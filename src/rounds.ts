import type {
  Candidate,
  InterviewRound,
  RadarSignal,
  RoundConclusion,
  RoundKey,
  ScoreDimension,
} from "./types";
import { weightedAvg } from "./dimensions";

export const ROUND_KEYS: RoundKey[] = ["first", "second", "final"];
export const ROUND_LABELS: Record<RoundKey, string> = { first: "初面", second: "二面", final: "终面" };
export const CONCLUSION_LABELS: Record<RoundConclusion, string> = { "": "待定", pass: "通过", reject: "不通过" };

export const currentRound = (c: Candidate): RoundKey => c.current_round || "first";

export const roundIndex = (key: RoundKey) => ROUND_KEYS.indexOf(key);

/** 当前轮次是否已经产生面试内容 */
export const hasRecord = (c: Candidate) =>
  Boolean(c.utterances.length || c.last_audio_path || c.final_report);

/** 当前轮次可以改成哪些轮次：不能和已归档的重复，也不能早于它们 */
export function relabelOptions(c: Candidate): RoundKey[] {
  const last = c.rounds?.length ? roundIndex(c.rounds[c.rounds.length - 1].key) : -1;
  return ROUND_KEYS.filter((_, i) => i > last);
}

/** 后台结果可能在进入下一轮之后才到，按发起时的轮次找到该写入的记录 */
export function roundTarget(c: Candidate, key: RoundKey): Candidate | InterviewRound {
  return c.rounds?.find((r) => r.key === key) ?? c;
}

/* ---------- 存疑 ---------- */

/** ASR 纠错也用 warn 级别，但不是对候选人的疑问 */
export const isDoubt = (s: RadarSignal) =>
  (s.kind === "warn" || s.kind === "danger") && !s.title.startsWith("ASR 纠错");

/** 待核实的存疑，风险 / 矛盾排在前面 */
export function openDoubts(signals: RadarSignal[]): RadarSignal[] {
  const open = signals.filter((s) => isDoubt(s) && !s.resolution);
  return [...open.filter((s) => s.kind === "danger"), ...open.filter((s) => s.kind !== "danger")];
}

/** AI 每次刷新会重复给出同一条，标题带结论的按标题去重，其余连同详情一起比较 */
export const signalKey = (s: RadarSignal) =>
  /^(存疑|矛盾|亮点) · /.test(s.title) ? s.title : `${s.title}|${s.detail}`;

/** 合并新信号：重复的跳过，超出上限时优先丢弃较早的非存疑条目 */
export function mergeSignals(incoming: RadarSignal[], existing: RadarSignal[], cap: number): RadarSignal[] {
  const seen = new Set(existing.map(signalKey));
  const fresh = incoming.filter((s) => {
    const key = signalKey(s);
    if (seen.has(key)) return false;
    seen.add(key);
    return true;
  });
  const all = [...fresh, ...existing];
  for (let i = all.length - 1; i >= 0 && all.length > cap; i--) {
    if (!isDoubt(all[i])) all.splice(i, 1);
  }
  return all;
}

/** 处理一条存疑；同一条可能同时存在于前面轮次的归档里，一并更新 */
export function resolveDoubt(c: Candidate, target: RadarSignal, resolution: "" | "cleared" | "confirmed") {
  const key = signalKey(target);
  for (const rec of [c, ...(c.rounds ?? [])]) {
    for (const s of rec.signals) {
      if (isDoubt(s) && signalKey(s) === key) s.resolution = resolution;
    }
  }
}

/* ---------- 轮次流转 ---------- */

const clone = <T>(v: T): T => JSON.parse(JSON.stringify(v)) as T;

export function nowLabel(): string {
  const d = new Date();
  const p = (n: number) => String(n).padStart(2, "0");
  return `${d.getFullYear()}-${p(d.getMonth() + 1)}-${p(d.getDate())} ${p(d.getHours())}:${p(d.getMinutes())}`;
}

export function finishRound(c: Candidate) {
  c.round_finished = true;
  c.round_ended_at = nowLabel();
}

