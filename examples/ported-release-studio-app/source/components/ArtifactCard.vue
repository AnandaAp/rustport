<script setup lang="ts">
const props = defineProps<{
  target: string;
  sha256: string;
  sizeMb: string;
}>();
</script>

<template>
  <article class="rounded-xl border border-slate-200 dark:border-slate-800 bg-white dark:bg-slate-900 p-4 shadow-md backdrop-blur-sm flex flex-col gap-1">
    <strong class="text-sm font-bold text-ink dark:text-white">{{ props.target }}</strong>
    <span class="text-xs text-slate-500">{{ props.sha256 }}</span>
    <span class="text-xs font-semibold text-mint">{{ props.sizeMb }}</span>
  </article>
</template>
