use crate::cli_detect::find_binary;
use crate::config::AppConfig;
use crate::domain::RadarSignal;
use crate::engine::{self, AsrCorrectionItem, CleanedTurn};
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
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex as StdMutex};
use tauri::{AppHandle, Emitter};
use tokio::sync::{mpsc, Mutex};
use tokio::time::{sleep, Duration};
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use tokio_tungstenite::tungstenite::http::HeaderValue;
use tokio_tungstenite::tungstenite::Message;
use uuid::Uuid;

#[derive(Clone, Serialize)]
pub struct AsrEventPayload {
    pub candidate_id: String,
    pub channel: String,
    pub role: String,       // "interviewer" | "candidate"
    pub similarity: f32,    // 0.0 ~ 1.0
    pub source: String,     // "dual_track" | "voiceprint" | "cluster" | "fallback"
    pub text: String,
    pub ts: String,
    pub speaker_label: Option<String>,
}

#[derive(Clone, Serialize)]
pub struct AsrStatusPayload {
    pub running: bool,
    pub message: String,
}

#[derive(Clone, Serialize)]
pub struct AudioSlicePayload {
    pub candidate_id: String,
    pub chunk_index: usize,
    pub time_range: String,
    pub signals: Vec<RadarSignal>,
    pub corrections: Vec<AsrCorrectionItem>,
    pub cleaned_turns: Vec<CleanedTurn>,
}

struct TrackBState {
    buffer: Vec<u8>,
    asr_lines: Vec<String>,
    chunk_index: usize,
    chunk_sec: u32,
    chunk_bytes: usize,
    slice_dir: PathBuf,
    candidate_id: String,
    candidate_name: String,
    cfg: AppConfig,
}

struct ChannelSession {
    tx: mpsc::UnboundedSender<Vec<u8>>,
    closing: Arc<AtomicBool>,
    ring: Arc<StdMutex<AudioRingBuffer>>,
    pcm_file: Option<Arc<StdMutex<File>>>,
    pcm_path: Option<PathBuf>,
    track_b: Option<Arc<StdMutex<TrackBState>>>,
    task_handle: tokio::task::JoinHandle<()>,
}

#[derive(Default)]
pub struct AsrManager {
    sessions: Mutex<HashMap<String, ChannelSession>>,
    vp: Arc<StdMutex<VoiceprintManager>>,
}

fn transcode_pcm_to_mp3(pcm_path: &Path, mp3_path: &Path) -> bool {
    let Some(ffmpeg) = find_binary("ffmpeg") else {
        return false;
    };
    Command::new(ffmpeg)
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
        .output()
        .map(|o| o.status.success() && mp3_path.is_file())
        .unwrap_or(false)
}

fn fmt_mmss(sec: usize) -> String {
    format!("{:02}:{:02}", sec / 60, sec % 60)
}

struct TrackBJob {
    app: AppHandle,
    cfg: AppConfig,
    candidate_id: String,
    candidate_name: String,
    chunk_index: usize,
    time_range: String,
    asr_window_text: String,
    slice_dir: PathBuf,
    pcm_bytes: Vec<u8>,
}

fn spawn_track_b_slice(job: TrackBJob) {
    tokio::spawn(async move {
        let _ = fs::create_dir_all(&job.slice_dir);
        let raw_path = job.slice_dir.join(format!("chunk_{:03}.pcm", job.chunk_index));
        let mp3_path = job.slice_dir.join(format!("chunk_{:03}.mp3", job.chunk_index));
        if fs::write(&raw_path, &job.pcm_bytes).is_err() {
            return;
        }
        let target = if transcode_pcm_to_mp3(&raw_path, &mp3_path) {
            let _ = fs::remove_file(&raw_path);
            mp3_path
        } else {
            return;
        };

        let _ = job.app.emit(
            "asr-status",
            AsrStatusPayload {
                running: true,
                message: format!(
                    "Track B 正在对照 ASR 复核第 {} 段原声（{}）…",
                    job.chunk_index, job.time_range
                ),
            },
        );

        if let Ok(review) = engine::review_audio_slice_with_asr(
            &job.cfg,
            &target.display().to_string(),
            &job.candidate_name,
            &job.time_range,
            &job.asr_window_text,
        )
        .await
        {
            if !review.signals.is_empty()
                || !review.corrections.is_empty()
                || !review.cleaned_turns.is_empty()
            {
                let _ = job.app.emit(
                    "audio-calibration",
                    AudioSlicePayload {
                        candidate_id: job.candidate_id,
                        chunk_index: job.chunk_index,
                        time_range: job.time_range,
                        signals: review.signals,
                        corrections: review.corrections,
                        cleaned_turns: review.cleaned_turns,
                    },
                );
            }
        }
    });
}

