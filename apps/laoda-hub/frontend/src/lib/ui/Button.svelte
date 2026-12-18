<script>
  let { children, variant = 'primary', type = 'button', disabled = false, busy = false, onclick, ...rest } = $props();
</script>
<button {...rest} {type} disabled={disabled || busy} aria-busy={busy} {onclick} class:primary={variant === 'primary'} class:secondary={variant === 'secondary'} class:text={variant === 'text'}>
  {@render children?.()}
</button>
<style>
  button { display:inline-flex; align-items:center; justify-content:center; gap:8px; min-height:var(--ul-control-height); padding:6px 12px; border:0; border-radius:var(--ul-radius-capsule); font:inherit; cursor:pointer; white-space:nowrap; }
  button:enabled:hover { filter:brightness(.96); }
  button:enabled:active { opacity:.65; }
  button:focus-visible { outline:2px solid var(--ul-link); outline-offset:3px; }
  .primary { background:var(--ul-action); color:var(--ul-on-action); }
  .secondary { background:var(--ul-inset); color:var(--ul-text); }
  .text { background:transparent; color:var(--ul-link); }
  button:disabled { background:var(--ul-disabled); color:var(--ul-on-disabled); cursor:default; }
  @media (max-width:767px),(pointer:coarse) { button { min-height:44px; } }
</style>