/** 归档当前轮次并开始下一轮；评分作为基准沿用，未核实的存疑带到新一轮继续追问 */
export function startRound(c: Candidate, key: RoundKey, dims: ScoreDimension[]) {
  const from = currentRound(c);
  if (!c.round_finished) finishRound(c);
  const archived: InterviewRound = clone({
    key: from,
    ended_at: c.round_ended_at ?? "",
    conclusion: c.round_conclusion ?? "",
    verdict: c.verdict,
    scores: c.scores,
    dimensions: dims,
    initial_scores: c.initial_scores ?? null,
    score_source: c.score_source ?? "",
    score_trail: c.score_trail ?? null,
    jj_dim_scores: c.jj_dim_scores ?? [],
    veto_checks: c.veto_checks ?? [],
    next_questions: c.next_questions,
    signals: c.signals,
    utterances: c.utterances,
    progress_summary: c.progress_summary,
    final_report: c.final_report,
    last_audio_path: c.last_audio_path,
  });
  c.rounds = [...(c.rounds ?? []), archived];
  c.current_round = key;
  c.round_finished = false;
  c.round_conclusion = "";
  c.round_ended_at = "";
  c.signals = openDoubts(clone(c.signals)).map((s) => ({ ...s, from_round: s.from_round || from }));
  c.next_questions = c.next_questions.filter((q) => !q.asked);
  c.initial_scores = weightedAvg(c.scores, dims) === null ? null : clone(c.scores);
  c.score_source = `沿用${ROUND_LABELS[from]}评分`;
  c.score_trail = null;
  c.utterances = [];
  c.progress_summary = "";
  c.final_report = "";
  c.last_audio_path = "";
}

/** 新一轮还没有内容时，撤回到上一轮继续 */
export function revertRound(c: Candidate) {
  const prev = c.rounds?.[c.rounds.length - 1];
  if (!prev || hasRecord(c)) return;
  const { key, ended_at, conclusion, ...rest } = prev;
  Object.assign(c, rest);
  c.current_round = key;
  c.round_finished = true;
  c.round_conclusion = conclusion;
  c.round_ended_at = ended_at;
  c.rounds = c.rounds!.slice(0, -1);
}

/* ---------- 展示 ---------- */

export interface RoundEntry {
  record: Candidate | InterviewRound;
  conclusion: RoundConclusion;
  finished: boolean;
  dimensions: ScoreDimension[];
}

/** 候选人在某一轮的结果，没有进行过则为 null；与 export/results.rs 的 round_entry 保持一致 */
export function roundEntry(c: Candidate, key: RoundKey, dims: ScoreDimension[]): RoundEntry | null {
  const r = c.rounds?.find((x) => x.key === key);
  if (r) {
    return { record: r, conclusion: r.conclusion, finished: true, dimensions: r.dimensions?.length ? r.dimensions : dims };
  }
  if (key !== currentRound(c) || !(hasRecord(c) || c.round_finished || c.round_conclusion)) return null;
  return { record: c, conclusion: c.round_conclusion ?? "", finished: Boolean(c.round_finished), dimensions: dims };
}

export type RoundState = "live" | "done" | "recorded" | "ready" | "idle" | "skipped";

export interface RoundCell {
  key: RoundKey;
  label: string;
  state: RoundState;
  conclusion: RoundConclusion;
  /** 是否为当前轮次（未归档） */
  current: boolean;
  text: string;
  score: string;
  doubts: number;
}

/** 三轮面试各自的状态，流程条、岗位树和总榜共用 */
export function roundCells(c: Candidate, listening: boolean, dims: ScoreDimension[]): RoundCell[] {
  const cur = currentRound(c);
  return ROUND_KEYS.map((key, i) => {
    const archived = c.rounds?.find((r) => r.key === key);
    const current = key === cur;
    const rec = archived ?? (current ? c : null);
    const conclusion = (archived ? archived.conclusion : current ? c.round_conclusion : "") || "";
    let state: RoundState;
    if (archived) state = "done";
    else if (!current) state = i < roundIndex(cur) ? "skipped" : "idle";
    else if (listening) state = "live";
    else if (c.round_finished) state = "done";
    else state = hasRecord(c) ? "recorded" : "ready";
    const text = {
      live: "面试中",
      done: conclusion ? CONCLUSION_LABELS[conclusion] : "已结束 · 待定结论",
      recorded: "已有记录 · 未结束",
      ready: "待开始",
      idle: "未进行",
      skipped: "未安排",
    }[state];
    const started = state === "live" || state === "done" || state === "recorded";
    const avg = started && rec ? weightedAvg(rec.scores, archived?.dimensions?.length ? archived.dimensions : dims) : null;
    return {
      key,
      label: ROUND_LABELS[key],
      state,
      conclusion,
      current,
      text,
      score: avg === null ? "" : avg.toFixed(1),
      doubts: rec ? openDoubts(rec.signals).length : 0,
    };
  });
}
