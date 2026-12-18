<script>
  import Button from '../../lib/ui/Button.svelte';
  import MarkdownIt from 'markdown-it';
  const markdown = new MarkdownIt({ html:false, breaks:true, linkify:true });
  const linkOpen = markdown.renderer.rules.link_open || ((tokens, idx, options, _env, self) => self.renderToken(tokens, idx, options));
  markdown.renderer.rules.link_open = (tokens, idx, options, env, self) => {
    tokens[idx].attrSet('target', '_blank');
    tokens[idx].attrSet('rel', 'noopener noreferrer');
    return linkOpen(tokens, idx, options, env, self);
  };
  let { current = null, older = [], onOlder, loadingOlder = false, onProcess } = $props();
  let messages = $derived([...older, ...(current?.messages || [])]);
</script>
<div class="log" role="log" aria-label="对话消息" aria-live="off">
  {#if current?.before || current?.offset}<div class="load"><Button variant="text" disabled={loadingOlder} onclick={onOlder}>加载更早的消息</Button></div>{/if}
  {#each messages as message, index (index)}
    {#if message.task}<details class="info"><summary>程序执行 · {message.task.status || '运行中'}</summary><code>{message.task.command}</code><Button variant="text" onclick={() => onProcess(message.task)}>查看执行记录</Button></details>
    {:else if message.role === 'compact'}<details class="info"><summary>第 {message.checkpoint?.count} 次压缩 · 查看摘要</summary><p>{message.checkpoint?.summary}</p></details>
    {:else if message.role === 'tool'}<div class="info" role="note"><strong>{message.name}</strong><code>{message.path}</code><span>{message.error || (message.bytes != null ? `${message.bytes} 字节` : '完成')}</span></div>
    {:else}<article class:user={message.role === 'user'} class:thinking={message.role === 'thinking'} title={message.model || ''}><span class="sr">{message.role === 'assistant' ? '助手' : message.role === 'user' ? '你' : '状态'}</span><div class="text">{#if message.role === 'assistant'}{@html markdown.render(message.text || '')}{:else}{message.text}{/if}</div></article>{/if}
  {/each}
  {#if current?.run}<article class="thinking" role="status">{current.preview || (current.compacting ? '正在压缩上下文…' : '正在思考…')}</article>{/if}
</div>
<style>
  .log { max-width:720px; width:100%; margin:auto; padding:24px 0; }
  article { padding:12px 0; overflow-wrap:anywhere; line-height:1.6; }
  .user { width:fit-content; max-width:min(85%, 560px); margin:12px 0 12px auto; padding:10px 14px; border-radius:var(--ul-radius-surface); background:var(--ul-inset); }
  .thinking { color:var(--ul-text-secondary); }
  .text { white-space:pre-wrap; }
  article:not(.user) .text { white-space:normal; }
  .text :global(p) { margin:0 0 12px; }
  .text :global(p:last-child) { margin-bottom:0; }
  .text :global(pre) { overflow:auto; max-width:100%; padding:12px; border-radius:var(--ul-radius-control); background:var(--ul-inset); font-size:12px; }
  .text :global(code) { overflow-wrap:anywhere; font-size:.92em; }
  .text :global(:not(pre) > code) { padding:2px 4px; border-radius:4px; background:var(--ul-inset); }
  .text :global(blockquote) { margin:12px 0; padding-left:12px; border-left:2px solid var(--ul-separator); color:var(--ul-text-secondary); }
  .text :global(ul), .text :global(ol) { padding-left:24px; }
  .text :global(a) { color:var(--ul-link); }
  .text :global(table) { display:block; overflow:auto; border-collapse:collapse; max-width:100%; }
  .text :global(th), .text :global(td) { padding:6px 10px; border-bottom:1px solid var(--ul-separator); text-align:left; }
  .text :global(img) { max-width:100%; height:auto; }
  .info { display:flex; flex-wrap:wrap; gap:8px; padding:8px 0; font-size:var(--ul-caption); color:var(--ul-text-secondary); overflow-wrap:anywhere; }
  .info code { white-space:pre-wrap; overflow-wrap:anywhere; }
  details.info { display:block; }
  details.info summary { cursor:pointer; }
  .load { text-align:center; }
  .sr { position:absolute; width:1px; height:1px; overflow:hidden; clip:rect(0,0,0,0); }
</style>
