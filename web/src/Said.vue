<script setup lang="ts">
// A message, its web addresses made links that open beside the page: what
// to do, where in AWS's console, as the agent says it.
import { computed } from "vue";

const props = defineProps<{ text: string }>();
const parts = computed(() => props.text.split(/(https:\/\/[^\s)]+)/).map((part, at) => ({ part, link: at % 2 === 1 })));
</script>

<template>
  <span class="said"><template v-for="(each, at) in parts" :key="at"><a v-if="each.link" :href="each.part" target="_blank" rel="noopener noreferrer">{{ each.part }}</a><template v-else>{{ each.part }}</template></template></span>
</template>

<style scoped>
a {
  color: #58a6ff;
  word-break: break-all;
}
</style>
