import { spawnSync } from 'node:child_process';
import { createHash } from 'node:crypto';
import { copyFileSync, existsSync, mkdirSync, readFileSync, writeFileSync } from 'node:fs';
import { homedir } from 'node:os';
import { join } from 'node:path';

const root = import.meta.dirname;
const windows = process.platform === 'win32';
const supervisor = join(root, 'apps/laoda-hub/supervisor/supervisor.mjs');
const tv = join(root, 'apps/laoda-tv');
const args = process.argv.slice(2);
const dryRun = args.includes('-n') || args.includes('--dry-run');

function run(program, argv, cwd = root, env = process.env) {
  if (dryRun) {
    console.log([program, ...argv].map(s => /\s/.test(s) ? `"${s}"` : s).join(' '));
    return;
  }
  const result = spawnSync(program, argv, { cwd, env, stdio: 'inherit' });
  if (result.error?.code === 'ENOENT') throw Error(`找不到 ${program}，请检查安装和 PATH。`);
  if (result.error) throw result.error;
  if (result.signal) process.kill(process.pid, result.signal);
  if (result.status !== 0) process.exit(result.status ?? 1);
}

function hub() {
  const env = { ...process.env };
  env.MIOT_PROFILE ||= 'xiaomi_home';
  run('cargo', ['run', '--locked', '-p', 'laoda-hub'], root, env);
}

function tvTest() {
  const env = { ...process.env, LAODA_INSTALL_TV: '0' };
  env.GRADLE_USER_HOME ||= join(tv, '.gradle-user');
  if (process.platform === 'darwin') {
    const jdk = '/opt/homebrew/opt/openjdk@17';
    if (existsSync(join(jdk, 'bin/java'))) env.JAVA_HOME ||= jdk;
    env.ANDROID_HOME ||= env.ANDROID_SDK_ROOT || join(homedir(), 'Library/Android/sdk');
  } else if (windows && env.LOCALAPPDATA) {
    env.ANDROID_HOME ||= env.ANDROID_SDK_ROOT || join(env.LOCALAPPDATA, 'Android/Sdk');
  }
  const java = env.JAVA_HOME ? join(env.JAVA_HOME, windows ? 'bin/java.exe' : 'bin/java') : 'java';
  run(java, ['-Dfile.encoding=UTF-8', '-jar', 'gradle/wrapper/gradle-wrapper.jar',
    ':app:assembleRelease', ':app:testDebugUnitTest', ':app:lintRelease'], tv, env);
  if (dryRun) return;

  // Keep the same release files as build.sh, without invoking Python or adb.
  const output = join(tv, 'app/build/outputs/apk/release');
  const { applicationId, elements } = JSON.parse(readFileSync(join(output, 'output-metadata.json'), 'utf8'));
  const target = applicationId === 'com.ts.launcher' ? 'xiaomi' : 'standard';
  const name = `laoda-launcher${target === 'xiaomi' ? '-xiaomi' : ''}-${elements[0].versionName}`;
  const file = name + '.apk';
  const dist = join(tv, 'dist');
  mkdirSync(dist, { recursive: true });
  const apk = join(dist, file);
  copyFileSync(join(output, elements[0].outputFile), apk);
  copyFileSync(apk, join(dist, 'laoda-launcher.apk'));
  const data = readFileSync(apk);
  const sha256 = createHash('sha256').update(data).digest('hex');
  const info = { file, target, applicationId, bytes: data.length, sha256 };
  for (const filename of [name + '.json', 'apk-info.json']) {
    writeFileSync(join(dist, filename), JSON.stringify(info, null, 2) + '\n');
  }
  writeFileSync(apk + '.sha256', `${sha256}  ${file}\n`);
  console.log(`APK: ${apk} (${data.length} bytes)`);
}

const tasks = {
  hub,
  'hub-release': () => run('cargo', ['build', '--release', '-p', 'laoda-hub']),
  'gateway-release': () => run('cargo', ['build', '--release', '--locked', '-p', 'laoda-gateway-server']),
  'hub-supervisor': () => {
    // Keep the shell's foreground PID alive through Supervisor shutdown on Ctrl+C.
    if (!dryRun && !windows && names.length === 1 && process.execve) {
      process.chdir(root);
      process.execve(process.execPath, [process.execPath, supervisor, 'serve-signals'], process.env);
    }
    run(process.execPath, [supervisor, 'serve-signals']);
  },
  'hub-status': () => run(process.execPath, [supervisor, 'status']),
  'hub-update': () => run(process.execPath, [supervisor, 'update']),
  'hub-restart': () => run(process.execPath, [supervisor, 'restart']),
  'hub-rollback': () => run(process.execPath, [supervisor, 'rollback']),
  'rust-test': () => run('cargo', ['test', '--workspace', '--locked']),
  'ios-core-test': () => run('swift', ['test', '--package-path', 'apps/laoda-kuaipao-ios/Core']),
  'ios-state-test': () => run('swift', ['test', '--package-path', 'apps/laoda-kuaipao-ios']),
  'tv-test': tvTest,
  test() {
    tasks['rust-test']();
    if (windows) {
      console.log('Windows 跳过 iOS 测试，请在 macOS 运行 node make.mjs ios-core-test ios-state-test。');
      return;
    }
    tasks['ios-core-test']();
    tasks['ios-state-test']();
  },
};

const names = args.filter(arg => arg !== '-n' && arg !== '--dry-run');
if (names.length === 0) names.push('hub');
if (names.some(name => ['help', '--help', '-h'].includes(name))) {
  console.log('用法：node make.mjs [-n|--dry-run] [任务 ...]（默认 hub）');
  console.log('可用任务：', Object.keys(tasks).join(' '));
} else {
  try {
    for (const name of names) {
      if (!Object.hasOwn(tasks, name)) throw Error(`未知任务 ${name}，运行 node make.mjs --help 查看可用任务。`);
    }
    for (const name of names) tasks[name]();
  } catch (error) {
    console.error(error.message);
    process.exitCode = 1;
  }
}
