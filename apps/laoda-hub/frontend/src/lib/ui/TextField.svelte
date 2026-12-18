<script>
  let { label, value = $bindable(''), placeholder = '', disabled = false, type = 'text', id, ...rest } = $props();
</script>
<label for={id}><span>{label}</span><input {...rest} {id} {type} bind:value {placeholder} {disabled} /></label>
<style>
  label { display:grid; gap:4px; min-width:0; font-size:var(--ul-body); color:var(--ul-text); }
  input { width:100%; min-width:0; min-height:var(--ul-control-height); padding:var(--ul-input-padding-y) var(--ul-input-padding-x); border:var(--ul-input-border) solid var(--ul-input-edge); border-radius:var(--ul-radius-control); background:var(--ul-input-bg); color:var(--ul-text); font:inherit; }
  input:focus { outline:none; border-color:var(--ul-link); }
  input[aria-invalid="true"] { border-color:var(--ul-danger); }
  @media (forced-colors:active) { input:focus { outline:2px solid Highlight; outline-offset:0; } }
  input:disabled { background-color:var(--ul-input-disabled-bg); color:var(--ul-on-disabled); }
  input::placeholder { color:var(--ul-placeholder); opacity:1; }
  @media (max-width:767px),(pointer:coarse) { input { min-height:44px; font-size:1rem; } }
</style>
