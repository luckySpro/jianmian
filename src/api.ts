import { invoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import { getCurrentWebview } from "@tauri-apps/api/webview";
import { confirm, open, save } from "@tauri-apps/plugin-dialog";
import type {
  ImportBatchResult,
  AnalysisResult,
  AppConfig,
  AsrEventPayload,
  AsrStatusPayload,
  AudioReconstructResult,
  AudioSlicePayload,
  Candidate,
  CliToolStatus,
  ExportFormat,
  FinalReport,
  JjDimScore,
  JjLibraryAskResult,
  JjLibrarySummary,
  JjMeInfo,
  ModelList,
  ParsedResumeMeta,
  Position,
  RoundKey,
  RadarSignal,
  Rubric,
  ScoreTrail,
  UpdateInfo,
  VoiceprintSummary,
} from "./types";
import { ROUND_LABELS } from "./rounds";

export const isTauri = () => typeof window !== "undefined" && "__TAURI_INTERNALS__" in window;

/**
 * 危险操作确认。必须 await：dialog 插件会把 window.confirm 换成异步版本，
 * 直接写 `!window.confirm()` 永远不会拦住操作。
 */
export async function confirmDanger(message: string): Promise<boolean> {
  if (!isTauri()) return window.confirm(message);
  return confirm(message, { title: "请确认", kind: "warning", okLabel: "确定", cancelLabel: "取消" });
}

/** 取走启动时的数据恢复提示 */
export async function takeStorageNotices(): Promise<string[]> {
  if (!isTauri()) return [];
  return invoke<string[]>("cmd_take_storage_notices");
}

export async function detectLocalClis(): Promise<CliToolStatus[]> {
  if (isTauri()) {
    return invoke<CliToolStatus[]>("cmd_detect_local_clis");
  }
  return [
    { id: "agy", name: "Antigravity CLI (agy)", category: "ai_cli", available: true, path: "/Users/lucky/.local/bin/agy", version: "agy (浏览器演示)", note: "双通道文字+原声精听首选" },
    { id: "claude", name: "Claude Code CLI", category: "ai_cli", available: true, path: "/Users/lucky/.local/bin/claude", version: "claude (浏览器演示)", note: "支持作为文字分析/简历解析引擎" },
    { id: "ffmpeg", name: "FFmpeg 音频引擎", category: "media_tool", available: true, path: "/opt/homebrew/bin/ffmpeg", version: "ffmpeg (浏览器演示)", note: "用于原声切片与 MP3 归档" },
    { id: "pdftotext", name: "Poppler pdftotext", category: "media_tool", available: true, path: "/opt/homebrew/bin/pdftotext", version: "pdftotext (浏览器演示)", note: "用于提取 PDF 简历文本层" },
  ];
}

export async function listModels(cfg: AppConfig): Promise<ModelList> {
  if (isTauri()) return invoke<ModelList>("cmd_list_models", { cfg });
  const demo: Record<string, string[]> = {
    agy: ["gemini-4-hydrogen-medium", "gemini-helium-medium", "gemini-4-carbon-medium", "gemini-3.8-flash-medium"],
    claude: ["sonnet", "opus", "haiku"],
    codex: ["gpt-6.3-astra", "gpt-6.2-sol"],
    gemini: ["auto", "pro", "flash"],
    ollama: ["qwen3:8b"],
    openai_compatible: ["gpt-4o-mini"],
  };
  const ids = demo[cfg.analyzer_backend] ?? [];
  return {
    models: ids.map((id) => ({ id, label: id })),
    recommended: ids[0] ?? "",
    note: "浏览器演示列表，桌面端会读取所选引擎的实际模型",
  };
}

export async function loadConfig(): Promise<AppConfig> {
  if (isTauri()) return invoke<AppConfig>("cmd_load_config");
  const raw = localStorage.getItem("ic_config");
  if (raw) return JSON.parse(raw) as AppConfig;
  return {
    analyzer_backend: "agy",
    custom_cli_path: "",
    text_model: "gemini-4-hydrogen-medium",
    audio_model: "gemini-4-carbon-medium",
    parse_model: "gemini-4-hydrogen-medium",
    openai_base_url: "https://api.openai.com/v1",
    openai_api_key: "",
    openai_model: "gpt-4o-mini",
    dashscope_api_key: "",
    dashscope_asr_model: "paraformer-realtime-v2",
    speaker_threshold: 0.4,
    qwen_fallback_enabled: true,
    qwen_text_model: "qwen3.7-plus",
    qwen_audio_model: "qwen3.8-omni-flash",
    auto_analyze_interval_sec: 15,
    audio_chunk_sec: 90,
    audio_analysis_enabled: true,
    theme: "dark",
    locale: "zh-CN",
    mic_device_id: "",
    secondary_device_id: "display",
    q_avoid_repeat: true,
    q_dual_track_mode: true,
    q_include_watch_for: true,
    q_auto_fill_blindspots: true,
    q_lock_active_on_refresh: true,
    q_target_duration_min: 30,
    q_custom_rules: "",
    jj_enabled: false,
    jj_base_url: "http://127.0.0.1:9010",
    jj_api_key: "",
    jj_subject: "user:interviewer",
  };
}

export async function saveConfig(cfg: AppConfig): Promise<AppConfig> {
  if (isTauri()) return invoke<AppConfig>("cmd_save_config", { cfg });
  localStorage.setItem("ic_config", JSON.stringify(cfg));
  return cfg;
}

export async function resetConfig(): Promise<AppConfig> {
  if (isTauri()) return invoke<AppConfig>("cmd_reset_config");
  localStorage.removeItem("ic_config");
  return loadConfig();
}

export async function loadPositions(): Promise<Position[]> {
  if (isTauri()) return invoke<Position[]>("cmd_load_positions");
  const rub = await loadRubric();
  return [
    {
      id: "pos-default",
      title: rub.role_title,
      created_at: "2026-12-19",
      expanded: true,
      rubric: rub,
      candidates: [],
    },
  ];
}

export async function savePositions(positions: Position[]): Promise<void> {
  if (isTauri()) await invoke("cmd_save_positions", { positions });
}

export async function createPosition(
  title?: string,
  rubric?: Rubric
): Promise<Position> {
  if (!isTauri()) throw new Error("请在桌面端新建岗位");
  return invoke<Position>("cmd_create_position", {
    title: title ?? null,
    rubric: rubric ?? null,
  });
}

export async function createCandidateInPosition(
  positionId: string,
  name: string,
  age = "",
  slot = "",
  modeHint = "online"
): Promise<Candidate> {
  if (!isTauri()) throw new Error("请在桌面端新建候选人");
  return invoke<Candidate>("cmd_create_candidate_in_position", {
    positionId,
    name,
    age,
    slot,
    modeHint,
  });
}

/** 可导入的简历格式，需与 Rust 端 extract_resume_text 保持一致 */
export const RESUME_EXTENSIONS = ["pdf", "docx", "doc", "md", "markdown"];

export const isResumeFile = (path: string) =>
  RESUME_EXTENSIONS.includes(path.split(".").pop()?.toLowerCase() ?? "");

export async function pickAndImportResumesToPosition(
  positionId: string
): Promise<ImportBatchResult> {
  if (!isTauri()) throw new Error("请在桌面端窗口中选择本地简历文件");
  const selected = await open({
    multiple: true,
    filters: [{ name: "简历 PDF / Word / Markdown（支持多选）", extensions: RESUME_EXTENSIONS }],
  });
  if (!selected) return { added: [], failed: [] };
  const filePaths = Array.isArray(selected) ? selected : [selected];
  if (!filePaths.length) return { added: [], failed: [] };
  return invoke<ImportBatchResult>("cmd_import_resumes_batch", {
    positionId,
    filePaths,
  });
}

export async function importResumesFromPaths(
  positionId: string,
  filePaths: string[]
): Promise<ImportBatchResult> {
  if (!isTauri() || !filePaths.length) return { added: [], failed: [] };
  return invoke<ImportBatchResult>("cmd_import_resumes_batch", {
    positionId,
    filePaths,
  });
}

export async function pickAndImportAudioForCandidate(
  positionId: string,
  candidateId: string
): Promise<string | null> {
  if (!isTauri()) throw new Error("请在桌面端窗口中选择本地录音文件");
  const selected = await open({
    multiple: false,
    filters: [
      {
        name: "音频 / 录音文件",
        extensions: ["mp3", "m4a", "wav", "aac", "ogg", "flac", "mp4", "webm"],
      },
    ],
  });
  if (typeof selected === "string" && selected) {
    return invoke<string>("cmd_import_audio_for_candidate", {
      positionId,
      candidateId,
      filePath: selected,
    });
  }
  return null;
}

export async function importAudioFromPath(
  positionId: string,
  candidateId: string,
  filePath: string
): Promise<string> {
  if (!isTauri()) throw new Error("请在桌面端窗口中上传录音");
  return invoke<string>("cmd_import_audio_for_candidate", {
    positionId,
    candidateId,
    filePath,
  });
}

export async function subscribeNativeFileDrop(handlers: {
  onHover: (x: number, y: number) => void;
  onDrop: (paths: string[], x: number, y: number) => void;
  onLeave: () => void;
}): Promise<UnlistenFn | null> {
  if (!isTauri()) return null;
  const webview = getCurrentWebview();
  return webview.onDragDropEvent((event) => {
    const dpr = window.devicePixelRatio || 1;
    const p = event.payload;
    if (p.type === "enter" || p.type === "over") {
      handlers.onHover(p.position.x / dpr, p.position.y / dpr);
    } else if (p.type === "drop") {
      handlers.onDrop(p.paths, p.position.x / dpr, p.position.y / dpr);
    } else {
      handlers.onLeave();
    }
  });
}

export async function pickAndReplaceCandidatePdf(
  positionId: string,
  candidateId: string
): Promise<Candidate | null> {
  if (!isTauri()) throw new Error("请在桌面端替换简历");
  const selected = await open({
    multiple: false,
    filters: [{ name: "简历 PDF / Word / Markdown", extensions: RESUME_EXTENSIONS }],
  });
  if (typeof selected === "string" && selected) {
    return invoke<Candidate>("cmd_replace_candidate_pdf", {
      positionId,
      candidateId,
      filePath: selected,
    });
  }
  return null;
}

export async function openFileInOs(filePath: string): Promise<void> {
  if (!isTauri()) throw new Error("请在桌面端打开本地文件");
  await invoke("cmd_open_file_in_os", { filePath });
}

const FORMAT_META: Record<ExportFormat, { name: string; ext: string }> = {
  md: { name: "Markdown 文档", ext: "md" },
  docx: { name: "Word 文档", ext: "docx" },
  xlsx: { name: "Excel 工作簿", ext: "xlsx" },
  pdf: { name: "PDF 文档", ext: "pdf" },
};

export async function exportCandidateWithFormat(
  candidate: Candidate,
  rubric: Rubric,
  format: ExportFormat
): Promise<string | null> {
  if (!isTauri()) throw new Error("请在桌面端导出文件");
  const meta = FORMAT_META[format];
  const safeName = candidate.name.replace(/[/\\:*?"<>|]/g, "_");
  const target = await save({
    defaultPath: `面试评估_${safeName}.${meta.ext}`,
    filters: [{ name: meta.name, extensions: [meta.ext] }],
  });
  if (!target) return null;
  await invoke("cmd_export_candidate_file", {
    candidate,
    rubric,
    format,
    outPath: target,
  });
  return target;
}

export async function exportPositionWithFormat(
  position: Position,
  format: ExportFormat
): Promise<string | null> {
  if (!isTauri()) throw new Error("请在桌面端导出文件");
  const meta = FORMAT_META[format];
  const safeTitle = position.title.replace(/[/\\:*?"<>|]/g, "_");
  const target = await save({
    defaultPath: `岗位总榜_${safeTitle}.${meta.ext}`,
    filters: [{ name: meta.name, extensions: [meta.ext] }],
  });
  if (!target) return null;
  await invoke("cmd_export_position_file", {
    position,
    format,
    outPath: target,
  });
  return target;
}

/** 导出岗位下各候选人的面试结果；round 为空时导出全部轮次并按轮次分组 */
export async function exportPositionResults(
  position: Position,
  round: RoundKey | "",
  format: ExportFormat
): Promise<string | null> {
  if (!isTauri()) throw new Error("请在桌面端导出文件");
  const meta = FORMAT_META[format];
  const safeTitle = position.title.replace(/[/\\:*?"<>|]/g, "_");
  const target = await save({
    defaultPath: `面试结果_${safeTitle}_${round ? ROUND_LABELS[round] : "全部轮次"}.${meta.ext}`,
    filters: [{ name: meta.name, extensions: [meta.ext] }],
  });
  if (!target) return null;
  await invoke("cmd_export_position_results", { position, round, format, outPath: target });
  return target;
}

export async function loadRubric(): Promise<Rubric> {
  if (isTauri()) return invoke<Rubric>("cmd_load_rubric");
  return {
    role_title: "AI 辅助全栈工程师 / 未来 FDE",
    core_goal: "培养能熟练驾驭 AI 编程工具的全栈交付工程师，未来具备 FDE（前线部署与客户沟通）及项目管理潜力。",
    key_traits: "听话（可塑性高、尊重拍板、执行力强）、能吃苦（抗压、接受客户现场短期驻场与救火）、诚实不硬编。",
    pragmatic_bar: "不追求即插即用大牛，接受简历适度润色，重在真实工程底子、AI 使用深度与培养潜力。",
    custom_questions: [
      "平时用哪些 AI 编程工具？有没有用过 Claude Code / Codex / Cursor 等 Agent 工具或 CLI？",
      "每月自己在 AI 工具上花多少钱？主要订阅哪家？",
      "你觉得 AI 给你提效了百分之多少或几倍？最近抓出过 AI 生成代码的什么隐蔽坑？",
      "能否接受项目交付期间 1–2 个月左右的短期出差或客户现场驻场？",
    ],
    extra_notes: "",
  };
}

export async function saveRubric(rubric: Rubric): Promise<Rubric> {
  if (isTauri()) return invoke<Rubric>("cmd_save_rubric", { rubric });
  return rubric;
}

export async function loadCandidates(): Promise<Candidate[]> {
  if (isTauri()) return invoke<Candidate[]>("cmd_load_candidates");
  return [];
}

export async function saveCandidates(candidates: Candidate[]): Promise<void> {
  if (isTauri()) await invoke("cmd_save_candidates", { candidates });
}

export async function createCandidate(
  name: string,
  age = "",
  slot = "",
  modeHint = "online"
): Promise<Candidate> {
  if (!isTauri()) throw new Error("请在桌面端新建候选人");
  return invoke<Candidate>("cmd_create_candidate", { name, age, slot, modeHint });
}

export async function pickAndImportResumePdf(): Promise<Candidate | null> {
  if (!isTauri()) throw new Error("请在桌面端窗口中选择本地简历文件");
  const selected = await open({
    multiple: false,
    filters: [{ name: "简历 PDF / Word / Markdown", extensions: RESUME_EXTENSIONS }],
  });
  if (typeof selected === "string" && selected) {
    return invoke<Candidate>("cmd_import_resume_pdf", { filePath: selected });
  }
  return null;
}

export async function exportMarkdownToFile(candidate: Candidate, rubric: Rubric): Promise<string | null> {
  const md = isTauri()
    ? await invoke<string>("cmd_export_markdown", { candidate, rubric })
    : `# 面试纪要：${candidate.name}\n\n${candidate.final_report || candidate.verdict}`;
  const fullContent = candidate.final_report
    ? `${candidate.final_report}\n\n---\n\n${md}`
    : md;

  if (isTauri()) {
    const target = await save({
      defaultPath: `面试纪要_${candidate.name}.md`,
      filters: [{ name: "Markdown", extensions: ["md"] }],
    });
    if (target) {
      await invoke("cmd_write_text_file", { filePath: target, content: fullContent });
      return target;
    }
    return null;
  }
  await navigator.clipboard?.writeText(fullContent).catch(() => {});
  return "clipboard";
}

export async function pickJdFile(): Promise<{ path: string; text: string } | null> {
  if (!isTauri()) throw new Error("请在桌面端选择本地岗位文件");
  const selected = await open({
    multiple: false,
    filters: [{ name: "岗位需求文件", extensions: ["txt", "md", "markdown", "docx", "doc", "pdf", "json"] }],
  });
  if (typeof selected === "string" && selected) {
    const text = await invoke<string>("cmd_read_jd_file", { filePath: selected });
    return { path: selected, text };
  }
  return null;
}

export async function parseJdToRubric(
  cfg: AppConfig,
  jdText: string,
  pdfPath?: string | null
): Promise<Rubric> {
  if (!isTauri()) throw new Error("请在桌面端运行 AI 岗位拆解");
  return invoke<Rubric>("cmd_parse_jd_to_rubric", {
    cfg,
    jdText,
    pdfPath: pdfPath ?? null,
  });
}

export async function exportLeaderboardToFile(
  candidates: Candidate[],
  rubric: Rubric
): Promise<string | null> {
  const md = isTauri()
    ? await invoke<string>("cmd_export_leaderboard", { candidates, rubric })
    : `# 候选人横向对比总榜\n\n共 ${candidates.length} 人`;
  if (isTauri()) {
    const target = await save({
      defaultPath: `横向对比总榜_${rubric.role_title.replace(/[/\\:*?"<>|]/g, "_")}.md`,
      filters: [{ name: "Markdown", extensions: ["md"] }],
    });
    if (target) {
      await invoke("cmd_write_text_file", { filePath: target, content: md });
      return target;
    }
    return null;
  }
  await navigator.clipboard?.writeText(md).catch(() => {});
  return "clipboard";
}

export async function jjCheckConnection(cfg: AppConfig): Promise<JjMeInfo> {
  if (!isTauri()) throw new Error("请在桌面端验证 jj-core 连接");
  return invoke<JjMeInfo>("cmd_jj_check_connection", { cfg });
}

export async function jjJdParse(
  cfg: AppConfig,
  title: string,
  jdText: string
): Promise<{ rubric: Rubric; veto_rules: string[]; jj_profile_json: unknown; profile_md: string }> {
  if (!isTauri()) throw new Error("请在桌面端调用 jj-core");
  return invoke("cmd_jj_jd_parse", { cfg, title, jdText });
}

export async function jjJdOptimize(
  cfg: AppConfig,
  title: string,
  jdText: string
): Promise<string> {
  if (!isTauri()) throw new Error("请在桌面端调用 jj-core");
  return invoke<string>("cmd_jj_jd_optimize", { cfg, title, jdText });
}

export async function jjResumeMatch(
  cfg: AppConfig,
  position: Position,
  candidate: Candidate
): Promise<{
  score: number;
  verdict: string;
  summary: string;
  signals: RadarSignal[];
  dim_scores: JjDimScore[];
  jj_assessment_json: unknown;
}> {
  if (!isTauri()) throw new Error("请在桌面端调用 jj-core");
  return invoke("cmd_jj_resume_match", { cfg, position, candidate });
}

export async function jjInterviewAssess(
  cfg: AppConfig,
  position: Position,
  candidate: Candidate
): Promise<{ trail: ScoreTrail; dim_scores: JjDimScore[]; report_md: string }> {
  if (!isTauri()) throw new Error("请在桌面端调用 jj-core");
  return invoke("cmd_jj_interview_assess", { cfg, position, candidate });
}

export async function jjListLibraries(cfg: AppConfig): Promise<JjLibrarySummary[]> {
  if (!isTauri()) return [];
  return invoke<JjLibrarySummary[]>("cmd_jj_list_libraries", { cfg });
}

export async function jjAskLibrary(
  cfg: AppConfig,
  code: string,
  question: string
): Promise<JjLibraryAskResult> {
  if (!isTauri()) throw new Error("请在桌面端调用 V3 知识库");
  return invoke<JjLibraryAskResult>("cmd_jj_ask_library", { cfg, code, question });
}

export async function checkAgyAuth(cfg: AppConfig): Promise<string> {
  if (!isTauri()) throw new Error("请在桌面端检测 AGY 登录态");
  return invoke<string>("cmd_check_agy_auth", { cfg });
}

export async function testEngine(cfg: AppConfig): Promise<string> {
  if (!isTauri()) throw new Error("请在桌面端窗口中测试本地引擎连通性");
  return invoke<string>("cmd_test_engine", { cfg });
}

export async function analyzeLive(
  cfg: AppConfig,
  candidate: Candidate,
  rubric: Rubric,
  elapsedSec = 0
): Promise<AnalysisResult> {
  if (!isTauri()) throw new Error("请在桌面端窗口中运行 AI 分析");
  return invoke<AnalysisResult>("cmd_analyze_live", { cfg, candidate, rubric, elapsedSec });
}

export async function parseResumeAi(
  cfg: AppConfig,
  candidate: Candidate,
  rubric: Rubric
): Promise<ParsedResumeMeta> {
  if (!isTauri()) throw new Error("请在桌面端窗口中运行 AI 简历解析");
  return invoke<ParsedResumeMeta>("cmd_parse_resume_ai", { cfg, candidate, rubric });
}

export async function generateFinalReport(
  cfg: AppConfig,
  candidate: Candidate,
  rubric: Rubric
): Promise<FinalReport> {
  if (!isTauri()) throw new Error("请在桌面端窗口中生成终评报告");
  return invoke<FinalReport>("cmd_generate_final_report", { cfg, candidate, rubric });
}

export async function analyzeAudioFile(
  cfg: AppConfig,
  audioPath: string,
  candidate: Candidate
): Promise<AudioReconstructResult> {
  if (!isTauri()) throw new Error("请在桌面端窗口中运行原声精听与对话重构");
  return invoke<AudioReconstructResult>("cmd_analyze_audio_file", { cfg, audioPath, candidate });
}

export async function vpList(): Promise<VoiceprintSummary[]> {
  if (!isTauri()) return [];
  return invoke<VoiceprintSummary[]>("cmd_vp_list");
}

export async function vpEnroll(label: string, pcmBase64: string): Promise<VoiceprintSummary> {
  if (!isTauri()) throw new Error("请在桌面端录入面试官声纹");
  return invoke<VoiceprintSummary>("cmd_vp_enroll", { label, pcmBase64 });
}

export async function vpClear(): Promise<void> {
  if (isTauri()) await invoke("cmd_vp_clear");
}

export async function vpDelete(id: string): Promise<VoiceprintSummary[]> {
  if (!isTauri()) return [];
  return invoke<VoiceprintSummary[]>("cmd_vp_delete", { id });
}

export async function vpRename(id: string, label: string): Promise<VoiceprintSummary[]> {
  if (!isTauri()) return [];
  return invoke<VoiceprintSummary[]>("cmd_vp_rename", { id, label });
}

export async function testAsrConnection(cfg: AppConfig): Promise<string> {
  if (!isTauri()) throw new Error("请在桌面端窗口中测试实时语音转写连接");
  return invoke<string>("cmd_test_asr", { cfg });
}

export async function asrStart(
  cfg: AppConfig,
  candidateId: string,
  candidateName: string,
  mode: "single" | "dual"
): Promise<void> {
  if (!isTauri()) throw new Error("请在桌面端窗口中启动实时语音转写");
  await invoke("cmd_asr_start", { cfg, candidateId, candidateName, mode });
}

export async function asrPushAudio(channel: string, pcmBase64: string): Promise<void> {
  if (isTauri()) {
    await invoke("cmd_asr_push_audio", { channel, pcmBase64 });
  }
}

export async function asrStop(): Promise<string | null> {
  if (!isTauri()) return null;
  return invoke<string | null>("cmd_asr_stop");
}

export async function subscribeAsrEvents(handlers: {
  onPartial: (p: AsrEventPayload) => void;
  onFinal: (p: AsrEventPayload) => void;
  onStatus: (p: AsrStatusPayload) => void;
  onAudioSlice: (p: AudioSlicePayload) => void;
  onError: (msg: string) => void;
  onSystemAudioSilent: (silent: boolean) => void;
}): Promise<UnlistenFn[]> {
  if (!isTauri()) return [];
  const u1 = await listen<AsrEventPayload>("asr-partial", (e) => handlers.onPartial(e.payload));
  const u2 = await listen<AsrEventPayload>("asr-final", (e) => handlers.onFinal(e.payload));
  const u3 = await listen<AsrStatusPayload>("asr-status", (e) => handlers.onStatus(e.payload));
  const u4 = await listen<AudioSlicePayload>("audio-calibration", (e) => handlers.onAudioSlice(e.payload));
  const u5 = await listen<string>("asr-error", (e) => handlers.onError(e.payload));
  const u6 = await listen<boolean>("system-audio-silent", (e) => handlers.onSystemAudioSilent(e.payload));
  return [u1, u2, u3, u4, u5, u6];
}

/** 检查新版本，没有更新时返回 null */
export async function checkUpdate(): Promise<UpdateInfo | null> {
  if (!isTauri()) return null;
  return invoke<UpdateInfo | null>("cmd_check_update");
}

/** 下载并安装 checkUpdate 找到的版本，成功后应用会自动重启 */
export async function installUpdate(onProgress: (percent: number) => void): Promise<void> {
  const un = await listen<number>("update-progress", (e) => onProgress(e.payload));
  try {
    await invoke("cmd_install_update");
  } finally {
    un();
  }
}

export async function openReleasesPage(): Promise<void> {
  if (isTauri()) await invoke("cmd_open_releases_page");
}

export async function setHudMode(enabled: boolean): Promise<void> {
  if (isTauri()) await invoke("cmd_set_hud_mode", { enabled });
}
