import { configuration } from './configuration.js';

const $ = id => document.getElementById(id);
let state, models = [], configText = '', activeRun, homeTimer, toastTimer, suggestedAddress = '';
const descriptions = {
  codex: '合并到 ~/.codex/config.toml。顶层字段放在表之前，再启动 Codex。',
  desktop: '合并到 ~/.codex/config.toml，再重启桌面端的 Codex 本地会话。',
  pi: '合并到 ~/.pi/agent/models.json。使用 /model 选择模型。',
  opencode: '合并到 ~/.config/opencode/opencode.json。重启客户端后选择模型。',
  curl: '在 Bash 或 Zsh 中运行。请求将使用上游模型额度。',
};
const moduleNames = { harness: '对话', proxy: '模型代理', home: '家庭', settings: '模块设置' };
const moduleTrigger = $('module-trigger'), moduleMenu = $('module-menu');
const moduleItems = [...moduleMenu.querySelectorAll('[data-module]')];
function closeModuleMenu(restoreFocus = false) {
  moduleMenu.hidden = true;
  moduleTrigger.setAttribute('aria-expanded', 'false');
  if (restoreFocus) moduleTrigger.focus();
}
function openModuleMenu(edge) {
  window.dispatchEvent(new Event('hub-module-menu-opening'));
  moduleMenu.hidden = false;
  moduleTrigger.setAttribute('aria-expanded', 'true');
  const current = moduleItems.find(item => item.hasAttribute('aria-current'));
  (edge === 'last' ? moduleItems.at(-1) : edge === 'first' ? moduleItems[0] : current || moduleItems[0]).focus();
}
moduleTrigger.addEventListener('click', () => {
  if (moduleMenu.hidden) openModuleMenu();
  else closeModuleMenu(true);
});
moduleTrigger.addEventListener('keydown', event => {
  if (event.key === 'ArrowDown' || event.key === 'ArrowUp') {
    event.preventDefault();
    openModuleMenu(event.key === 'ArrowUp' ? 'last' : 'first');
  }
});
moduleMenu.addEventListener('keydown', event => {
  const index = moduleItems.indexOf(document.activeElement);
  let next;
  if (event.key === 'ArrowDown') next = (index + 1) % moduleItems.length;
  if (event.key === 'ArrowUp') next = (index - 1 + moduleItems.length) % moduleItems.length;
  if (event.key === 'Home') next = 0;
  if (event.key === 'End') next = moduleItems.length - 1;
  if (next !== undefined) { event.preventDefault(); moduleItems[next].focus(); }
  if (event.key === 'Tab') closeModuleMenu(true);
});
document.addEventListener('keydown', event => {
  if (event.key === 'Escape' && !moduleMenu.hidden) {
    event.preventDefault(); closeModuleMenu(true);
  }
});
document.addEventListener('click', event => {
  if (!event.target.closest('.hub-module-switcher')) closeModuleMenu();
});
document.addEventListener('focusin', event => {
  if (!event.target.closest('.hub-module-switcher')) closeModuleMenu();
});
async function api(path, body) {
  const response = await fetch(path, {
    ...(body === undefined ? {} : { method: 'POST', headers: { 'Content-Type': 'application/json', 'x-laoda-console': '1' }, body: JSON.stringify(body) }),
    signal: AbortSignal.timeout(45000),
  });
  const value = await response.json().catch(() => ({}));
  if (!response.ok) throw new Error(typeof value.error === 'string' ? value.error : value.message || `请求失败 (${response.status})`);
  return value;
}
function notify(text) {
  clearTimeout(toastTimer); $('toast').textContent = text; $('toast').hidden = false;
  toastTimer = setTimeout(() => { $('toast').hidden = true; }, 3500);
}
function show(module) {
  if (!['harness', 'proxy', 'home', 'settings'].includes(module)) module = 'harness';
  document.querySelectorAll('[data-module]').forEach(button => {
    if (button.dataset.module === module) button.setAttribute('aria-current', 'page');
    else button.removeAttribute('aria-current');
    button.setAttribute('aria-checked', String(button.dataset.module === module));
  });
  $('module-label').textContent = moduleNames[module];
  moduleTrigger.setAttribute('aria-label', '切换中枢模块，当前：' + moduleNames[module]);
  $('conversation-toolbar').hidden = module !== 'harness';
  document.querySelectorAll('.module').forEach(section => { section.hidden = section.id !== module + '-view'; });
  const url = new URL(location.href); url.searchParams.set('module', module); history.replaceState(null, '', url);
  window.dispatchEvent(new CustomEvent('hub-module-changed', { detail: module }));
  if (module === 'home' && state) refreshFamily();
}
moduleItems.forEach(button => { button.onclick = () => { show(button.dataset.module); closeModuleMenu(true); }; });
document.querySelectorAll('[data-open-settings]').forEach(button => { button.onclick = () => {
  show('settings'); $('settings-title').tabIndex = -1; $('settings-title').focus();
}; });
show(new URL(location.href).searchParams.get('module'));
function setTheme(theme) {
  document.documentElement.dataset.theme = theme;
  $('theme').value = $('theme-settings').value = theme;
}
async function saveTheme(event) {
  const selected = event.target.value, previous = state?.settings.theme || 'system';
  setTheme(selected);
  try { await api('/api/appearance', { theme: selected }); if(state) state.settings.theme=selected; }
  catch(error) { setTheme(previous); notify(error.message); }
}
$('theme').onchange = $('theme-settings').onchange = saveTheme;

