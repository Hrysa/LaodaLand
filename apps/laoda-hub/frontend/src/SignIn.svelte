<script>
  import { request } from './api/request.js';
  import brand from './assets/brand.png';
  import TextField from './lib/ui/TextField.svelte';
  import Feedback from './lib/ui/Feedback.svelte';
  import Button from './lib/ui/Button.svelte';

  const member = document.documentElement.dataset.session === 'member';
  const expired = new URLSearchParams(location.search).has('expired');
  let name = $state(''), password = $state(''), busy = $state(false), error = $state('');
  async function submit(event) {
    event.preventDefault();
    if (busy) return;
    busy = true; error = '';
    try {
      if (member) await request('/api/gateway-admin/logout', {});
      else await request('/api/gateway-admin/login', {name, password});
      location.reload();
    } catch (e) { error = e.message; busy = false; }
  }
</script>
<svelte:head><title>中枢 · 登录</title></svelte:head>
<main>
  <form onsubmit={submit}>
    <h1><img src={brand} alt="" width="32" height="32" />牢大中枢</h1>
    {#if expired}<p>授权已过期，请重新打开原应用。</p>{/if}
    {#if member}
      <p>已登录。管理中枢需要管理员权限，请返回原应用或切换账号。</p>
    {:else}
      <TextField id="account" label="账号" autocomplete="username" required bind:value={name} />
      <TextField id="password" label="密码" autocomplete="current-password" type="password" required bind:value={password} />
    {/if}
    <Feedback kind="error" message={error} />
    <Button type="submit" {busy}>{busy ? '处理中…' : member ? '退出登录' : '登录'}</Button>
  </form>
</main>
<style>
  main { display:grid; place-items:center; min-height:100dvh; padding:24px 16px; background:var(--ul-canvas); }
  form { display:grid; gap:16px; width:min(100%,22rem); min-width:0; }
  h1 { display:flex; align-items:center; gap:8px; margin:0 0 8px; font-size:1.25rem; font-weight:600; }
  p { margin:0; color:var(--ul-text-secondary); }
</style>
