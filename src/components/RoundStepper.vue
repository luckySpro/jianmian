<script setup lang="ts">
import type { RoundCell } from "../rounds";
import type { RoundKey } from "../types";

defineProps<{ cells: RoundCell[]; viewing: RoundKey; elapsed: string }>();
const emit = defineEmits<{ select: [cell: RoundCell] }>();

function mark(c: RoundCell, i: number) {
  if (c.state !== "done") return String(i + 1);
  return c.conclusion === "reject" ? "✕" : c.conclusion === "pass" ? "✓" : "?";
}
</script>

<template>
  <nav class="rf-steps" aria-label="面试轮次">
    <button
      v-for="(c, i) in cells"
      :key="c.key"
      class="rf-step"
      :class="[c.state, c.conclusion, { viewing: c.key === viewing }]"
      :disabled="c.state === 'skipped'"
      :aria-current="c.key === viewing ? 'step' : undefined"
      @click="emit('select', c)"
    >
      <span class="rf-mark">{{ mark(c, i) }}</span>
      <span class="rf-step-body">
        <span class="rf-step-name">
          {{ c.label }}
          <span v-if="c.score" class="rf-step-score num">{{ c.score }} 分</span>
        </span>
        <span class="rf-step-text">{{ c.text }}<template v-if="c.state === 'live'"> <span class="num">{{ elapsed }}</span></template></span>
      </span>
      <span v-if="c.doubts" class="rf-doubt-count num">存疑 {{ c.doubts }}</span>
    </button>
  </nav>
</template>