function fields(settings) {
  const p = settings.proxy, h = settings.harness;
  $('set-proxy-enabled').checked = p.enabled; $('set-proxy-bind').value = p.bind; $('set-proxy-key').value = p.key;
  $('set-codex-home').value = p.options.codex_home; $('set-profile').value = p.options.profile || '';
  $('set-codex-bin').value = p.options.codex_bin; $('set-timeout').value = p.options.timeout_seconds;
  $('set-harness-enabled').checked = h.enabled; $('set-source').value = h.source;
$('set-provider').value = h.provider || ''; $('set-model').value = h.model || '';
$('set-tools').checked = h.tools; $('set-steps').value = h.max_steps;
  sourceFields();
}
function readSettings() {
  return {
    theme: state?.settings.theme || 'system',
    proxy: { enabled: $('set-proxy-enabled').checked, bind: $('set-proxy-bind').value.trim(), key: $('set-proxy-key').value,
      options: { codex_home: $('set-codex-home').value.trim(), profile: $('set-profile').value.trim() || null, codex_bin: $('set-codex-bin').value.trim(), timeout_seconds: Number($('set-timeout').value) } },
    harness: { enabled: $('set-harness-enabled').checked, source: $('set-source').value, provider: $('set-provider').value.trim() || null, model: $('set-model').value.trim() || null, tools: $('set-tools').checked, max_steps: Number($('set-steps').value) },
  };
}
function sourceFields() { document.querySelectorAll('[data-file-setting]').forEach(node => { node.hidden = $('set-source').value !== 'file'; }); }
$('set-source').onchange = sourceFields;
function renderState(data, populate = false) {
  state = { ...state, ...data };
  if (populate) fields(state.settings);
  setTheme(state.settings.theme || 'system');
  if (state.paths) { $('model-config-path').value = state.paths.models; $('storage-location').textContent = '所有设置与对话统一保存在：'+state.paths.data; }
  $('proxy-status').textContent = state.proxy.running ? '✓ 代理已启用' : '代理未运行';
  $('proxy-toggle').disabled = false; $('proxy-toggle').textContent = state.proxy.running ? '停用代理' : '启用代理';
  $('proxy-error').textContent = state.proxy.error || '';
  if (!$('proxy-address').value || $('proxy-address').value === suggestedAddress) {
    const address = state.proxy.address || state.settings.proxy.bind;
    suggestedAddress = 'http://' + address.replace(/^0\.0\.0\.0:/, '127.0.0.1:').replace(/^\[::\]:/, '[::1]:') + '/v1';
    $('proxy-address').value = suggestedAddress;
  }
  const home = state.home;
  if (home) {
    const modes = { off: '任务未启用', local: '本地规则', demo: '模拟家庭', responses: 'Responses 模型' };
    $('home-mode').textContent = `家庭任务：${modes[home.mode] || home.mode} · 米家${home.miot ? '已配置' : '未配置'}`;
    $('settings-home').textContent = $('home-mode').textContent;
    $('home-hint').textContent = home.mode === 'off' ? '请先设置 LAODA_AGENT 并重启中枢。' : '';
    $('home-submit').disabled = home.mode === 'off';
    $('family-login').disabled = $('family-sync').disabled = !home.miot;
  }
  renderConfig();
}
async function apply(settings) {
  const result = await api('/api/settings', settings);
  renderState(result, true); window.dispatchEvent(new Event('hub-modules-changed'));
  notify('模块设置已应用');
}
$('settings-form').onsubmit = async event => {
  event.preventDefault(); $('settings-save').disabled = true; $('settings-feedback').textContent = '正在应用…';
  try { await apply(readSettings()); $('settings-feedback').textContent = '✓ 已保存'; }
  catch (error) { $('settings-feedback').textContent = error.message; }
  finally { $('settings-save').disabled = false; }
};
$('proxy-toggle').onclick = async () => {
  if (!state) return;
  $('proxy-toggle').disabled = true; $('proxy-error').textContent = '';
  try { const settings = structuredClone(state.settings); settings.proxy.enabled = !state.proxy.running; await apply(settings); }
  catch (error) { $('proxy-error').textContent = error.message; }
  finally { $('proxy-toggle').disabled = false; }
};

