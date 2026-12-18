<script>
  let { message = '', kind = 'status' } = $props();
</script>
{#if message}
  <p class:error={kind === 'error'} role={kind === 'error' ? 'alert' : 'status'}>{message}</p>
{/if}
<style>
  p { margin:0; font-size:var(--ul-caption); color:var(--ul-text-secondary); overflow-wrap:anywhere; }
  .error { color:var(--ul-danger); }
</style>
