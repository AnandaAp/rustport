<script lang="ts">
  let alertsEnabled = $state(true);
</script>

<section class="dashboard-shell">
  <h2>Workspace Settings</h2>
  {#if alertsEnabled}
    <p>Webhook alerts enabled</p>
  {/if}
  <button on:click={toggleAlerts}>Toggle Alerts</button>
</section>