async function refreshCatalog() {
  $('catalog-refresh').disabled = true; $('catalog-status').textContent = '正在读取模型目录…';
  try {
    const data = await api('/api/proxy/catalog'); models = data.models;
    $('proxy-models').replaceChildren(...models.map((model, i) => new Option(model.id, model.id, false, i === 0)));
    $('catalog-status').textContent = `已读取 ${models.length} 个模型，实际访问能力以上游请求为准。`;
    renderConfig();
  } catch (error) { $('catalog-status').textContent = error.message + '；仍可手动填写模型 ID。'; }
  finally { $('catalog-refresh').disabled = false; }
}
$('catalog-refresh').onclick = refreshCatalog;
function renderConfig() {
  const client = $('client').value;
  const ids = [...$('proxy-models').selectedOptions].map(o => o.value);
  const multi = ['pi', 'opencode'].includes(client);
  let selected = models.filter(m => ids.includes(m.id));
  if (!multi) selected = selected.slice(0, 1);
  const manual = $('manual-model').value.trim();
  if (manual) selected = multi ? [...selected.filter(m => m.id !== manual), { id: manual }] : [{ id: manual }];
  configText = ''; $('config-error').textContent = '';
  if (state) {
    try { configText = configuration(client, $('proxy-address').value.trim(), selected, state.settings.proxy.key); }
    catch (error) { $('config-error').textContent = !selected.length ? '请选择模型或填写模型 ID。' : error.message === 'Invalid model ID' ? '请输入有效的模型 ID。' : '请输入有效的 HTTP(S) API 地址。'; }
  }
  $('config-preview').textContent = configText;
  $('config-copy').disabled = $('config-download').disabled = !configText;
  $('config-help').textContent = descriptions[client];
}
for (const id of ['client', 'proxy-address', 'manual-model', 'proxy-models']) $(id).addEventListener('input', renderConfig);
$('config-copy').onclick = async () => { try { await navigator.clipboard.writeText(configText); notify('配置已复制'); } catch { notify('复制失败，请手动选择配置文本'); } };
$('config-download').onclick = () => {
  const a = document.createElement('a'), url = URL.createObjectURL(new Blob([configText + '\n'], { type: 'text/plain;charset=utf-8' }));
  a.href = url; a.download = ['codex', 'desktop'].includes($('client').value) ? 'config.toml' : $('client').value === 'curl' ? 'request.sh' : $('client').value === 'opencode' ? 'opencode.json' : 'models.json';
  a.click(); setTimeout(() => URL.revokeObjectURL(url), 10000);
};

