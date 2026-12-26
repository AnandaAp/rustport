<script setup lang="ts">
import { ref } from "vue";
const selected = ref("overview");
</script>

<template>
  <nav class="flex items-center justify-between px-6 py-3 bg-ink text-white border-b border-slate-800">
    <div class="flex items-center gap-3">
      <img src="/studio-icon.svg" alt="Studio" width="22" height="22" />
      <span class="text-sm font-bold">Release Studio</span>
    </div>
    <div class="flex items-center gap-2">
      <button class="rounded-md bg-studio px-3 py-1 text-xs font-semibold text-white" @click="selected = 'overview'">
        Overview
      </button>
      <button class="rounded-md bg-slate-800 px-3 py-1 text-xs font-semibold text-slate-200" @click="selected = 'channels'">
        Channels
      </button>
    </div>
  </nav>
</template>
