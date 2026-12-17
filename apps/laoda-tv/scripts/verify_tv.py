#!/usr/bin/env python3
"""Verify installed launcher UI and actual Home routing without granting permissions."""
import json,os,re,subprocess,time,xml.etree.ElementTree as ET
from pathlib import Path

ROOT=Path(__file__).resolve().parents[1]
OUT=ROOT/'docs/validation'
ADB=str(Path(os.environ.get('ANDROID_HOME',str(Path.home()/'Library/Android/sdk')))/'platform-tools/adb')
SERIAL=os.environ.get('ADB_SERIAL','192.168.100.12:5555')
APK=ROOT/'dist/laoda-launcher.apk'
PACKAGE=json.loads((ROOT/'dist/apk-info.json').read_text())['applicationId']
COMPONENT=PACKAGE+'/com.laoda.launcher.HomeActivity'


def adb(*args,binary=False):
    result=subprocess.run([ADB,'-s',SERIAL,*args],capture_output=True,timeout=45)
    if result.returncode:raise RuntimeError(result.stderr.decode('utf-8','replace')[:800])
    return result.stdout if binary else result.stdout.decode('utf-8','replace')


def default_home():
    text=adb('shell','cmd','package','resolve-activity','--brief','-a','android.intent.action.MAIN','-c','android.intent.category.HOME')
    return next(line.strip() for line in text.splitlines() if re.fullmatch(r'[\w.$]+/[\w.$]+',line.strip()))


def foreground():
    text=adb('shell','dumpsys','window','windows')
    return next((line.strip() for line in text.splitlines() if 'mCurrentFocus=' in line),'')


def dump(name):
    adb('shell','uiautomator','dump','--compressed','/data/local/tmp/laoda-launcher-ui.xml')
    text=adb('exec-out','cat','/data/local/tmp/laoda-launcher-ui.xml')
    (OUT/(name+'.xml')).write_text(text)
    return ET.fromstring(text)


def by_id(tree,name):
    return next((n for n in tree.iter('node') if n.get('resource-id')==PACKAGE+':id/'+name),None)


def focus(tree):
    n=next((n for n in tree.iter('node') if n.get('focused')=='true'),None)
    assert n is not None,'No focused element'
    return {'id':n.get('resource-id'),'text':n.get('text'),'description':n.get('content-desc')}


