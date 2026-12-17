#!/usr/bin/env python3
"""Read-only observer for a physical remote sleep/wake test. Never sends keys."""
import json, os, re, subprocess, time
from pathlib import Path

ROOT=Path(__file__).resolve().parents[1]
ADB=str(Path(os.environ.get('ANDROID_HOME',str(Path.home()/'Library/Android/sdk')))/'platform-tools/adb')
SERIAL=os.environ.get('ADB_SERIAL','192.168.100.12:5555')
OUT=ROOT/'docs/validation/wake-observation.json'

def adb(*args):
    p=subprocess.run([ADB,'-s',SERIAL,*args],capture_output=True,text=True,timeout=5)
    if p.returncode: raise RuntimeError(p.stderr.strip() or p.stdout.strip())
    return p.stdout

def power():
    s=adb('shell','dumpsys','power')
    result={}
    for key in ['mWakefulness','mLastWakeTime','mLastSleepTime']:
        m=re.search(key+r'=([^\s]+)',s)
        if m: result[key]=m.group(1)
    return result

def foreground():
    return next((s.strip() for s in adb('shell','dumpsys','window','windows').splitlines() if 'mCurrentFocus=' in s),'')

def main():
    baseline=power()
    start=time.monotonic()
    report={'read_only':True,'baseline_power':baseline,'samples':[],'wake_observed':False}
    OUT.write_text(json.dumps(report,ensure_ascii=False,indent=2)+'\n')
    print('Observer ready; no input injection.',flush=True)
    while time.monotonic()-start<240:
        try:
            state=power()
            if state.get('mLastWakeTime')!=baseline.get('mLastWakeTime') and state.get('mWakefulness')=='Awake':
                report['wake_observed']=True
                report['wake_power']=state
                wake_at=time.monotonic()
                for delay in [1,4,10,20]:
                    time.sleep(max(0,wake_at+delay-time.monotonic()))
                    sample={'seconds_after_detection':delay,'foreground':foreground()}
                    report['samples'].append(sample)
                    print(json.dumps(sample,ensure_ascii=False),flush=True)
                report['passed']=all('com.ts.launcher/' in s['foreground'] for s in report['samples'])
                report['resolved_home']=adb('shell','cmd','package','resolve-activity','--brief','-a','android.intent.action.MAIN','-c','android.intent.category.HOME').strip()
                break
        except (subprocess.TimeoutExpired,RuntimeError) as failure:
            report['last_connection_error']=str(failure)
        time.sleep(1)
    OUT.write_text(json.dumps(report,ensure_ascii=False,indent=2)+'\n')
    print(json.dumps(report,ensure_ascii=False,indent=2),flush=True)

if __name__=='__main__':main()
