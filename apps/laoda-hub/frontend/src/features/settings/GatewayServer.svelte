<script>
  import GatewayAdmin from './GatewayAdmin.svelte';
  import { onMount } from 'svelte';
  import { request } from '../../api/request.js';
  import TextField from '../../lib/ui/TextField.svelte';
  import Button from '../../lib/ui/Button.svelte';
  import Feedback from '../../lib/ui/Feedback.svelte';

  const path = '/api/gateway-server';
  let state = $state(null), draft = $state(null), saving = $state(false);
  let error = $state(''), offline = $state('');
  let revision = 0;
  let automatic = $state(false);
  const fields = ({domain, hub_label, listen, expose, email, zone, cf_token, secret, proxies}) => ({domain, hub_label, listen, expose, email, zone, agree:!!cf_token, cf_token, secret, proxies});
  onMount(() => {
    let active = true, timer;
    async function refresh() {
      const before = revision;
      try {
        if (saving) return;
        const data = await request(path);
        if (before !== revision || !active) return;
        state = data;
        if (!draft) { draft = fields(data); automatic = !!data.cf_token; }
        offline = '';
      } catch (e) { if (before === revision) offline = e.message; }
      finally { if (active) timer = setTimeout(refresh, 5000); }
    }
    refresh();
    return () => { active = false; clearTimeout(timer); };
  });
  async function apply(enabled) {
    if (saving) return;
    saving = true; revision++; error = '';
    try {
      const config = automatic ? draft : {...draft, email:'', zone:'', agree:false, cf_token:''};
      state = await request(path, enabled ? {...config, enabled} : { enabled });
      automatic = !!state.cf_token;
      draft = fields(state);
      offline = '';
    } catch (e) { error = e.message; }
    finally { saving = false; }
  }
</script>
<section aria-labelledby="server-title">
  <h2 id="server-title">网关</h2>
  <p role="status">{offline || state?.status || '正在读取网关状态…'}</p>
  {#if state?.runtime && !offline}
    <dl class="runtime" aria-live="polite">
      {#each [['Expose 连接', state.runtime.expose], ['HTTPS 证书', state.runtime.certificate]] as [label, item]}
        <div>
          <dt>{label}</dt>
          <dd class={item.state}>{item.message}</dd>
        </div>
      {/each}
    </dl>
  {/if}
  {#if state?.user}
    <GatewayAdmin />
  {/if}
  {#if draft && state}
    <form onsubmit={e => { e.preventDefault(); apply(true); }}>
      <fieldset disabled={saving}>
        <TextField id="gs-domain" label="业务域名后缀" placeholder="example.com" bind:value={draft.domain} required />
        <TextField id="gs-hub-label" label="中枢子域名" placeholder="hub" maxlength="63" required bind:value={draft.hub_label} />
        <TextField id="gs-listen" label="HTTPS 监听地址" bind:value={draft.listen} required />
        <TextField id="gs-expose" label="Expose 地址（可选）" placeholder="203.0.113.10:7443" bind:value={draft.expose} />
        <TextField id="gs-secret" label="Expose 配对密钥" type="text" autocomplete="off" autocapitalize="off" spellcheck={false} placeholder="粘贴 pairing 文件内容" required={!!draft.expose.trim()} minlength="32" maxlength="256" bind:value={draft.secret} />
        <div class="proxy-rules">
          <label for="gs-proxies">反向代理规则</label>
          <textarea id="gs-proxies" rows="3" maxlength="16384" spellcheck="false" aria-describedby="gs-proxy-help" placeholder="nas=192.168.1.20:8080" bind:value={draft.proxies}></textarea>
          <p id="gs-proxy-help">每行一条「子域名=IP:端口」，目标须可从中枢通过 HTTP 访问。访问应用前需登录。</p>
        </div>
        <label><input type="checkbox" bind:checked={automatic} /> Cloudflare DNS-01 自动签发与续期</label>
        {#if automatic}
          <TextField id="gs-email" label="ACME 邮箱" type="email" required bind:value={draft.email} />
          <TextField id="gs-zone" label="Cloudflare Zone ID" minlength="32" maxlength="32" required bind:value={draft.zone} />
          <TextField id="gs-cf" label="DNS API Token" type="text" autocomplete="off" autocapitalize="off" spellcheck={false} placeholder="仅授予该区域 DNS 编辑权限" required bind:value={draft.cf_token} />
          <label><input type="checkbox" required bind:checked={draft.agree} /> 已阅读并同意 Let's Encrypt 服务条款</label>
        {/if}
      </fieldset>
      {#if draft.domain.trim() && draft.hub_label.trim()}
        <p>中枢域名：{draft.hub_label.trim().toLowerCase()}.{draft.domain.trim().toLowerCase()}</p>
      {/if}
      <p>未配置证书时自动使用自签名证书。Expose 可留空；使用时请从转发器的 pairing 文件复制配对密钥。配置保存后重启中枢生效。</p>
      <Feedback kind="error" message={error} />
      <div class="actions">
        {#if state.enabled}<Button variant="secondary" busy={saving} onclick={() => apply(false)}>停用应用映射</Button>{/if}
        <Button type="submit" busy={saving}>{saving ? '正在保存…' : '保存配置'}</Button>
      </div>
    </form>
  {/if}
</section>
<style>
  label {grid-column:1/-1; min-height:var(--ul-control-height); display:flex; gap:8px; align-items:center;}
  .proxy-rules {grid-column:1/-1; min-width:0;}
  textarea {display:block; box-sizing:border-box; width:100%; resize:vertical; padding:var(--ul-input-padding-y) var(--ul-input-padding-x); border:var(--ul-input-border) solid var(--ul-input-edge); border-radius:var(--ul-radius-control); background:var(--ul-input-bg); color:var(--ul-text); font:inherit; }
  textarea:focus-visible {outline:2px solid var(--ul-link); outline-offset:2px;}
  textarea:disabled {background:var(--ul-input-disabled-bg); color:var(--ul-on-disabled);}
  textarea::placeholder {color:var(--ul-placeholder); opacity:1;}
  section { margin-top:24px; }
  h2 { margin:0; font-size:var(--ul-section-title); }
  p { margin:8px 0; color:var(--ul-text-secondary); font-size:var(--ul-caption); overflow-wrap:anywhere; }
  .runtime {display:grid; gap:8px; margin:12px 0; font-size:var(--ul-caption);}
  .runtime div {display:flex; flex-wrap:wrap; column-gap:12px; row-gap:4px;}
  dt {font-weight:600; min-width:6em;}
  dd {margin:0; min-width:0; overflow-wrap:anywhere; color:var(--ul-text-secondary);}
  dd.working {color:var(--ul-link);}
  dd.success {color:var(--ul-success);}
  dd.error {color:var(--ul-danger);}
  fieldset { display:grid; grid-template-columns:repeat(3,minmax(0,1fr)); gap:16px; margin:0; padding:0; border:0; min-width:0; }
  .actions { display:flex; justify-content:flex-end; gap:12px; flex-wrap:wrap; margin-top:16px; }
  @media(max-width:767px) { fieldset { grid-template-columns:1fr; } }
</style>
