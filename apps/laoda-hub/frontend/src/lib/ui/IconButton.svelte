<script>
  let { label, children, disabled = false, onclick, type = 'button', ...rest } = $props();
</script>
<button {...rest} aria-label={label} title={label} {disabled} {onclick} {type}>{@render children?.()}</button>
<style>
  button { display:inline-flex; align-items:center; justify-content:center; flex:none; width:var(--ul-control-height); min-height:var(--ul-control-height); padding:0; border:0; border-radius:var(--ul-radius-capsule); background:transparent; color:var(--ul-text-secondary); cursor:pointer; }
  button:enabled:hover { color:var(--ul-link); }
  button:enabled:active { opacity:.65; }
  button:focus-visible { outline:2px solid var(--ul-link); outline-offset:3px; }
  button:disabled { color:var(--ul-on-disabled); cursor:default; }
  :global(svg) { width:var(--ul-icon-size); height:var(--ul-icon-size); }
  @media (max-width:767px),(pointer:coarse) { button { width:44px; min-height:44px; } }
</style>
