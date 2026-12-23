<script setup lang="ts">
import { computed, onBeforeUnmount, ref, watch } from "vue";
import { openDoubts, ROUND_LABELS, signalKey } from "../rounds";
import type { RadarSignal, RoundKey } from "../types";

const props = defineProps<{ signals: RadarSignal[]; candidateId: string; compact?: boolean }>();
const emit = defineEmits<{
  ask: [s: RadarSignal];
  resolve: [s: RadarSignal, resolution: "cleared" | "confirmed"];
}>();

const doubts = computed(() => openDoubts(props.signals));
const expanded = ref(false);
/** 用户点开查看的那条，默认显示最要紧的一条 */
const pickedKey = ref("");
const top = computed(() => doubts.value.find((d) => signalKey(d) === pickedKey.value) ?? doubts.value[0]);
const rest = computed(() => doubts.value.filter((d) => d !== top.value));

/** 有新存疑时闪动几秒，并把新的一条顶到最前 */
const alerting = ref(false);
let timer: number | undefined;
watch(
  () => ({ id: props.candidateId, keys: doubts.value.map(signalKey) }),
  (next, prev) => {
    if (next.id !== prev.id) {
      pickedKey.value = "";
      expanded.value = false;
      alerting.value = false;
      return;
    }
    const added = next.keys.find((k) => !prev.keys.includes(k));
    if (!added) return;
    pickedKey.value = added;
    alerting.value = true;
    window.clearTimeout(timer);
    timer = window.setTimeout(() => (alerting.value = false), 6000);
  }
);
onBeforeUnmount(() => window.clearTimeout(timer));
</script>

<template>
  <section v-if="top" class="rf-doubts" :class="{ danger: top.kind === 'danger', alerting, compact }" aria-live="polite">
    <div class="rf-doubt-main">
      <span class="rf-doubt-badge">{{ alerting ? "新存疑" : "待核实" }} <b class="num">{{ doubts.length }}</b></span>
      <div class="rf-doubt-body">
        <div class="rf-doubt-title">
          {{ top.title }}
          <span v-if="top.from_round" class="rf-from">{{ ROUND_LABELS[top.from_round as RoundKey] }}遗留</span>
        </div>
        <div v-if="top.detail" class="rf-doubt-detail">{{ top.detail }}</div>
      </div>
      <div class="rf-doubt-acts">
        <button class="rf-btn solid" @click="emit('ask', top)">追问这条</button>
        <button class="rf-btn" @click="emit('resolve', top, 'cleared')">已澄清</button>
        <button class="rf-btn" @click="emit('resolve', top, 'confirmed')">确有问题</button>
        <button v-if="rest.length" class="rf-more" @click="expanded = !expanded">
          {{ expanded ? "收起 ▴" : `其余 ${rest.length} 条 ▾` }}
        </button>
      </div>
    </div>
    <div v-if="expanded && rest.length" class="rf-doubt-rest">
      <button v-for="d in rest" :key="signalKey(d)" :class="d.kind" :title="d.detail" @click="pickedKey = signalKey(d)">
        {{ d.title }}
      </button>
    </div>
  </section>
</template>
