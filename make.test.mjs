import test from 'node:test';
import assert from 'node:assert/strict';
import { spawnSync } from 'node:child_process';
import * as fs from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { createHash } from 'node:crypto';
import { pathToFileURL } from 'node:url';

function fixture(t) {
  const root = fs.mkdtempSync(join(tmpdir(), 'laoda 测试 '));
  t.after(() => fs.rmSync(root, { recursive: true, force: true }));
  const entry = join(root, 'make.mjs');
  fs.copyFileSync(new URL('./make.mjs', import.meta.url), entry);
  const preload = join(root, 'mock.mjs');
  fs.writeFileSync(preload, `
    import cp from 'node:child_process';
    import { syncBuiltinESMExports } from 'node:module';
    cp.spawnSync = (program, args, { cwd, env, shell }) => {
      const { MIOT_PROFILE, LAODA_BIND, LAODA_INSTALL_TV } = env;
      console.log(JSON.stringify({program, args, cwd, shell, MIOT_PROFILE, LAODA_BIND, LAODA_INSTALL_TV}));
      return { status: Number(process.env.MOCK_STATUS || 0) };
    };
    syncBuiltinESMExports();
  `);
  function run(args, env = {}) {
    const result = spawnSync(process.execPath, ['--import', pathToFileURL(preload).href, entry, ...args], {
      cwd: tmpdir(), encoding: 'utf8', env: { ...process.env, MIOT_PROFILE: '', LAODA_BIND: '', LAODA_INSTALL_TV: '0', ...env },
    });
    assert.ifError(result.error);
    const calls = result.stdout.split(/\r?\n/).filter(line => line.startsWith('{')).map(line => JSON.parse(line));
    return { ...result, calls };
  }
  return { root: fs.realpathSync(root), run };
}

test('hub defaults, explicit overrides and working directory', t => {
  const { root, run } = fixture(t);
  const result = run([]);
  assert.equal(result.status, 0, result.stderr);
  assert.deepEqual(result.calls, [{
    program: 'cargo', args: ['run', '--locked', '-p', 'laoda-hub'], cwd: root,
    MIOT_PROFILE: 'xiaomi_home', LAODA_BIND: '', LAODA_INSTALL_TV: '0',
  }]);
  const [hub] = run(['hub'], { MIOT_PROFILE: 'custom', LAODA_BIND: '127.0.0.1:1234' }).calls;
  assert.equal(hub.MIOT_PROFILE, 'custom');
  assert.equal(hub.LAODA_BIND, '127.0.0.1:1234');
});

test('validate before running, dry run, stop on failure and preserve exit code', t => {
  const { run } = fixture(t);
  const invalid = run(['hub-update', 'constructor']);
  assert.notEqual(invalid.status, 0);
  assert.deepEqual(invalid.calls, []);
  const preview = run(['-n', 'gateway-release', 'hub-status']);
  assert.equal(preview.status, 0);
  assert.match(preview.stdout, /laoda-gateway-server[\s\S]*supervisor\.mjs"? status/);
  assert.doesNotMatch(preview.stdout, /laoda-gateway-client/);
  assert.deepEqual(preview.calls, []);
  const failed = run(['hub-release', 'hub-update'], { MOCK_STATUS: '27' });
  assert.equal(failed.status, 27);
  assert.equal(failed.calls.length, 1);
});

test('test runs the workspace suite and platform-specific Swift tests', t => {
  const { run } = fixture(t);
  const { calls, status } = run(['test']);
  assert.equal(status, 0);
  assert.deepEqual(calls[0].args, ['test', '--workspace', '--locked']);
  assert.deepEqual(calls.slice(1).map(call => call.program), process.platform === 'win32' ? [] : ['swift', 'swift']);
});

test('tv-test packages APK metadata and checksums without installing', t => {
  const { root, run } = fixture(t);
  const tv = join(root, 'apps/laoda-tv');
  const output = join(tv, 'app/build/outputs/apk/release');
  fs.mkdirSync(output, { recursive: true });
  fs.writeFileSync(join(output, 'app.apk'), 'fixture');
  fs.writeFileSync(join(output, 'output-metadata.json'), JSON.stringify({
    applicationId: 'com.ts.launcher', elements: [{ versionName: '1.2', outputFile: 'app.apk' }],
  }));
  const result = run(['tv-test'], { LAODA_INSTALL_TV: '1' });
  assert.equal(result.status, 0, result.stderr);
  assert.equal(result.calls.length, 1);
  const [java] = result.calls;
  assert.equal(java.cwd, tv);
  assert.equal(java.LAODA_INSTALL_TV, '0');
  assert.deepEqual(java.args.slice(-3), [':app:assembleRelease', ':app:testDebugUnitTest', ':app:lintRelease']);
  const read = name => fs.readFileSync(join(tv, 'dist', name), 'utf8');
  const file = 'laoda-launcher-xiaomi-1.2.apk';
  const sha256 = createHash('sha256').update('fixture').digest('hex');
  assert.equal(read('laoda-launcher.apk'), 'fixture');
  assert.equal(read(file + '.sha256'), sha256 + '  ' + file + '\n');
  assert.deepEqual(JSON.parse(read('apk-info.json')), { file, target: 'xiaomi', applicationId: 'com.ts.launcher', bytes: 7, sha256 });
});
