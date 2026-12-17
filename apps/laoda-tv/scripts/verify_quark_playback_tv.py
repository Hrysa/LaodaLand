#!/usr/bin/env python3
"""Play first available Quark video; report only decoder/status metadata, never filenames or URLs."""
import json,re,sys,time
from pathlib import Path
from verify_cloud_tv import adb,tree,node,key,has,click,PACKAGE,ROOT

def logs():
    pid=adb('shell','pidof',PACKAGE).strip()
    return adb('logcat','-d','--pid='+pid,'-v','brief','-s','LaodaPlayback:I') if pid else ''

def main():
    version=json.loads((ROOT/'app/build/outputs/apk/release/output-metadata.json').read_text())['elements'][0]['versionName']
    report={'version':version,'private_names_or_urls_recorded':False,'checks':{}}
    adb('shell','am','start','-W','-a','android.intent.action.MAIN','-c','android.intent.category.HOME','-n',PACKAGE+'/com.laoda.launcher.HomeActivity')
    key(3);root=tree();click(node(root, **{'resource-id':PACKAGE+':id/cloud_tab'}))
    root=tree();assert any(n.get('text')=='进入文件目录' for n in root.iter('node'))
    key(20,20,23);time.sleep(2)
    for depth in range(6):
        root=tree()
        listing=node(root, **{'resource-id':PACKAGE+':id/cloud_list'})
        assert listing is not None and listing.get('focused')=='true', 'Directory focus missing'
        candidates=[];folders=[]
        for i,row in enumerate(list(listing)):
            values=[n.get('text','') for n in row.iter('node')]
            if any(v.startswith('▶ 视频 · ') for v in values):candidates.append(i)
            elif '文件夹' in values:folders.append(i)
        if candidates:
            i=candidates[0]
            if i:key(*([20]*i))
            key(23);break
        assert folders,'No video available in visible directory'
        i=folders[0]
        if i:key(*([20]*i))
        key(23);time.sleep(2)
    else:raise AssertionError('No video found within folder traversal limit')
    report['checks']['directory_video_opens_player']=True
    print('player_opened=true',flush=True)
    start=time.monotonic()
    while time.monotonic()-start<50:
        text=logs()
        if 'First video frame' in text and 'Playing=true' in text:
            report['checks']['first_frame']=True;report['checks']['playing']=True;break
        time.sleep(2)
    else:
        root=tree();status=node(root, **{'resource-id':PACKAGE+':id/playback_status'})
        print(json.dumps({'player_status':status.get('text') if status else 'not_visible'},ensure_ascii=False),flush=True)
        print(text,flush=True)
        raise AssertionError('No rendered video frame')
    report['decoder_metadata']=[line.strip() for line in text.splitlines() if any(s in line for s in ['Video decoder=','Audio decoder=','Ready duration_ms='])]
    report['checks']['audio_decoder_initialized']='Audio decoder=' in text
    print(json.dumps(report,ensure_ascii=False),flush=True)
    (ROOT/'docs/validation/quark-playback-smoke.json').write_text(json.dumps(report,ensure_ascii=False,indent=2)+'\n')
    adb('shell','rm','-f','/data/local/tmp/cloud-test.xml')
if __name__=='__main__':main()
