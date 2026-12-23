<script setup lang="ts">
import { clampWeight, defaultDimensions, MAX_DIMENSIONS, newDimension, weightShare } from "../dimensions";
import type { ScoreDimension } from "../types";

const dims = defineModel<ScoreDimension[]>({ required: true });

const remove = (key: string) => (dims.value = dims.value.filter((d) => d.key !== key));
const add = () => (dims.value = [...dims.value, newDimension()]);
</script>

<template>
  <div class="dim-editor">
    <div class="dim-head">
      <span>评分维度与权重</span>
      <span class="dim-acts">
        <button class="rf-btn" @click="dims = defaultDimensions()">恢复默认五维</button>
        <button class="rf-btn" :disabled="dims.length >= MAX_DIMENSIONS" @click="add">+ 添加维度</button>
      </span>
    </div>
    <p class="rf-dim">AI 只按这里的维度追问、打分和定性，岗位不需要的直接删除。权重按比例折算，填 0 表示只打分、不计入均分。</p>
    <div v-for="d in dims" :key="d.key" class="dim-line">
      <input v-model="d.name" class="dim-name" placeholder="维度名称" aria-label="维度名称" maxlength="20" />
      <input
        :value="d.weight"
        class="dim-weight num"
        type="number"
        min="0"
        max="100"
        step="5"
        :aria-label="`${d.name || '新维度'}的权重`"
        @change="
          d.weight = clampWeight(($event.target as HTMLInputElement).value);
          ($event.target as HTMLInputElement).value = String(d.weight);
        "
      />
      <span class="dim-share num">{{ weightShare(d, dims) }}</span>
      <input v-model="d.criteria" class="dim-criteria" placeholder="怎样算高分、怎样算低分（选填）" aria-label="评分标准" />
      <button
        class="rf-btn"
        :disabled="dims.length <= 1"
        :aria-label="`删除维度 ${d.name}`"
        @click="remove(d.key)"
      >删除</button>
    </div>
  </div>
</template>

<style scoped>
.dim-editor { display: flex; flex-direction: column; gap: 8px; font-size: 12.5px; color: var(--text-2); }
.dim-head { display: flex; justify-content: space-between; align-items: center; gap: 8px; flex-wrap: wrap; }
.dim-acts { display: flex; gap: 8px; }
.dim-line { display: grid; grid-template-columns: 140px 68px 48px minmax(0, 1fr) auto; gap: 8px; align-items: center; }
.dim-line input {
  background: var(--surface); border: 1px solid var(--border); border-radius: 8px; min-width: 0;
  padding: 8px 10px; color: var(--text-1); font-family: inherit; font-size: 13px; outline: none;
}
.dim-line input:focus-visible { border-color: var(--brand); }
.dim-share { color: var(--text-3); }
</style>
