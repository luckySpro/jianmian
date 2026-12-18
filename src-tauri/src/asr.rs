use crate::cli_detect::find_binary;
use crate::config::AppConfig;
use crate::storage::app_data_dir;
use crate::voiceprint::{AudioRingBuffer, VoiceprintManager};
use base64::Engine as _;
use chrono::Local;
use futures_util::{SinkExt, StreamExt};
use serde::Serialize;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::fs::{self, File, OpenOptions};
use std::io::Write;
use std::path::PathBuf;
use std::process::Command;
use std::sync::{Arc, Mutex as StdMutex};
use tauri::{AppHandle, Emitter};
use tokio::sync::{mpsc, Mutex};
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use tokio_tungstenite::tungstenite::http::HeaderValue;
use tokio_tungstenite::tungstenite::Message;
use uuid::Uuid;

#[derive(Clone, Serialize)]
pub struct AsrEventPayload {
    pub channel: String,
    pub role: String,       // "interviewer" | "candidate"
    pub similarity: f32,    // 0.0 ~ 1.0
    pub source: String,     // "dual_track" | "voiceprint" | "cluster" | "fallback"
    pub text: String,
    pub ts: String,
}

#[derive(Clone, Serialize)]
pub struct AsrStatusPayload {
    pub running: bool,
    pub message: String,
}

struct ChannelSession {
    tx: mpsc::UnboundedSender<Vec<u8>>,
    ring: Arc<StdMutex<AudioRingBuffer>>,
    pcm_file: Option<Arc<StdMutex<File>>>,
    pcm_path: Option<PathBuf>,
    task_handle: tokio::task::JoinHandle<()>,
}

#[derive(Default)]
pub struct AsrManager {
    sessions: Mutex<HashMap<String, ChannelSession>>,
    vp: Arc<StdMutex<VoiceprintManager>>,
}

impl AsrManager {
    /// 启动单麦声纹（mode = "single"）或线上双轨（mode = "dual"）实时转写
    pub async fn start_mode(
        &self,
        app: AppHandle,
        cfg: &AppConfig,
        candidate_id: &str,
        mode: &str,
    ) -> Result<(), String> {
        self.stop_all(app.clone()).await?;
        if let Ok(mut vp) = self.vp.lock() {
            vp.reset_session();
        }

        let channels: Vec<(&str, bool)> = if mode == "dual" {
            vec![("interviewer", false), ("candidate", true)]
        } else {
            vec![("single", true)]
        };

        for (ch, record_file) in channels {
            self.start_channel(app.clone(), cfg, candidate_id, ch, record_file)
                .await?;
        }
        Ok(())
    }

