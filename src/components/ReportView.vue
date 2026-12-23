<script setup lang="ts">
import { computed } from "vue";
import { parseReport } from "../markdown";
import MdBlocks from "./MdBlocks";

const props = defineProps<{ markdown: string }>();
const sections = computed(() => parseReport(props.markdown));
</script>

<template>
  <div class="rp">
    <section v-for="(s, i) in sections" :key="i" class="rp-sec" :class="s.tone">
      <h4 v-if="s.title" class="rp-title">
        <span v-if="s.no" class="rp-no num">{{ s.no }}</span>
        <span>{{ s.title }}</span>
      </h4>
      <div v-if="s.tokens.length" class="rp-body"><MdBlocks :tokens="s.tokens" /></div>
    </section>
  </div>
</template>
