<script>
  import ListRow from '../../lib/ui/ListRow.svelte';
  import IconButton from '../../lib/ui/IconButton.svelte';
  let { chats = [], workspaces = [], scope = 'chat', active = null, onNavigate, onNew, onDelete, onWorkspace } = $props();
  const viewOf = chat => chat.workspace_id == null ? chat.kind : String(chat.workspace_id);
</script>
<aside aria-label="会话侧栏">
  <div class="group"><h2>全局</h2><ListRow title="Chat" selected={scope === 'chat'} onclick={() => onNavigate(null, 'chat')} /><ListRow title="Harness" selected={scope === 'harness'} onclick={() => onNavigate(null, 'harness')} /></div>
  <div class="group"><div class="heading"><h2>工作区</h2><IconButton label="添加工作区" onclick={() => onWorkspace(null)}>＋</IconButton></div>{#each workspaces.filter(space => !space.removed) as space (space.id)}<ListRow title={space.name + (!space.available ? ' · 目录失效' : '')} selected={scope === String(space.id)} onclick={() => onNavigate(null, String(space.id))} actionLabel={`编辑工作区：${space.name}`} onaction={() => onWorkspace(space)} />{/each}</div>
  <div class="group"><div class="heading"><h2>最近对话</h2><IconButton label="新建对话" onclick={onNew}>＋</IconButton></div>
    {#each chats.filter(chat => viewOf(chat) === scope) as chat (chat.id)}
      <ListRow title={chat.title + (chat.busy ? ' · 正在生成' : '')} selected={active === chat.id} onclick={() => onNavigate(chat.id, scope)} actionLabel={chat.busy ? undefined : `删除对话：${chat.title}`} onaction={chat.busy ? undefined : () => onDelete(chat.id)} />
    {:else}<p>暂无对话</p>{/each}
  </div>
</aside>
<style>
  aside { width:208px; flex:none; min-height:0; overflow:auto; padding:16px 8px; background:var(--ul-navigation); }
  .group + .group { margin-top:24px; }
  h2 { margin:0 12px 8px; font-size:var(--ul-caption); font-weight:500; color:var(--ul-text-secondary); }
  .heading { display:flex; align-items:center; justify-content:space-between; min-height:32px; }
  .heading h2 { margin-bottom:0; }
  p { margin:8px 12px; color:var(--ul-text-secondary); font-size:var(--ul-caption); }
  @media (min-width:768px) and (max-width:1000px) { aside { width:184px; } }
  @media (max-width:767px) { aside { width:min(80vw,280px); padding:16px 8px; } }
</style>
