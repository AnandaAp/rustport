<script setup lang="ts">
import { computed, ref } from "vue";
import PantryRow from "./components/PantryRow.vue";

interface Item {
  id: number;
  name: string;
  qty: number;
}

const items = ref<Item[]>([
  { id: 1, name: "Rice", qty: 2 },
  { id: 2, name: "Coffee beans", qty: 1 },
  { id: 3, name: "Dried chillies", qty: 0 },
]);
const showAll = ref(true);
const visible = computed(() =>
  items.value.filter((item) => showAll.value || item.qty > 0),
);

function restock(id: number) {
  const item = items.value.find((entry) => entry.id === id);
  if (item) item.qty += 1;
}
</script>

<template>
  <main class="pantry">
    <h1>Pantry List</h1>
    <label>
      <input v-model="showAll" type="checkbox" />
      Show out-of-stock items
    </label>
    <p v-if="visible.length === 0">Everything is stocked. Nothing to buy.</p>
    <ul v-else class="items">
      <PantryRow
        v-for="item in visible"
        :key="item.id"
        :name="item.name"
        :qty="item.qty"
        @restock="restock(item.id)"
      />
    </ul>
  </main>
</template>

<style scoped>
.pantry {
  max-width: 36rem;
  margin: 0 auto;
  padding: 1.5rem 1rem;
}
</style>
