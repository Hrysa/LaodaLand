<script>
  import { onMount, tick } from 'svelte';
  import Dialog from '../../lib/ui/Dialog.svelte';
  import { request } from '../../api/request.js';
  import TextField from '../../lib/ui/TextField.svelte';
  import Button from '../../lib/ui/Button.svelte';
  import Feedback from '../../lib/ui/Feedback.svelte';

  let code = $state(''), error = $state(''), message = $state(''), busy = $state(false);
  let devices = $state(null), listError = $state(''), listLoading = $state(false);
  let selected = $state(null), open = $state(false), removing = $state(false);
  let removalError = $state(''), removed = $state(''), heading;
  let requestId = 0;

  async function refresh() {
    const id = ++requestId;
    listLoading = true;
    try {
      const data = await request('/api/workspace-agents');
      if (id === requestId) { devices = data.devices; listError = ''; }
    } catch (cause) {
      if (id === requestId) listError = cause.message;
    } finally {
      if (id === requestId) listLoading = false;
    }
  }

  onMount(() => {
    refresh();
    const timer = setInterval(() => { if (!listLoading && !document.hidden) refresh(); }, 5000);
    return () => { clearInterval(timer); requestId++; };
  });

  function confirm(device) {
    selected = device;
    removalError = ''; removed = '';
    open = true;
  }

  async function revoke() {
    if (!selected || removing) return;
    removing = true; removalError = '';
    const { id, name } = selected;
    try {
      await request('/api/workspace-agents/revoke', { id });
      const restore = open || document.activeElement?.dataset.deviceId === id;
      open = false;
      devices = devices?.filter(device => device.id !== id) ?? [];
      removed = `已删除「${name}」并撤销授权。`;
      refresh();
      await tick();
      if (restore) heading?.focus();
    } catch (cause) {
      removalError = cause.message;
      refresh();
    } finally { removing = false; }
  }

  async function approve(event) {
    event.preventDefault();
    if (busy) return;
    busy = true; error = ''; message = '';
    try {
      await request('/api/workspace-agents/approve', { code:code.trim() });
      code = '';
      message = '已批准。终端领取凭证后即可启动 Agent。';
      refresh();
    } catch (cause) { error = cause.message; }
    finally { busy = false; }
  }
</script>

<section aria-labelledby="workspace-agents-heading">
  <h2 id="workspace-agents-heading" tabindex="-1" bind:this={heading}>工作区设备</h2>
  <p>在终端运行 <code>workspace-agent init &lt;Hub 地址&gt;</code>，然后输入终端显示的配对码。配对只登记设备，不创建工作区。只批准你认识的设备。</p>
  <form onsubmit={approve}>
    <TextField id="workspace-agent-code" label="配对码" bind:value={code} required maxlength="12" pattern={'[0-9A-Fa-f]{12}'} autocomplete="off" spellcheck="false" disabled={busy} aria-invalid={error ? 'true' : undefined} />
    <Button type="submit" {busy}>{busy ? '正在批准…' : '批准配对'}</Button>
  </form>
  <Feedback message={error} kind="error" />
  <Feedback {message} />
  <div class="devices">
    <h3>已登记设备</h3>
    {#if listError}
      <Feedback message={listError} kind="error" />
      <Button variant="text" busy={listLoading} onclick={refresh}>刷新列表</Button>
    {/if}
    {#if devices?.length}
      <ul>
        {#each devices as device (device.id)}
          <li>
            <div>
              <span>{device.name}</span>
              <p>{device.online ? '在线' : '离线'}</p>
            </div>
            <Button variant="text" disabled={removing} data-device-id={device.id} aria-label={`删除设备 ${device.name}`} onclick={() => confirm(device)}>删除</Button>
          </li>
        {/each}
      </ul>
    {:else if devices}
      <p>尚无已登记的设备。</p>
    {:else if !listError}
      <p role="status">正在读取设备…</p>
    {/if}
    {#if !open}<Feedback message={removalError} kind="error" />{/if}
    <Feedback message={removed} />
  </div>
</section>

<Dialog title="删除工作区设备" bind:open>
  <p class="warning">删除「{selected?.name}」会立即撤销其连接权限。不会删除终端文件或会话历史，已经开始的本机操作可能仍在运行。</p>
  <Feedback message={removalError} kind="error" />
  <div class="actions">
    <Button variant="secondary" onclick={() => open = false}>取消</Button>
    <Button busy={removing} onclick={revoke}>{removing ? '正在删除…' : '确认删除'}</Button>
  </div>
</Dialog>

<style>
  section { display:grid; gap:8px; margin-top:24px; }
  h2, h3 { margin:0; font-size:var(--ul-section-title); }
  p { margin:0; overflow-wrap:anywhere; color:var(--ul-text-secondary); font-size:var(--ul-caption); }
  h3 { font-size:inherit; }
  h2:focus-visible { outline:2px solid var(--ul-link); outline-offset:3px; }
  .devices { min-width:0; margin-top:8px; display:grid; gap:8px; justify-items:start; }
  ul { width:100%; min-width:0; margin:0; padding:0; list-style:none; }
  li { display:grid; grid-template-columns:minmax(0, 1fr) auto; gap:8px; align-items:center; min-height:44px; }
  li span { overflow-wrap:anywhere; }
  .warning { font-size:inherit; color:inherit; }
  .actions { display:flex; flex-wrap:wrap; justify-content:flex-end; gap:8px; margin-top:16px; }
  form { display:flex; flex-wrap:wrap; align-items:end; gap:8px; }
</style>
