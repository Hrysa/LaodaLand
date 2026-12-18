<script>
  import { onMount } from 'svelte';
  import { request } from '../../api/request.js';
  import Button from '../../lib/ui/Button.svelte';
  import SelectField from '../../lib/ui/SelectField.svelte';
  import Feedback from '../../lib/ui/Feedback.svelte';

  const phases = { running:'正在处理', waiting:'等待确认', completed:'已完成', cancelled:'已停止', failed:'任务失败', needs_review:'需要核实', budget_exceeded:'达到运行上限' };
  let state = $state(null), homes = $state([]), models = $state([]), devices = $state([]);
  let homeId = $state(''), model = $state(''), instruction = $state('');
  let activeRun = $state(null), choices = $state([]), authorization = $state('');
  let loading = $state(true), refreshing = $state(false), submitting = $state(false), deciding = $state(false), integrating = $state(false);
  let error = $state(''), feedback = $state(''), deviceFeedback = $state('');
  let timer, generation = 0, mounted = false;
  let running = $derived(['running','waiting'].includes(activeRun?.status));
  onMount(() => {
    mounted = true;
    request('/api/state').then(data => { if (mounted) { state = data; refresh(); } })
      .catch(cause => { if (mounted) error = `无法读取中枢状态：${cause.message}`; })
      .finally(() => { if (mounted) loading = false; });
    return () => { mounted = false; generation++; clearTimeout(timer); };
  });
  async function refresh() {
    if (!state || refreshing) return;
    refreshing = true; error = ''; deviceFeedback = '';
    try {
      if (state.home.mode !== 'off') {
        const [homeData, catalog] = await Promise.all([request('/api/home/homes'), request('/api/home/v1/agent/models')]);
        if (!mounted) return;
        homes = homeData.homes || [];
        models = catalog.models || [];
        if (!homes.some(h => h.id === homeId)) homeId = ['demo','local'].includes(state.home.mode) ? homes[0]?.id || '' : '';
        if (!models.includes(model)) model = catalog.selected || models[0] || '';
      }
    } catch (cause) { if (mounted) error = cause.message; }
    try {
      if (!state.home.miot) { deviceFeedback = '尚未配置米家。启用 MIOT_PROFILE 后重启中枢，可在这里登录并查看设备。'; return; }
      const response = await request('/api/family/v1/devices');
      if (mounted) devices = Array.isArray(response) ? response : response.devices || [];
    } catch (cause) { if (mounted) deviceFeedback = cause.message; }
    finally { refreshing = false; }
  }
  async function integrate(action) {
    if (integrating) return;
    integrating = true; feedback = '正在处理…';
    try {
      const result = await request(`/api/family/v1/integrations/xiaomi/${action}`, {});
      if (action === 'authorize') {
        const url = new URL(result.url);
        if (url.protocol !== 'https:') throw Error('授权地址无效');
        authorization = url.href;
        feedback = '请打开授权页面完成米家登录，再同步家庭。';
      } else { feedback = '✓ 同步完成'; await refresh(); }
    } catch (cause) { feedback = cause.message; }
    finally { integrating = false; }
  }
  async function poll(id, seq) {
    clearTimeout(timer);
    if (!mounted || seq !== generation) return;
    try {
      const result = await request(`/api/home/v1/agent/runs/${id}`);
      if (!mounted || seq !== generation) return;
      activeRun = result; error = '';
      if (['running','waiting'].includes(result.status)) timer = setTimeout(() => poll(id, seq), 700);
    } catch (cause) {
      if (mounted && seq === generation) { error = cause.message; timer = setTimeout(() => poll(id, seq), 3000); }
    }
  }
  async function submit(event) {
    event.preventDefault();
    const text = instruction.trim();
    if (!text || submitting || running) return;
    submitting = true; error = '';
    try {
      const id = crypto.randomUUID().replaceAll('-', '');
      const result = await request('/api/home/v1/agent/runs', { id, instruction:text, source:'text', home_id:homeId, model:model || null });
      generation++; clearTimeout(timer);
      activeRun = { id, status:'running', text:'' };
      choices = result.choices || [];
      poll(id, generation);
    } catch (cause) { error = cause.message; }
    finally { submitting = false; }
  }
  async function decision(action, accept) {
    if (!activeRun || deciding) return;
    deciding = true; error = '';
    const run = activeRun;
    try {
      await request(`/api/home/v1/agent/runs/${run.id}/${action}`, action === 'decision' ? { revision:run.revision, accept } : {});
      if (action === 'cancel') clearTimeout(timer);
      await poll(run.id, generation);
    } catch (cause) { error = cause.message; }
    finally { deciding = false; }
  }
