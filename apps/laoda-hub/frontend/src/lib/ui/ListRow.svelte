<script>
  let { title, selected = false, onclick, actionLabel, onaction } = $props();
</script>
<div class:active={selected} class="row">
  <button class="main" aria-current={selected ? 'page' : undefined} {onclick} title={title}>{title}</button>
  {#if actionLabel && onaction}
    <button class="action" aria-label={actionLabel} title={actionLabel} onclick={onaction}>⋯</button>
  {/if}
</div>
<style>
  .row { display:flex; align-items:center; min-width:0; min-height:var(--ul-row-height); border-radius:var(--ul-radius-selection); }
  .row:hover { background:var(--ul-inset); }
  .row.active { background:var(--ul-selection); }
  button { border:0; background:transparent; color:var(--ul-text); font:inherit; cursor:pointer; }
  button:focus-visible { outline:2px solid var(--ul-link); outline-offset:2px; }
  .main { flex:1; min-width:0; min-height:var(--ul-row-height); padding:8px 12px; overflow:hidden; text-overflow:ellipsis; white-space:nowrap; text-align:left; }
  .action { flex:none; width:32px; min-height:32px; padding:0; opacity:0; pointer-events:none; }
  .row:hover .action, .row:focus-within .action { opacity:1; pointer-events:auto; }
  @media (hover:none),(pointer:coarse) { .action { width:44px; min-height:44px; opacity:1; pointer-events:auto; } }
</style>
