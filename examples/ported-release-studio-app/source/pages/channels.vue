<script setup lang="ts">
import { ref } from "vue";

const canaryEnabled = ref(true);
const notesDraft = ref("Release notes for v0.3.1-beta03");
</script>

<template>
  <main class="flex flex-col gap-6 p-6 bg-slate-50 dark:bg-slate-950 text-ink dark:text-slate-100">
    <h1 class="text-2xl font-bold">Distribution Channels</h1>
    <section class="rounded-xl border border-slate-200 dark:border-slate-800 bg-white dark:bg-slate-900 p-4 flex flex-col gap-4">
      <label class="flex items-center gap-2 text-sm font-medium">
        <input type="checkbox" checked />
        <span>Enable staged canary rollout (10% -> 50% -> 100%)</span>
      </label>
      <input
        type="text"
        placeholder="Release notes headline..."
        class="rounded-lg border border-slate-300 dark:border-slate-700 px-3 py-2 text-sm"
      />
      <p v-if="canaryEnabled" class="text-xs font-semibold text-mint">{{ notesDraft }}</p>
    </section>
  </main>
</template>
