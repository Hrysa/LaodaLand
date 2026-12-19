<script>
  import { onMount, tick, untrack } from 'svelte';
  import { chatIdFromHash, forgetRecentChat, rememberRecentChat, rememberTabChat, restoreChat, writeChatHash } from './selection.js';
  import { harness } from '../../api/harness.js';
  import { request } from '../../api/request.js';
  import { appearance } from '../../lib/appearance.svelte.js';
  import { MediaQuery } from 'svelte/reactivity';
  import IconButton from '../../lib/ui/IconButton.svelte';
  import Sidebar from './Sidebar.svelte';
  import Messages from './Messages.svelte';
  import Composer from './Composer.svelte';
  import WorkspaceDialog from './WorkspaceDialog.svelte';
  import Dialog from '../../lib/ui/Dialog.svelte';
  import ProcessDialog from './ProcessDialog.svelte';
  import Feedback from '../../lib/ui/Feedback.svelte';

  let { visible = true } = $props();
  const restored = restoreChat();
  let active = $state(restored.id);
  let linkedSelection = restored.fromLink;
  let scope = $state('chat');
  let devices = $state([]), device = $state('');
  let visibleWorkspaces = $derived(workspaces.filter(w => (w.device || '') === device));
  let current = $state(null);
  let chats = $state([]), workspaces = $state([]), models = $state([]), levels = $state({}), windows = $state({});
  let model = $state(''), level = $state(''), priority = $state(false), text = $state('');
  let connected = $state(false), busy = $state(false), error = $state(''), provider = $state('');
  let older = $state([]), cursor = $state(0), offset = $state(0), loadingOlder = $state(false);
  let workspaceOpen = $state(false), editingWorkspace = $state(null), workspaceDevice = $state('');
  let processes = $state([]), listOpen = $state(false), hasShell = $state(false);
  let processOpen = $state(false), selectedTask = $state(null);
  let timer, serial = 0, destroyed = false, scroller;
  const drafts = new Map();
  let defaults = {};
  try { defaults = JSON.parse(localStorage.getItem('hub-generation') || '{}'); } catch { /* Private mode. */ }
  $effect(() => { document.documentElement.dataset.theme = appearance.theme; try { localStorage.setItem('hub-theme', appearance.theme); } catch { /* Private mode. */ } });
  let blocked = $derived(!!(current ? current.workspace_id : Number(scope)) && !workspaces.find(w => w.id === Number(current ? current.workspace_id : scope) && (!current?.device || w.device === current.device))?.available);

  function loadGeneration(data) {
    const next = data.current;
    const chosen = next?.model || (data.models.includes(defaults.model) ? defaults.model : data.model);
    model = chosen || data.models[0] || '';
    level = next ? next.level || '' : defaults.model === model ? defaults.level || '' : '';
    priority = next ? !!next.priority : !!defaults.priority;
  }
  function paint(data, follow = false) {
    const previous = current;
    const changed = previous?.id !== data.current?.id;
    const atEnd = scroller && scroller.scrollHeight - scroller.scrollTop - scroller.clientHeight < 32;
    if (changed || previous?.before !== data.current?.before) {
      older = []; cursor = data.current?.before || 0; offset = data.current?.offset || 0;
    } else if (previous?.offset !== data.current?.offset && data.current) {
      const moved = data.current.offset - previous.offset;
      if ((older.length || !atEnd) && moved > 0 && moved <= previous.messages.length) older = [...older, ...previous.messages.slice(0, moved)];
      else { older = []; cursor = data.current.before; offset = data.current.offset || 0; }
    }
    current = data.current;
    const nextId = current?.id ?? null;
    if (nextId !== active) {
      if (nextId === null) forgetRecentChat(active);
      selectChat(nextId);
    } else if (linkedSelection && nextId !== null) {
      rememberRecentChat(nextId);
      linkedSelection = false;
    }
    if (active) scope = current.workspace_id == null ? current.kind : String(current.workspace_id);
    if (changed) text = drafts.get(active ?? scope) || '';
    processes = data.processes || []; hasShell = !!data.shell;
    chats = data.chats || []; workspaces = data.workspaces || []; devices = data.devices || [];
    const workspace = workspaces.find(w => w.id === current?.workspace_id && (!current.device || w.device === current.device));
    if (workspace) device = workspace.device || '';
    else if (device && !devices.some(d => d.id === device)) device = '';
    models = data.models || []; levels = data.levels || {}; windows = data.context_windows || {};
    provider = data.provider || 'Harness';
    loadGeneration(data);
    if (data.unsaved) error = '对话未能保存到磁盘，请检查磁盘空间和文件权限。';
    if (follow || atEnd) tick().then(() => { if (scroller) scroller.scrollTop = scroller.scrollHeight; });
  }
  function schedule() {
    if (destroyed) return;
    clearTimeout(timer);
    timer = setTimeout(refresh, !connected ? 2500 : current?.run ? 320 : processes.length || listOpen ? 1200 : 5000);
  }
  async function refresh() {
    if (busy || destroyed) { schedule(); return; }
    const seq = ++serial;
    try {
      const data = await harness('state', active);
      if (seq !== serial || destroyed) return;
      connected = true; error = '';
      paint(data);
    } catch (cause) {
      if (seq === serial) { connected = false; error = `无法连接本地服务：${cause.message}`; }
    } finally { if (seq === serial) schedule(); }
  }
  async function act(action, extra = {}, options = {}) {
    if (busy) return;
    clearTimeout(timer);
    busy = true; error = '';
    const seq = ++serial;
    try {
      const data = await harness(action, active, extra);
      if (seq !== serial || destroyed) return;
      connected = true;
      if (action === 'send') { if (text.trim() === extra.text) text = ''; drafts.delete(active ?? scope); }
      if (action === 'delete') {
        forgetRecentChat(extra.id);
        if (active !== extra.id) {
          if (!current && active !== null) return data;
          data.current = current;
        }
      }
      paint(data, action === 'send' || action === 'stop');
      return data;
    } catch (cause) {
      if (options.form) throw cause;
      if (seq === serial) { error = cause.message; if (action === 'set_model' || action === 'set_generation') await refreshStateAfterFailure(); }
    } finally { if (seq === serial) { busy = false; schedule(); } }
  }
  async function refreshStateAfterFailure() {
    try { const data = await harness('state', active); paint(data); } catch { connected = false; }
  }
  function generation(kind) {
    if (!current) {
      defaults = { model, level, priority };
      try { localStorage.setItem('hub-generation', JSON.stringify(defaults)); } catch { /* Private mode. */ }
      return;
    }
    act(kind === 'model' ? 'set_model' : 'set_generation', kind === 'model' ? { model } : { level: level || null, priority });
  }
  function send(value) {
    const extra = { text: value, model, level: level || undefined, priority };
    if (!active) Object.assign(extra, { kind: scope === 'chat' ? 'chat' : 'harness', workspace_id: Number(scope) || null });
    act('send', extra);
  }
  const narrow = new MediaQuery('(max-width: 767px)');
  let drawer = $state();
  function closeDrawer() { drawer?.close(); }
  function selectChat(id, fromLink = false) {
    active = id;
    linkedSelection = fromLink;
    rememberTabChat(id);
    if (id !== null && !fromLink) rememberRecentChat(id);
    if (visible) writeChatHash(id);
  }
  function syncChatHash() {
    if (!visible) return;
    const id = chatIdFromHash();
    if (id !== null && id !== active) navigate(id, scope, true);
    else writeChatHash(active);
  }
  $effect(() => { if (visible && !busy) untrack(syncChatHash); });

  function changeDevice(event) {
    const next = event.currentTarget.value;
    if (busy || next === device) return;
    device = next;
    if (Number(scope)) navigate(null, 'chat');
  }
  function navigate(id, nextScope = scope, fromLink = false) {
    if (busy) return;
    closeDrawer();
    drafts.set(active ?? scope, text);
    scope = nextScope; selectChat(id, fromLink); current = null; text = drafts.get(id ?? scope) || '';
    older = []; cursor = offset = 0; error = ''; connected = false;
    refresh();
  }
  async function loadOlder() {
    if (!active || loadingOlder) return;
    loadingOlder = true;
    const height = scroller?.scrollHeight || 0;
    const top = scroller?.scrollTop || 0;
    try {
      const data = await harness('older', active, { before: cursor, offset });
      older = [...data.messages, ...older]; cursor = data.before; offset = data.offset || 0;
      await tick(); if (scroller) scroller.scrollTop = top + scroller.scrollHeight - height;
    } catch (cause) { error = cause.message; }
    finally { loadingOlder = false; }
  }
  function remove(id) { if (confirm('删除这段对话及其全部消息？')) act('delete', { id }); }
  function editWorkspace(space) { closeDrawer(); editingWorkspace = space; workspaceDevice = device; workspaceOpen = true; }
  function viewProcess(task) { selectedTask = task; processOpen = true; }
  function saveWorkspace(fields) { return act('workspace', fields, { form:true }); }
  function removeWorkspace(key) { return act('workspace', { remove:true, key }, { form:true }); }
  onMount(() => {
    addEventListener('hashchange', syncChatHash);
    refresh();
    request('/api/state').then(data => { if (!destroyed) { appearance.theme = data.settings.theme || 'system'; appearance.saved = appearance.theme; } }).catch(() => { /* Keep the local preference if appearance cannot be read. */ });
    return () => { destroyed = true; clearTimeout(timer); ++serial; removeEventListener('hashchange', syncChatHash); };
  });
