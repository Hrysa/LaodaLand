<script>
  let { label, value = $bindable(''), options = [], disabled = false, id, ...rest } = $props();
</script>
<label for={id}><span>{label}</span><select class="ul-select" {...rest} {id} bind:value {disabled}>
  {#each options as option (option.value)}<option value={option.value}>{option.label}</option>{/each}
</select></label>
<style>
  label { display:grid; gap:4px; min-width:0; font-size:var(--ul-body); color:var(--ul-text); }
  select { width:100%; min-width:0; min-height:var(--ul-control-height); padding:var(--ul-input-padding-y) calc(var(--ul-select-inset) + var(--ul-select-arrow-size) + var(--ul-select-gap)) var(--ul-input-padding-y) var(--ul-select-inset); border:var(--ul-input-border) solid var(--ul-input-edge); border-radius:var(--ul-radius-control); background-color:var(--ul-input-bg); color:var(--ul-text); font:inherit; }
  select:focus { outline:none; border-color:var(--ul-link); }
  select[aria-invalid="true"] { border-color:var(--ul-danger); }
  @media (forced-colors:active) { select:focus { outline:2px solid Highlight; outline-offset:0; } }
  select:disabled { background-color:var(--ul-input-disabled-bg); color:var(--ul-on-disabled); }
  @media (max-width:767px),(pointer:coarse) { select { min-height:44px; font-size:1rem; } }
</style>
