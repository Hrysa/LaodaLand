<script>
  let { title, open = $bindable(false), children } = $props();
  let dialog;
  let returnFocus;

  $effect(() => {
    if (!dialog) return;
    if (open && !dialog.open) {
      returnFocus = document.activeElement;
      dialog.showModal();
      dialog.querySelector('input, select, textarea, button')?.focus();
    } else if (!open && dialog.open) {
      dialog.close();
    }
  });
  function closed() {
    open = false;
    returnFocus?.focus?.();
  }
</script>
<dialog bind:this={dialog} aria-label={title} onclose={closed}>
  <header><h2>{title}</h2><button type="button" aria-label="关闭{title}" onclick={() => dialog.close()}>×</button></header>
  {@render children?.()}
</dialog>
<style>
  dialog { width:min(420px, calc(100vw - 32px)); max-height:calc(100dvh - 32px); overflow:auto; margin:auto; padding:16px; border:0; border-radius:var(--ul-radius-overlay); background:var(--ul-raised); color:var(--ul-text); box-shadow:var(--ul-float-shadow); }
  dialog::backdrop { background:var(--ul-scrim); }
  header { display:flex; justify-content:space-between; align-items:center; gap:16px; margin-bottom:16px; }
  h2 { margin:0; font-size:var(--ul-section-title); }
  button { width:32px; min-height:32px; border:0; border-radius:var(--ul-radius-capsule); background:transparent; color:var(--ul-text-secondary); font:inherit; cursor:pointer; }
  button:focus-visible { outline:2px solid var(--ul-link); outline-offset:3px; }
  @media (max-width:767px),(pointer:coarse) { button { width:44px; min-height:44px; } }
</style>
