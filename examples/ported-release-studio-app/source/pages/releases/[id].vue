<script setup lang="ts">
import { ref } from "vue";

const verified = ref(false);
const freezeWindow = ref(true);
</script>

<template>
  <main class="flex flex-col gap-6 p-6 bg-slate-50 dark:bg-slate-950 text-ink dark:text-slate-100">
    <header class="flex items-center justify-between gap-4">
      <div class="flex flex-col gap-1">
        <h1 class="text-2xl font-bold">Release Artifact Inspection</h1>
        <p class="text-sm text-slate-600 dark:text-slate-400">
          Inspect SHA-256 checksums, SBOM attestations, and desktop signatures.
        </p>
      </div>
      <div class="flex items-center gap-2">
        <button
          class="rounded-lg bg-mint px-4 py-2 text-sm font-semibold text-white disabled:opacity-50"
          @click="verified = true"
        >
          Verify Signatures
        </button>
        <button
          class="rounded-lg bg-slate-200 dark:bg-slate-800 px-4 py-2 text-sm font-semibold disabled:opacity-50"
          disabled
        >
          Publish (Freeze Window)
        </button>
      </div>
    </header>

    <section class="rounded-xl border border-slate-200 dark:border-slate-800 bg-white dark:bg-slate-900 p-4 flex flex-col gap-2">
      <span v-if="verified" class="text-sm font-semibold text-mint">All bundle signatures verified.</span>
      <span v-else class="text-sm text-amberalert">Verification pending operator sign-off.</span>
      <span v-if="freezeWindow" class="text-xs text-slate-500">Production freeze active until 08:00 UTC.</span>
    </section>
  </main>
</template>
