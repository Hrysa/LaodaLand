import test from 'node:test';
import assert from 'node:assert/strict';
import { spawn, execFileSync } from 'node:child_process';
import { once } from 'node:events';
import * as fs from 'node:fs';
import net from 'node:net';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { pathToFileURL } from 'node:url';
import { setTimeout as sleep } from 'node:timers/promises';

for (const existing of [false, true]) test(`isolated ${existing ? 'upgrade' : 'first start'}, failure, rollback, recovery`, {timeout: 25000}, async t => {
  const tmp = fs.mkdtempSync(join(tmpdir(), 'laoda test-'));
  const entry = join(tmp, 'apps/laoda-hub/supervisor/supervisor.mjs');
  const windows = process.platform === 'win32';
  const exe = windows ? 'laoda-hub.exe' : 'laoda-hub';
  fs.mkdirSync(`${tmp}/apps/laoda-hub/supervisor`, {recursive:true});
  fs.copyFileSync(new URL('./supervisor.mjs', import.meta.url), entry);
  const probe = net.createServer().listen(0, '127.0.0.1');
  await once(probe, 'listening');
  const port = probe.address().port;
  probe.close();
  const env = { ...process.env, LAODA_DATA_DIR:tmp, LAODA_ADMIN_BIND:`127.0.0.1:${port}` };
  // Run both fixtures under Node, including on Windows where scripts aren't executables.
  const preload = join(tmp, 'fixtures.mjs');
  fs.writeFileSync(preload, `
    import cp from 'node:child_process';
    import { syncBuiltinESMExports } from 'node:module';
    import { join } from 'node:path';
    import assert from 'node:assert/strict';
    delete process.env.NODE_OPTIONS;
    process.once('message', () => process.emit('SIGINT'));
    const spawn = cp.spawn;
    cp.spawn = (program, args, options) => {
      if (program !== 'cargo') return spawn(process.execPath, [program], options);
      assert.deepEqual(args, ['build','--locked','-p','laoda-hub','--bin','laoda-hub',
        '--target-dir',join(options.cwd,'target')]);
      return spawn(process.execPath, ['build.cjs'], options);
    };
    syncBuiltinESMExports();
  `);
  fs.writeFileSync(join(tmp, 'build.cjs'), `
    const fs = require('node:fs');
    setTimeout(() => {
      fs.mkdirSync('target/debug', { recursive: true });
      fs.copyFileSync('candidate', 'target/debug/${exe}');
    }, 500);
  `);
  const candidate = `${tmp}/candidate`;
  const good = `require('http').createServer((q,r)=>r.end('ok')).listen(${port},'127.0.0.1');`;
  fs.writeFileSync(candidate, good);
  const bin = `${tmp}/supervisor/bin`;
  const stale = good + '\n// stale';
  if (existing) {
    fs.mkdirSync(bin, {recursive:true});
    fs.writeFileSync(join(bin,exe), stale, {mode:0o700});
  }
  const daemon = spawn(process.execPath,[entry,'serve-signals'],{
    env: { ...env, NODE_OPTIONS: '--import=' + pathToFileURL(preload) },
    stdio: ['ignore','pipe','pipe','ipc'],
  });
  t.after(async () => {
    if (daemon.connected) { const done = once(daemon,'exit'); daemon.send('stop'); await done; }
    fs.rmSync(tmp,{force:true,recursive:true});
  });
  let logs = '';
  for (const stream of [daemon.stdout, daemon.stderr]) stream.on('data', data => logs += data);
  async function waitFor(text) {
    for (let i=0; i<100; i++) {
      if (logs.includes(text)) return logs;
      await sleep(50);
    }
    assert.fail(`waiting for ${text}: ${logs}`);
  }
  env.LAODA_SUPERVISOR_PID = String(daemon.pid);
  function cli(action) {
    logs = '';
    return execFileSync(process.execPath,[entry,action],{env,encoding:'utf8'});
  }
  const first = Number((await waitFor('update ready')).match(/ready (\d+)/)[1]);
  assert.equal(fs.readFileSync(join(bin,exe),'utf8'),good);
  if (existing) assert.equal(fs.readFileSync(join(bin,exe + '.prev'),'utf8'),stale);
  assert.ok(cli('status').includes(String(daemon.pid)));
  assert.throws(() => execFileSync(process.execPath, [entry, 'restart'], {
    env: { ...env, LAODA_SUPERVISOR_PID: '0' }, stdio: 'pipe',
  }));
  fs.unlinkSync(candidate);
  cli('update');
  await waitFor('update begin');
  cli('restart');
  await waitFor('busy: restart');
  await waitFor('update failed');
  process.kill(first, 0);
  fs.writeFileSync(candidate,'process.exit(42)');
  cli('update');
  await waitFor('restored');
  const second = good + '\n// v2';
  fs.writeFileSync(candidate,second);
  cli('update');
  await waitFor('update ready');
  assert.equal(fs.readFileSync(join(bin,exe),'utf8'),second);
  cli('rollback');
  await waitFor('rollback ready');
  assert.equal(fs.readFileSync(join(bin,exe),'utf8'),good);
  assert.equal(fs.readFileSync(join(bin,exe + '.prev'),'utf8'),second);
  cli('restart');
  const pid = Number((await waitFor('restart ready')).match(/ready (\d+)/)[1]);
  logs = '';
  process.kill(pid,'SIGKILL');
  await waitFor('restart ready');
  assert.deepEqual(fs.readdirSync(`${tmp}/supervisor`).sort(), windows ? ['bin','control.key'] : ['bin']);
  assert.deepEqual(fs.readdirSync(bin).sort(),[exe,exe + '.prev']);
});