</script>
<svelte:head><title>中枢 · 家庭 Svelte 迁移预览</title></svelte:head>
<main>
  <header><div><p class="eyebrow">家庭与设备</p><h1>家庭</h1><p class="muted">{loading ? '正在加载' : ({off:'家庭任务未启用',local:'本地规则',demo:'模拟家庭',responses:'Responses 模型'})[state?.home?.mode] || '家庭任务状态未知'}</p></div><Button variant="secondary" busy={refreshing} disabled={!state} onclick={refresh}>刷新设备</Button></header>
  <Feedback message={error} kind="error" />
  <div class="actions"><Button disabled={!state?.home?.miot || integrating} onclick={() => integrate('authorize')}>登录米家</Button>{#if authorization}<a href={authorization} target="_blank" rel="noopener noreferrer" referrerpolicy="no-referrer">打开授权页面</a>{/if}<Button variant="secondary" disabled={!state?.home?.miot || integrating} onclick={() => integrate('sync')}>同步家庭</Button></div>
  <Feedback message={feedback} />
  <section aria-labelledby="devices-heading"><h2 id="devices-heading">设备</h2>{#if devices.length}<ul>{#each devices as device}<li><span>{device.name}</span><small>{[device.room, typeof device.state === 'string' ? device.state : ''].filter(Boolean).join(' · ')}</small></li>{/each}</ul>{:else}<p class="muted">{deviceFeedback || '暂无设备。登录米家后同步家庭。'}</p>{/if}{#if deviceFeedback && devices.length}<Feedback message={deviceFeedback} kind="error" />{/if}</section>
  <section aria-labelledby="task-heading"><h2 id="task-heading">家庭任务</h2><p class="muted">查询设备或提交家庭指令；需要确认的操作会在此处等待。</p>
    <form onsubmit={submit}><div class="grid"><SelectField id="home-select" label="执行范围" bind:value={homeId} disabled={running} options={[{value:'',label:'独立对话'},...homes.map(h => ({value:h.id,label:h.name}))]} /><SelectField id="home-model" label="推理模型" bind:value={model} disabled={running} options={models.map(m => ({value:m,label:m}))} /></div>
      <label for="home-input">指令</label><textarea id="home-input" bind:value={instruction} rows="3" maxlength="2048" required placeholder="查询客厅灯" disabled={running}></textarea><div class="submit-row"><span class="muted">{state?.home?.mode === 'off' ? '尚未启用家庭任务' : ''}</span><Button type="submit" busy={submitting} disabled={!state || state.home.mode === 'off' || running}>运行任务</Button></div></form>
    {#if activeRun}<div class="result" aria-live="polite"><div class="result-head"><h3>{phases[activeRun.status] || activeRun.status}</h3>{#if running}<Button variant="text" disabled={deciding} onclick={() => decision('cancel')}>停止任务</Button>{/if}</div><pre>{activeRun.text || ''}</pre>
      {#if choices.length}<div class="actions">{#each choices as choice}<Button variant="secondary" onclick={() => instruction = choice} disabled={running}>{choice}</Button>{/each}</div>{/if}
      {#if activeRun.status === 'waiting' && activeRun.approval}<div class="approval"><p>将{activeRun.approval.on ? '打开' : '关闭'} {activeRun.approval.target}，是否继续？</p><div class="actions"><Button disabled={deciding} onclick={() => decision('decision',true)}>确认操作</Button><Button variant="secondary" disabled={deciding} onclick={() => decision('decision',false)}>拒绝操作</Button></div></div>{/if}</div>{/if}
  </section>
</main>
<style>
  main { max-width:1120px; margin:auto; padding:24px; min-width:0; }
  header,.result-head,.submit-row { display:flex; align-items:center; justify-content:space-between; gap:16px; }
  header { align-items:flex-start; }
  .eyebrow { margin:0; color:var(--ul-text-secondary); font-size:var(--ul-caption); }
  h1 { margin:4px 0; font-size:var(--ul-page-title); }
  h2 { margin:0 0 16px; font-size:var(--ul-section-title); }
  h3 { margin:0; font-size:var(--ul-body); }
  .muted { color:var(--ul-text-secondary); font-size:var(--ul-caption); }
  section { margin-top:24px; }
  .actions { display:flex; gap:8px; align-items:center; flex-wrap:wrap; margin-top:16px; }
  .actions a { color:var(--ul-link); padding:6px 4px; }
  a:focus-visible { outline:2px solid var(--ul-link); outline-offset:2px; }
  ul { list-style:none; padding:0; margin:0; }
  li { display:flex; gap:16px; align-items:baseline; padding:8px 0; border-bottom:1px solid var(--ul-separator); }
  li small { color:var(--ul-text-secondary); }
  .grid { display:grid; grid-template-columns:repeat(2,minmax(0,1fr)); gap:16px; }
  form label { display:block; margin:16px 0 4px; }
  textarea { width:100%; min-width:0; border:var(--ul-input-border) solid var(--ul-input-edge); padding:var(--ul-input-padding-y) var(--ul-input-padding-x); background:var(--ul-input-bg); border-radius:var(--ul-radius-control); color:var(--ul-text); font:inherit; resize:vertical; }
  textarea:focus-visible { outline:none; border-color:var(--ul-link); }
  textarea::placeholder { color:var(--ul-placeholder); opacity:1; }
  .result { margin-top:24px; }
  pre { overflow:auto; max-height:45vh; white-space:pre-wrap; overflow-wrap:anywhere; padding:12px; border-radius:var(--ul-radius-control); background:var(--ul-inset); font:inherit; }
  .approval { margin-top:16px; padding:16px; background:var(--ul-selection); border-radius:var(--ul-radius-surface); }
  @media(max-width:767px) { main { padding:16px; } .grid { grid-template-columns:1fr; } header { flex-wrap:wrap; } }
  @media(max-width:767px),(pointer:coarse) { textarea { font-size:1rem; } }
</style>