    async fn start_channel(
        &self,
        app: AppHandle,
        cfg: &AppConfig,
        candidate_id: &str,
        channel: &str,
        record_file: bool,
    ) -> Result<(), String> {
        let api_key = cfg.dashscope_api_key.trim().to_string();
        if api_key.is_empty() {
            return Err(
                "未配置阿里云百炼 DASHSCOPE_API_KEY，请先在「模型与本地 CLI」设置页填写"
                    .to_string(),
            );
        }
        let model = if cfg.dashscope_asr_model.trim().is_empty() {
            "paraformer-realtime-v2".to_string()
        } else {
            cfg.dashscope_asr_model.trim().to_string()
        };

        let (pcm_file, pcm_path) = if record_file {
            let audio_dir = app_data_dir()?.join("sessions").join("audio");
            fs::create_dir_all(&audio_dir).map_err(|e| format!("创建录音目录失败: {e}"))?;
            let stamp = Local::now().format("%Y%m%d_%H%M%S");
            let safe_cid: String = candidate_id
                .chars()
                .filter(|c| c.is_alphanumeric() || *c == '-' || *c == '_')
                .collect();
            let path = audio_dir.join(format!("{safe_cid}_{stamp}.pcm"));
            let file = OpenOptions::new()
                .create(true)
                .write(true)
                .truncate(true)
                .open(&path)
                .map_err(|e| format!("创建录音文件失败: {e}"))?;
            (Some(Arc::new(StdMutex::new(file))), Some(path))
        } else {
            (None, None)
        };

        let ws_url = "wss://dashscope.aliyuncs.com/api-ws/v1/inference";
        let mut req = ws_url
            .into_client_request()
            .map_err(|e| format!("构造 WebSocket 请求失败: {e}"))?;
        req.headers_mut().insert(
            "Authorization",
            HeaderValue::from_str(&format!("Bearer {api_key}"))
                .map_err(|e| format!("无效的 API Key 字符: {e}"))?,
        );
        req.headers_mut()
            .insert("user-agent", HeaderValue::from_static("interview-copilot/0.2"));

        let (ws_stream, _) = tokio_tungstenite::connect_async(req)
            .await
            .map_err(|e| format!("[{channel}] 连接阿里云百炼 ASR 失败: {e}"))?;
        let (mut write, mut read) = ws_stream.split();

        let task_id = Uuid::new_v4().simple().to_string();
        let run_task = json!({
            "header": {
                "action": "run-task",
                "task_id": task_id,
                "streaming": "duplex"
            },
            "payload": {
                "task_group": "audio",
                "task": "asr",
                "function": "recognition",
                "model": model,
                "parameters": {
                    "format": "pcm",
                    "sample_rate": 16000,
                    "max_sentence_silence": 800,
                    "punctuation_prediction_enabled": true,
                    "inverse_text_normalization_enabled": true
                },
                "input": {}
            }
        });
        write
            .send(Message::Text(run_task.to_string().into()))
            .await
            .map_err(|e| format!("[{channel}] 发送 run-task 失败: {e}"))?;

        let (tx, mut rx) = mpsc::unbounded_channel::<Vec<u8>>();
        let ring = Arc::new(StdMutex::new(AudioRingBuffer::new(120)));
        let ring_clone = ring.clone();
        let vp_clone = self.vp.clone();
        let threshold = cfg.vp_threshold;
        let ch_name = channel.to_string();
        let app_clone = app.clone();
        let tid_clone = task_id.clone();

        let task_handle = tokio::spawn(async move {
            let _ = app_clone.emit(
                "asr-status",
                AsrStatusPayload {
                    running: true,
                    message: format!("[{ch_name}] 实时转写已连接"),
                },
            );

            loop {
                tokio::select! {
                    maybe_pcm = rx.recv() => {
                        match maybe_pcm {
                            Some(bytes) if !bytes.is_empty() => {
                                if write.send(Message::Binary(bytes.into())).await.is_err() {
                                    break;
                                }
                            }
                            None => {
                                let finish = json!({
                                    "header": {
                                        "action": "finish-task",
                                        "task_id": tid_clone,
                                        "streaming": "duplex"
                                    },
                                    "payload": { "input": {} }
                                });
                                let _ = write.send(Message::Text(finish.to_string().into())).await;
                                let _ = write.close().await;
                                break;
                            }
                            _ => {}
                        }
                    }
                    maybe_msg = read.next() => {
                        match maybe_msg {
                            Some(Ok(Message::Text(txt))) => {
                                if let Ok(v) = serde_json::from_str::<Value>(&txt) {
                                    let event = v["header"]["event"].as_str().unwrap_or("");
                                    if event == "result-generated" {
                                        let sentence = &v["payload"]["output"]["sentence"];
                                        let text = sentence["text"].as_str().unwrap_or("").trim();
                                        if text.is_empty() {
                                            continue;
                                        }
                                        let is_end = sentence["sentence_end"].as_bool().unwrap_or(false);
                                        let ts = Local::now().format("%H:%M:%S").to_string();

                                        if is_end {
                                            let (role, similarity, source) = if ch_name == "interviewer" || ch_name == "candidate" {
                                                (ch_name.clone(), 1.0, "dual_track".to_string())
                                            } else {
                                                let begin_ms = sentence["begin_time"].as_u64().unwrap_or(0);
                                                let end_ms = sentence["end_time"].as_u64().unwrap_or(begin_ms + 400);
                                                let pcm_slice = ring_clone
                                                    .lock()
                                                    .map(|rb| rb.slice_ms(begin_ms, end_ms, 120))
                                                    .unwrap_or_default();
                                                if let Ok(mut vp) = vp_clone.lock() {
                                                    let dec = vp.classify(&pcm_slice, threshold);
                                                    (dec.role, dec.similarity, dec.source)
                                                } else {
                                                    ("candidate".to_string(), 0.0, "fallback".to_string())
                                                }
                                            };
                                            let _ = app_clone.emit("asr-final", AsrEventPayload {
                                                channel: ch_name.clone(),
                                                role,
                                                similarity,
                                                source,
                                                text: text.to_string(),
                                                ts,
                                            });
                                        } else {
                                            let preview_role = if ch_name == "interviewer" { "interviewer" } else { "candidate" };
                                            let _ = app_clone.emit("asr-partial", AsrEventPayload {
                                                channel: ch_name.clone(),
                                                role: preview_role.to_string(),
                                                similarity: 0.0,
                                                source: "partial".to_string(),
                                                text: text.to_string(),
                                                ts,
                                            });
                                        }
                                    } else if event == "task-failed" {
                                        let err = v["header"]["error_message"]
                                            .as_str()
                                            .unwrap_or("百炼 ASR 返回 task-failed");
                                        let _ = app_clone.emit("asr-error", format!("[{ch_name}] {err}"));
                                        break;
                                    } else if event == "task-finished" {
                                        break;
                                    }
                                }
                            }
                            Some(Err(e)) => {
                                let _ = app_clone.emit("asr-error", format!("[{ch_name}] ASR 连接中断: {e}"));
                                break;
                            }
                            None => break,
                            _ => {}
                        }
                    }
                }
            }
        });

        let mut guard = self.sessions.lock().await;
        guard.insert(
            channel.to_string(),
            ChannelSession {
                tx,
                ring,
                pcm_file,
                pcm_path,
                task_handle,
            },
        );
        Ok(())
    }

