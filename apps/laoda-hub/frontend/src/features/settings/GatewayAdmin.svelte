<script>
  import { onMount } from 'svelte';
  import { request } from '../../api/request.js';
  import Button from '../../lib/ui/Button.svelte';
  import TextField from '../../lib/ui/TextField.svelte';
  import Feedback from '../../lib/ui/Feedback.svelte';

  const api = '/api/gateway-admin/';
  let data = $state(null), busy = $state(false), error = $state(''), notice = $state('');
  let action = $state(''), name = $state(''), password = $state(''), current = $state('');
  function edit(next, target = '') {
    action = next; name = target; current = ''; password = ''; error = ''; notice = '';
  }
  async function run(path, body) {
    if (busy) return;
    busy = true; error = ''; notice = '';
    try {
      if (path) {
        await request(api + path, body);
        if (body.action === 'change') { location.replace('/'); return; }
        edit(''); notice = '操作成功';
      }
      data = await request(api + 'state');
      if (!data.admin) throw Error('请重新登录管理员账号');
    } catch (e) { error = e.message; }
    finally { busy = false; }
  }
  onMount(() => { run(); });
</script>
<Feedback message={error} kind="error" />
<Feedback message={busy ? '处理中…' : notice} />
{#if data?.admin}
  <div class="row"><strong>账号</strong><Button disabled={busy} onclick={() => edit('create')}>添加账号</Button></div>
  {#if action}
    <form onsubmit={e => {e.preventDefault(); run('accounts', {action, name, password, current});}}>
      {#if action === 'create'}<TextField id="ga-user" label="账号" required maxlength="48" bind:value={name} />
      {:else}<strong>{action === 'change' ? '修改密码' : '重置密码'} · {name}</strong>{/if}
      {#if action === 'change'}<TextField id="ga-old" label="当前密码" type="password" autocomplete="current-password" required bind:value={current} />{/if}
      <TextField id="ga-password" label="新密码（至少 12 个字符）" type="password" autocomplete="new-password" required minlength="12" bind:value={password} />
      <div class="row"><Button variant="secondary" disabled={busy} onclick={() => edit('')}>取消</Button><Button type="submit" busy={busy}>保存</Button></div>
    </form>
  {/if}
  {#each data.accounts as a (a.name)}
    <div class="row">
      <span>{a.name} · {a.enabled ? `${a.sessions} 个会话` : '已停用'}</span>
      {#if a.name === data.user}<Button variant="text" disabled={busy} onclick={() => edit('change', a.name)}>修改密码</Button>
      {:else}
        <Button variant="text" disabled={busy} onclick={() => edit('reset', a.name)}>重置密码</Button>
        <Button variant="secondary" disabled={busy} onclick={() => run('accounts', {action:'enable', name:a.name, enabled:!a.enabled})}>{a.enabled ? '停用' : '启用'}</Button>
        <Button variant="secondary" disabled={busy} onclick={() => confirm(`删除账号 ${a.name}？`) && run('accounts', {action:'delete', name:a.name})}>删除</Button>
      {/if}
    </div>
  {/each}
{/if}
<style>
  .row { display:flex; gap:8px; align-items:center; flex-wrap:wrap; margin:12px 0; }
  span,strong { overflow-wrap:anywhere; margin-right:auto; }
  form { display:grid; gap:12px; padding:16px; background:var(--ul-surface); border-radius:var(--ul-radius-surface); }
</style>
