import { spawnSync } from 'node:child_process';

const result = spawnSync('make', process.argv.slice(2), {
  cwd: import.meta.dirname,
  stdio: 'inherit',
});
if (result.error) {
  console.error(result.error.message);
  process.exitCode = 1;
} else if (result.signal) {
  process.kill(process.pid, result.signal);
} else {
  process.exitCode = result.status;
}
