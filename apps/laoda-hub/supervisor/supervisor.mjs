import { spawn, execFileSync } from 'node:child_process';
import { createHash, randomUUID } from 'node:crypto';
import { once } from 'node:events';
import * as fs from 'node:fs';
import http from 'node:http';
import net from 'node:net';
import { homedir } from 'node:os';
import { join, resolve } from 'node:path';
import { setTimeout as sleep } from 'node:timers/promises';

const env = process.env;
const windows = process.platform === 'win32';
const root = resolve(import.meta.dirname, '../../..');
const dir = resolve(env.LAODA_DATA_DIR ?? join(homedir(), '.laoda'), 'supervisor');
const bin = join(dir, 'bin');
const executable = windows ? 'laoda-hub.exe' : 'laoda-hub';
const current = join(bin, executable);
const previous = current + '.prev';
const next = current + '.next';
const target = join(root, 'target');
const admin = new URL(`http://${env.LAODA_ADMIN_BIND ?? `127.0.0.1:${env.LAODA_ADMIN_PORT ?? 8790}`}/`);
if (admin.hostname === '0.0.0.0') admin.hostname = '127.0.0.1';
if (admin.hostname === '[::]') admin.hostname = '[::1]';
const signals = { update: 'SIGUSR2', restart: 'SIGHUP', rollback: 'SIGURG' };
// Only one Windows supervisor may own the binaries in a data directory.
const socketPath = '\\\\.\\pipe\\laoda-hub-' + createHash('sha256').update(dir.toLowerCase()).digest('hex');
const workspace = createHash('sha256').update(root.toLowerCase()).digest('hex');
const keyFile = join(dir, 'control.key');
const command = process.argv[2];
if (command === 'serve-signals') {
  await serve();
} else if (windows) {
  try {
    await sendControl(command);
  } catch (error) {
    console.error(['ENOENT', 'ECONNREFUSED'].includes(error.code)
      ? '未找到本工作区的 Supervisor，请先运行 node make.mjs hub-supervisor 并检查 LAODA_DATA_DIR。'
      : error.message);
    process.exitCode = 1;
  }
} else {
  if (command !== 'status' && !Object.hasOwn(signals, command)) throw Error('未知命令');
  const ids = instances();
  const pid = Number(env.LAODA_SUPERVISOR_PID || (ids.length === 1 && ids[0]));
  if (!ids.includes(pid)) throw Error('未找到唯一的信号版 Supervisor，请检查启动方式或指定 LAODA_SUPERVISOR_PID');
  console.log('Supervisor PID:', pid);
  if (command !== 'status') {
    process.kill(pid, signals[command]);
    console.log('已发送', signals[command], '，结果见 Supervisor 终端');
  }
}

async function sendControl(action) {
  const key = fs.readFileSync(keyFile, 'utf8');
  const req = http.request({
    socketPath, method: 'POST', path: '/' + action, agent: false,
    headers: { authorization: key, 'x-workspace': workspace, 'x-supervisor-pid': env.LAODA_SUPERVISOR_PID || '' },
  });
  req.setTimeout(3000, () => req.destroy(Error('Supervisor 请求超时')));
  req.end();
  const [res] = await once(req, 'response');
  res.resume();
  if (res.statusCode !== 200) throw Error('Supervisor 拒绝请求，请检查工作区、数据目录和 LAODA_SUPERVISOR_PID。');
  console.log('Supervisor PID:', res.headers['x-supervisor-pid']);
  if (action !== 'status') console.log('已发送', action, '，结果见 Supervisor 终端');
}

async function listenControl(execute) {
  const key = randomUUID();
  const server = http.createServer((req, res) => {
    const pid = req.headers['x-supervisor-pid'];
    const action = req.url.slice(1);
    if (req.method !== 'POST' || req.headers.authorization !== key || req.headers['x-workspace'] !== workspace ||
        (pid && pid !== String(process.pid)) ||
        (action !== 'status' && !Object.hasOwn(signals, action))) {
      return res.writeHead(403).end();
    }
    res.writeHead(200, { 'x-supervisor-pid': process.pid }).end();
    if (action !== 'status') void execute(action);
  });
  server.listen(socketPath);
  await once(server, 'listening');
  fs.writeFileSync(keyFile, key);
  return () => {
    fs.rmSync(keyFile, { force: true });
    server.close();
  };
}

function instances() {
  // Only target a unique, signal-aware instance owned by this user.
  const rows = execFileSync('ps', ['-ww', '-U', String(process.getuid()), '-o', 'pid=,command='], {encoding:'utf8'});
  return rows.split('\n').flatMap(row => {
    const m = row.match(/^\s*(\d+)\s+(?:\S*\/)?node\s+(\/.*\/supervisor\.mjs) serve-signals\s*$/);
    if (!m || !fs.existsSync(m[2])) return [];
    return fs.realpathSync(m[2]) === import.meta.filename ? [Number(m[1])] : [];
  });
}

