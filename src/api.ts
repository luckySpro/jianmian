import { invoke } from "@tauri-apps/api/core";
import { open } from "@tauri-apps/plugin-dialog";
import type { AppConfig, Candidate, CliToolStatus, Rubric } from "./types";

const isTauri = () => typeof window !== "undefined" && "__TAURI_INTERNALS__" in window;

export async function detectLocalClis(): Promise<CliToolStatus[]> {
  if (isTauri()) {
    return invoke<CliToolStatus[]>("cmd_detect_local_clis");
  }
  return [
    { id: "agy", name: "Antigravity CLI (agy)", category: "ai_cli", available: true, path: "/usr/local/bin/agy", version: "agy 0.9.x (演示)", note: "双通道文字+原声精听首选" },
    { id: "claude", name: "Claude Code CLI", category: "ai_cli", available: true, path: "/opt/homebrew/bin/claude", version: "claude 1.x (演示)", note: "支持作为文字分析/简历解析引擎" },
    { id: "codex", name: "OpenAI Codex CLI", category: "ai_cli", available: false, path: "", version: "", note: "未在系统 PATH 中找到 `codex`" },
    { id: "gemini", name: "Gemini CLI", category: "ai_cli", available: true, path: "/opt/homebrew/bin/gemini", version: "gemini 0.3.x (演示)", note: "支持 Google Gemini 模型调用" },
    { id: "ollama", name: "Ollama 本地模型", category: "ai_cli", available: false, path: "", version: "", note: "未在系统 PATH 中找到 `ollama`" },
    { id: "ffmpeg", name: "FFmpeg 音频引擎", category: "media_tool", available: true, path: "/opt/homebrew/bin/ffmpeg", version: "ffmpeg 7.1 (演示)", note: "用于 90s 原声切片与 MP3 归档" },
    { id: "pdftotext", name: "Poppler pdftotext", category: "media_tool", available: true, path: "/opt/homebrew/bin/pdftotext", version: "pdftotext 24.x (演示)", note: "用于快速提取 PDF 简历文本层" },
  ];
}

export async function loadConfig(): Promise<AppConfig> {
  if (isTauri()) {
    return invoke<AppConfig>("cmd_load_config");
  }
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
    vp_threshold: 0.48,
    auto_analyze_interval_sec: 15,
    audio_chunk_sec: 90,
    audio_analysis_enabled: true,
    theme: "dark",
    locale: "zh-CN",
  };
}

export async function saveConfig(cfg: AppConfig): Promise<AppConfig> {
  if (isTauri()) {
    return invoke<AppConfig>("cmd_save_config", { cfg });
  }
  localStorage.setItem("ic_config", JSON.stringify(cfg));
  return cfg;
}

export async function resetConfig(): Promise<AppConfig> {
  if (isTauri()) {
    return invoke<AppConfig>("cmd_reset_config");
  }
  localStorage.removeItem("ic_config");
  return loadConfig();
}

export async function loadRubric(): Promise<Rubric> {
  if (isTauri()) {
    return invoke<Rubric>("cmd_load_rubric");
  }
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
  if (isTauri()) {
    return invoke<Rubric>("cmd_save_rubric", { rubric });
  }
  return rubric;
}

export async function loadCandidates(): Promise<Candidate[]> {
  if (isTauri()) {
    return invoke<Candidate[]>("cmd_load_candidates");
  }
  return [
    {
      id: "demo-1",
      name: "林知行",
      age: "26岁",
      slot: "14:00 线上",
      mode_hint: "online",
      tier: "A+",
      role_tag: "高频 Agent 实战派",
      summary: "3 年全栈开发经验，近期独立用 Claude Code + Rust/Vue 交付企业内部工具。",
      verdict: "强烈推荐",
      focus_points: ["AI 代码排坑实例", "独立架构权衡", "1–2月驻场接受度"],
      scores: {
        tech_base: { score: 8.5, note: "排障逻辑扎实" },
        ai_leverage: { score: 9.0, note: "深度自费实战" },
        coachable: { score: 8.0, note: "务实不硬编" },
        grit: { score: 8.5, note: "有驻场经验" },
        fde_pm: { score: 7.5, note: "待追问沟通" },
      },
      next_questions: [
        {
          category: "FDE 潜质 · 客户沟通",
          question: "在银行现场封闭开发那次，客户临时改需求但工期不延，你当时怎么跟甲方和老板对齐的？",
          why: "验证真实沟通抗压能力与向上管理意识",
          asked: false,
        },
        {
          category: "专业抽检 · 工程底子",
          question: "你刚才说改了 WAL 模式和写队列，如果进程突然断电，队列里还没落盘的数据怎么保证不丢？",
          why: "排除背八股，确认真正踩过持久化的坑",
          asked: false,
        },
      ],
      signals: [
        { kind: "ok", title: "语气可信度高（原声校准）", detail: "回答驻场与排坑细节语速平稳，无停顿编造感。" },
        { kind: "warn", title: "待核实 · 简历夸大风险", detail: "「主导千人级系统重构」尚未展开，建议核实个人实际职责占比。" },
      ],
      utterances: [
        { id: "u1", role: "interviewer", text: "你平时用 Claude Code 或者 Cursor 比较多？大概每个月在 AI 工具上自己花多少钱，最近抓出过它什么隐蔽的坑？", ts: "14:06:12" },
        { id: "u2", role: "candidate", text: "我主力是 Claude Code 配 Cursor，每月大概自己花 100 多美金。上周做 SQLite 并发写入时，AI 默认帮我加了个全局互斥锁，结果把异步运行时阻塞死了，后来我查日志改成 WAL 模式加独立写队列才解决。", ts: "14:06:38", audio_note: "原声已校准 WAL" },
      ],
      resume_text: "",
    },
  ];
}

export async function saveCandidates(candidates: Candidate[]): Promise<void> {
  if (isTauri()) {
    await invoke("cmd_save_candidates", { candidates });
  }
}

export async function pickAndImportResumePdf(): Promise<Candidate | null> {
  if (!isTauri()) {
    return null;
  }
  const selected = await open({
    multiple: false,
    filters: [{ name: "PDF 简历", extensions: ["pdf"] }],
  });
  if (typeof selected === "string" && selected) {
    return invoke<Candidate>("cmd_import_resume_pdf", { filePath: selected });
  }
  return null;
}

export async function exportCandidateMarkdown(candidate: Candidate): Promise<string> {
  if (isTauri()) {
    return invoke<string>("cmd_export_markdown", { candidate });
  }
  return `# 面试纪要：${candidate.name}\n\n当前定性：${candidate.verdict}\n`;
}

export async function setHudMode(enabled: boolean): Promise<void> {
  if (isTauri()) {
    await invoke("cmd_set_hud_mode", { enabled });
  }
}
