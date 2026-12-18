<script>
  import { onMount } from 'svelte';
  import Dialog from '../../lib/ui/Dialog.svelte';
  import Button from '../../lib/ui/Button.svelte';
  import Feedback from '../../lib/ui/Feedback.svelte';
  import { harness } from '../../api/harness.js';
  let { task = null, open = $bindable(false) } = $props();
  let details = $state(null), loading = $state(false), error = $state('');
  let timer;
  async function load() {
    if (!open || !task || loading) return;
    loading = true;
    try {
      const result = await harness('process_info', null, { session:task.session, execution_id:task.execution_id, logs:true });
      if (open && task?.execution_id === result.execution_id) { details = result; error = ''; }
    } catch (cause) { if (open) error = cause.message; }
    finally { loading = false; }
  }
  $effect(() => {
    if (open && task) { details = task; error = ''; queueMicrotask(load); }
    else details = null;
  });
  onMount(() => {
    timer = setInterval(() => { if (open && ['starting','running','background'].includes(details?.status)) load(); }, 2000);
    return () => clearInterval(timer);
  });
  async function stop() {
    if (!task || !confirm('停止这个后台程序？')) return;
    loading = true;
    try { await harness('process_stop', null, { session:task.session, execution_id:task.execution_id }); error = ''; }
    catch (cause) { error = cause.message; }
    finally { loading = false; load(); }
  }
</script>
<Dialog title="程序执行记录" bind:open>
  {#if details}
    <div class="meta"><span>状态：{details.status || '未知'}</span>{#if details.exit_code != null}<span>退出码：{details.exit_code}</span>{/if}{#if details.ports?.length}<span>端口：{details.ports.join('、')}</span>{/if}</div>
    <p class="caption">执行命令</p><pre>{details.command}</pre>
    <p class="caption">标准输出</p><pre class="logs">{details.stdout || '暂无输出'}</pre>
    <p class="caption">错误输出</p><pre class="logs">{details.stderr || '暂无输出'}</pre>
  {/if}
  <Feedback message={error} kind="error" />
  <div class="actions"><Button variant="secondary" onclick={load} disabled={loading}>刷新</Button><span></span>{#if ['starting','running','background'].includes(details?.status)}<Button variant="secondary" onclick={stop} disabled={loading}>停止程序</Button>{/if}<Button onclick={() => open = false}>关闭</Button></div>
</Dialog>
<style>
  .meta { display:flex; flex-wrap:wrap; gap:12px; color:var(--ul-text-secondary); }
  .caption { margin:16px 0 4px; color:var(--ul-text-secondary); font-size:var(--ul-caption); }
  pre { margin:0; padding:10px; max-height:24vh; overflow:auto; background:var(--ul-inset); border-radius:var(--ul-radius-control); font-size:12px; white-space:pre-wrap; overflow-wrap:anywhere; }
  .logs { min-height:48px; }
  .actions { display:flex; gap:8px; margin-top:16px; }
  .actions span { flex:1; }
</style>