function run(program, args = []) {
  const child = spawn(program, args, { cwd: root, stdio: ['ignore', 'inherit', 'inherit'] });
  child.done = new Promise(resolve => {
    child.once('error', e => resolve(e.message));
    child.once('exit', (code, signal) => resolve(signal ?? code));
  });
  return child;
}
async function terminate(child) {
  if (!child?.pid || child.exitCode !== null || child.signalCode !== null) return;
  child.kill('SIGTERM');
  const timer = setTimeout(() => child.kill('SIGKILL'), 8000);
  await child.done;
  clearTimeout(timer);
}
async function requireFreePort() {
  const probe = net.createServer();
  await new Promise((ok, fail) => {
    probe.once('error', fail);
    probe.listen(Number(admin.port || 80), admin.hostname.replace(/[\[\]]/g, ''), () => probe.close(ok));
  });
}
async function serve() {
  if (!windows) {
    process.umask(0o077);
    if (instances().some(pid => pid !== process.pid)) throw Error('本工作区已有 Supervisor');
  }
  await requireFreePort(); // Never take over an independently started hub.
  fs.mkdirSync(bin, {recursive:true});
  if (fs.existsSync(current + '.old')) throw Error('上次切换中断，请先人工检查 bin 下的 .old 文件');
  let hub, cargo, busy = false, closing = false;
  let crashes = [];
  env.LAODA_SUPERVISOR_PID = String(process.pid);
  // Signal listeners alone do not keep Node alive when the hub is down.
  const keepAlive = setInterval(() => {}, 3600000);
  function checkOpen() { if (closing) throw Error('Supervisor 正在退出'); }
  async function build() {
    cargo = run('cargo', ['build', '--locked', '-p', 'laoda-hub', '--bin', 'laoda-hub', '--target-dir', target]);
    const result = await cargo.done;
    cargo = null;
    if (result !== 0) throw Error(`cargo build: ${result}`);
    checkOpen();
    fs.rmSync(next, {force:true});
    fs.copyFileSync(join(target, 'debug', executable), next, fs.constants.COPYFILE_EXCL);
    fs.chmodSync(next, 0o700);
  }
  async function stop() {
    const old = hub;
    hub = null;
    await terminate(old);
  }
  async function start() {
    await requireFreePort();
    checkOpen();
    const child = hub = run(current);
    child.done.then(result => {
      if (hub !== child) return;
      hub = null;
      console.error('中枢退出:', result);
      if (!closing && !busy) recover();
    });
    for (let i = 0; i < 60; i++) {
      await sleep(250);
      checkOpen();
      if (hub !== child) throw Error(`中枢启动失败: ${await child.done}`);
      try {
        const res = await fetch(admin, { signal: AbortSignal.timeout(500), redirect: 'error' });
        await res.body?.cancel();
        if (res.ok && hub === child) return;
      } catch { /* wait until the admin listener is ready */ }
    }
    throw Error('管理页健康检查超时');
  }
  function recover() {
    crashes = crashes.filter(t => Date.now() - t < 60000);
    if (crashes.length >= 3) return console.error('一分钟内重试已达上限，请手动 restart');
    crashes.push(Date.now());
    void execute('restart');
  }
  async function execute(action) {
    if (closing || busy) return console.error('busy:', action);
    busy = true;
    const source = action === 'rollback' ? previous : next;
    const switching = action !== 'restart';
    const hadCurrent = fs.existsSync(current);
    let moved = false, installed = false;
    console.log(action, 'begin');
    try {
      if (action === 'update') await build();
      fs.accessSync(switching ? source : current, fs.constants.X_OK);
      await stop();
      checkOpen();
      if (switching) {
        // Keep the old executable until the new process passes its health check.
        if (hadCurrent) {
          fs.renameSync(current, current + '.old');
          moved = true;
        }
        fs.renameSync(source, current);
        installed = true;
      }
      await start();
      if (moved) fs.renameSync(current + '.old', previous);
      console.log(action, 'ready', hub.pid);
    } catch (error) {
      console.error(action, 'failed:', error.message);
      if (installed || action === 'restart') await stop();
      if (installed) fs.renameSync(current, source);
      if (moved) fs.renameSync(current + '.old', current);
      if (moved && !closing) {
        try { await start(); console.log('restored', hub.pid); }
        catch (err) { console.error(err.message); await stop(); }
      }
    } finally {
      if (action === 'update') fs.rmSync(next, {force:true});
      busy = false;
      if (!closing && !hub && fs.existsSync(current)) setImmediate(() => {
        if (!closing && !busy && !hub) recover();
      });
    }
  }
  async function shutdown() {
    if (closing) return;
    closing = true;
    closeControl?.();
    clearInterval(keepAlive);
    await Promise.all([terminate(cargo), stop()]);
  }
  let closeControl;
  if (windows) {
    closeControl = await listenControl(execute);
  } else {
    for (const [action, signal] of Object.entries(signals)) {
      process.on(signal, () => void execute(action));
    }
  }
  process.on('SIGTERM', shutdown);
  process.on('SIGINT', shutdown);
  console.log('Supervisor PID:', process.pid);
  await execute(fs.existsSync(current) ? 'restart' : 'update');
}