</script>
<svelte:head><title>中枢 · 对话 Svelte 迁移预览</title></svelte:head>
<div class="shell">
  <div class="body">
    {#snippet sidebar()}
      <Sidebar {chats} workspaces={visibleWorkspaces} remote={!!device} deviceOnline={devices.find(d => d.id === device)?.online} canAddWorkspace={!device || devices.some(d => d.id === device && d.online)} {scope} {active} onNavigate={navigate} onNew={() => navigate(null)}
        onDelete={remove} onWorkspace={editWorkspace} onClose={narrow.current ? closeDrawer : undefined} />
    {/snippet}
    {#if narrow.current}
      <dialog class="drawer" bind:this={drawer} aria-label="会话导航" closedby="any">{@render sidebar()}</dialog>
    {:else}
      {@render sidebar()}
    {/if}
    <main><header class="topbar">
      {#if narrow.current}
        <IconButton label="打开会话侧栏" aria-haspopup="dialog" onclick={event => { event.currentTarget.focus(); drawer.showModal(); }}>
          <svg class="ul-icon" viewBox="0 0 24 24" aria-hidden="true"><rect x="3" y="4" width="18" height="16" rx="3" /><path d="M9 4v16" /></svg>
        </IconButton>
      {/if}
      <strong>{current?.title || (active ? (error ? '等待重新连接…' : '正在加载对话…') : '新对话')}</strong>
      {#if hasShell}
        <IconButton label={`运行中的程序：${processes.length} 个`} aria-haspopup="dialog" onclick={event => { event.currentTarget.focus(); listOpen = true; refresh(); }}>
          <svg class="ul-icon" viewBox="0 0 24 24" aria-hidden="true"><rect x="3" y="4" width="18" height="16" rx="3"/><path d="m7 9 3 3-3 3m6 0h4"/></svg>
          <span class="count" aria-hidden="true">{processes.length}</span>
        </IconButton>
      {/if}
      <span class="connection" role="status" title={connected ? `${provider} 在线` : '中枢连接中断'}><span aria-hidden="true">{connected ? '●' : '○'}</span><span class="sr">{connected ? `${provider} 在线` : '中枢连接中断'}</span></span>
      <select class="ul-input ul-select device" aria-label="工作区设备" value={device} onchange={changeDevice} disabled={busy}>
        <option value="">中枢本机</option>
        {#each devices as target (target.id)}<option value={target.id}>{target.name} · {target.online ? '在线' : '离线'}</option>{/each}
      </select></header><div bind:this={scroller} class="scroll"><div class="reading">
      {#if !active}<h1>{scope === 'chat' ? '今天想聊点什么？' : '要完成什么任务？'}</h1>{/if}
      <Messages {current} {older} onOlder={loadOlder} {loadingOlder} onProcess={viewProcess} />
    </div></div><div class="footer"><Feedback message={error} kind="error" /><Composer remote={!!current?.device} bind:text bind:model bind:level bind:priority {models} {levels} {windows} {current} {connected} {busy} {blocked} onSend={send} onStop={() => act('stop', { run: current.run })} onGeneration={generation} /><p>Enter 发送 · Shift + Enter 换行</p></div></main>
  </div>
</div>
<WorkspaceDialog bind:open={workspaceOpen} workspace={editingWorkspace} workspaces={workspaces.filter(w => (w.device || '') === workspaceDevice)}
  device={workspaceDevice} deviceName={devices.find(d => d.id === workspaceDevice)?.name} busy={busy} onSave={saveWorkspace} onRemove={removeWorkspace} />
<Dialog title="运行中的程序" bind:open={listOpen}>
  {#if !connected}<Feedback message="连接中断，正在重新连接…" kind="error" />
  {:else if listOpen}
    {#each processes as task (task.execution_id)}
      <button type="button" class="job" aria-haspopup="dialog" onclick={() => viewProcess(task)}>
        <span>{chats.find(chat => chat.id === task.session)?.title || '未命名对话'}{task.ports?.length ? ` · 端口 ${task.ports.join('、')}` : ''}</span>
        <code>{task.command}</code>
      </button>
    {:else}
      <p>当前没有运行中的程序。已结束的执行记录保留在原对话中。</p>
    {/each}
  {/if}
</Dialog>
<ProcessDialog bind:open={processOpen} task={selectedTask} />
<style>
  :global(body) { margin:0; }
  .shell { display:flex; flex-direction:column; height:100dvh; min-height:320px; color:var(--ul-text); }
  .topbar { display:flex; align-items:center; gap:8px; flex:none; min-height:52px; padding:0 24px; background:var(--ul-surface); border-bottom:1px solid var(--ul-separator); }
  .topbar strong { flex:1; min-width:0; overflow:hidden; text-overflow:ellipsis; white-space:nowrap; font-weight:600; }
  .count { font-size:var(--ul-caption); margin-left:2px; font-variant-numeric:tabular-nums; }
  .job { display:block; width:100%; min-height:44px; padding:8px; border:0; border-radius:var(--ul-radius-selection); background:transparent; color:var(--ul-text); font:inherit; text-align:left; overflow-wrap:anywhere; cursor:pointer; }
  .job:hover { background:var(--ul-inset); }
  .job:focus-visible { outline:2px solid var(--ul-link); }
  .job span { color:var(--ul-text-secondary); font-size:var(--ul-caption); }
  .job code { display:-webkit-box; -webkit-line-clamp:2; -webkit-box-orient:vertical; overflow:hidden; }
  .device { flex:0 0 auto; width:min(40%, 9rem); padding-block:4px; overflow:hidden; text-overflow:ellipsis; }
  .sr { position:absolute; width:1px; height:1px; overflow:hidden; clip-path:inset(50%); white-space:nowrap; }
  .connection { font-size:var(--ul-caption); color:var(--ul-text-secondary); white-space:nowrap; }
  .body { display:flex; flex:1; min-height:0; position:relative; }
  .drawer { margin:0; padding:0; border:0; width:min(320px, 88vw); height:100dvh; max-height:none; color:var(--ul-text); background:var(--ul-navigation); box-shadow:var(--ul-float-shadow); }
  .drawer::backdrop { background:var(--ul-scrim); }
  main { flex:1; min-width:0; display:flex; flex-direction:column; background:var(--ul-surface); }
  .scroll { position:relative; flex:1; overflow:auto; min-height:0; overscroll-behavior-y:contain; }
  .reading { max-width:768px; margin:auto; padding:0 24px; }
  h1 { margin:20vh 0 24px; font-size:var(--ul-page-title); font-weight:600; text-align:center; }
  .footer { width:100%; max-width:768px; margin:0 auto; padding:8px 24px 16px; }
  .footer p { margin:6px 0 0; color:var(--ul-text-secondary); font-size:var(--ul-caption); }
  @media(pointer:coarse) { .device { min-height:44px; font-size:1rem; } }
  @media(max-width:767px) {
    .topbar { gap:4px; padding:0 16px; }

    .reading { padding:0 16px; }
    .footer { padding:8px 16px max(12px, env(safe-area-inset-bottom)); }
    main { min-height:0; }
  }
</style>
