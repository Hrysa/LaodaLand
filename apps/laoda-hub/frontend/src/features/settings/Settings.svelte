<script>
  import { onMount } from 'svelte';
  import { request } from '../../api/request.js';
  import { appearance } from '../../lib/appearance.svelte.js';
  import TextField from '../../lib/ui/TextField.svelte';
  import SelectField from '../../lib/ui/SelectField.svelte';
  import Button from '../../lib/ui/Button.svelte';
  import Feedback from '../../lib/ui/Feedback.svelte';

  let state = $state(null), draft = $state(null), theme = $state('system');
  let loading = $state(true), saving = $state(false), themeSaving = $state(false), error = $state(''), message = $state('');
  $effect(() => { theme = appearance.theme; if (draft) draft.theme = appearance.theme; });
  onMount(() => {
    let active = true;
    request('/api/state').then(data => {
      if (!active) return;
      state = data;
      draft = $state.snapshot(data.settings);
      theme = data.settings.theme || 'system';
      appearance.theme = theme;
      appearance.saved = theme;
      document.documentElement.dataset.theme = theme;
    }).catch(cause => { if (active) error = `无法读取中枢状态：${cause.message}`; })
      .finally(() => { if (active) loading = false; });
    return () => { active = false; };
  });
  async function changeTheme() {
    if (themeSaving || saving) return;
    const chosen = theme;
    const previous = appearance.theme;
    themeSaving = true; document.documentElement.dataset.theme = chosen; error = '';
    try {
      await request('/api/appearance', { theme:chosen });
      state.settings.theme = chosen;
      draft.theme = chosen;
      appearance.theme = chosen;
      appearance.saved = chosen;
    } catch (cause) {
      theme = previous;
      document.documentElement.dataset.theme = previous;
      error = cause.message;
    } finally { themeSaving = false; }
  }
  async function save(event) {
    event.preventDefault();
    if (!draft || saving || themeSaving) return;
    error = ''; message = '正在应用…'; saving = true;
    try {
      const next = $state.snapshot(draft);
      next.theme = appearance.theme;
      next.proxy.bind = next.proxy.bind.trim();
      next.proxy.options.codex_home = next.proxy.options.codex_home.trim();
      next.proxy.options.codex_bin = next.proxy.options.codex_bin.trim();
      next.proxy.options.profile = String(next.proxy.options.profile || '').trim() || null;
      next.proxy.options.timeout_seconds = Number(next.proxy.options.timeout_seconds);
      next.harness.provider = String(next.harness.provider || '').trim() || null;
      next.harness.model = String(next.harness.model || '').trim() || null;
      next.harness.max_steps = Number(next.harness.max_steps);
      const data = await request('/api/settings', next);
      state = { ...state, ...data };
      draft = $state.snapshot(data.settings);
      message = '✓ 已保存';
    } catch (cause) { error = cause.message; message = ''; }
    finally { saving = false; }
  }
