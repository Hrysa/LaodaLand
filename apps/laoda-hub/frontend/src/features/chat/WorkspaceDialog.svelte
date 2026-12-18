<script>
  import Dialog from '../../lib/ui/Dialog.svelte';
  import Button from '../../lib/ui/Button.svelte';
  import SelectField from '../../lib/ui/SelectField.svelte';
  import Feedback from '../../lib/ui/Feedback.svelte';

  let { open = $bindable(false), workspace = null, workspaces = [], busy = false, onSave, onRemove } = $props();
  let name = $state(''), root = $state(''), restore = $state(''), error = $state('');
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
    const result = await onSave({ key, name:name.trim(), root:root.trim() });
    if (result) open = false;
    else error = '保存失败。请检查上方错误提示后重试。';
  }
  async function remove() {
    if (!workspace || busy || !confirm(`移除工作区「${workspace.name}」？已有对话不会删除。`)) return;
    error = '';
    const result = await onRemove(workspace.id);
    if (result) open = false;
    else error = '移除失败。请检查上方错误提示后重试。';
  }
</script>
<Dialog title={workspace ? '编辑工作区' : '添加工作区'} bind:open>
  <form onsubmit={submit}>
    {#if !workspace && removed.length}<SelectField id="workspace-restore" label="恢复已移除的工作区" bind:value={restore} {options} />{/if}
    <label for="workspace-root">中枢所在电脑的目录</label>
    <input id="workspace-root" bind:value={root} required autocomplete="off" placeholder="输入已有目录的绝对路径" />
    <label for="workspace-name">工作区名称</label>
    <input id="workspace-name" bind:value={name} maxlength="64" placeholder="默认使用目录名" />
    <Feedback message={error} kind="error" />
    <div class="actions">
      {#if workspace}<Button variant="text" type="button" disabled={busy} onclick={remove}>移除</Button>{/if}
      <span></span><Button variant="secondary" type="button" onclick={() => open = false}>取消</Button><Button type="submit" {busy}>保存</Button>
    </div>
  </form>
</Dialog>
<style>
  form { display:flex; flex-direction:column; gap:8px; }
  label { margin-top:8px; color:var(--ul-text-secondary); font-size:var(--ul-caption); }
  input { min-height:var(--ul-control-height); width:100%; min-width:0; padding:6px 10px; border:1px solid var(--ul-separator); border-radius:var(--ul-radius-control); background:var(--ul-inset); color:var(--ul-text); font:inherit; }
  input:focus-visible { outline:2px solid var(--ul-link); outline-offset:2px; }
  .actions { display:flex; align-items:center; gap:8px; margin-top:16px; }
  .actions span { flex:1; }
  @media(max-width:767px),(pointer:coarse) { input { min-height:44px; } }
</style>
