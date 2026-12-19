import assert from 'node:assert/strict';
import { spawn } from 'node:child_process';
import { once } from 'node:events';
import { mkdir, mkdtemp, readFile, rm, writeFile } from 'node:fs/promises';
import { createServer } from 'node:net';
import { tmpdir } from 'node:os';
import { join, resolve } from 'node:path';
import { setTimeout as delay } from 'node:timers/promises';
import { withFirefox } from './firefox.mjs';

const reserve = createServer().listen(0, '127.0.0.1');
await once(reserve, 'listening');
const { port } = reserve.address();
await new Promise(done => reserve.close(done));
const temp = await mkdtemp(join(tmpdir(), 'hub-live-'));
const file = name => join(temp, name);
const executable = resolve(import.meta.dirname, '../../../../target/debug', process.platform === 'win32' ? 'laoda-hub.exe' : 'laoda-hub');
let hub, exited;
try {
  await mkdir(file('supervisor'));
  await writeFile(file('config.json'), JSON.stringify({ harness: { enabled: false }, proxy: { enabled: false } }));
  const env = { ...process.env };
  for (const key of Object.keys(env)) if (/^(LAODA_|MIOT_)/i.test(key)) delete env[key];
  hub = spawn(executable, [], { stdio: 'ignore', env: {
    ...env, LAODA_DATA_DIR: temp, LAODA_AGENT: 'demo', LAODA_BIND: '127.0.0.1:0',
    LAODA_HTTPS_BIND: `127.0.0.1:${port}`, LAODA_SUPERVISOR_READY: 'isolated', CODEX_HOME: file('codex'),
  } });
  await once(hub, 'spawn');
  exited = once(hub, 'exit');
  for (let i = 0; i < 150; i++) {
    if (hub.exitCode !== null) throw Error(`隔离中枢启动失败：${hub.exitCode}`);
    if (await readFile(file('supervisor/ready'), 'utf8').catch(() => '') === 'isolated') break;
    await delay(100);
  }
  assert.equal(await readFile(file('supervisor/ready'), 'utf8'), 'isolated');
  const password = (await readFile(file('data/identity/initial-password'), 'utf8')).trim();
  await withFirefox(`https://localhost:${port}`, async ({ load, run, wait, click, command, tab }) => {
    await load('/?view=home');
    await wait("!!document.querySelector('#account')");
    assert.ok([401, 403].includes(await run("fetch('/api/state').then(r => r.status)")));
    await run(`(() => {
      for (const [id, value] of [['account','admin'],['password',${JSON.stringify(password)}]]) {
        const input = document.getElementById(id);
        input.value = value;
        input.dispatchEvent(new Event('input', { bubbles: true }));
      }
      document.querySelector('form').requestSubmit();
    })()`);
    await wait("document.querySelector('#home-select')?.value");
    assert.equal(await run("document.querySelector('#home-select').selectedOptions[0].textContent"), '模拟家庭');
    await run(`(() => {
      const input = document.querySelector('#home-input');
      input.value = '查询客厅灯';
      input.dispatchEvent(new Event('input',{bubbles:true}));
      input.form.requestSubmit();
    })()`);
    await wait("document.querySelector('.result h3')?.textContent === '已完成'");
    assert.ok(await run("document.querySelector('.result pre').textContent.length > 0"));
    await click('a[href="?view=settings"]');
    await wait("document.querySelector('#settings-theme')?.value === 'system'");
    await run(`(() => {const x=document.querySelector('#settings-theme');x.value='dark';x.dispatchEvent(new Event('change',{bubbles:true}));})()`);
    await wait("document.documentElement.dataset.theme === 'dark' && !document.querySelector('#settings-theme').disabled");
    await run("document.querySelector('#settings-theme').closest('form').requestSubmit()");
    await wait("document.querySelector('.save-row')?.textContent.includes('已保存')");
    assert.equal(JSON.parse(await readFile(file('config.json'), 'utf8')).theme, 'dark');
    for (const width of [1280, 390, 320]) {
      await command('browsingContext.setViewport', { context: tab.current, viewport: { width, height: 800 } });
      for (const view of ['home','proxy','chat','settings']) {
        await click(`a[href="?view=${view}"]`);
        await wait(`document.querySelector('a[aria-current="page"]')?.getAttribute('href') === '?view=${view}'`);
        for (const scale of [100, 200]) {
          await run(`document.documentElement.style.fontSize = '${scale}%'`);
          assert.ok(await run('document.documentElement.scrollWidth <= innerWidth'), `${view} @ ${width} / ${scale}%`);
        }
        await run("document.documentElement.style.fontSize = ''");
      }
    }
  }, true); // Only this temporary browser profile trusts the ephemeral local certificate.
  console.log('隔离 HTTPS 登录、模拟家庭任务、设置保存和导航检查通过');
} finally {
  if (exited && hub.kill()) await exited;
  await rm(temp, { recursive: true, force: true });
}
