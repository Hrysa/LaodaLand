import assert from 'node:assert/strict';
import { withFirefox } from './firefox.mjs';
import { readFile } from 'node:fs/promises';
import { createServer } from 'node:http';
import { extname } from 'node:path';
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
try {
  await new Promise(resolve => server.listen(0, '127.0.0.1', resolve));
  const base = `http://127.0.0.1:${server.address().port}`;
  await withFirefox(base, async ({ tab, open, command, load, reload, run, wait, click }) => {
    const shown = n => wait(`location.hash === '#${n}' && document.querySelector('.log')?.textContent.includes('消息 ${n}')`);
    const first = tab.current;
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

    tab.current = await open();
    await load('/app.html?view=chat');
    await shown(2);
    await load('/app.html?view=chat#1');
    await shown(1);
    await click('button[aria-label="新建对话"]');
    await reload();
    await wait("!location.hash && document.querySelector('main .topbar strong')?.textContent === '新对话'");

    tab.current = first;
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
    tab.current = await open();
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
    await command('browsingContext.setViewport', { context: tab.current, viewport: {width: 320, height: 760} });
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
  });
} finally {
  server.close();
}
