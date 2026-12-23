import type { DimensionScore, Rubric, ScoreDimension, Scores } from "./types";

export const MAX_DIMENSIONS = 10;
const DEFAULT_WEIGHT = 20;

/** 与 domain.rs 的 default_dimensions 保持一致 */
export const defaultDimensions = (): ScoreDimension[] =>
  [
    ["tech_base", "专业底子"],
    ["ai_leverage", "AI 提效"],
    ["coachable", "可塑性"],
    ["grit", "抗压吃苦"],
    ["fde_pm", "FDE 潜质"],
  ].map(([key, name]) => ({ key, name, weight: DEFAULT_WEIGHT, criteria: "" }));

export const newDimension = (name = ""): ScoreDimension => ({
  key: `dim_${crypto.randomUUID().slice(0, 8)}`,
  name,
  weight: DEFAULT_WEIGHT,
  criteria: "",
});

export const clampWeight = (v: unknown): number => {
  const n = Number(v);
  return Number.isFinite(n) ? Math.min(100, Math.max(0, n)) : 0;
};

/** 岗位实际生效的评分维度；没有配置时沿用默认五维 */
export function dimsOf(rubric?: Rubric | null): ScoreDimension[] {
  const dims = (rubric?.dimensions ?? []).filter((d) => d.key && d.name.trim());
  return dims.length ? dims : defaultDimensions();
}

export const dimScore = (scores: Scores | null | undefined, key: string): DimensionScore =>
  scores?.[key] ?? { score: 0, note: "" };

export const isRated = (score: number) => score > 0.05;

/** 按权重计算均分，待评维度不参与；与 domain.rs 的 weighted_avg 保持一致 */
export function weightedAvg(scores: Scores | null | undefined, dims: ScoreDimension[]): number | null {
  let sum = 0;
  let total = 0;
  for (const d of dims) {
    const { score } = dimScore(scores, d.key);
    if (isRated(score) && d.weight > 0) {
      sum += score * d.weight;
      total += d.weight;
    }
  }
  return total > 0 ? sum / total : null;
}

/** 该维度占总权重的百分比文本 */
export function weightShare(d: ScoreDimension, dims: ScoreDimension[]): string {
  const total = dims.reduce((acc, x) => acc + x.weight, 0);
  return d.weight > 0 && total > 0 ? `${Math.round((d.weight / total) * 100)}%` : "不计入";
}

/** 校验导入的维度配置，去掉没有名称或重名的 */
export function normalizeDimensions(raw: unknown): ScoreDimension[] {
  const out: ScoreDimension[] = [];
  for (const item of Array.isArray(raw) ? raw : []) {
    if (!item || typeof item !== "object" || out.length >= MAX_DIMENSIONS) continue;
    const { key, name, weight, criteria } = item as Record<string, unknown>;
    const label = typeof name === "string" ? name.trim() : "";
    if (!label || out.some((d) => d.name === label)) continue;
    const base = newDimension(label);
    out.push({
      key: typeof key === "string" && key && !out.some((d) => d.key === key) ? key : base.key,
      name: label,
      weight: weight === undefined ? base.weight : clampWeight(weight),
      criteria: typeof criteria === "string" ? criteria.trim() : "",
    });
  }
  return out.length ? out : defaultDimensions();
}

/** 重新拆解 JD 后，同名维度沿用原来的 key，已有评分不丢 */
export function keepDimensionKeys(next: Rubric, prev: Rubric): Rubric {
  const old = dimsOf(prev);
  return {
    ...next,
    dimensions: dimsOf(next).map((d) => ({ ...d, key: old.find((o) => o.name === d.name)?.key ?? d.key })),
  };
}
