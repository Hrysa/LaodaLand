<script>
  import Popover from '../../lib/ui/Popover.svelte';
  import SelectField from '../../lib/ui/SelectField.svelte';
  import Button from '../../lib/ui/Button.svelte';
  import IconButton from '../../lib/ui/IconButton.svelte';
  import ProgressRing from '../../lib/ui/ProgressRing.svelte';

  let { text = $bindable(''), model = $bindable(''), level = $bindable(''), priority = $bindable(false), models = [], levels = {}, windows = {}, current = null, connected = false, busy = false, blocked = false, remote = false, onSend, onStop, onGeneration } = $props();
  const labels = { minimal:'极低', low:'低', medium:'中', high:'高', xhigh:'超高', max:'最高' };
  let levelOptions = $derived([{ value:'', label:'由上游决定' }, ...Object.keys(levels[model] || {}).map(key => ({ value:key, label:labels[key] || key }))]);
  let used = $derived(current ? current.model === model ? current.context_tokens ?? current.estimate ?? null : null : 0);
  let summary = $derived([model, level ? labels[level] || level : '', priority ? 'Fast' : ''].filter(Boolean).join(' · ') || '选择模型');
  function selectModel(next) { model = next; level = current?.model === next ? current.level || '' : ''; onGeneration?.('model'); }
  function submit(event) { event.preventDefault(); if (busy || !connected) return; if (current?.run) onStop?.(); else if (text.trim() && !blocked) onSend?.(text.trim()); }
  function keys(event) { if (event.key === 'Enter' && !event.shiftKey && !event.isComposing) { event.preventDefault(); event.currentTarget.form.requestSubmit(); } }
</script>
<form class="composer" data-popover-boundary onsubmit={submit}>
  <label class="sr" for="chat-prompt">消息</label>
  <textarea id="chat-prompt" bind:value={text} onkeydown={keys} rows="2" maxlength="32768" placeholder="输入消息…" disabled={!connected || blocked}></textarea>
  <div class="tools">
    <div class="picker"><Popover label={summary} disabled={!connected || busy || !!current?.run}>
      <p class="heading">模型</p>
      {#each models as item (item)}<button type="button" class="model-option" data-popover-close aria-pressed={model === item} onclick={() => selectModel(item)}>{item}{model === item ? ' ✓' : ''}</button>{/each}
      <SelectField label="推理深度" id="chat-level" bind:value={level} options={levelOptions} disabled={busy || levelOptions.length < 2} onchange={() => onGeneration?.('settings')} />
      <SelectField label="速度" id="chat-speed" value={priority ? 'priority' : ''} options={[{ value:'', label:'默认' }, { value:'priority', label:'Fast' }]} disabled={busy} onchange={event => { priority = event.currentTarget.value === 'priority'; onGeneration?.('settings'); }} />
    </Popover></div>
    <ProgressRing requests used={current?.requests ?? 0} limit={current?.max_steps ?? null} />
    <ProgressRing {used} limit={windows[model] ?? null} estimated={current?.estimate != null} />
    <Button variant="text" disabled={!connected || busy || !current || !!current.run || blocked || remote} onclick={() => onSend?.('/compact')}>压缩</Button>
    <IconButton label={current?.run ? '停止生成' : '发送'} type="submit" disabled={!connected || busy || (!current?.run && (!text.trim() || blocked))}>
      {#if current?.run}<svg viewBox="0 0 24 24" aria-hidden="true"><rect x="6" y="6" width="12" height="12" rx="1" fill="currentColor" /></svg>
      {:else}<svg viewBox="0 0 24 24" aria-hidden="true" fill="none" stroke="currentColor" stroke-width="1.5"><path d="M12 20V4m-7 7 7-7 7 7"/></svg>{/if}
    </IconButton>
  </div>
</form>
<style>
  .composer { container-type:inline-size; width:100%; max-width:720px; min-width:0; padding:12px 16px; border-radius:var(--ul-radius-surface); background:var(--ul-input-bg); border:var(--ul-input-border) solid var(--ul-input-edge); }
  textarea { display:block; width:100%; min-height:56px; max-height:min(40vh, 320px); border:0; resize:none; overflow-y:auto; background:transparent; color:var(--ul-text); font:inherit; }
  textarea:focus { outline:0; } .composer:focus-within { border-color:var(--ul-link); }
  textarea::placeholder { color:var(--ul-placeholder); opacity:1; }
  .tools { display:flex; align-items:center; gap:8px; min-width:0; }
  .picker { min-width:0; margin-right:auto; }
  @container (max-width: 18rem) {
    .tools { flex-wrap:wrap; justify-content:flex-end; gap:4px; }
    .picker { flex-basis:100%; }
    .tools :global(.tip.requests) { right:auto; left:0; transform:none; }
  }
  .heading { margin:0 0 4px; color:var(--ul-text-secondary); font-size:var(--ul-caption); }
  .model-option { display:block; width:100%; min-height:44px; border:0; padding:8px; text-align:left; background:transparent; color:var(--ul-text); font:inherit; overflow-wrap:anywhere; cursor:pointer; }
  .model-option[aria-pressed="true"] { background:var(--ul-selection); }
  .model-option:focus-visible { outline:2px solid var(--ul-link); }
  .sr { position:absolute; width:1px; height:1px; overflow:hidden; clip:rect(0,0,0,0); }
  @media (max-width:767px) { textarea { font-size:1rem; } }
</style>