</script>
<svelte:head><title>中枢 · 模块设置 Svelte 迁移预览</title></svelte:head>
<main>
  <p class="eyebrow">模块管理</p><h1>模块设置</h1><p class="muted">设置保存在本机，重启后恢复已启用的模块。<a href="/proxy.html">返回模型代理</a></p>
  {#if loading}<p role="status">正在读取设置…</p>{/if}
  <Feedback message={error} kind="error" />
  {#if draft}
    <p class="muted">所有设置与对话统一保存在：{state.paths?.data || '本机'}</p>
    <form onsubmit={save}>
      <SelectField id="settings-theme" label="外观" bind:value={theme} disabled={themeSaving || saving} onchange={changeTheme} options={[{value:'system',label:'跟随系统'},{value:'light',label:'浅色'},{value:'dark',label:'深色'}]} />
      <section><h2>模型代理</h2><label class="check"><input type="checkbox" bind:checked={draft.proxy.enabled} /> 启用模型代理</label>
        <div class="grid"><TextField id="set-proxy-bind" label="监听地址" bind:value={draft.proxy.bind} required placeholder="127.0.0.1:8789" /><TextField id="set-proxy-key" label="独立客户端密钥" type="password" bind:value={draft.proxy.key} minlength="16" required autocomplete="off" /><TextField id="set-codex-home" label="Codex 配置目录" bind:value={draft.proxy.options.codex_home} placeholder="留空使用 ~/.codex" /><TextField id="set-profile" label="Profile（可选）" bind:value={draft.proxy.options.profile} /><TextField id="set-codex-bin" label="Codex 程序" bind:value={draft.proxy.options.codex_bin} required /><TextField id="set-timeout" label="上游读取超时（秒）" type="number" min="1" max="3600" bind:value={draft.proxy.options.timeout_seconds} required /></div>
        <p class="muted">默认读取本机 Codex 的文件登录与提供商配置，ChatGPT 登录过期时调用 Codex 续期。仅存在系统钥匙串中的凭据，需要先在本机执行文件登录。HTTP 跨设备访问请配合可信网络或加密隧道。</p>
      </section>
      <section><h2>Harness</h2><label class="check"><input type="checkbox" bind:checked={draft.harness.enabled} /> 启用对话服务</label>
        <div class="grid"><SelectField id="set-source" label="模型来源" bind:value={draft.harness.source} options={[{value:'proxy',label:'使用 Hub 模型代理'},{value:'file',label:'使用 models.json'}]} /><TextField id="set-model" label="默认模型（可选）" bind:value={draft.harness.model} placeholder="默认使用目录第一项" />
          {#if draft.harness.source === 'file'}<TextField id="model-config-path" label="模型配置文件" value={state.paths?.models || ''} readonly /><TextField id="set-provider" label="Provider（多提供商时填写）" bind:value={draft.harness.provider} />{/if}
          <TextField id="set-steps" label="每条消息最多请求模型次数" type="number" min="1" max="1024" bind:value={draft.harness.max_steps} required /></div>
        <label class="check"><input type="checkbox" bind:checked={draft.harness.tools} /> 启用本机文件、Shell 与后台进程工具</label><p class="tool-notice">开启工具后，模型可直接修改文件并以当前用户身份执行命令；仅 Harness 可用，相对路径从工作区或默认文件目录开始，绝对路径可访问其他位置。停止生成不会撤销已经完成的操作。</p>
      </section>
      <section><h2>家庭模块</h2><p class="muted">家庭任务：{({off:'任务未启用',local:'本地规则',demo:'模拟家庭',responses:'Responses 模型'})[state.home?.mode] || state.home?.mode || '未知'} · 米家{state.home?.miot ? '已配置' : '未配置'}</p><p class="muted">使用 LAODA_AGENT=local、demo 或 responses 选择家庭任务模式，使用 MIOT_PROFILE 配置米家接入，修改后重启中枢。</p></section>
      <div class="save-row"><Feedback message={message} /><Button type="submit" busy={saving} disabled={themeSaving}>保存并应用</Button></div><p class="muted">有正在生成的回复或后台程序时，请先停止后再修改。配置失败会恢复之前的模块设置。</p>
    </form>
  {/if}
</main>
<style>
  main { max-width:1120px; margin:auto; padding:24px; }
  .eyebrow { margin:0; font-size:var(--ul-caption); color:var(--ul-text-secondary); }
  h1 { margin:4px 0; font-size:var(--ul-page-title); }
  h2 { margin:0 0 16px; font-size:var(--ul-section-title); }
  .muted { margin:8px 0; color:var(--ul-text-secondary); font-size:var(--ul-caption); }
  a { color:var(--ul-link); }
  a:focus-visible { outline:2px solid var(--ul-link); outline-offset:2px; }
  form { margin-top:24px; }
  section { margin-top:24px; }
  .grid { display:grid; grid-template-columns:repeat(2,minmax(0,1fr)); gap:16px; }
  .check { display:flex; align-items:center; gap:8px; min-height:32px; margin:8px 0; }
  .check input { width:18px; height:18px; accent-color:var(--ul-action); }
  .check:focus-within { color:var(--ul-link); }
  .tool-notice { margin:8px 0; padding:12px; background:var(--ul-warning-bg); color:var(--ul-warning); border-radius:var(--ul-radius-control); }
  .save-row { display:flex; justify-content:flex-end; align-items:center; gap:12px; margin-top:24px; }
  @media(max-width:767px) { main { padding:16px; } .grid { grid-template-columns:1fr; } .check { min-height:44px; } }
</style>
