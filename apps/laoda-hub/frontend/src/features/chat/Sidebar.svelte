<script>
  import ListRow from '../../lib/ui/ListRow.svelte';
  import IconButton from '../../lib/ui/IconButton.svelte';
  let { chats = [], workspaces = [], remote = false, scope = 'chat', active = null, canAddWorkspace = true, deviceOnline = false, onNavigate, onNew, onDelete, onWorkspace, onClose } = $props();
  const viewOf = chat => chat.workspace_id == null ? chat.kind : String(chat.workspace_id);
</script>

{#snippet add(label, onclick)}
  <IconButton {label} {onclick}>
    <svg class="ul-icon" viewBox="0 0 24 24" aria-hidden="true"><path d="M5 12h14M12 5v14" /></svg>
  </IconButton>
{/snippet}

<aside aria-label="会话侧栏">
  <section>
    <header>
      <h2>全局</h2>
      {#if onClose}
        <IconButton label="关闭会话侧栏" onclick={onClose}>
          <svg class="ul-icon" viewBox="0 0 24 24" aria-hidden="true"><path d="M6 6l12 12M18 6 6 18" /></svg>
        </IconButton>
      {/if}
    </header>
    <ListRow title="Chat" selected={scope === 'chat'} onclick={() => onNavigate(null, 'chat')} />
    <ListRow title="Harness" selected={scope === 'harness'} onclick={() => onNavigate(null, 'harness')} />
  </section>
  <section>
    <header><h2>工作区</h2>{#if canAddWorkspace}{@render add('添加工作区', () => onWorkspace(null))}{/if}</header>
    {#each workspaces.filter(space => !space.removed) as space (space.id)}
      <ListRow title={space.name} status={!space.available ? (space.device && !deviceOnline ? '终端离线' : '目录不可用') : ''}
        selected={scope === String(space.id)} onclick={() => onNavigate(null, String(space.id))}
        actionLabel={`编辑工作区：${space.name}`} onaction={() => onWorkspace(space)} />
    {:else}
      {#if remote}<p>{canAddWorkspace ? '暂无工作区' : '终端离线，无法添加工作区'}</p>{/if}
    {/each}
  </section>
  <section>
    <header><h2>最近对话</h2>{@render add('新建对话', onNew)}</header>
    {#each chats.filter(chat => viewOf(chat) === scope) as chat (chat.id)}
      <ListRow title={chat.title} status={chat.busy ? '正在生成' : ''}
        selected={active === chat.id} onclick={() => onNavigate(chat.id, scope)}
        actionLabel={chat.busy ? undefined : `删除对话：${chat.title}`} onaction={() => onDelete(chat.id)} />
    {:else}
      <p>暂无对话</p>
    {/each}
  </section>
</aside>
<style>
  aside { flex:none; width:var(--ul-sidebar-width); height:100%; overflow:auto; padding:16px 8px; background:var(--ul-navigation); }
  section + section { margin-top:var(--ul-section-gap); }
  header { display:flex; align-items:center; justify-content:space-between; min-height:var(--ul-control-height); padding-left:12px; }
  header:not(:last-child) { margin-bottom:8px; }
  h2, p { margin:0; font-size:var(--ul-caption); color:var(--ul-text-secondary); }
  h2 { font-weight:500; }
  p { padding:0 12px; }
  @media (min-width:768px) and (max-width:1000px) { aside { width:184px; } }
  @media (max-width:767px) { aside { width:100%; } }
  @media (max-width:767px),(pointer:coarse) { header { min-height:44px; } }
</style>