def tap(node):
    assert node is not None,'Expected control missing'
    x1,y1,x2,y2=map(int,re.findall(r'\d+',node.get('bounds','')))
    adb('shell','input','tap',str((x1+x2)//2),str((y1+y2)//2))


def by_text(tree,text):
    return next((n for n in tree.iter('node') if n.get('text')==text),None)


def settled_foreground():
    time.sleep(1.5)
    return foreground()


def launch(home=False):
    args=['shell','am','start','-W']
    if home:args+=['-a','android.intent.action.MAIN','-c','android.intent.category.HOME']
    return adb(*args,'-n',COMPONENT)


def activate_id(tree,name):
    node=by_id(tree,name)
    assert node is not None,name
    already_focused=node.get('focused')=='true'
    tap(node)
    if not already_focused:adb('shell','input','keyevent','23')


def texts(tree):
    return [n.get('text') for n in tree.iter('node') if n.get('text')]


def main():
    OUT.mkdir(parents=True,exist_ok=True)
    report={'device':SERIAL,'package':PACKAGE,'permission_granted_by_test':False,'version':'0.2.4'}
    before=default_home()
    preferred_before=adb('shell','dumpsys','package','preferred-xml')
    report['default_home_before']=before
    try:
        skip_install=os.environ.get('LAUNCHER_SKIP_INSTALL')=='1'
        if not skip_install:assert 'Success' in adb('install','-r',str(APK))
        report['installed']=True
        assert adb('shell','dumpsys','package','preferred-xml')==preferred_before,'Install changed manual default preference'
        report['manual_preference_preserved_after_install']=True
        if not skip_install:assert 'Success' in adb('shell','cmd','package','compile','-m','speed','-f',PACKAGE)
        report['aot_compiled']=True
        startup=launch(home=True);assert 'Status: ok' in startup
        (OUT/'cinema-startup.txt').write_text(startup)
        pid=adb('shell','pidof',PACKAGE).strip();report['initial_pid']=pid
        tree=dump('cinema-home')
        initial=texts(tree)
        for title in ['电影','电视剧','片库','视频','创：战纪','为你精选','星际穿越','沙丘','流浪地球2','盗梦空间','楚门的世界','火星救援']:assert title in initial,title
        assert '我的' not in initial and '常用应用' not in initial
        assert by_id(tree,'account_shortcut') is not None
        report['navigation_and_movie_layout']=True
        report['home_initial_focus']=focus(tree)
        assert report['home_initial_focus']['id']==PACKAGE+':id/start_movies'
        (OUT/'cinema-home.png').write_bytes(adb('exec-out','screencap','-p',binary=True))
        adb('shell','input','keyevent','20')
        tree=dump('cinema-poster-focus');assert focus(tree)['id']==PACKAGE+':id/movie_card_0'
        adb('shell','input','keyevent','22','22','22','22','22','23')
        tree=dump('cinema-movie-details');assert '火星救援' in texts(tree) and '打开影视应用' in texts(tree)
        report['poster_remote_navigation_and_details']=True
        adb('shell','input','keyevent','4')
        launch(home=True)
        adb('shell','input','keyevent','19','22','23')
        tree=dump('cinema-series');assert '好故事，值得一集接一集。' in texts(tree)
        assert focus(tree)['id']==PACKAGE+':id/series_tab'
        report['series_tab']=True
        adb('shell','input','keyevent','22','23')
        tree=dump('cinema-library');assert by_id(tree,'filter_all') is not None
        assert focus(tree)['id']==PACKAGE+':id/library_tab'
        adb('shell','input','keyevent','20','22','22','22','23')
        tree=dump('cinema-library-drama')
        assert '楚门的世界' in texts(tree) and '星际穿越' not in texts(tree)
        report['library_filters']=True
        launch(home=True)
        adb('shell','input','keyevent','19','22','22','22','23')
        tree=dump('cinema-videos');assert '换个视角，发现更多精彩。' in texts(tree)
        report['videos_tab']=True
        activate_id(tree,'account_shortcut');tree=dump('cinema-account')
        assert '账号信息' in texts(tree) and '打开牢大快跑' in texts(tree)
        report['account_on_right']=True
        adb('shell','input','keyevent','4')
        launch(home=True);tree=dump('cinema-before-search')
        activate_id(tree,'search_shortcut');tree=dump('cinema-search')
        assert '搜索影片' in texts(tree)
        report['search_dialog']=True
        adb('shell','input','keyevent','4','4')
        launch(home=True);tree=dump('cinema-before-settings')
        activate_id(tree,'settings_shortcut');tree=dump('cinema-settings')
        for title in ['桌面设置','设为默认桌面','电视系统设置','全部应用','小米桌面']:assert title in texts(tree),title
        report['settings_actions']=True
        tap(by_text(tree,'全部应用'));tree=dump('cinema-apps')
        assert '已安装应用' in texts(tree)
        report['apps_moved_to_settings']=True
        adb('shell','input','keyevent','4');tree=dump('cinema-back-movies')
        assert '为你精选' in texts(tree) and '常用应用' not in texts(tree)
        activate_id(tree,'settings_shortcut');tree=dump('cinema-system-settings-menu')
        tap(by_text(tree,'电视系统设置'));system=settled_foreground()
        assert 'settings/' in system or '.settings/' in system,system
        adb('shell','input','keyevent','3');report['home_from_settings']=settled_foreground()
        assert PACKAGE+'/' in report['home_from_settings']
        launch(home=True);tree=dump('cinema-before-watch')
        activate_id(tree,'start_movies');movie=settled_foreground()
        assert 'com.laoda.kuaipao/' in movie,movie
        report['existing_movie_app_opens']=True
        adb('shell','input','keyevent','3');report['home_from_movie']=settled_foreground()
        assert PACKAGE+'/' in report['home_from_movie']
        tree=dump('cinema-final-home');assert '为你精选' in texts(tree)
        (OUT/'cinema-final-home.png').write_bytes(adb('exec-out','screencap','-p',binary=True))
        current_pid=adb('shell','pidof',PACKAGE).strip();assert current_pid
        logs='\n'.join(adb('logcat','-d','--pid='+p,'-v','brief','-s','LaodaLauncher:I','AndroidRuntime:E') for p in sorted({pid,current_pid}))
        (OUT/'cinema-runtime.log').write_text(logs)
        assert 'FATAL EXCEPTION' not in logs,logs
        report['no_crash']=True
        memory=adb('shell','dumpsys','meminfo',PACKAGE);(OUT/'cinema-meminfo.txt').write_text(memory)
        total=re.search(r'TOTAL PSS:\s+(\d+)',memory) or re.search(r'^\s*TOTAL\s+(\d+)',memory,re.M)
        if total:report['total_pss_kb']=int(total[1])
        assert adb('shell','dumpsys','package','preferred-xml')==preferred_before
        report['manual_preference_preserved']=True
        report['passed']=True
    except Exception as failure:
        report['passed']=False;report['error']=str(failure)
        raise
    finally:
        report['default_home_after']=default_home()
        (OUT/'cinema-ui-smoke.json').write_text(json.dumps(report,ensure_ascii=False,indent=2)+'\n')
        print(json.dumps(report,ensure_ascii=False,indent=2),flush=True)
        adb('shell','rm','-f','/data/local/tmp/laoda-launcher-ui.xml')


if __name__=='__main__':main()
