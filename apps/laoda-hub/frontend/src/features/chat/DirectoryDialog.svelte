<script>
  import { tick } from 'svelte';
  import { request } from '../../api/request.js';
  import Dialog from '../../lib/ui/Dialog.svelte';
  import Button from '../../lib/ui/Button.svelte';
  import Feedback from '../../lib/ui/Feedback.svelte';

  let { open = $bindable(false), start = '', device = '', onChoose } = $props();
  let listing = $state(null), busy = $state(false), error = $state('');
  let lastPath = $state(null), serial = 0, heading;

  $effect(() => {
    if (open) void browse(start || null, false, device);
    return () => { ++serial; };
  });

  async function browse(path, focus = false, target = device) {
    const seq = ++serial;
    lastPath = path;
    listing = null;
    busy = true;
    error = '';
    try {
      const data = await request('/api/explorer', { path, device:target || null });
      if (seq === serial) listing = data;
    } catch (cause) {
      if (seq === serial) error = cause.message;
    } finally {
      if (seq === serial) {
        busy = false;
        if (focus) {
          await tick();
          if (seq === serial) heading?.focus();
        }
      }
    }
  }
</script>
<Dialog title={device ? '选择终端目录' : '选择服务器目录'} bind:open>
  <div class="explorer">
    <div class="toolbar">
      <Button variant="text" disabled={busy} onclick={() => browse(null, true)}>{device ? '浏览根目录' : '主目录'}</Button>
      <Button variant="text" disabled={busy || !listing?.parent} onclick={() => browse(listing.parent, true)}>上一级</Button>
    </div>
    <p class="path" tabindex="-1" bind:this={heading}>{listing?.path ?? lastPath ?? (device ? '终端浏览根目录' : '服务器主目录')}</p>
    {#if busy}
      <Feedback message="正在读取目录…" />
    {:else if error}
      <Feedback message={error} kind="error" />
      <Button variant="secondary" onclick={() => browse(lastPath, true)}>重试</Button>
    {:else if listing?.directories.length}
      <ul aria-label="子目录">
        {#each listing.directories as directory (directory.path)}
          <li><button type="button" onclick={() => browse(directory.path, true)}>{directory.name}</button></li>
        {/each}
      </ul>
    {:else if listing}
      <Feedback message="此目录没有可显示的子目录。" />
    {/if}
    {#if listing?.selectable === false}<Feedback message="此目录不能用作工作区，请选择子目录。" />{/if}
    <div class="actions">
      <Button variant="secondary" onclick={() => open = false}>取消</Button>
      <Button disabled={busy || !listing || listing.selectable === false} onclick={() => { onChoose(listing.path); open = false; }}>选用此目录</Button>
    </div>
  </div>
</Dialog>
<style>
  .explorer { display:grid; gap:8px; }
  .toolbar, .actions { display:flex; flex-wrap:wrap; gap:8px; }
  .actions { justify-content:flex-end; margin-top:8px; }
  .path { margin:0; color:var(--ul-text-secondary); overflow-wrap:anywhere; white-space:pre-wrap; }
  ul { list-style:none; margin:0; padding:4px; max-height:36dvh; overflow:auto; }
  li button { width:100%; min-height:var(--ul-row-height); padding:6px 12px; border:0; border-radius:var(--ul-radius-selection); background:transparent; color:var(--ul-text); font:inherit; text-align:start; overflow-wrap:anywhere; white-space:pre-wrap; cursor:pointer; }
  li button:hover { background:var(--ul-selection); }
  li button:active { opacity:.65; }
  li button:focus-visible, .path:focus-visible { outline:2px solid var(--ul-link); outline-offset:2px; }
</style>
