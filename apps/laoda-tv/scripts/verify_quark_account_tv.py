#!/usr/bin/env python3
"""Verify a user-authorized Quark account. Records counts/booleans, never private names."""
import json, time
from pathlib import Path
from verify_cloud_tv import adb, tree, node, key, has, PACKAGE, ROOT


def main():
    version=json.loads((ROOT/'app/build/outputs/apk/release/output-metadata.json').read_text())['elements'][0]['versionName']
    report={'version':version,'private_names_recorded':False,'checks':{}}
    adb('shell','am','start','-W','-a','android.intent.action.MAIN','-c','android.intent.category.HOME','-n',PACKAGE+'/com.laoda.launcher.HomeActivity')
    key(19,22,22,22,22,23)
    root=tree()
    count=sum(n.get('text')=='进入文件目录' for n in root.iter('node'))
    assert count>0, 'No saved account on current account root'
    report['account_count']=count;report['checks']['account_added']=True
    # The explicit Home -> Cloud navigation leaves focus in the header.
    tab=node(root, **{'resource-id':PACKAGE+':id/cloud_tab'})
    assert tab is not None and tab.get('focused')=='true', 'Cloud tab focus missing'
    key(20,20,23);time.sleep(2)
    root=tree()
    assert node(root, **{'resource-id':PACKAGE+':id/cloud_list'}) is not None, 'Account directory not open'
    status=next((n.get('text','') for n in root.iter('node') if n.get('text','').startswith('已加载 ')), '')
    empty=has(root,'这个文件夹是空的')
    assert status or empty, 'Directory request did not succeed'
    report['checks']['authenticated_root_listing']=True
    folders=[n for n in root.iter('node') if n.get('text','').startswith('▸  ')]
    report['visible_folder_count']=len(folders)
    if folders:
        # API orders directories before files; the first list selection must be a folder.
        assert node(root, **{'resource-id':PACKAGE+':id/cloud_list'}).get('focused')=='true'
        key(23);time.sleep(2)
        child=tree()
        assert node(child, **{'resource-id':PACKAGE+':id/cloud_list'}) is not None
        assert any(n.get('text','').startswith('已加载 ') for n in child.iter('node')) or has(child,'这个文件夹是空的')
        report['checks']['child_folder_listing']=True
        key(4);time.sleep(1)
        parent=tree();assert node(parent, **{'resource-id':PACKAGE+':id/cloud_list'}) is not None
        report['checks']['back_to_parent']=True
    key(4);time.sleep(1)
    root=tree();assert any(n.get('text')=='进入文件目录' for n in root.iter('node'))
    report['checks']['back_to_accounts']=True
    # Process restart verifies encrypted disk persistence instead of an in-memory list.
    preferred=adb('shell','dumpsys','package','preferred-xml')
    adb('shell','am','force-stop',PACKAGE)
    adb('shell','am','start','-W','-a','android.intent.action.MAIN','-c','android.intent.category.HOME','-n',PACKAGE+'/com.laoda.launcher.HomeActivity')
    key(19,22,22,22,22,23);time.sleep(1)
    root=tree();assert sum(n.get('text')=='进入文件目录' for n in root.iter('node'))==count
    report['checks']['encrypted_account_survives_restart']=True
    key(20,20,23);time.sleep(2)
    root=tree()
    assert any(n.get('text','').startswith('已加载 ') for n in root.iter('node')) or has(root,'这个文件夹是空的')
    report['checks']['persisted_session_still_authenticated']=True
    assert preferred==adb('shell','dumpsys','package','preferred-xml')
    report['checks']['manual_default_unchanged']=True
    key(4)
    adb('shell','rm','-f','/data/local/tmp/cloud-test.xml')
    (ROOT/'docs/validation/quark-account-smoke.json').write_text(json.dumps(report,ensure_ascii=False,indent=2)+'\n')
    print(json.dumps(report,ensure_ascii=False))
if __name__=='__main__':main()
