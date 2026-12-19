<script>
  import { onMount, tick } from 'svelte';
  import brand from './assets/brand.png';
  import Chat from './features/chat/Chat.svelte';
  import Home from './features/home/Home.svelte';
  import Proxy from './features/proxy/Proxy.svelte';
  import Settings from './features/settings/Settings.svelte';

  const pages = [{id:'chat',label:'对话'},{id:'home',label:'家庭'},{id:'proxy',label:'模型代理'},{id:'settings',label:'模块设置'}];
  const current = () => pages.some(page => page.id === new URLSearchParams(location.search).get('view')) ? new URLSearchParams(location.search).get('view') : 'chat';
  let view = $state(current());
  let visited = $state([current()]);
  function update() { view = current(); if (!visited.includes(view)) visited = [...visited,view]; tick().then(() => { document.title = `中枢 · ${pages.find(p => p.id === view).label}`; }); }
  function navigate(event, id) {
    if (event.defaultPrevented || event.button !== 0 || event.metaKey || event.ctrlKey || event.shiftKey || event.altKey) return;
    event.preventDefault();
    if (view === id) return;
    history.pushState(null,'',`?view=${id}`);
    update();
  }
  onMount(() => { update(); addEventListener('popstate',update); return () => removeEventListener('popstate',update); });
</script>
<nav class="app-nav" aria-label="中枢导航"><span class="brand"><img src={brand} width="24" height="24" alt="" />中枢</span>{#each pages as page}<a href="?view={page.id}" aria-current={view === page.id ? 'page' : undefined} onclick={event => navigate(event,page.id)}>{page.label}</a>{/each}</nav>
<div class="app-panels">
  {#if visited.includes('chat')}<div hidden={view !== 'chat'}><Chat visible={view === 'chat'} /></div>{/if}
  {#if visited.includes('home')}<div hidden={view !== 'home'}><Home /></div>{/if}
  {#if visited.includes('proxy')}<div hidden={view !== 'proxy'}><Proxy /></div>{/if}
  {#if visited.includes('settings')}<div hidden={view !== 'settings'}><Settings /></div>{/if}
</div>
<style>
  .app-nav { height:52px; display:flex; align-items:center; gap:4px; padding:0 24px; background:var(--ul-canvas); white-space:nowrap; overflow-x:auto; }
  .brand { display:inline-flex; align-items:center; gap:8px; font-weight:600; margin-right:16px; }
  a { display:inline-flex; align-items:center; min-height:32px; padding:0 12px; color:var(--ul-text-secondary); border-radius:var(--ul-radius-control); text-decoration:none; }
  a:hover { background:var(--ul-inset); color:var(--ul-text); }
  a[aria-current=page] { background:var(--ul-selection); color:var(--ul-link); font-weight:600; }
  a:focus-visible { outline:2px solid var(--ul-link); outline-offset:2px; }
  :global(.app-panels .shell) { height:calc(100dvh - 52px); }
  @media(max-width:767px) { .app-nav { padding:0 12px; } .brand { margin-right:8px; } a { padding:0 9px; } }
</style>
