<script>
  import { onMount } from 'svelte';
  import { request } from '../../api/request.js';
  import { configuration } from './configuration.js';
  import Button from '../../lib/ui/Button.svelte';
  import TextField from '../../lib/ui/TextField.svelte';
  import SelectField from '../../lib/ui/SelectField.svelte';
  import Feedback from '../../lib/ui/Feedback.svelte';

  let state = $state(null), models = $state([]), selected = $state([]);
  let address = $state(''), suggested = '', client = $state('codex'), manual = $state('');
  let loading = $state(true), refreshing = $state(false), toggling = $state(false);
  let error = $state(''), catalogStatus = $state('启用代理后可读取模型目录。'), notice = $state('');
  const clients = [
    {value:'codex',label:'Codex CLI'}, {value:'desktop',label:'ChatGPT Desktop'},
    {value:'pi',label:'Pi'}, {value:'opencode',label:'OpenCode'}, {value:'curl',label:'cURL'},
  ];
  const help = {
    codex:'合并到 ~/.codex/config.toml。顶层字段放在表之前，再启动 Codex。',
    desktop:'合并到 ~/.codex/config.toml，再重启桌面端的 Codex 本地会话。',
    pi:'合并到 ~/.pi/agent/models.json。使用 /model 选择模型。',
    opencode:'合并到 ~/.config/opencode/opencode.json。重启客户端后选择模型。',
    curl:'在 Bash 或 Zsh 中运行。请求将使用上游模型额度。',
  };
  function applyState(data) {
    state = data;
    const host = (data.proxy.address || data.settings.proxy.bind).replace(/^0\.0\.0\.0:/,'127.0.0.1:').replace(/^\[::\]:/,'[::1]:');
    if (!address || address === suggested) address = `http://${host}/v1`;
    suggested = `http://${host}/v1`;
  }
  onMount(() => {
    let active = true;
    (async () => {
      try {
        const data = await request('/api/state');
        if (!active) return;
        applyState(data);
        if (data.proxy.running) refreshCatalog();
      } catch (cause) { if (active) error = `无法读取中枢状态：${cause.message}`; }
      finally { if (active) loading = false; }
    })();
    return () => { active = false; };
  });
  async function toggle() {
    if (!state || toggling) return;
    toggling = true; error = ''; notice = '';
    try {
      const settings = $state.snapshot(state.settings);
      settings.proxy.enabled = !state.proxy.running;
      const result = await request('/api/settings', settings);
      applyState({ ...state, ...result });
      notice = '模块设置已应用';
      if (result.proxy.running) refreshCatalog();
    } catch (cause) { error = cause.message; }
    finally { toggling = false; }
  }
  async function refreshCatalog() {
    if (refreshing) return;
    refreshing = true; catalogStatus = '正在读取模型目录…';
    try {
      const data = await request('/api/proxy/catalog');
      models = data.models;
      selected = models.length ? [models[0].id] : [];
      catalogStatus = `已读取 ${models.length} 个模型，实际访问能力以上游请求为准。`;
    } catch (cause) { catalogStatus = `${cause.message}；仍可手动填写模型 ID。`; }
    finally { refreshing = false; }
  }
  let preview = $derived.by(() => {
    if (!state) return { text:'', error:'' };
    const multi = client === 'pi' || client === 'opencode';
    let chosen = models.filter(item => selected.includes(item.id));
    if (!multi) chosen = chosen.slice(0, 1);
    const model = manual.trim();
    if (model) chosen = multi ? [...chosen.filter(item => item.id !== model), { id:model }] : [{ id:model }];
    try { return { text:configuration(client, address.trim(), chosen, state.settings.proxy.key), error:'' }; }
    catch (cause) {
      return { text:'', error: !chosen.length ? '请选择模型或填写模型 ID。' : cause.message === 'Invalid model ID' ? '请输入有效的模型 ID。' : '请输入有效的 HTTP(S) API 地址。' };
    }
  });
  async function copy() {
    try { await navigator.clipboard.writeText(preview.text); notice = '配置已复制'; }
    catch { notice = '复制失败，请手动选择配置文本'; }
  }
  function download() {
    const url = URL.createObjectURL(new Blob([preview.text+'\n'], { type:'text/plain;charset=utf-8' }));
    const link = document.createElement('a');
    link.href = url;
    link.download = ['codex','desktop'].includes(client) ? 'config.toml' : client === 'curl' ? 'request.sh' : client === 'opencode' ? 'opencode.json' : 'models.json';
    link.click();
    setTimeout(() => URL.revokeObjectURL(url), 10000);
  }
