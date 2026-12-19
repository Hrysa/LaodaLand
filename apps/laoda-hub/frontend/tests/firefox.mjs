import { spawn } from 'node:child_process';
import { mkdtemp, rm } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { setTimeout as delay } from 'node:timers/promises';

export async function withFirefox(base, test, acceptInsecureCerts = false) {
  const profile = await mkdtemp(join(tmpdir(), 'hub-firefox-'));
  const tab = {};
  let browser, ws;
  try {
    browser = spawn(process.env.FIREFOX_PATH || (process.platform === 'darwin' ? '/Applications/Firefox.app/Contents/MacOS/firefox' : 'firefox'), ['--headless', '--no-remote', '--profile', profile, '--remote-debugging-port', '0', 'about:blank']);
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
    let id = 0;
    const pending = new Map();
    const command = (method, params) => new Promise((resolve, reject) => {
      const serial = ++id;
      const timeout = setTimeout(() => { pending.delete(serial); reject(Error(`Firefox 超时：${method}`)); }, 15000);
      pending.set(serial, { resolve, reject, timeout });
      ws.send(JSON.stringify({ id, method, params }));
    });
    ws.onmessage = ({ data }) => {
      const result = JSON.parse(data);
      const reply = pending.get(result.id);
      if (!reply) return;
      clearTimeout(reply.timeout);
      pending.delete(result.id);
      if (result.type === 'error') reply.reject(Error(`${result.error}: ${result.message}`));
      else reply.resolve(result.result);
    };
    const open = async () => (await command('browsingContext.create', { type: 'tab' })).context;
    const load = (path = '/') => command('browsingContext.navigate', { context: tab.current, url: base + path, wait: 'complete' });
    const reload = () => command('browsingContext.reload', { context: tab.current, wait: 'complete' });
    async function run(expression) {
      const result = await command('script.evaluate', { target: { context: tab.current }, expression, awaitPromise: true });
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
    await command('session.new', { capabilities: { alwaysMatch: { acceptInsecureCerts } } });
    tab.current = await open();
    return await test({ tab, open, command, load, reload, run, wait, click });
  } finally {
    ws?.close();
    if (browser?.pid && browser.exitCode === null && browser.signalCode === null) {
      const exited = new Promise(resolve => browser.once('exit', resolve));
      if (browser.kill()) await exited;
    }
    await rm(profile, { recursive: true, force: true });
  }
}
