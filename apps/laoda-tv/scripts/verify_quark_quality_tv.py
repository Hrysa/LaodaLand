#!/usr/bin/env python3
"""Verify actual Quark quality changes and playback controls, without private filenames/URLs."""
import json,re,time
from verify_cloud_tv import adb,tree,node,key,PACKAGE,ROOT


def current_pid(): return adb('shell','pidof',PACKAGE).strip()
PID=''
def logs():
    assert current_pid()==PID,'Player process exited during controls/quality test'
    return adb('logcat','-d','--pid='+PID,'-v','epoch','-s','LaodaPlayback:I')
def events(text):
    return [(float(m[1]),m[2]) for line in text.splitlines() if (m:=re.match(r'^\s*(\d+\.\d+)\s+\d+\s+\d+\s+\w\s+LaodaPlayback\s*:\s*(.*)',line))]
def stamp(): return max((t for t,_ in events(logs())),default=0)
def wait_for(marker,after,timeout=20):
    start=time.monotonic()
    while time.monotonic()-start<timeout:
        text=logs();fresh=[(t,msg) for t,msg in events(text) if t>after]
        if any(marker in msg for _,msg in fresh):return fresh
        time.sleep(.35)
    raise AssertionError('Expected player event missing: '+marker)
def tap(n):
    assert n is not None,'Known player control missing'
    x1,y1,x2,y2=map(int,re.findall(r'\d+',n.get('bounds')))
    adb('shell','input','tap',str((x1+x2)//2),str((y1+y2)//2))
def qualities():
    key(82);root=tree();tap(node(root,text='画质 / 码率'));return tree()
def select(root,prefix):
    target=next((n for n in root.iter('node') if n.get('text','').startswith(prefix) and n.get('enabled')=='true' and not any(w in n.get('text','') for w in ['不可用','专享'])),None)
    assert target is not None,'Requested available quality missing'
    before=stamp();tap(target);return before

def main():
    global PID
    PID=current_pid();assert PID
    report={'version':'0.4.1','private_names_or_urls_recorded':False,'checks':{}}
    assert 'Quality applied' in logs(),'Initial actual quality not verified'
    key(126)
    root=qualities()
    labels=[n.get('text') for n in root.iter('node') if re.match(r'^(自动|流畅|标清|高清|超清|2K|4K)',n.get('text',''))]
    report['quality_rows']=labels
    assert any('Mbps' in label and '0.00 Mbps' not in label for label in labels)
    report['checks']['quality_menu_and_mbps_units']=True
    before=select(root,'流畅')
    fresh=wait_for('Quality applied requested=low actual=low',before)
    low=next(msg for _,msg in fresh if 'Quality applied' in msg)
    report['low_quality_verified_event']=low
    report['checks']['switch_to_low_actual_dimensions_and_source_rate']=True
    print('low_quality_verified=true',flush=True)
    before=stamp();key(127);wait_for('PlayWhenReady=false',before)
    report['checks']['remote_pause']=True
    before=stamp();key(90,90,90,90,90,90)
    time.sleep(2)
    fresh=[(t,msg) for t,msg in events(logs()) if t>before]
    seeks=[(t,int(re.search(r'position_ms=(\d+)',msg)[1])) for t,msg in fresh if msg.startswith('Seek position_ms=')]
    assert seeks,'Remote seek did not execute'
    last_seek,last_position=seeks[-1]
    ready=[t for t,msg in fresh if t>=last_seek and msg.startswith('Ready duration_ms=')]
    if not ready:
        wait_for('Ready duration_ms=',last_seek)
        ready=[t for t,msg in events(logs()) if t>=last_seek and msg.startswith('Ready duration_ms=')]
    report['seek_recovery_ms']=round((ready[0]-last_seek)*1000)
    assert report['seek_recovery_ms']<10_000
    report['checks']['remote_seek_beyond_forward_buffer']=True
    before=stamp();key(126);wait_for('PlayWhenReady=true',before)
    report['checks']['remote_resume']=True
    # Back first hides controls, then returns to the original folder. Stop as soon as activity changes.
    for _ in range(2):
        key(4);time.sleep(1)
        focus=adb('shell','dumpsys','activity','activities')
        current=next((line for line in focus.splitlines() if 'mResumedActivity' in line),'')
        if 'PlaybackActivity' not in current:break
    root=tree();listing=node(root, **{'resource-id':PACKAGE+':id/cloud_list'})
    assert listing is not None and listing.get('focused')=='true','Playback did not return to directory selection'
    report['checks']['return_to_same_directory_focus']=True
    before_items=[n.get('text','') for n in listing.iter('node')]
    before=stamp();key(23);time.sleep(.7)
    activities=adb('shell','dumpsys','activity','activities')
    resumed=next((line for line in activities.splitlines() if 'mResumedActivity' in line),'')
    if 'HomeActivity' in resumed:
        # Pointer selection in the quality dialog leaves TV ListView in touch mode. The first
        # center key can resurrect selection without clicking. Retry only if the directory is unchanged.
        current=tree();current_list=node(current, **{'resource-id':PACKAGE+':id/cloud_list'})
        assert current_list is not None and [n.get('text','') for n in current_list.iter('node')]==before_items
        key(23)
    fresh=wait_for('Quality applied requested=low actual=low',before)
    source=next(msg for _,msg in fresh if msg.startswith('Source domain='))
    resume=int(re.search(r'resume_ms=(\d+)',source)[1]);assert resume>=last_position-1000
    report['resume_position_ms']=resume
    report['checks']['verified_quality_preference_and_position_persisted']=True
    print('quality_preference_and_resume_verified=true',flush=True)
    root=qualities();before=select(root,'自动')
    fresh=wait_for('Quality applied requested=auto actual=super',before)
    report['restored_auto_verified_event']=next(msg for _,msg in fresh if 'Quality applied' in msg)
    report['checks']['restore_auto_to_verified_super']=True
    steady=max(t for t,msg in fresh if 'Quality applied' in msg)
    for _ in range(3):time.sleep(10)
    fresh=[(t,msg) for t,msg in events(logs()) if t>steady]
    rebuffer=sum(msg.startswith('Buffering position_ms=') for _,msg in fresh)
    report['continuous_playback_seconds']=30;report['continuous_rebuffer_count']=rebuffer
    assert rebuffer==0,'Continuous online playback still rebuffers'
    report['checks']['continuous_online_playback_without_rebuffer']=True
    assert current_pid()==PID
    report['checks']['no_process_exit_during_switch_back_and_resume']=True
    adb('shell','rm','-f','/data/local/tmp/cloud-test.xml')
    (ROOT/'docs/validation/quark-quality-smoke.json').write_text(json.dumps(report,ensure_ascii=False,indent=2)+'\n')
    print(json.dumps(report,ensure_ascii=False),flush=True)
if __name__=='__main__':main()
