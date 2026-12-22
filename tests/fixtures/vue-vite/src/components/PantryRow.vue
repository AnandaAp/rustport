<script setup lang="ts">
defineProps<{ name: string; qty: number }>();
defineEmits<{ restock: [] }>();
</script>

<template>
  <li class="row">
    <span>{{ name }}</span>
    <span v-if="qty > 0" class="qty">{{ qty }} in stock</span>
    <span v-else class="qty empty">out of stock</span>
    <button @click="$emit('restock')">Restock</button>
  </li>
</template>
