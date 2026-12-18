<script>
  import { tick } from 'svelte';

  let { label, children, disabled = false } = $props();
  let open = $state(false);
  let button = $state();
  let panel = $state();
  let left = $state(0);
  let top = $state(0);
  let width = $state(0);
  let height = $state(0);

  function close(restore = false) {
    open = false;
    if (restore) button?.focus();
  }

  async function toggle() {
    if (open) { close(true); return; }
    const anchor = button.getBoundingClientRect();
    const boundary = button.closest('[data-popover-boundary]')?.getBoundingClientRect();
    const availableWidth = Math.min(innerWidth - 32, (boundary?.width ?? innerWidth) - 16);
    width = Math.max(0, Math.min(264, availableWidth));
    left = Math.max(16, Math.min(anchor.left, innerWidth - width - 16));
    const above = anchor.top - 16;
    const below = innerHeight - anchor.bottom - 16;
    const placeBelow = below >= above || above < 200;
    height = Math.max(0, Math.min(320, (placeBelow ? below : above) - 8));
    top = placeBelow ? anchor.bottom + 8 : anchor.top - height - 8;
    open = true;
    await tick();
    const first = panel?.querySelector('button:not(:disabled), select:not(:disabled), input:not(:disabled)');
    (first ?? panel)?.focus();
  }

  function outside(event) {
    if (open && !button?.contains(event.target) && !panel?.contains(event.target)) close();
  }
  function keys(event) {
    if (open && event.key === 'Escape') {
      event.preventDefault();
      close(true);
    }
  }
  function selected(event) {
    if (event.target.closest('[data-popover-close]')) close(true);
  }
</script>
<svelte:document onpointerdown={outside} onfocusin={outside} onkeydown={keys} />
<svelte:window onresize={() => close()} onscroll={(event) => { if (open && !panel?.contains(event.target)) close(); }} />
<div class="anchor">
  <button bind:this={button} type="button" {disabled} aria-haspopup="dialog" aria-expanded={open} onclick={toggle}>
    <span class="label">{label}</span><span aria-hidden="true">⌄</span>
  </button>
  {#if open}
    <div bind:this={panel} class="panel" role="dialog" tabindex="-1" aria-label={label} style:left="{left}px" style:top="{top}px" style:width="{width}px" style:max-height="{height}px" onclick={selected} onkeydown={(event) => { if (event.key === 'Enter' || event.key === ' ') selected(event); }}>
      {@render children?.()}
    </div>
  {/if}
</div>
<style>
  .anchor { display:inline-block; min-width:0; max-width:100%; }
  button { display:inline-flex; align-items:center; gap:8px; max-width:100%; min-height:var(--ul-control-height); padding:6px 12px; border:0; border-radius:var(--ul-radius-control); background:transparent; color:var(--ul-text); font:inherit; cursor:pointer; }
  .label { min-width:0; overflow:hidden; text-overflow:ellipsis; white-space:nowrap; }
  button:hover, button[aria-expanded="true"] { background:var(--ul-canvas); }
  button:focus-visible { outline:2px solid var(--ul-link); outline-offset:3px; }
  button:disabled { color:var(--ul-on-disabled); cursor:default; }
  .panel { position:fixed; z-index:20; overflow:auto; overscroll-behavior:contain; padding:8px; border-radius:var(--ul-radius-compact-surface); background:var(--ul-raised); color:var(--ul-text); box-shadow:var(--ul-float-shadow); }
  @media (max-width:767px),(pointer:coarse) { button { min-height:44px; } }
</style>
