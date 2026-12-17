#!/usr/bin/env python3
"""Test Xiaomi native Home routing without replacing manual Home confirmation.

No root, data clearing, uninstallation, or accessibility permission changes.
Legacy --configure-home/--disable-stock modes explicitly change configuration
and roll back to stock on failure. Ordinary checks preserve Home preferences.
"""
import argparse, json, os, re, subprocess, time
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
OUT = ROOT/'docs/validation'
ADB = str(Path(os.environ.get('ANDROID_HOME', str(Path.home()/'Library/Android/sdk')))/'platform-tools/adb')
SERIAL = os.environ.get('ADB_SERIAL', '192.168.100.12:5555')
PACKAGE = 'com.ts.launcher'
COMPONENT = PACKAGE+'/com.laoda.launcher.HomeActivity'
STOCK = 'com.mitv.tvhome'
STOCK_HOME = STOCK+'/.MainActivityUserMode'

def adb(*args, binary=False):
    result = subprocess.run([ADB, '-s', SERIAL, *args], capture_output=True, timeout=40)
    if result.returncode:
        raise RuntimeError(f'{args}: '+(result.stdout+result.stderr).decode('utf-8', 'replace'))
    return result.stdout if binary else result.stdout.decode('utf-8', 'replace').strip()

def resolve():
    return adb('shell','cmd','package','resolve-activity','--brief','-a','android.intent.action.MAIN','-c','android.intent.category.HOME')

def foreground():
    return next((line.strip() for line in adb('shell','dumpsys','window','windows').splitlines() if 'mCurrentFocus=' in line),'')

def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--installed', action='store_true', help='Use the already-installed test APK from this project')
    parser.add_argument('--configure-home', action='store_true', help='Legacy diagnostic only: replace manual preference using the shell command')
    parser.add_argument('--disable-stock', action='store_true')
    args = parser.parse_args()
    stage = 2 if args.disable_stock else 1
    report = {'package': PACKAGE, 'accessibility_used': False, 'stock_package_disabled': False}
    passed = False
    disabled_attempted = False
    configuration_changed = False
    try:
        installed = adb('shell','pm','list','packages',PACKAGE)
        if args.installed:
            assert 'package:'+PACKAGE in installed, 'Test APK is not installed'
        else:
            assert not installed, 'Refuse to overwrite an existing package'
            report['install'] = adb('install',str(ROOT/'dist/laoda-launcher.apk'))
            assert 'Success' in report['install'], report['install']
        report['explicit_start'] = adb('shell','am','start','-W','-n',COMPONENT)
        assert 'Status: ok' in report['explicit_start'], report['explicit_start']
        if args.configure_home or args.disable_stock:
            configuration_changed = True
            report['set_home'] = adb('shell','cmd','package','set-home-activity','--user','0',COMPONENT)
        report['resolved_before_disable'] = resolve()
        print('HOME:',report['resolved_before_disable'],flush=True)
        if args.disable_stock:
            assert PACKAGE+'/' in report['resolved_before_disable'] or 'ResolverActivity' in report['resolved_before_disable'], 'Target not accepted by HOME resolver; do not disable stock'
            stock_dump = adb('shell','dumpsys','package',STOCK)
            state = re.search(r'User 0:.*?enabled=(\d+)',stock_dump)
            assert state and state.group(1)=='0', 'Unexpected stock enabled state; stop before changing it'
            report['recovery_precheck'] = adb('shell','pm','default-state','--user','0',STOCK)
            assert 'default' in report['recovery_precheck'], report['recovery_precheck']
            disabled_attempted = True
            report['disable_stock'] = adb('shell','pm','disable-user','--user','0',STOCK)
            assert 'disabled-user' in report['disable_stock'], report['disable_stock']
            report['stock_package_disabled'] = True
            report['set_home_after_disable'] = adb('shell','cmd','package','set-home-activity','--user','0',COMPONENT)
        report['resolved'] = resolve()
        report['preferred'] = adb('shell','dumpsys','package','preferred-xml')
        assert PACKAGE+'/' in report['resolved'], 'Native HOME is not yet resolved to the target'
        report['aot_compile'] = adb('shell','cmd','package','compile','-m','speed','-f',PACKAGE)
        report['tests'] = []
        origins = ['com.laoda.kuaipao/com.xx.blbl.ui.MainActivity','com.android.tv.settings/.MainSettings','com.xiaomi.eetv.litehome/.Launcher']
        for origin in origins:
            started = adb('shell','am','start','-W','-n',origin)
            assert 'Status: ok' in started, started
            adb('shell','input','keyevent','3')
            time.sleep(1)
            first = foreground()
            time.sleep(3)
            settled = foreground()
            test = {'origin':origin,'after_1s':first,'after_4s':settled,'passed':PACKAGE+'/' in first and PACKAGE+'/' in settled}
            report['tests'].append(test)
            print(json.dumps(test,ensure_ascii=False),flush=True)
            assert test['passed'], 'Actual HOME key did not stay on target'
        report['passed'] = passed = True
        (OUT/'xiaomi-native-home.png').write_bytes(adb('exec-out','screencap','-p',binary=True))
    except Exception as failure:
        report['error'] = str(failure)
        report['passed'] = False
    finally:
        if not passed and configuration_changed:
            if disabled_attempted:
                report['restore_stock'] = adb('shell','pm','default-state','--user','0',STOCK)
            report['restore_home'] = adb('shell','cmd','package','set-home-activity','--user','0',STOCK_HOME)
            adb('shell','input','keyevent','3')
        (OUT/f'xiaomi-native-home-stage{stage}.json').write_text(json.dumps(report,ensure_ascii=False,indent=2)+'\n')
        print(json.dumps(report,ensure_ascii=False,indent=2),flush=True)

if __name__=='__main__': main()
