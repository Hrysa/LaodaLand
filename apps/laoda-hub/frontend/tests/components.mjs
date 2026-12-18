import { spawn } from 'node:child_process';
import { mkdtemp, readFile, rm } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import path from 'node:path';
import assert from 'node:assert/strict';

const chrome = process.env.CHROME_PATH || 'C:\\Program Files\\Google\\Chrome\\Application\\chrome.exe';
const profile = await mkdtemp(path.join(tmpdir(), 'hub-ui-test-'));
const processChrome = spawn(chrome, ['--headless=new', '--no-first-run', '--no-default-browser-check', '--disable-gpu', '--remote-debugging-port=0', `--user-data-dir=${profile}`, 'about:blank'], { stdio: 'ignore' });
let ws;
try {
  let port;
  for (let tries = 0; tries < 100; tries++) {
    try { port = Number((await readFile(path.join(profile, 'DevToolsActivePort'), 'utf8')).split('\n')[0]); break; }
    catch { await new Promise(resolve => setTimeout(resolve, 100)); }
  }
  assert.ok(port, 'Chrome 未启动 DevTools');
  const tabs = await (await fetch(`http://127.0.0.1:${port}/json/list`)).json();
  ws = new WebSocket(tabs[0].webSocketDebuggerUrl);
  await new Promise((resolve, reject) => { ws.addEventListener('open', resolve, { once: true }); ws.addEventListener('error', reject, { once: true }); });
  let serial = 0;
  const requests = new Map();
  ws.addEventListener('message', event => {
    const data = JSON.parse(event.data);
    const pending = requests.get(data.id);
    if (pending) { requests.delete(data.id); data.error ? pending.reject(Error(data.error.message)) : pending.resolve(data.result); }
  });
  function command(method, params = {}) {
    const id = ++serial;
    return new Promise((resolve, reject) => { requests.set(id, { resolve, reject }); ws.send(JSON.stringify({ id, method, params })); });
  }
  async function run(expression) {
    const result = await command('Runtime.evaluate', { expression, returnByValue: true, awaitPromise: true });
    if (result.exceptionDetails) throw Error(result.exceptionDetails.text);
    return result.result.value;
  }
  async function wait(expression) {
    for (let i = 0; i < 60; i++) {
      if (await run(expression)) return;
      await new Promise(resolve => setTimeout(resolve, 100));
    }
    throw Error(`未出现预期状态: ${expression}`);
  }
  await command('Runtime.enable');
  await command('Page.enable');
  await command('Page.navigate', { url: 'http://127.0.0.1:5173/' });
  await wait("!!document.querySelector('.composer textarea')");
  for (const width of [1440, 390, 320]) {
    await command('Emulation.setDeviceMetricsOverride', { width, height: 800, deviceScaleFactor: 1, mobile: false });
    await wait(`innerWidth === ${width}`);
    await new Promise(resolve => setTimeout(resolve, 150));
    const size = await run(`(() => {
      const composer = document.querySelector('.composer').getBoundingClientRect();
      const send = document.querySelector('[aria-label="发送"]').getBoundingClientRect();
      const ring = document.querySelector('.meter').getBoundingClientRect();
      const compress = [...document.querySelectorAll('button')].find(x => x.textContent === '压缩').getBoundingClientRect();
      return { composer: [composer.left, composer.right], send: [send.left, send.right], ring: [ring.left, ring.right], compress: [compress.left, compress.right], overflow: document.documentElement.scrollWidth > innerWidth };
    })()`);
    assert.equal(size.overflow, false, `${width}px 页面横向溢出`);
    assert.ok(size.composer[0] <= size.ring[0] && size.ring[1] <= size.compress[0] && size.compress[1] <= size.send[0] && size.send[1] <= size.composer[1] + 1, `${width}px 操作区次序/边界错误: ${JSON.stringify(size)}`);
    await run("document.querySelector('.picker button').click()");
    await wait("document.querySelector('.panel') !== null");
    const popover = await run(`(() => { const r = document.querySelector('.panel').getBoundingClientRect(); const c = document.querySelector('.composer').getBoundingClientRect(); return { left:r.left, right:r.right, top:r.top, bottom:r.bottom, width:r.width, composerWidth:c.width }; })()`);
    assert.ok(popover.left >= 15 && popover.right <= width - 15 && popover.top >= 0 && popover.bottom <= 800 && popover.width < popover.composerWidth, `${width}px 浮层越界: ${JSON.stringify(popover)}`);
    await command('Input.dispatchKeyEvent', { type: 'keyDown', key: 'Escape', code: 'Escape', windowsVirtualKeyCode: 27 });
    await wait("!document.querySelector('.panel')");
    assert.equal(await run("document.activeElement === document.querySelector('.picker button')"), true, 'Esc 未归还焦点');
  }
  await run("document.querySelector('#preview-theme').value = 'dark'; document.querySelector('#preview-theme').dispatchEvent(new Event('change', { bubbles:true }))");
  await wait("document.documentElement.dataset.theme === 'dark'");
  await run("[...document.querySelectorAll('button')].find(x => x.textContent === '打开对话框').click()");
  await wait("document.querySelector('dialog').open");
  await command('Input.dispatchKeyEvent', { type:'keyDown', key:'Escape', code:'Escape', windowsVirtualKeyCode:27 });
  await wait("!document.querySelector('dialog').open");
  console.log('组件浏览器检查通过：1440/390/320、顺序与溢出、浮层边界、Esc 焦点、深色主题、模态框。');
} finally {
  ws?.close();
  processChrome.kill();
  await rm(profile, { recursive:true, force:true, maxRetries:5, retryDelay:100 });
}
