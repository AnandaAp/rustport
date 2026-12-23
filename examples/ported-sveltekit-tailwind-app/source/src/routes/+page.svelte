<script lang="ts">
  let activeOrders = $state(4);
  let urgentOrders = $derived(activeOrders * 2);
  let items = $state(["ORD-101", "ORD-102", "ORD-103"]);
</script>

<main class="dashboard-shell" class:active={activeOrders > 0}>
  <header>
    <img src="/badge.svg" alt="Ops Dashboard" />
    <h1>Operations Overview ({activeOrders} active / {urgentOrders} queued)</h1>
  </header>
  {#if activeOrders > 0}
    <p>Queue healthy</p>
  {:else}
    <p>No pending orders</p>
  {/if}
  <ul>
    {#each items as order}
      <li>{order}</li>
    {/each}
  </ul>
  <button on:click={refreshQueue}>Refresh Queue</button>
</main>
