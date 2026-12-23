<script setup lang="ts">
import { computed } from "vue";
import {
  CONCLUSION_LABELS,
  isDoubt,
  openDoubts,
  ROUND_LABELS,
} from "../rounds";
import { dimScore, isRated, weightedAvg, weightShare } from "../dimensions";
import ReportView from "./ReportView.vue";
import type { Candidate, InterviewRound, RadarSignal, RoundConclusion, RoundKey, ScoreDimension } from "../types";

const props = defineProps<{
  record: Candidate | InterviewRound;
  roundKey: RoundKey;
  dimensions: ScoreDimension[];
  conclusion: RoundConclusion;
  endedAt: string;
  candidateName: string;
  /** 已归档的轮次只能查看和补结论 */
  archived: boolean;
  generating: boolean;
  uploading: boolean;
  calibrating: boolean;
}>();
const emit = defineEmits<{
  conclude: [c: RoundConclusion];
  resolve: [s: RadarSignal, resolution: "" | "cleared" | "confirmed"];
  report: [];
  copy: [text: string];
  upload: [];
  calibrate: [];
}>();

const CONCLUSIONS: RoundConclusion[] = ["pass", "", "reject"];

const avg = computed(() => weightedAvg(props.record.scores, props.dimensions));
const open = computed(() => openDoubts(props.record.signals));
const handled = computed(() => props.record.signals.filter((s) => isDoubt(s) && s.resolution));
const facts = computed(() => props.record.signals.filter((s) => !isDoubt(s)));
const empty = computed(
  () => !props.record.utterances.length && !props.record.last_audio_path && !props.record.final_report
);
</script>

