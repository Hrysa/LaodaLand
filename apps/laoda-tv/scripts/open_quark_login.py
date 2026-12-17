#!/usr/bin/env python3
"""Open the native Quark QR screen. Only prints readiness, never QR data or credentials."""
import time
from verify_cloud_tv import adb, tree, node, click, key, has, PACKAGE

def main():
    adb('shell','am','start','-W','-a','android.intent.action.MAIN','-c','android.intent.category.HOME','-n',PACKAGE+'/com.laoda.launcher.HomeActivity')
    key(19,22,22,22,22,23,20,23)
    root=tree()
    click(node(root,text='夸克网盘 · 扫码登录'))
    time.sleep(2)
    root=tree()
    assert has(root,'使用夸克 App 扫码，并在手机上确认登录'), 'Quark QR screen not ready'
    print('quark_qr_ready=true')
    adb('shell','rm','-f','/data/local/tmp/cloud-test.xml')
if __name__=='__main__':main()
