#!/usr/bin/env bash
set -euo pipefail
PROJECT_ROOT="$(cd "$(dirname "$0")" && pwd)"
if [[ -z "${JAVA_HOME:-}" && -x /opt/homebrew/opt/openjdk@17/bin/java ]]; then
    export JAVA_HOME=/opt/homebrew/opt/openjdk@17
fi
export GRADLE_USER_HOME="${GRADLE_USER_HOME:-$PROJECT_ROOT/.gradle-user}"
export ANDROID_HOME="${ANDROID_HOME:-$HOME/Library/Android/sdk}"
"$PROJECT_ROOT/gradlew" -p "$PROJECT_ROOT" :app:assembleRelease "$@"
python3 - "$PROJECT_ROOT" <<'PY'
import hashlib, json, os, re, shutil, subprocess, sys
from pathlib import Path
root = Path(sys.argv[1])
output = root/'app/build/outputs/apk/release'
metadata = json.loads((output/'output-metadata.json').read_text())
package = metadata['applicationId']
target = 'xiaomi' if package == 'com.ts.launcher' else 'standard'
element = metadata['elements'][0]
name = f"laoda-launcher{'-xiaomi' if target=='xiaomi' else ''}-{element['versionName']}"
dist = root/'dist'; dist.mkdir(exist_ok=True)
apk = dist/f'{name}.apk'
shutil.copy2(output/element['outputFile'], apk)
shutil.copy2(apk, dist/'laoda-launcher.apk')
info = {'file': apk.name, 'target': target, 'applicationId': package, 'bytes': apk.stat().st_size, 'sha256': hashlib.sha256(apk.read_bytes()).hexdigest()}
for filename in (f'{name}.json', 'apk-info.json'):
    (dist/filename).write_text(json.dumps(info, indent=2)+'\n')
(dist/f'{name}.apk.sha256').write_text(f"{info['sha256']}  {apk.name}\n")
print(f"APK: {apk} ({info['bytes']} bytes)", flush=True)

if target == 'xiaomi' and os.environ.get('LAODA_INSTALL_TV', '1') != '0':
    serial = os.environ.get('ADB_SERIAL') or '192.168.100.12:5555'
    sdk_adb = Path(os.environ['ANDROID_HOME']) / 'platform-tools' / 'adb'
    adb = str(sdk_adb) if sdk_adb.is_file() else shutil.which('adb')
    if not adb:
        sys.exit('APK 已打包，但找不到 adb，未能安装到电视。')
    device = [adb, '-s', serial]

    def is_connected():
        state = subprocess.run(device + ['get-state'], capture_output=True, text=True, timeout=10)
        return state.returncode == 0 and state.stdout.strip() == 'device'

    try:
        connected = is_connected()
        if not connected and ':' in serial:
            subprocess.run([adb, 'connect', serial], check=False, timeout=15)
            connected = is_connected()
        if not connected:
            sys.exit(f'APK 已打包，但电视 {serial} 未连接，未能安装。')
        subprocess.run(device + ['install', '-r', str(apk)], check=True, timeout=120)
        installed = subprocess.check_output(device + ['shell', 'dumpsys', 'package', package], text=True, timeout=15)
    except (OSError, subprocess.SubprocessError) as error:
        sys.exit(f'APK 已打包，但安装或版本核对失败：{error}')

    version_name = re.search(r'^\s+versionName=(\S+)', installed, re.MULTILINE)
    version_code = re.search(r'^\s+versionCode=(\d+)', installed, re.MULTILINE)
    if (not version_name or version_name[1] != element['versionName'] or
            not version_code or int(version_code[1]) != element['versionCode']):
        sys.exit(f'电视 {serial} 的已安装版本与本次 APK 不一致。')
    print(f'已安装到小米电视 {serial}：{version_name[1]}（{version_code[1]}）')
PY
