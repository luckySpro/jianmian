export interface ModelOption {
  id: string;
  label: string;
}

export interface ModelList {
  models: ModelOption[];
  recommended: string;
  note: string;
}

export interface CliToolStatus {
  id: string;
  name: string;
  category: "ai_cli" | "media_tool" | string;
  available: boolean;
  path: string;
  version: string;
  note: string;
}

export interface AppConfig {
  analyzer_backend: string;
  custom_cli_path: string;
  text_model: string;
  audio_model: string;
  parse_model: string;
  openai_base_url: string;
  openai_api_key: string;
  openai_model: string;
  dashscope_api_key: string;
  dashscope_asr_model: string;
  speaker_threshold: number;
  qwen_fallback_enabled: boolean;
  qwen_text_model: string;
  qwen_audio_model: string;
  auto_analyze_interval_sec: number;
  audio_chunk_sec: number;
  audio_analysis_enabled: boolean;
  theme: "dark" | "light";
  locale: string;
  mic_device_id: string;
  secondary_device_id: string;
  q_avoid_repeat: boolean;
  q_dual_track_mode: boolean;
  q_include_watch_for: boolean;
  q_auto_fill_blindspots: boolean;
  q_lock_active_on_refresh: boolean;
  q_target_duration_min: number;
  q_custom_rules: string;
  jj_enabled: boolean;
  jj_base_url: string;
  jj_api_key: string;
  jj_subject: string;
}

export interface JjMeInfo {
  service_version: string;
  app_name: string;
  tenant_name: string;
  scopes: string[];
  has_engine: boolean;
  has_library: boolean;
}

export interface JjLibrarySummary {
  code: string;
  name: string;
  description: string;
}

export interface JjLibraryAskResult {
  enough: boolean;
  answer: string;
  cites: string[];
}

export interface VetoCheck {
  name: string;
  status: "pending" | "pass" | "fail" | string;
  note: string;
}

export interface ScoreTrail {
  from_score: number;
  to_score: number;
  decision: string;
  decision_reason: string;
  cleared: string[];
  new_checks: string[];
}

export interface AudioDeviceItem {
  deviceId: string;
  label: string;
}

/** 岗位的一个评分维度；key 是评分的存储键 */
export interface ScoreDimension {
  key: string;
  name: string;
  /** 相对权重，不要求合计 100；0 表示只打分、不计入均分 */
  weight: number;
  criteria: string;
}

export interface Rubric {
  role_title: string;
  core_goal: string;
  key_traits: string;
  pragmatic_bar: string;
  custom_questions: string[];
  extra_notes: string;
  /** 旧数据没有这一项时沿用默认五维 */
  dimensions?: ScoreDimension[];
}

export interface DimensionScore {
  score: number;
  note: string;
}

export interface JjDimScore {
  name: string;
  score: number;
  note: string;
}

/** 维度 key → 评分 */
export type Scores = Record<string, DimensionScore>;

export interface Utterance {
  id: string;
  role: "interviewer" | "candidate" | string;
  text: string;
  ts: string;
  audio_note?: string | null;
}

export interface SuggestedQuestion {
  category: string;
  question: string;
  why: string;
  watch_for?: string;
  kind?: "deep_dive" | "blindspot" | string;
  asked: boolean;
}

export interface RadarSignal {
  kind: "ok" | "warn" | "danger" | string;
  title: string;
  detail: string;
  /** 面试官对存疑的处理：空为待核实 */
  resolution?: "" | "cleared" | "confirmed" | string;
  /** 从前面轮次带过来的存疑，记录来源轮次 */
  from_round?: string;
}

export type RoundKey = "first" | "second" | "final";
export type RoundConclusion = "" | "pass" | "reject";