</script>
<svelte:head><title>中枢 · 模型代理 Svelte 迁移预览</title></svelte:head>
<main>
  <header class="heading"><div><p class="eyebrow">模型连接</p><h1>模型代理</h1><p class="muted">让其他客户端使用这台电脑的模型访问能力。</p></div><span role="status">{loading ? '正在加载' : state?.proxy.running ? '✓ 代理已启用' : '代理未运行'}</span></header>
  <div class="toolbar"><Feedback message={error || state?.proxy.error} kind="error" /><Feedback message={notice} /><span></span><Button busy={toggling} disabled={!state} onclick={toggle}>{state?.proxy.running ? '停用代理' : '启用代理'}</Button><a class="settings-link" href="/settings.html">模块设置</a></div>
  <section aria-labelledby="config-title"><div class="section-head"><h2 id="config-title">接入配置</h2><Button variant="secondary" busy={refreshing} onclick={refreshCatalog}>刷新模型</Button></div>
    <div class="grid"><TextField id="proxy-address" label="客户端可访问的 API 地址" type="url" bind:value={address} placeholder="http://127.0.0.1:8789/v1" spellcheck="false" /><SelectField id="proxy-client" label="客户端" bind:value={client} options={clients} /></div>
    <p class="muted">地址仅用于生成配置。跨设备使用时填写客户端能访问的地址；对话和工具仍在客户端运行。</p>
    <div class="grid form-row"><label for="proxy-models">模型（Pi / OpenCode 可多选）<select id="proxy-models" multiple size="5" aria-describedby="catalog-status" bind:value={selected}>{#each models as model (model.id)}<option value={model.id}>{model.id}</option>{/each}</select></label><div><TextField id="manual-model" label="或手动填写模型 ID" bind:value={manual} placeholder="使用上游支持的模型 ID" spellcheck="false" /><p id="catalog-status" class="muted" role="status">{catalogStatus}</p></div></div>
    <div class="section-head form-row"><h2>配置预览</h2><div class="actions"><Button variant="text" disabled={!preview.text} onclick={download}>下载</Button><Button variant="secondary" disabled={!preview.text} onclick={copy}>复制配置</Button></div></div>
    <textarea class="preview" readonly aria-label="配置预览" value={preview.text} rows="8"></textarea><Feedback message={preview.error} kind="error" /><p class="muted">{help[client]}</p>
  </section>
</main>
<style>
  main { max-width:1120px; margin:0 auto; padding:24px; min-width:0; }
  .heading,.toolbar,.section-head { display:flex; align-items:center; gap:12px; }
  .heading { justify-content:space-between; align-items:flex-start; }
  .heading span { color:var(--ul-text-secondary); white-space:nowrap; }
  .eyebrow { margin:0; color:var(--ul-text-secondary); font-size:var(--ul-caption); }
  h1 { margin:4px 0; font-size:var(--ul-page-title); }
  h2 { margin:0; font-size:var(--ul-section-title); }
  .muted { margin:8px 0; font-size:var(--ul-caption); color:var(--ul-text-secondary); }
  .toolbar { margin:24px 0; flex-wrap:wrap; }
  .toolbar span { flex:1; }
  .settings-link { color:var(--ul-link); padding:6px 4px; }
  .settings-link:focus-visible { outline:2px solid var(--ul-link); outline-offset:2px; }
  section { margin-top:24px; }
  .section-head { justify-content:space-between; margin-bottom:16px; }
  .grid { display:grid; grid-template-columns:repeat(2,minmax(0,1fr)); gap:16px; }
  label { display:grid; gap:4px; min-width:0; }
  select { width:100%; min-height:32px; padding:6px 12px; border:0; border-radius:var(--ul-radius-control); background:var(--ul-inset); color:var(--ul-text); font:inherit; }
  select:focus-visible { outline:2px solid var(--ul-link); outline-offset:2px; }
  .form-row { margin-top:24px; }
  .actions { display:flex; gap:8px; }
  .preview { display:block; width:100%; min-height:104px; max-height:50vh; overflow:auto; padding:16px; border:0; background:var(--ul-inset); color:var(--ul-text); border-radius:var(--ul-radius-surface); font-size:12px; line-height:1.5; white-space:pre; overflow-wrap:normal; resize:vertical; }
  .preview:focus-visible { outline:2px solid var(--ul-link); outline-offset:2px; }
  @media(max-width:767px) { main { padding:16px; } .grid { grid-template-columns:1fr; } .heading { flex-wrap:wrap; } }
  @media(max-width:767px),(pointer:coarse) { select { min-height:44px; font-size:1rem; } }
</style>
