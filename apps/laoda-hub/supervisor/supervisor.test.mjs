import test from 'node:test';
import assert from 'node:assert/strict';
import { spawn, execFileSync } from 'node:child_process';
import { once } from 'node:events';
import * as fs from 'node:fs';
import net from 'node:net';
import { setTimeout as sleep } from 'node:timers/promises';

test('isolated update, failure, rollback, recovery', {timeout: 25000}, async t => {
  const tmp = fs.mkdtempSync('/tmp/laoda-test-');
  const entry = `${tmp}/apps/laoda-hub/supervisor/supervisor.mjs`;
  fs.mkdirSync(`${tmp}/apps/laoda-hub/supervisor`, {recursive:true});
  fs.copyFileSync(new URL('./supervisor.mjs', import.meta.url), entry);
  const probe = net.createServer().listen(0, '127.0.0.1');
  await once(probe, 'listening');
  const port = probe.address().port;
  probe.close();
  const env = { ...process.env, LAODA_DATA_DIR:tmp, LAODA_ADMIN_BIND:`127.0.0.1:${port}`, PATH:`${tmp}:${process.env.PATH}` };
  fs.writeFileSync(`${tmp}/cargo`, `#!/bin/sh
set -eu
sleep 0.3
test -f candidate
test "$*" = "build --locked -p laoda-hub --bin laoda-hub --target-dir $PWD/target"
mkdir -p target/debug
cp candidate target/debug/laoda-hub
`, { mode:0o700 });
  const candidate = `${tmp}/candidate`;
  const good = `#!/usr/bin/env node\nrequire('http').createServer((q,r)=>r.end('ok')).listen(${port},'127.0.0.1');`;
  fs.writeFileSync(candidate, good);
  const daemon = spawn(process.execPath,[entry,'serve-signals'],{env});
  t.after(async () => {
    if (daemon.exitCode === null && !daemon.signalCode) { const done = once(daemon,'exit'); daemon.kill(); await done; }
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
    execFileSync(process.execPath,[entry,action],{env});
  }
  const bin = `${tmp}/supervisor/bin`;
  const first = Number((await waitFor('update ready')).match(/ready (\d+)/)[1]);
  fs.unlinkSync(candidate);
  cli('update');
  await waitFor('update begin');
  daemon.kill('SIGHUP');
  await waitFor('busy: restart');
  await waitFor('update failed');
  process.kill(first, 0);
  fs.writeFileSync(candidate,'#!/bin/sh\nexit 42\n');
  cli('update');
  await waitFor('restored');
  const second = good + '\n// v2';
  fs.writeFileSync(candidate,second);
  cli('update');
  await waitFor('update ready');
  assert.equal(fs.readFileSync(`${bin}/laoda-hub`,'utf8'),second);
  cli('rollback');
  await waitFor('rollback ready');
  assert.equal(fs.readFileSync(`${bin}/laoda-hub`,'utf8'),good);
  assert.equal(fs.readFileSync(`${bin}/laoda-hub.prev`,'utf8'),second);
  cli('restart');
  const pid = Number((await waitFor('restart ready')).match(/ready (\d+)/)[1]);
  logs = '';
  process.kill(pid,'SIGKILL');
  await waitFor('restart ready');
  assert.deepEqual(fs.readdirSync(`${tmp}/supervisor`),['bin']);
  assert.deepEqual(fs.readdirSync(bin).sort(),['laoda-hub','laoda-hub.prev']);
});
