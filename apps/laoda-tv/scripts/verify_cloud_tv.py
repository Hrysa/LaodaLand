#!/usr/bin/env python3
"""Cloud UI smoke test; never stores login tokens, cookies or private directory names."""
import json, re, subprocess, time, xml.etree.ElementTree as ET
from pathlib import Path
ROOT = Path(__file__).resolve().parents[1]
ADB = '/Users/valhsu/Library/Android/sdk/platform-tools/adb'
SERIAL = '192.168.100.12:5555'
PACKAGE = 'com.ts.launcher'
OUT = ROOT / 'docs/validation'

def adb(*args, binary=False):
    result = subprocess.run([ADB, '-s', SERIAL, *args], capture_output=True, timeout=45, check=True)
    return result.stdout if binary else result.stdout.decode()

def tree():
    adb('shell', 'uiautomator', 'dump', '--compressed', '/data/local/tmp/cloud-test.xml')
    return ET.fromstring(adb('exec-out', 'cat', '/data/local/tmp/cloud-test.xml'))

def node(root, **attrs):
    return next((n for n in root.iter('node') if all(n.get(k)==v for k,v in attrs.items())), None)

def click(n):
    assert n is not None, 'Expected control missing'
    coords = list(map(int, re.findall(r'\d+', n.get('bounds'))))
    adb('shell', 'input', 'tap', str((coords[0]+coords[2])//2), str((coords[1]+coords[3])//2))
    if n.get('focused') != 'true': adb('shell', 'input', 'keyevent', '23')

def key(*keys): adb('shell', 'input', 'keyevent', *map(str, keys))
def has(root, text): return node(root, text=text) is not None

def main():
    version = json.loads((ROOT/'app/build/outputs/apk/release/output-metadata.json').read_text())['elements'][0]['versionName']
    report = {'version':version, 'checks':{}, 'private_data_recorded':False}
    before = adb('shell', 'dumpsys', 'package', 'preferred-xml')
    assert 'Success' in adb('install', '-r', str(ROOT/'dist/laoda-launcher.apk'))
    report['checks']['manual_default_preserved'] = before == adb('shell', 'dumpsys', 'package', 'preferred-xml')
    assert report['checks']['manual_default_preserved']
    assert 'Success' in adb('shell','cmd','package','compile','-m','speed','-f', PACKAGE)
    adb('shell','am','start','-W','-a','android.intent.action.MAIN','-c','android.intent.category.HOME','-n', PACKAGE+'/com.laoda.launcher.HomeActivity')
    key(19,22,22,22,22,23)
    root=tree()
    tab=node(root, **{'resource-id':PACKAGE+':id/cloud_tab'})
    assert tab is not None and tab.get('focused')=='true'
    report['checks']['fifth_tab_confirm_keeps_focus']=True
    assert has(root,'＋ 添加网盘账号')
    report['checks']['account_root']=True
    (OUT/'cloud-root.png').write_bytes(adb('exec-out','screencap','-p',binary=True))
    key(20,23)
    root=tree();assert has(root,'夸克网盘 · 扫码登录')
    report['checks']['quark_provider_choice']=True
    click(node(root,text='夸克网盘 · 扫码登录'))
    time.sleep(3)
    root=tree()
    assert has(root,'使用夸克 App 扫码，并在手机上确认登录'), 'QR request did not complete'
    assert node(root, **{'content-desc':'夸克登录二维码'}) is not None
    report['checks']['live_qr_created']=True
    click(node(root,text='刷新二维码'))
    time.sleep(2)
    root=tree();assert has(root,'使用夸克 App 扫码，并在手机上确认登录')
    report['checks']['qr_refresh']=True
    click(node(root,text='取消'))
    root=tree();assert has(root,'＋ 添加网盘账号')
    report['checks']['qr_cancel_returns_to_accounts']=True
    assert before == adb('shell','dumpsys','package','preferred-xml')
    OUT.mkdir(parents=True,exist_ok=True)
    (OUT/'cloud-smoke.json').write_text(json.dumps(report,ensure_ascii=False,indent=2)+'\n')
    print(json.dumps(report,ensure_ascii=False))
if __name__ == '__main__': main()