    pub async fn push_pcm_base64(&self, channel: &str, pcm_base64: &str) -> Result<(), String> {
        let bytes = base64::engine::general_purpose::STANDARD
            .decode(pcm_base64)
            .map_err(|e| format!("解码 PCM Base64 失败: {e}"))?;
        let guard = self.sessions.lock().await;
        if let Some(sess) = guard.get(channel) {
            if let Ok(mut rb) = sess.ring.lock() {
                rb.append_le_bytes(&bytes);
            }
            if let Some(f_arc) = &sess.pcm_file {
                if let Ok(mut f) = f_arc.lock() {
                    let _ = f.write_all(&bytes);
                }
            }
            let _ = sess.tx.send(bytes);
        }
        Ok(())
    }

    pub async fn stop_all(&self, app: AppHandle) -> Result<Option<String>, String> {
        let drained: Vec<(String, ChannelSession)> = {
            let mut guard = self.sessions.lock().await;
            guard.drain().collect()
        };
        if drained.is_empty() {
            return Ok(None);
        }

        let mut saved_audio: Option<String> = None;
        for (_, sess) in drained {
            drop(sess.tx);
            let _ =
                tokio::time::timeout(std::time::Duration::from_secs(3), sess.task_handle).await;
            drop(sess.pcm_file);

            if let Some(pcm_path) = sess.pcm_path {
                let size = fs::metadata(&pcm_path).map(|m| m.len()).unwrap_or(0);
                if size < 3200 {
                    let _ = fs::remove_file(&pcm_path);
                    continue;
                }
                if let Some(ffmpeg) = find_binary("ffmpeg") {
                    let mp3_path = pcm_path.with_extension("mp3");
                    let status = Command::new(ffmpeg)
                        .args([
                            "-y",
                            "-f",
                            "s16le",
                            "-ar",
                            "16000",
                            "-ac",
                            "1",
                            "-i",
                            &pcm_path.display().to_string(),
                            "-b:a",
                            "24k",
                            &mp3_path.display().to_string(),
                        ])
                        .output();
                    if let Ok(o) = status {
                        if o.status.success() && mp3_path.is_file() {
                            let _ = fs::remove_file(&pcm_path);
                            saved_audio = Some(mp3_path.display().to_string());
                            continue;
                        }
                    }
                }
                saved_audio = Some(pcm_path.display().to_string());
            }
        }

        let _ = app.emit(
            "asr-status",
            AsrStatusPayload {
                running: false,
                message: "已停止收听".to_string(),
            },
        );
        Ok(saved_audio)
    }
}
