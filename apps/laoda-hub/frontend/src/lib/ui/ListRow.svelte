<script>
  let { title, status = '', selected = false, onclick, actionLabel, onaction } = $props();
</script>
<div class:active={selected} class="row">
  <button class="main" aria-current={selected ? 'page' : undefined} {onclick} {title}>
    <span>{title}</span>
    {#if status}<small>{status}</small>{/if}
  </button>
  {#if actionLabel && onaction}
    <button class="ul-icon-button action" aria-label={actionLabel} title={actionLabel} onclick={onaction}>
      <svg class="ul-icon" viewBox="0 0 24 24" aria-hidden="true">
        <circle cx="5" cy="12" r="1" /><circle cx="12" cy="12" r="1" /><circle cx="19" cy="12" r="1" />
      </svg>
    </button>
  {/if}
</div>
<style>
  .row { display:flex; align-items:center; border-radius:var(--ul-radius-selection); }
  .row:hover, .row:active { background:var(--ul-inset); }
  .row.active { background:var(--ul-selection); font-weight:500; }
  .main { flex:1; min-width:0; min-height:36px; padding:6px 12px; border:0; border-radius:inherit; background:transparent; color:inherit; text-align:left; }
  .main:active { opacity:.65; }
  span { display:block; overflow:hidden; text-overflow:ellipsis; white-space:nowrap; }
  small { display:block; color:var(--ul-text-secondary); font-size:var(--ul-caption); }
  @media (hover:hover) and (pointer:fine) {
    .row:not(:hover):not(:focus-within) .action { opacity:0; pointer-events:none; }
  }
  @media (max-width:767px),(pointer:coarse) {
    .main, .action { min-height:44px; }
    .action { width:44px; }
  }
</style>