impl AsrManager {
    /// 启动单麦声纹（mode = "single"）或线上双轨（mode = "dual"）实时转写
    pub async fn start_mode(
        &self,
        app: AppHandle,
        cfg: &AppConfig,
        candidate_id: &str,
        candidate_name: &str,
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
            self.start_channel(app.clone(), cfg, candidate_id, candidate_name, ch, record_file)
                .await?;
        }
        Ok(())
    }

    async fn start_channel(
        &self,
        app: AppHandle,
        cfg: &AppConfig,
        candidate_id: &str,
        candidate_name: &str,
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

        let stamp = Local::now().format("%Y%m%d_%H%M%S").to_string();
        let safe_cid: String = candidate_id
            .chars()
            .filter(|c| c.is_alphanumeric() || *c == '-' || *c == '_')
            .collect();

        let (pcm_file, pcm_path, track_b) = if record_file {
            let audio_dir = app_data_dir()?.join("sessions").join("audio");
            fs::create_dir_all(&audio_dir).map_err(|e| format!("创建录音目录失败: {e}"))?;
            let path = audio_dir.join(format!("{safe_cid}_{stamp}.pcm"));
            let file = OpenOptions::new()
                .create(true)
                .write(true)
                .truncate(true)
                .open(&path)
                .map_err(|e| format!("创建录音文件失败: {e}"))?;

            let tb = if cfg.audio_analysis_enabled && cfg.analyzer_backend == "agy" {
                let slice_dir = audio_dir.join(format!("{safe_cid}_{stamp}_slices"));
                let csec = cfg.audio_chunk_sec.max(30);
                Some(Arc::new(StdMutex::new(TrackBState {
                    buffer: Vec::new(),
                    asr_lines: Vec::new(),
                    chunk_index: 0,
                    chunk_sec: csec,
                    chunk_bytes: (csec as usize) * 16000 * 2,
                    slice_dir,
                    candidate_id: candidate_id.to_string(),
                    candidate_name: candidate_name.to_string(),
                    cfg: cfg.clone(),
                })))
            } else {
                None
            };
            (Some(Arc::new(StdMutex::new(file))), Some(path), tb)
        } else {
            (None, None, None)
        };

        let (tx, mut rx) = mpsc::unbounded_channel::<Vec<u8>>();
        let closing = Arc::new(AtomicBool::new(false));
        let closing_clone = closing.clone();
        let ring = Arc::new(StdMutex::new(AudioRingBuffer::new(180)));
        let ring_clone = ring.clone();
        let vp_clone = self.vp.clone();
        let tb_for_task = track_b.clone();
        let threshold = cfg.vp_threshold;
        let ch_name = channel.to_string();
        let app_clone = app.clone();
        let cand_id = candidate_id.to_string();

        // 后台连接循环：支持握手缓冲 + 断线自动重连（最多 10 次）+ 时间偏移对齐
        let task_handle = tokio::spawn(async move {
            let mut time_offset_ms: u64 = 0;
            let mut last_end_ms: u64 = 0;
            let mut retries: u32 = 0;
            let mut pending: Vec<Vec<u8>> = Vec::new();

            while !closing_clone.load(Ordering::Relaxed) && retries <= 10 {
                let ws_url = "wss://dashscope.aliyuncs.com/api-ws/v1/inference";
                let Ok(mut req) = ws_url.into_client_request() else {
                    break;
                };
                let Ok(auth_val) = HeaderValue::from_str(&format!("Bearer {api_key}")) else {
                    let _ = app_clone.emit("asr-error", "无效的 DASHSCOPE_API_KEY 字符".to_string());
                    break;
                };
                req.headers_mut().insert("Authorization", auth_val);
                req.headers_mut()
                    .insert("user-agent", HeaderValue::from_static("interview-copilot/0.3"));

                let conn = tokio_tungstenite::connect_async(req).await;
                let Ok((ws_stream, _)) = conn else {
                    retries += 1;
                    let _ = app_clone.emit(
                        "asr-status",
                        AsrStatusPayload {
                            running: true,
                            message: format!("[{ch_name}] 连接失败，正在第 {retries} 次重连…"),
                        },
                    );
                    sleep(Duration::from_secs(1)).await;
                    continue;
                };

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
                if write.send(Message::Text(run_task.to_string().into())).await.is_err() {
                    retries += 1;
                    sleep(Duration::from_secs(1)).await;
                    continue;
                }

                let mut started = false;
                let mut fatal_err = false;
                let status_msg = if retries == 0 {
                    format!("[{ch_name}] 实时转写已连接")
                } else {
                    format!("[{ch_name}] 已自动重连（第 {retries} 次）")
                };
                retries = 0;
                let _ = app_clone.emit(
                    "asr-status",
                    AsrStatusPayload {
                        running: true,
                        message: status_msg,
                    },
                );

                loop {
                    tokio::select! {
                        maybe_pcm = rx.recv() => {
                            match maybe_pcm {
                                Some(bytes) if !bytes.is_empty() => {
                                    if !started {
                                        pending.push(bytes);
                                        if pending.len() > 60 {
                                            pending.remove(0);
                                        }
                                    } else if write.send(Message::Binary(bytes.into())).await.is_err() {
                                        break;
                                    }
                                }
                                None => {
                                    closing_clone.store(true, Ordering::Relaxed);
                                    let finish = json!({
                                        "header": {
                                            "action": "finish-task",
                                            "task_id": task_id,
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
                                        if event == "task-started" {
                                            started = true;
                                            for buf in pending.drain(..) {
                                                let _ = write.send(Message::Binary(buf.into())).await;
                                            }
                                        } else if event == "result-generated" {
                                            let sentence = &v["payload"]["output"]["sentence"];
                                            let text = sentence["text"].as_str().unwrap_or("").trim();
                                            if text.is_empty() {
                                                continue;
                                            }
                                            let is_end = sentence["sentence_end"].as_bool().unwrap_or(false);
                                            let ts = Local::now().format("%H:%M:%S").to_string();
                                            let begin_ms = sentence["begin_time"].as_u64().unwrap_or(0) + time_offset_ms;
                                            let end_ms = sentence["end_time"].as_u64().unwrap_or(sentence["begin_time"].as_u64().unwrap_or(0) + 400) + time_offset_ms;
                                            if end_ms > last_end_ms {
                                                last_end_ms = end_ms;
                                            }

                                            if is_end {
                                                let (mut role, similarity, mut source, speaker_label) = if ch_name == "interviewer" || ch_name == "candidate" {
                                                    (ch_name.clone(), 1.0, "dual_track".to_string(), None)
                                                } else {
                                                    let pcm_slice = ring_clone
                                                        .lock()
                                                        .map(|rb| rb.slice_ms(begin_ms, end_ms, 120))
                                                        .unwrap_or_default();
                                                    if let Ok(mut vp) = vp_clone.lock() {
                                                        let dec = vp.classify(&pcm_slice, threshold);
                                                        (dec.role, dec.similarity, dec.source, dec.speaker_label)
                                                    } else {
                                                        ("candidate".to_string(), 0.0, "fallback".to_string(), None)
                                                    }
                                                };
                                                // 多面试官对 1 候选人场景：声纹未命中或盲聚类置信度偏低时，结合提问/自述语义智能校准
                                                if source == "fallback" || (source == "cluster" && similarity < 0.62) {
                                                    let is_interviewer_cue = text.contains("介绍一下")
                                                        || text.contains("讲讲你")
                                                        || text.contains("说说你")
                                                        || text.contains("你平时")
                                                        || text.contains("你觉得")
                                                        || text.contains("能接受")
                                                        || text.contains("为什么离职")
                                                        || text.contains("期望薪资")
                                                        || text.contains("有什么想问")
                                                        || text.contains("我们这边")
                                                        || text.ends_with("吗？")
                                                        || text.ends_with("呢？");
                                                    let is_candidate_cue = text.starts_with("我之前")
                                                        || text.starts_with("我在上家")
                                                        || text.starts_with("我主要负责")
                                                        || text.starts_with("我毕业")
                                                        || text.starts_with("我目前");
                                                    if is_interviewer_cue && !is_candidate_cue {
                                                        role = "interviewer".to_string();
                                                        source = "semantic".to_string();
                                                    } else if is_candidate_cue && !is_interviewer_cue {
                                                        role = "candidate".to_string();
                                                        source = "semantic".to_string();
                                                    }
                                                }
                                                if let Some(tb_arc) = &tb_for_task {
                                                    if let Ok(mut tb) = tb_arc.lock() {
                                                        let role_cn = if role == "interviewer" {
                                                            speaker_label.as_deref().unwrap_or("面试官")
                                                        } else {
                                                            "候选人"
                                                        };
                                                        tb.asr_lines.push(format!("[{}] {}: {}", ts, role_cn, text));
                                                    }
                                                }
                                                let _ = app_clone.emit("asr-final", AsrEventPayload {
                                                    candidate_id: cand_id.clone(),
                                                    channel: ch_name.clone(),
                                                    role,
                                                    similarity,
                                                    source,
                                                    text: text.to_string(),
                                                    ts,
                                                    speaker_label,
                                                });
                                            } else {
                                                let preview_role = if ch_name == "interviewer" { "interviewer" } else { "candidate" };
                                                let _ = app_clone.emit("asr-partial", AsrEventPayload {
                                                    candidate_id: cand_id.clone(),
                                                    channel: ch_name.clone(),
                                                    role: preview_role.to_string(),
                                                    similarity: 0.0,
                                                    source: "partial".to_string(),
                                                    text: text.to_string(),
                                                    ts,
                                                    speaker_label: None,
                                                });
                                            }
                                        } else if event == "task-failed" {
                                            let err = v["header"]["error_message"]
                                                .as_str()
                                                .unwrap_or("百炼 ASR 返回 task-failed");
                                            let _ = app_clone.emit("asr-error", format!("[{ch_name}] {err}"));
                                            fatal_err = true;
                                            break;
                                        } else if event == "task-finished" {
                                            break;
                                        }
                                    }
                                }
                                Some(Err(_)) | None => break,
                                _ => {}
                            }
                        }
                    }
                }

                if fatal_err || closing_clone.load(Ordering::Relaxed) {
                    break;
                }
                time_offset_ms = last_end_ms;
                retries += 1;
                sleep(Duration::from_millis(900)).await;
            }
        });

        let mut guard = self.sessions.lock().await;
        guard.insert(
            channel.to_string(),
            ChannelSession {
                tx,
                closing,
                ring,
                pcm_file,
                pcm_path,
                track_b,
                task_handle,
            },
        );
        Ok(())
    }

    pub async fn push_pcm_base64(
        &self,
        app: &AppHandle,
        channel: &str,
        pcm_base64: &str,
    ) -> Result<(), String> {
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
            // Track B：累计满 chunk_sec（默认 90s）自动异步切片精听
            if let Some(tb_arc) = &sess.track_b {
                if let Ok(mut tb) = tb_arc.lock() {
                    tb.buffer.extend_from_slice(&bytes);
                    if tb.buffer.len() >= tb.chunk_bytes {
                        let n = tb.chunk_bytes;
                        let slice_bytes: Vec<u8> = tb.buffer.drain(..n).collect();
                        let start_s = tb.chunk_index * (tb.chunk_sec as usize);
                        tb.chunk_index += 1;
                        let end_s = tb.chunk_index * (tb.chunk_sec as usize);
                        let time_range = format!("{}–{}", fmt_mmss(start_s), fmt_mmss(end_s));
                        let asr_win = std::mem::take(&mut tb.asr_lines).join("\n");
                        spawn_track_b_slice(TrackBJob {
                            app: app.clone(),
                            cfg: tb.cfg.clone(),
                            candidate_id: tb.candidate_id.clone(),
                            candidate_name: tb.candidate_name.clone(),
                            chunk_index: tb.chunk_index,
                            time_range,
                            asr_window_text: asr_win,
                            slice_dir: tb.slice_dir.clone(),
                            pcm_bytes: slice_bytes,
                        });
                    }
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
            sess.closing.store(true, Ordering::Relaxed);
            drop(sess.tx);
            let _ = tokio::time::timeout(Duration::from_secs(3), sess.task_handle).await;
            drop(sess.pcm_file);

            // 若 Track B 尾片 >= 3 秒（96000 字节），异步补跑最后一段对照 ASR 复核
            if let Some(tb_arc) = sess.track_b {
                if let Ok(mut tb) = tb_arc.lock() {
                    if tb.buffer.len() >= 16000 * 2 * 3 {
                        let tail = std::mem::take(&mut tb.buffer);
                        let start_s = tb.chunk_index * (tb.chunk_sec as usize);
                        tb.chunk_index += 1;
                        let end_s = start_s + (tail.len() / (16000 * 2));
                        let time_range = format!("{}–{} 尾片", fmt_mmss(start_s), fmt_mmss(end_s));
                        let asr_win = std::mem::take(&mut tb.asr_lines).join("\n");
                        spawn_track_b_slice(TrackBJob {
                            app: app.clone(),
                            cfg: tb.cfg.clone(),
                            candidate_id: tb.candidate_id.clone(),
                            candidate_name: tb.candidate_name.clone(),
                            chunk_index: tb.chunk_index,
                            time_range,
                            asr_window_text: asr_win,
                            slice_dir: tb.slice_dir.clone(),
                            pcm_bytes: tail,
                        });
                    }
                }
            }

            if let Some(pcm_path) = sess.pcm_path {
                let size = fs::metadata(&pcm_path).map(|m| m.len()).unwrap_or(0);
                if size < 3200 {
                    let _ = fs::remove_file(&pcm_path);
                    continue;
                }
                let mp3_path = pcm_path.with_extension("mp3");
                if transcode_pcm_to_mp3(&pcm_path, &mp3_path) {
                    let _ = fs::remove_file(&pcm_path);
                    saved_audio = Some(mp3_path.display().to_string());
                } else {
                    saved_audio = Some(pcm_path.display().to_string());
                }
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

/// 开始收听前一键检测百炼实时 ASR 连通性、Key 与额度状态（握手等待 task-started）
pub async fn test_asr_connection(cfg: &AppConfig) -> Result<String, String> {
    let api_key = cfg.dashscope_api_key.trim().to_string();
    if api_key.is_empty() {
        return Err("未填写阿里云百炼 DASHSCOPE_API_KEY，请先到「全局设置 → 语音转写与声纹」配置".to_string());
    }
    let model = if cfg.dashscope_asr_model.trim().is_empty() {
        "paraformer-realtime-v2".to_string()
    } else {
        cfg.dashscope_asr_model.trim().to_string()
    };

    let ws_url = "wss://dashscope.aliyuncs.com/api-ws/v1/inference";
    let mut req = ws_url
        .into_client_request()
        .map_err(|e| format!("构造 ASR WebSocket 请求失败: {e}"))?;
    let auth_val = HeaderValue::from_str(&format!("Bearer {api_key}"))
        .map_err(|_| "无效的 DASHSCOPE_API_KEY 字符".to_string())?;
    req.headers_mut().insert("Authorization", auth_val);
    req.headers_mut()
        .insert("user-agent", HeaderValue::from_static("interview-copilot/0.8"));

    let (ws_stream, _) = tokio::time::timeout(
        Duration::from_secs(8),
        tokio_tungstenite::connect_async(req),
    )
    .await
    .map_err(|_| "连接百炼 ASR 超时（8 秒），请检查网络或代理".to_string())?
    .map_err(|e| format!("连接百炼 ASR 失败: {e}"))?;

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
                "sample_rate": 16000
            },
            "input": {}
        }
    });
    write
        .send(Message::Text(run_task.to_string().into()))
        .await
        .map_err(|e| format!("发送 ASR 握手指令失败: {e}"))?;

    let wait_res = tokio::time::timeout(Duration::from_secs(8), async {
        while let Some(msg) = read.next().await {
            match msg {
                Ok(Message::Text(txt)) => {
                    if let Ok(v) = serde_json::from_str::<Value>(&txt) {
                        let event = v["header"]["event"].as_str().unwrap_or("");
                        if event == "task-started" {
                            return Ok(format!("百炼实时 ASR ({model}) 连通正常，额度与通道已就绪"));
                        } else if event == "task-failed" {
                            let err = v["header"]["error_message"]
                                .as_str()
                                .unwrap_or("百炼 ASR 返回 task-failed");
                            return Err(err.to_string());
                        }
                    }
                }
                Ok(Message::Close(_)) | Err(_) => {
                    return Err("百炼 ASR 连接异常断开，请检查 API Key 是否有效".to_string());
                }
                _ => {}
            }
        }
        Err("未收到百炼 ASR 握手响应".to_string())
    })
    .await
    .map_err(|_| "等待百炼 ASR 握手超时（8 秒）".to_string())?;

    let finish = json!({
        "header": {
            "action": "finish-task",
            "task_id": task_id,
            "streaming": "duplex"
        },
        "payload": { "input": {} }
    });
    let _ = write.send(Message::Text(finish.to_string().into())).await;
    let _ = write.close().await;
    wait_res
}
