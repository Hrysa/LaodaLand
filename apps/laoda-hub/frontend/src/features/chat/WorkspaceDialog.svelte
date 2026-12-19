<script>
  import Dialog from '../../lib/ui/Dialog.svelte';
  import DirectoryDialog from './DirectoryDialog.svelte';
  import Button from '../../lib/ui/Button.svelte';
  import SelectField from '../../lib/ui/SelectField.svelte';
  import Feedback from '../../lib/ui/Feedback.svelte';

  let { open = $bindable(false), workspace = null, workspaces = [], device = '', deviceName = '', busy = false, onSave, onRemove } = $props();
  let name = $state(''), root = $state(''), restore = $state(''), error = $state('');
  let browsing = $state(false), browseStart = $state('');
  $effect(() => {
    if (!open) return;
    name = workspace?.name || '';
    root = workspace?.root || '';
    restore = '';
    error = '';
  });
  let removed = $derived(workspaces.filter(item => item.removed));
  let options = $derived([{ value:'', label:'新建工作区' }, ...removed.map(item => ({ value:String(item.id), label:item.name }))]);
  async function submit(event) {
    event.preventDefault();
    if (busy) return;
    error = '';
    const key = workspace?.id || Number(restore) || undefined;
    try {
      if (await onSave({ key, name:name.trim(), root, device:device || null })) open = false;
    } catch (cause) { error = cause.message; }
  }
  async function remove() {
    if (!workspace || busy || !confirm(`移除工作区「${workspace.name}」？已有对话不会删除。`)) return;
    error = '';
    try {
      if (await onRemove(workspace.id)) open = false;
    } catch (cause) { error = cause.message; }
  }
</script>
<Dialog title={workspace ? '编辑工作区' : '添加工作区'} bind:open>
  <form onsubmit={submit}>
    {#if !workspace && removed.length}<SelectField id="workspace-restore" label="恢复已移除的工作区" bind:value={restore} {options} />{/if}
    <label for="workspace-root">{device ? `${deviceName || '终端'}上的目录` : '中枢所在电脑的目录'}</label>
    <div class="directory-field">
      <input class="ul-input" id="workspace-root" bind:value={root} required autocomplete="off" placeholder="目录的绝对路径" />
      <Button variant="secondary" disabled={busy} onclick={event => { event.currentTarget.focus(); browseStart = root; browsing = true; }}>浏览目录</Button>
    </div>
    <label for="workspace-name">工作区名称</label>
    <input class="ul-input" id="workspace-name" bind:value={name} maxlength="64" placeholder="默认使用目录名" />
    <Feedback message={error} kind="error" />
    <div class="actions">
      {#if workspace}<Button variant="text" type="button" disabled={busy} onclick={remove}>移除</Button>{/if}
      <span></span><Button variant="secondary" type="button" onclick={() => open = false}>取消</Button><Button type="submit" {busy}>保存</Button>
    </div>
  </form>
</Dialog>
<DirectoryDialog bind:open={browsing} start={browseStart} {device} onChoose={path => root = path} />
<style>
  form { display:flex; flex-direction:column; gap:8px; }
  label { margin-top:8px; color:var(--ul-text-secondary); font-size:var(--ul-caption); overflow-wrap:anywhere; }
  .directory-field { display:flex; flex-wrap:wrap; align-items:center; gap:8px; }
  .directory-field input { flex:1 1 12rem; }
  .actions { display:flex; align-items:center; flex-wrap:wrap; gap:8px; margin-top:16px; }
  .actions span { flex:1; }
  @media(max-width:767px),(pointer:coarse) { input { min-height:44px; } }
</style>
