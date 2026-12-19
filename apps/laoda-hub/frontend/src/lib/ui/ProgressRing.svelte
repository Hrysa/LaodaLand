<script>
  let { used = null, limit = null, estimated = false, requests = false } = $props();
  let known = $derived(Number.isFinite(used) && Number.isFinite(limit) && limit > 0);
  let percent = $derived(known ? Math.min(100, Math.round(used / limit * 100)) : 0);
  const format = n => Number.isFinite(n) ? `${Number((n / 1000).toFixed(1))}k` : '—';
  let label = $derived(requests ? '本轮模型请求' : estimated ? '估算上下文' : '上下文窗口用量');
  let description = $derived(requests ? `${used} / ${limit ?? "—"}` : `${format(used)}/${format(limit)} ${known ? `${percent}%` : '—'}`);
</script>
<button type="button" class="meter" onclick={event => event.currentTarget.focus()} aria-label="{label}：{description}">
  <svg viewBox="0 0 32 32" aria-hidden="true"><circle class="track" cx="16" cy="16" r="12"/><circle class="fill" cx="16" cy="16" r="12" pathLength="100" stroke-dasharray="{percent} 100"/></svg>
  <span class="tip" class:requests>{requests ? `${label}：` : ''}{description}</span>
</button>
<style>
  .meter { position:relative; display:grid; flex:none; place-items:center; width:var(--ul-control-height); height:var(--ul-control-height); padding:0; border:0; background:transparent; border-radius:var(--ul-radius-control); }
  .meter:focus-visible { outline:2px solid var(--ul-link); outline-offset:2px; }
  svg { width:24px; height:24px; transform:rotate(-90deg); }
  circle { fill:none; stroke-width:3.5; }
  .track { stroke:var(--ul-separator); } .fill { stroke:var(--ul-link); }
  .tip { display:none; position:absolute; bottom:calc(100% + 8px); right:0; z-index:21; width:max-content; max-width:calc(100vw - 32px); padding:6px 10px; border-radius:var(--ul-radius-control); background:var(--ul-raised); color:var(--ul-text); box-shadow:var(--ul-float-shadow); font-size:var(--ul-caption); white-space:nowrap; pointer-events:none; }
  .tip.requests { right:50%; transform:translateX(50%); }
  .meter:is(:hover,:focus) .tip { display:block; }
  @media (max-width:767px),(pointer:coarse) { .meter { width:44px; height:44px; } }
</style>
