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
  vp_threshold: number;
  auto_analyze_interval_sec: number;
  audio_chunk_sec: number;
  audio_analysis_enabled: boolean;
  theme: "dark" | "light";
  locale: string;
}

export interface Rubric {
  role_title: string;
  core_goal: string;
  key_traits: string;
  pragmatic_bar: string;
  custom_questions: string[];
  extra_notes: string;
}

export interface DimensionScore {
  score: number;
  note: string;
}

export interface FiveScores {
  tech_base: DimensionScore;
  ai_leverage: DimensionScore;
  coachable: DimensionScore;
  grit: DimensionScore;
  fde_pm: DimensionScore;
}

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
  asked: boolean;
}

export interface RadarSignal {
  kind: "ok" | "warn" | "danger" | string;
  title: string;
  detail: string;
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
  scores: FiveScores;
  next_questions: SuggestedQuestion[];
  signals: RadarSignal[];
  utterances: Utterance[];
  resume_text: string;
}