/** 已归档的一轮面试；正在进行的那一轮始终保存在 Candidate 自身字段里 */
export interface InterviewRound {
  key: RoundKey;
  ended_at: string;
  conclusion: RoundConclusion;
  verdict: string;
  scores: Scores;
  /** 归档时的评分维度，之后调整岗位标准不影响这一轮 */
  dimensions?: ScoreDimension[];
  initial_scores?: Scores | null;
  score_source: string;
  score_trail?: ScoreTrail | null;
  jj_dim_scores: JjDimScore[];
  veto_checks: VetoCheck[];
  next_questions: SuggestedQuestion[];
  signals: RadarSignal[];
  utterances: Utterance[];
  progress_summary: string;
  final_report: string;
  last_audio_path: string;
}

export interface Candidate {
  id: string;
  name: string;
  age: string;
  slot: string;
  mode_hint: string;
  tier: string;
  role_tag: string;
  summary: string;
  verdict: string;
  focus_points: string[];
  scores: Scores;
  next_questions: SuggestedQuestion[];
  signals: RadarSignal[];
  utterances: Utterance[];
  resume_text: string;
  /** 简历原件路径，可能是 PDF / Word / Markdown */
  resume_pdf: string;
  progress_summary: string;
  final_report: string;
  last_audio_path: string;
  asked_questions?: string[];
  covered_rubric_questions?: string[];
  veto_checks?: VetoCheck[];
  jj_assessment_json?: unknown;
  score_trail?: ScoreTrail | null;
  score_source?: string;
  jj_dim_scores?: JjDimScore[];
  initial_scores?: Scores | null;
  /** 当前轮次，旧数据为空时按初面处理 */
  current_round?: RoundKey | "";
  round_finished?: boolean;
  round_conclusion?: RoundConclusion;
  round_ended_at?: string;
  rounds?: InterviewRound[];
}

export interface ImportBatchResult {
  added: Candidate[];
  /** 未能导入的文件及原因 */
  failed: string[];
}

export type ExportFormat = "md" | "docx" | "xlsx" | "pdf";

export interface Position {
  id: string;
  title: string;
  created_at: string;
  expanded: boolean;
  rubric: Rubric;
  candidates: Candidate[];
  veto_rules?: string[];
  anti_fraud_buzzwords?: string[];
  anti_fraud_alerts?: string[];
  jj_profile_json?: unknown;
}

export interface AnalysisResult {
  progress_summary: string;
  verdict: string;
  verdict_reason: string;
  scores: Scores;
  next_questions: SuggestedQuestion[];
  signals: RadarSignal[];
  engine: string;
  model: string;
  latency_ms: number;
}

export interface ParsedResumeMeta {
  name: string;
  age: string;
  tier: string;
  role_tag: string;
  summary: string;
  focus_points: string[];
  starter_questions: string[];
  resume_text?: string | null;
  scores?: Scores;
}

export interface UpdateInfo {
  current: string;
  version: string;
  notes: string;
  /** 低于最低可用版本，必须升级 */
  required: boolean;
}

export interface VoiceprintSummary {
  id: string;
  label: string;
  created_at: string;
  /** 旧版算法录入，需要重新录入才能参与识别 */
  outdated: boolean;
}

export interface AsrStatusPayload {
  running: boolean;
  message: string;
}

export interface AsrCorrectionItem {
  asr: string;
  actual: string;
}

export interface CleanedTurn {
  role: "interviewer" | "candidate" | string;
  text: string;
  speaker?: string;
  ts_hint?: string;
}

export interface FinalReport {
  report_md: string;
  fallback_note: string;
}

export interface AudioReconstructResult {
  signals: RadarSignal[];
  utterances: Utterance[];
  fallback_note: string;
}

export interface AudioSlicePayload {
  candidate_id: string;
  chunk_index: number;
  time_range?: string;
  signals: RadarSignal[];
  corrections?: AsrCorrectionItem[];
  cleaned_turns?: CleanedTurn[];
}

export interface AsrEventPayload {
  candidate_id: string;
  channel: string;
  role: "interviewer" | "candidate" | string;
  similarity: number;
  source: "dual_track" | "voiceprint" | "cluster" | "semantic" | "fallback" | "partial" | string;
  text: string;
  ts: string;
  speaker_label?: string | null;
}
