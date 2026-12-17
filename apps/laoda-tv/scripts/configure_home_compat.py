#!/usr/bin/env python3
"""Enable/disable only this launcher's scoped accessibility service via ADB."""
import argparse, json, os, subprocess
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
SERVICE = 'com.laoda.launcher/com.laoda.launcher.HomeGuardService'
SHORT_SERVICE = 'com.laoda.launcher/.HomeGuardService'
ADB = str(Path(os.environ.get('ANDROID_HOME', str(Path.home()/'Library/Android/sdk')))/'platform-tools/adb')
SERIAL = os.environ.get('ADB_SERIAL', '192.168.100.12:5555')

def adb(*args):
    result = subprocess.run([ADB, '-s', SERIAL, *args], capture_output=True, text=True, timeout=30)
    if result.returncode:
        raise RuntimeError(result.stdout + result.stderr)
    return result.stdout.strip()

def configure(enable):
    before = adb('shell', 'settings', 'get', 'secure', 'enabled_accessibility_services')
    services = [] if before in ('', 'null') else before.split(':')
    services = [s for s in services if s not in (SERVICE, SHORT_SERVICE)]
    if enable: services.append(SERVICE)
    if services:
        adb('shell', 'settings', 'put', 'secure', 'enabled_accessibility_services', ':'.join(services))
    else:
        adb('shell', 'settings', 'delete', 'secure', 'enabled_accessibility_services')
    if services:
        adb('shell', 'settings', 'put', 'secure', 'accessibility_enabled', '1')
    else:
        adb('shell', 'settings', 'put', 'secure', 'accessibility_enabled', '0')
    after = adb('shell', 'settings', 'get', 'secure', 'enabled_accessibility_services')
    report = {'enabled': enable, 'services_before': before, 'services_after': after}
    output = ROOT/'docs/validation/home-compat-configuration.json'
    output.parent.mkdir(parents=True, exist_ok=True)
    output.write_text(json.dumps(report, ensure_ascii=False, indent=2)+'\n')
    print(json.dumps(report, ensure_ascii=False, indent=2))

if __name__ == '__main__':
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--disable', action='store_true')
    configure(not parser.parse_args().disable)
