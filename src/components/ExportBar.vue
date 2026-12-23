<script setup lang="ts">
import type { ExportFormat } from "../types";

defineProps<{
  label: string;
  /** 正在导出的格式，空为没有导出任务 */
  busy: string;
  disabled?: boolean;
}>();
const emit = defineEmits<{ export: [format: ExportFormat] }>();

const FORMATS: [ExportFormat, string][] = [
  ["docx", "Word"],
  ["xlsx", "Excel"],
  ["pdf", "PDF"],
  ["md", "MD"],
];
</script>

<template>
  <div class="ex-bar" role="group" :aria-label="label">
    <span class="rf-dim">{{ label }}</span>
    <button v-for="[fmt, name] in FORMATS" :key="fmt" :disabled="disabled || !!busy" @click="emit('export', fmt)">
      {{ name }}
    </button>
  </div>
</template>
