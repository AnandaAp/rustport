<script>
  let entries = $state([
    { id: 1, bed: "North bed", note: "Beans sprouting", watered: true },
    { id: 2, bed: "Herb spiral", note: "Basil needs shade", watered: false },
    { id: 3, bed: "South bed", note: "Compost turned", watered: false },
  ]);
  let thirsty = $derived(entries.filter((entry) => !entry.watered));

  function water(id) {
    entries = entries.map((entry) =>
      entry.id === id ? { ...entry, watered: true } : entry,
    );
  }
</script>

<main class="garden">
  <h1>Garden Log</h1>
  {#if thirsty.length === 0}
    <p>Every bed is watered. Put the can away.</p>
  {:else}
    <p>{thirsty.length} beds still need water.</p>
  {/if}
  <ul>
    {#each entries as entry (entry.id)}
      <li class:watered={entry.watered}>
        <strong>{entry.bed}</strong>
        <span>{entry.note}</span>
        {#if !entry.watered}
          <button onclick={() => water(entry.id)}>Water</button>
        {/if}
      </li>
    {/each}
  </ul>
  <a href="/about">About this log</a>
</main>

<style>
  .garden {
    max-width: 38rem;
    margin: 0 auto;
    padding: 1.5rem 1rem;
  }
  .watered {
    opacity: 0.65;
  }
</style>