<template>
  <div class="rf-result">
    <div class="rf-col">
      <section class="rf-card">
        <div class="rf-card-head">
          <b>{{ ROUND_LABELS[roundKey] }}综评</b>
          <span v-if="endedAt" class="rf-dim num">结束于 {{ endedAt }}</span>
        </div>
        <div class="rf-overview">
          <span class="rf-score num" :class="{ none: avg === null }">{{ avg === null ? "待评" : avg.toFixed(1) }}</span>
          <div style="min-width:0;">
            <div class="rf-verdict">AI 定性：{{ record.verdict || "暂无" }}</div>
            <div class="rf-dim">{{ record.score_source || "待评估" }}</div>
          </div>
          <div class="rf-conclude" role="group" aria-label="本轮结论">
            <span class="rf-dim">本轮结论</span>
            <button
              v-for="c in CONCLUSIONS"
              :key="c"
              :class="[c || 'hold', { on: conclusion === c }]"
              :aria-pressed="conclusion === c"
              @click="emit('conclude', c)"
            >{{ CONCLUSION_LABELS[c] }}</button>
          </div>
        </div>
        <p v-if="record.progress_summary" class="rf-text">{{ record.progress_summary }}</p>
        <p v-if="empty" class="rf-dim">本轮还没有面试内容，下面的分数来自简历初评或上一轮。</p>
        <div class="rf-dims">
          <div v-for="d in dimensions" :key="d.key" class="rf-dim-row">
            <span :title="`${d.name} · 权重 ${weightShare(d, dimensions)}`">{{ d.name }}</span>
            <span class="rf-bar"><i :style="{ width: `${dimScore(record.scores, d.key).score * 10}%` }"></i></span>
            <b class="num">{{ isRated(dimScore(record.scores, d.key).score) ? dimScore(record.scores, d.key).score.toFixed(1) : "待评" }}</b>
            <span class="rf-dim rf-note">{{ dimScore(record.scores, d.key).note }}</span>
          </div>
        </div>
        <div v-if="record.jj_dim_scores?.length" class="rf-dims rf-split">
          <div v-for="(d, i) in record.jj_dim_scores" :key="i" class="rf-dim-row">
            <span :title="d.name">{{ d.name }}</span>
            <span class="rf-bar"><i :style="{ width: `${Math.min(100, d.score > 10 ? d.score : d.score * 10)}%` }"></i></span>
            <b class="num">{{ d.score.toFixed(1) }}</b>
            <span class="rf-dim rf-note">{{ d.note }}</span>
          </div>
        </div>
        <div v-if="record.veto_checks?.length" class="rf-vetos rf-split">
          <span v-for="(v, i) in record.veto_checks" :key="i" class="rf-veto" :class="v.status" :title="v.note">
            {{ v.name }}：{{ v.status === "pass" ? "通过" : v.status === "fail" ? "否决" : "待核" }}
          </span>
        </div>
      </section>

      <section class="rf-card">
        <div class="rf-card-head">
          <b>终评报告</b>
          <span class="rf-acts">
            <button v-if="record.final_report" class="rf-btn" @click="emit('copy', record.final_report)">复制</button>
            <button v-if="!archived" class="rf-btn" :disabled="generating" @click="emit('report')">
              {{ generating ? "生成中…" : record.final_report ? "重新生成" : "生成终评" }}
            </button>
          </span>
        </div>
        <ReportView v-if="record.final_report" :markdown="record.final_report" />
        <p v-else class="rf-dim">本轮{{ archived ? "没有生成" : "还没有生成" }}终评报告。</p>
      </section>

      <details class="rf-card">
        <summary>对话实录（{{ record.utterances.length }} 条）</summary>
        <div v-for="u in record.utterances" :key="u.id" class="rf-talk">
          <span :class="{ cand: u.role !== 'interviewer' }">{{ u.role === "interviewer" ? "面试官" : candidateName }}</span>
          <span>{{ u.text }} <span class="rf-dim num">{{ u.ts }}</span></span>
        </div>
      </details>
    </div>

    <div class="rf-col">
      <section class="rf-card rf-card-doubt" :class="{ has: open.length }">
        <div class="rf-card-head">
          <b>待核实的存疑</b>
          <span v-if="open.length" class="rf-doubt-count num">{{ open.length }}</span>
        </div>
        <p v-if="!open.length" class="rf-dim">没有待核实的存疑。</p>
        <div v-for="(s, i) in open" :key="i" class="rf-signal" :class="s.kind">
          <b>{{ s.title }}<span v-if="s.from_round" class="rf-from">{{ ROUND_LABELS[s.from_round as RoundKey] }}遗留</span></b>
          <span>{{ s.detail }}</span>
          <span class="rf-acts">
            <button class="rf-btn" @click="emit('resolve', s, 'cleared')">已澄清</button>
            <button class="rf-btn" @click="emit('resolve', s, 'confirmed')">确有问题</button>
          </span>
        </div>
        <template v-if="handled.length">
          <div class="rf-dim rf-split">已处理</div>
          <div v-for="(s, i) in handled" :key="'h' + i" class="rf-signal handled" :class="s.resolution">
            <b>{{ s.title }}</b>
            <span>{{ s.detail }}</span>
            <span class="rf-acts">
              <span class="rf-res">{{ s.resolution === "cleared" ? "已澄清" : "确有问题" }}</span>
              <button class="rf-btn" @click="emit('resolve', s, '')">改回待核实</button>
            </span>
          </div>
        </template>
      </section>

      <section class="rf-card">
        <div class="rf-card-head">
          <b>原声与简历雷达</b>
          <span v-if="!archived" class="rf-acts">
            <button class="rf-btn" :disabled="uploading" @click="emit('upload')">
              {{ uploading ? "上传中…" : record.last_audio_path ? "换录音" : "上传录音" }}
            </button>
            <button
              v-if="record.last_audio_path"
              class="rf-btn"
              :disabled="calibrating"
              title="重听完整归档录音，重构清晰对话并刷新评分"
              @click="emit('calibrate')"
            >{{ calibrating ? "重构复核中…" : "重听重构对话" }}</button>
          </span>
        </div>
        <div v-if="record.last_audio_path" class="rf-audio">已关联录音{{ archived ? "" : " · 可点击「重听重构对话」复核" }}</div>
        <p v-if="!facts.length" class="rf-dim">暂无亮点、核实或纠错条目。</p>
        <div v-for="(s, i) in facts" :key="i" class="rf-signal" :class="s.kind === 'ok' ? 'ok' : 'fix'">
          <b>{{ s.title }}</b>
          <span>{{ s.detail }}</span>
        </div>
      </section>
    </div>
  </div>
</template>
