<script setup lang="ts">
import { computed, ref, watch } from "vue";
import { dimScore, dimsOf, isRated, weightedAvg } from "../dimensions";
import { CONCLUSION_LABELS, openDoubts, ROUND_KEYS, ROUND_LABELS, roundEntry, type RoundEntry } from "../rounds";
import type { Candidate, ExportFormat, Position, RoundKey } from "../types";
import ExportBar from "./ExportBar.vue";

const props = defineProps<{ position: Position; busy: string }>();
const emit = defineEmits<{
  export: [round: RoundKey | "", format: ExportFormat];
  open: [c: Candidate, round: RoundKey];
}>();

const round = ref<RoundKey | "">("");
watch(() => props.position.id, () => (round.value = ""));

const dims = computed(() => dimsOf(props.position.rubric));

interface Row extends RoundEntry {
  cand: Candidate;
  avg: number | null;
}

/** 每一轮单独成组，组内按均分从高到低 */
const groups = computed(() =>
  ROUND_KEYS.map((key) => {
    const rows = props.position.candidates
      .flatMap((cand): Row[] => {
        const e = roundEntry(cand, key, dims.value);
        return e ? [{ ...e, cand, avg: weightedAvg(e.record.scores, e.dimensions) }] : [];
      })
      .sort((a, b) => (b.avg ?? -1) - (a.avg ?? -1));
    // 归档轮次用当时的维度，和岗位现在的维度可能不同，表头取并集
    const cols = new Map(rows.flatMap((r) => r.dimensions).map((d) => [d.key, d.name]));
    return { key, rows, cols: [...cols] };
  })
);
const shown = computed(() => groups.value.filter((g) => g.rows.length && (!round.value || g.key === round.value)));
const total = computed(() => groups.value.reduce((n, g) => n + g.rows.length, 0));
const count = (key: RoundKey | "") => (key ? groups.value.find((g) => g.key === key)!.rows.length : total.value);

function cell(r: Row, key: string): string {
  if (!r.dimensions.some((d) => d.key === key)) return "—";
  const { score } = dimScore(r.record.scores, key);
  return isRated(score) ? score.toFixed(1) : "待评";
}
</script>

<template>
  <section class="pr">
    <div class="pr-head">
      <div>
        <h3 class="pr-h3">岗位面试结果</h3>
        <p class="rf-dim">按面试轮次整理每位候选人的结论、评分、存疑和终评报告，不含对话实录。</p>
      </div>
      <ExportBar
        :label="round ? `导出${ROUND_LABELS[round]}结果` : '导出全部轮次'"
        :busy="busy"
        :disabled="!count(round)"
        @export="(f) => emit('export', round, f)"
      />
    </div>

    <div class="pr-seg" role="group" aria-label="面试轮次">
      <button v-for="k in (['', ...ROUND_KEYS] as const)" :key="k" :class="{ on: round === k }" :aria-pressed="round === k" @click="round = k">
        {{ k ? ROUND_LABELS[k] : "全部轮次" }} <span v-if="k" class="num">{{ count(k) }}</span>
      </button>
    </div>

    <p v-if="!shown.length" class="pr-empty rf-dim">
      {{ round ? `还没有候选人进行过${ROUND_LABELS[round]}。` : "这个岗位还没有面试结果。" }}
    </p>
    <div v-for="g in shown" :key="g.key" class="pr-group">
      <h4>{{ ROUND_LABELS[g.key] }}<span class="rf-dim num">{{ g.rows.length }} 人</span></h4>
      <div class="pr-table">
        <table class="num">
          <thead>
            <tr>
              <th>候选人</th><th>本轮结论</th><th>均分</th>
              <th v-for="[key, name] in g.cols" :key="key">{{ name }}</th>
              <th>待核实存疑</th><th>AI 定性</th><th>终评</th>
            </tr>
          </thead>
          <tbody>
            <tr v-for="r in g.rows" :key="r.cand.id" @click="emit('open', r.cand, g.key)">
              <td><b>{{ r.cand.name }}</b></td>
              <td>
                <span class="pr-tag" :class="r.conclusion || (r.finished ? 'hold' : 'open')">
                  {{ r.conclusion || r.finished ? CONCLUSION_LABELS[r.conclusion] : "未结束" }}
                </span>
              </td>
              <td><b>{{ r.avg === null ? "待评" : r.avg.toFixed(1) }}</b></td>
              <td v-for="[key] in g.cols" :key="key">{{ cell(r, key) }}</td>
              <td>{{ openDoubts(r.record.signals).length || "无" }}</td>
              <td>{{ r.record.verdict || "暂无" }}</td>
              <td>{{ r.record.final_report ? "已生成" : "未生成" }}</td>
            </tr>
          </tbody>
        </table>
      </div>
    </div>
  </section>
</template>
