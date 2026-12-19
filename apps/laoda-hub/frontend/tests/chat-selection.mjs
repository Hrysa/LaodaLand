import assert from 'node:assert/strict';
import { spawn } from 'node:child_process';
import { mkdtemp, readFile, rm } from 'node:fs/promises';
import { createServer } from 'node:http';
import { tmpdir } from 'node:os';
import { extname, join } from 'node:path';
import { setTimeout as delay } from 'node:timers/promises';

const dist = new URL('../dist/', import.meta.url);
const chats = new Map([1, 2].map(id => [id, { id, title: `对话 ${id}`, kind: 'chat', messages: [{ role: 'user', text: `消息 ${id}` }] }]));
let offline = false, pause = false;
const devices = [{ id: 'a', name: '终端 A', online: true }, { id: 'b', name: '终端 B', online: false }];
const workspaces = [{ id: 101, name: '项目 A', device: 'a', available: true }, { id: 102, name: '项目 B', device: 'b', available: false }];
const actions = [];
const directoryRequests = [], workspaceRequests = [];
const server = createServer(async (req, res) => {
  const pathname = new URL(req.url, 'http://localhost').pathname;
  res.setHeader('Cache-Control', 'no-store');

  try {
    if (pathname.startsWith('/api/')) {
      res.setHeader('Content-Type', 'application/json');
      if (!['/api/harness', '/api/explorer'].includes(pathname)) return res.end(JSON.stringify({ settings: { theme: 'system' } }));
      let body = '';
      for await (const chunk of req) body += chunk;
      const input = JSON.parse(body);
      const { action, id } = input;
      if (pathname === '/api/explorer') {
        directoryRequests.push(input);
        if (directoryRequests.length === 1) { res.statusCode = 409; return res.end('{"error":"终端未返回目录"}'); }
        const path = input.path || '/remote';
        return res.end(JSON.stringify({ path, parent: input.path ? '/remote' : null, selectable: !!input.path,
          directories: input.path ? [] : [{ name: '测试目录', path: '/remote/project' }] }));
      }
      if (action === 'workspace') {
        workspaceRequests.push(input);
        workspaces.push({ id: 103, name: '新工作区', device: input.device, root: input.root, available: true });
      }
      actions.push(action);
      if (action === 'state' && id === 2 && pause) await delay(600);
      if (offline) { res.statusCode = 503; return res.end('{"error":"测试服务离线"}'); }
      if (action === 'delete') chats.delete(id);
      return res.end(JSON.stringify({ chats: Array.from(chats.values()), current: chats.get(id) ?? null, devices, workspaces, models: [] }));
    }
    const file = pathname === '/' ? '/app.html' : pathname;
    const content = await readFile(new URL(`.${file}`, dist));
    res.setHeader('Content-Type', { '.html': 'text/html', '.js': 'text/javascript', '.css': 'text/css', '.png': 'image/png' }[extname(file)]);
    res.end(content);
  } catch { res.statusCode = 404; res.end(); }
});
const profile = await mkdtemp(join(tmpdir(), 'hub-chat-selection-'));
let browser, ws;
try {
  await new Promise(resolve => server.listen(0, '127.0.0.1', resolve));
  const base = `http://127.0.0.1:${server.address().port}`;
  browser = spawn(process.env.FIREFOX_PATH || 'firefox', ['--headless', '--no-remote', '--profile', profile, '--remote-debugging-port', '0', 'about:blank']);
  let logs = '';
  const endpoint = await new Promise((resolve, reject) => {
    const timer = setTimeout(() => reject(Error(`Firefox 未启动：${logs}`)), 10000);
    browser.on('error', error => { clearTimeout(timer); reject(error); });
    browser.stderr.on('data', chunk => {
      logs += chunk;
      const url = logs.match(/WebDriver BiDi listening on (ws:\/\/\S+)/)?.[1];
      if (url) { clearTimeout(timer); resolve(`${url}/session`); }
    });
  });
  ws = new WebSocket(endpoint);
  await new Promise((resolve, reject) => { ws.onopen = resolve; ws.onerror = reject; });
  let id = 0, activeTab;
  const pending = new Map();
  const command = (method, params) => new Promise((resolve, reject) => {
    pending.set(++id, { resolve, reject });
    ws.send(JSON.stringify({ id, method, params }));
  });
  ws.onmessage = ({ data }) => {
    const result = JSON.parse(data);
    const reply = pending.get(result.id);
    if (!reply) return;
    pending.delete(result.id);
    if (result.type === 'error') reply.reject(Error(`${result.error}: ${result.message}`));
    else reply.resolve(result.result);
  };
  const open = async () => (await command('browsingContext.create', { type: 'tab' })).context;
  const load = (path = '/') => command('browsingContext.navigate', { context: activeTab, url: base + path, wait: 'complete' });
  const reload = () => command('browsingContext.reload', { context: activeTab, wait: 'complete' });
  async function run(expression) {
    const result = await command('script.evaluate', { target: { context: activeTab }, expression, awaitPromise: true });
    if (result.type === 'exception') throw Error(result.exceptionDetails.text);
    return result.result.value;
  }
  async function wait(expression) {
    for (let i = 0; i < 100; i++) {
      if (await run(expression)) return;
      await delay(50);
    }
    throw Error(`未出现预期状态：${expression}`);
  }
  const click = selector => run(`document.querySelector(${JSON.stringify(selector)}).click()`);
  const shown = n => wait(`location.hash === '#${n}' && document.querySelector('.log')?.textContent.includes('消息 ${n}')`);
  await command('session.new', { capabilities: {} });
  const first = activeTab = await open();
  await load('/#1');
  await shown(1);
  await reload();
  await shown(1);
  pause = true;
  await click('aside button[title="对话 2"]');
  assert.equal(await run("location.hash === '#2' && !document.querySelector('.log')?.textContent.includes('消息 2')"), true, '请求完成前即记住选择');
  await shown(2);
  pause = false;
  await click('a[href="?view=proxy"]');
  assert.equal(await run("location.search === '?view=proxy' && !location.hash"), true);
  await click('a[href="?view=chat"]');
  await shown(2);
  await click('a[href="?view=proxy"]');
  await reload();
  await click('a[href="?view=chat"]');
  await shown(2);

  activeTab = await open();
  await load('/app.html?view=chat');
  await shown(2);
  await load('/app.html?view=chat#1');
  await shown(1);
  await click('button[aria-label="新建对话"]');
  await reload();
  await wait("!location.hash && document.querySelector('main .topbar strong')?.textContent === '新对话'");

  activeTab = first;
  offline = true;
  await reload();
  await wait("location.hash === '#2' && document.body.textContent.includes('测试服务离线')");
  offline = false;
  await shown(2);
  await run('window.confirm = () => true');
  await click('button[aria-label="删除对话：对话 2"]');
  await wait("!location.hash && document.querySelector('main .topbar strong')?.textContent === '新对话'");
  await load('/chat.html#2');
  await wait("!location.hash && document.querySelector('.connection')?.textContent.includes('在线')");
  activeTab = await open();
  await load();
  await shown(1);
  chats.set(3, { id: 3, title: 'A 正在运行', kind: 'harness', device: 'a', workspace_id: 101, busy: true, run: 42,
    messages: [{ role: 'user', text: '在 A 上执行' }] });
  await load('/#3');
  const picker = 'select[aria-label="工作区设备"]';
  const changeDevice = device => run(`(() => { const el = document.querySelector(${JSON.stringify(picker)}); el.value = ${JSON.stringify(device)}; el.dispatchEvent(new Event('change', { bubbles: true })); })()`);
  await wait(`document.querySelector('${picker}')?.value === 'a' && document.querySelector('aside button[title="项目 A"]')`);
  assert.equal(await run(`!!document.querySelector('aside button[title="项目 B"]')`), false);
  await changeDevice('b');
  await wait(`!location.hash && document.querySelector('${picker}')?.selectedOptions[0].textContent.includes('离线') && document.querySelector('aside button[title="项目 B"]')`);
  assert.equal(await run("document.querySelector('aside').textContent.includes('Chat') && document.querySelector('aside').textContent.includes('Harness')"), true);
  assert.equal(actions.includes('stop'), false, '切换工作区设备不应停止在 A 运行的任务');
  assert.equal(await run(`!!document.querySelector('button[aria-label="添加工作区"]')`), false);
  await changeDevice('a');
  await click('aside button[title="项目 A"]');
  await click('aside button[title="A 正在运行"]');
  await wait("location.hash === '#3' && document.querySelector('.log')?.textContent.includes('在 A 上执行')");
  await command('browsingContext.setViewport', { context: activeTab, viewport: {width: 320, height: 760} });
  for (const theme of ['light', 'dark']) {
    await run(`document.documentElement.dataset.theme = '${theme}'; document.querySelector('${picker}').focus()`);
    assert.equal(await run(`document.activeElement === document.querySelector('${picker}') && document.documentElement.scrollWidth <= 320`), true);
  }
  await run("document.documentElement.style.fontSize='32px'");
  await click('button[aria-label="打开会话侧栏"]');
  await click('dialog[open] button[aria-label="添加工作区"]');
  const textButton = text => run(`Array.from(document.querySelectorAll('dialog[open] button')).find(b => b.textContent.trim() === ${JSON.stringify(text)}).click()`);
  await wait(`document.querySelector('dialog[open][aria-label="添加工作区"] label')?.textContent.includes('终端 A')`);
  await textButton('浏览目录');
  const directory = 'dialog[open][aria-label="选择终端目录"]';
  await wait(`document.querySelector('${directory} [role="alert"]')?.textContent.includes('终端未返回目录')`);
  await textButton('重试');
  await wait(`document.querySelector('${directory}')?.textContent.includes('测试目录')`);
  assert.equal(await run(`(() => { const d = document.querySelector('${directory}'); return d.scrollWidth <= d.clientWidth && d.contains(document.activeElement) && [...d.querySelectorAll('button')].find(b => b.textContent === '选用此目录').disabled; })()`), true);
  await textButton('测试目录');
  await wait(`([...document.querySelectorAll('${directory} button')].find(b => b.textContent.trim() === '选用此目录')?.disabled === false)`);
  await textButton('选用此目录');
  await wait(`document.querySelector('#workspace-root')?.value === '/remote/project' && document.activeElement?.textContent.trim() === '浏览目录'`);
  assert.equal(workspaceRequests.length, 0);
  await textButton('保存');
  await wait(`!document.querySelector('dialog[open][aria-label="添加工作区"]')`);
  assert.deepEqual(directoryRequests, [{ path:null, device:'a' }, { path:null, device:'a' }, { path:'/remote/project', device:'a' }]);
  assert.equal(workspaceRequests[0].device, 'a');
  assert.equal(workspaceRequests[0].root, '/remote/project');
  await click('button[aria-label="打开会话侧栏"]');
  await wait(`document.querySelector('aside button[title="新工作区"]')`);
  console.log('设备切换及对话定位浏览器回归通过');
} finally {
  ws?.close();
  if (browser?.pid) {
    const exited = new Promise(resolve => browser.once('exit', resolve));
    if (browser.kill()) await exited;
  }
  server.close();
  await rm(profile, { recursive: true, force: true });
}