async function refreshFamily() {
  if (!state) return;
  $('family-refresh').disabled = true;
  if (state.home.mode !== 'off') {
    try {
      const [homes, catalog] = await Promise.all([api('/api/home/homes'), api('/api/home/v1/agent/models')]);
      $('home-select').replaceChildren(new Option('独立对话', ''), ...homes.homes.map(h => new Option(h.name, h.id)));
      if (['demo', 'local'].includes(state.home.mode) && homes.homes.length) $('home-select').value = homes.homes[0].id;
      $('home-model').replaceChildren(...catalog.models.map(m => new Option(m, m)));
      $('home-model').value = catalog.selected;
    } catch (error) { $('home-error').textContent = error.message; }
  }
  try {
    if (!state.home.miot) { $('family-refresh').disabled = false; $('devices').textContent = '尚未配置米家。启用 MIOT_PROFILE 后重启中枢，可在这里登录并查看设备。'; return; }
    const devices = await api('/api/family/v1/devices');
    const list = Array.isArray(devices) ? devices : devices.devices || [];
    $('devices').replaceChildren(...list.map(device => {
      const row = document.createElement('div'); row.className = 'device-row';
      const name = document.createElement('span'); name.textContent = device.name;
      const meta = document.createElement('small'); meta.textContent = [device.room, typeof device.state === 'string' ? device.state : ''].filter(Boolean).join(' · ');
      row.append(name, meta); return row;
    }));
    if (!list.length) $('devices').textContent = '暂无设备。登录米家后同步家庭。';
  } catch (error) { $('family-feedback').textContent = error.message; }
  finally { $('family-refresh').disabled = false; }
}
$('family-refresh').onclick = refreshFamily;
for (const [id, action] of [['family-login', 'authorize'], ['family-sync', 'sync']]) $(id).onclick = async () => {
  $(id).disabled = true; $('family-feedback').textContent = '正在处理…';
  try {
    const result = await api('/api/family/v1/integrations/xiaomi/' + action, {});
    if (action === 'authorize') {
      const url = new URL(result.url);
      if (url.protocol !== 'https:') throw new Error('授权地址无效');
      $('family-authorize').href = url; $('family-authorize').hidden = false;
      $('family-feedback').textContent = '请打开授权页面完成米家登录，再同步家庭。';
    } else { $('family-feedback').textContent = '✓ 同步完成'; await refreshFamily(); }
  } catch (error) { $('family-feedback').textContent = error.message; }
  finally { $(id).disabled = false; }
};
$('home-form').onsubmit = async event => {
  event.preventDefault(); $('home-submit').disabled = true; $('home-error').textContent = '';
  try {
    const id = [...crypto.getRandomValues(new Uint8Array(16))].map(byte => byte.toString(16).padStart(2, '0')).join('');
    const result = await api('/api/home/v1/agent/runs', { id, instruction: $('home-input').value.trim(), source: 'text', home_id: $('home-select').value, model: $('home-model').value || null });
    activeRun = { id }; $('home-result').hidden = false;
    $('home-choices').replaceChildren(...(result.choices || []).map(text => { const b = document.createElement('button'); b.className = 'ul-button secondary'; b.textContent = text; b.onclick = () => { $('home-input').value = text; }; return b; }));
    pollHome();
  } catch (error) { $('home-error').textContent = error.message; }
  finally { $('home-submit').disabled = false; }
};
async function pollHome() {
  clearTimeout(homeTimer);
  if (!activeRun) return;
  try {
    activeRun = await api('/api/home/v1/agent/runs/' + activeRun.id);
    const phases = { running: '正在处理', waiting: '等待确认', completed: '已完成', cancelled: '已停止', failed: '任务失败', needs_review: '需要核实', budget_exceeded: '达到运行上限' };
    $('home-phase').textContent = phases[activeRun.status] || activeRun.status;
    $('home-output').textContent = activeRun.text;
    $('home-approval').hidden = activeRun.status !== 'waiting';
    $('home-cancel').hidden = !['running', 'waiting'].includes(activeRun.status);
    if (activeRun.approval) $('home-target').textContent = `将${activeRun.approval.on ? '打开' : '关闭'} ${activeRun.approval.target}，是否继续？`;
    if (['running', 'waiting'].includes(activeRun.status)) homeTimer = setTimeout(pollHome, 700);
  } catch (error) { $('home-error').textContent = error.message; homeTimer = setTimeout(pollHome, 3000); }
}
for (const [id, action, accept] of [['home-yes', 'decision', true], ['home-no', 'decision', false], ['home-cancel', 'cancel', null]]) $(id).onclick = async () => {
  if (!activeRun) return; $(id).disabled = true;
  try { await api(`/api/home/v1/agent/runs/${activeRun.id}/${action}`, action === 'decision' ? { revision: activeRun.revision, accept } : {}); await pollHome(); }
  catch (error) { $('home-error').textContent = error.message; }
  finally { $(id).disabled = false; }
};

try { renderState(await api('/api/state'), true); if (state.proxy.running) refreshCatalog(); if (!$('home-view').hidden) refreshFamily(); }
catch (error) { $('global-error').textContent = '无法读取中枢状态：' + error.message; $('global-error').hidden = false; }
