import { spawn } from 'node:child_process';
import { mkdtemp, readFile, rm } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import path from 'node:path';
import assert from 'node:assert/strict';

const chrome = process.env.CHROME_PATH || 'C:\\Program Files\\Google\\Chrome\\Application\\chrome.exe';
const profile = await mkdtemp(path.join(tmpdir(), 'hub-chat-test-'));
const child = spawn(chrome, ['--headless=new','--no-first-run','--no-default-browser-check','--disable-gpu','--remote-debugging-port=0',`--user-data-dir=${profile}`,'about:blank'], { stdio:'ignore' });
let ws;
try {
  let port;
  for (let i=0; i<100; i++) { try { port = Number((await readFile(path.join(profile,'DevToolsActivePort'),'utf8')).split('\n')[0]); break; } catch { await new Promise(r => setTimeout(r,100)); } }
  assert.ok(port, 'Chrome 未启动');
  const tabs = await (await fetch(`http://127.0.0.1:${port}/json/list`)).json();
  ws = new WebSocket(tabs[0].webSocketDebuggerUrl);
  await new Promise((resolve,reject) => { ws.addEventListener('open',resolve,{once:true}); ws.addEventListener('error',reject,{once:true}); });
  let serial=0;
  const pending=new Map();
  function command(method,params={}) { const id=++serial; return new Promise((resolve,reject) => { pending.set(id,{resolve,reject}); ws.send(JSON.stringify({id,method,params})); }); }
  let current=null;
  let workspaces=[];
  let browseAttempts=0;
  const models=['测试模型','极长极长的模型名称用于检查窄屏空间'];
  const devices = [{id:'remote',name:'这是一台名称特别长用来检查标题栏布局的远程设备',online:true}];
  function state() { return { current, chats: current ? [{id:1,title:'验证会话',kind:'chat',workspace_id:null}] : [], workspaces, devices, models, levels:{'测试模型':{low:true,high:true}}, context_windows:{'测试模型':250000}, model:'测试模型', provider:'测试服务' }; }
  ws.addEventListener('message',event => {
    const data=JSON.parse(event.data);
    if (data.method==='Fetch.requestPaused') {
      const req=JSON.parse(data.params.request.postData || '{}');
      if (new URL(data.params.request.url).pathname === '/api/explorer') {
        const child = req.path === '/server/home/项目';
        const failure = !child && ++browseAttempts === 1;
        const response = failure ? {error:'无法读取目录'} : child
          ? {path:'/server/home/项目',parent:'/server/home',directories:[]}
          : {path:'/server/home',parent:'/server',directories:[{name:'项目',path:'/server/home/项目'}]};
        const body=Buffer.from(JSON.stringify(response)).toString('base64');
        command('Fetch.fulfillRequest',{requestId:data.params.requestId,responseCode:failure?500:200,responseHeaders:[{name:'Content-Type',value:'application/json'}],body}).catch(console.error);
        return;
      }
      if (req.action==='send') current={id:1,title:'验证会话',kind:'chat',workspace_id:null,model:req.model,level:req.level||null,priority:!!req.priority,messages:[{role:'user',text:req.text}],run:null,context_tokens:18000};
      if (req.action==='set_model' && current) current.model=req.model;
      if (req.action==='set_generation' && current) { current.level=req.level; current.priority=req.priority; }
      if (req.action==='workspace') {
        if (req.remove) workspaces=workspaces.map(w=>w.id===req.key?{...w,removed:true,available:false}:w);
        else if (req.key) workspaces=workspaces.map(w=>w.id===req.key?{...w,name:req.name||'项目',root:req.root,removed:false,available:true}:w);
        else workspaces.push({id:2,name:req.name||'项目',root:req.root,removed:false,available:true});
      }
      const response = req.action === 'process_info' ? { session:1,execution_id:42,status:'background',command:'echo test',stdout:'测试输出',stderr:'',ports:[] } : req.action === 'process_stop' ? {requested:true} : state();
      const body=Buffer.from(JSON.stringify(response)).toString('base64');
      command('Fetch.fulfillRequest',{requestId:data.params.requestId,responseCode:200,responseHeaders:[{name:'Content-Type',value:'application/json'}],body}).catch(console.error);
    }
    const p=pending.get(data.id);
    if(p){pending.delete(data.id);data.error?p.reject(Error(data.error.message)):p.resolve(data.result);}
  });
  async function run(expression) { const x=await command('Runtime.evaluate',{expression,returnByValue:true,awaitPromise:true}); if(x.exceptionDetails)throw Error(x.exceptionDetails.text); return x.result.value; }
  async function wait(expression) { for(let i=0;i<50;i++){if(await run(expression))return;await new Promise(r=>setTimeout(r,100));}throw Error(`未出现预期状态: ${expression}`); }
  await command('Page.enable');
  await command('Fetch.enable',{patterns:['harness','explorer'].map(path => ({urlPattern:`http://127.0.0.1:5173/api/${path}`,requestStage:'Request'}))});
  await command('Page.navigate',{url:'http://127.0.0.1:5173/chat.html'});
  await wait("document.querySelector('#chat-prompt') && document.querySelector('.picker button')?.textContent.includes('测试模型')");
  assert.equal(await run("!!document.querySelector('#chat-theme')"),false,'外观只能在设置配置');
  assert.equal(await run("getComputedStyle(document.querySelector('#chat-prompt')).resize"),'none','输入框不显示缩放角标');
  await command('Emulation.setDeviceMetricsOverride',{width:1440,height:800,deviceScaleFactor:1,mobile:false});
  await wait("document.querySelector('aside')?.offsetWidth === 208");
  assert.deepEqual(await run(`Array.from(document.querySelectorAll('aside header'), h => [h.offsetHeight, getComputedStyle(h).marginBottom])`),
    [[32,'8px'],[32,'0px'],[32,'8px']], '分组等高，空组不留内容间距');
  assert.equal(await run("!!document.querySelector('main > .topbar')"),true,'标题栏属于内容区');
  for (const theme of ['light','dark']) {
    await run(`document.documentElement.dataset.theme='${theme}'`);
    assert.equal(await run("getComputedStyle(document.querySelector('main')).backgroundColor"),theme === 'light' ? 'rgb(255, 255, 255)' : 'rgb(28, 28, 30)','内容区使用 surface 而不是透出 canvas');
    assert.equal(await run("getComputedStyle(document.querySelector('aside')).backgroundColor"),theme === 'light' ? 'rgb(247, 247, 248)' : 'rgb(22, 22, 24)','侧栏保留 navigation 底色');
    assert.equal(await run("getComputedStyle(document.querySelector('.topbar')).backgroundColor === getComputedStyle(document.querySelector('main')).backgroundColor"),true,'标题栏与内容区同色');
    assert.equal(await run("getComputedStyle(document.querySelector('.topbar')).borderBottomWidth"),'1px');
    assert.equal(await run("getComputedStyle(document.querySelector('.composer')).borderTopWidth"),'1px');
    await run("document.querySelector('#chat-prompt').focus()");
    assert.equal(await run("getComputedStyle(document.querySelector('.composer')).outlineStyle"),'none');
  }
  const deviceGeometry = `(() => {
    const header = document.querySelector('.topbar');
    const select = header.querySelector('select');
    const title = header.querySelector('strong');
    const contentWidth = header.clientWidth - 2 * parseFloat(getComputedStyle(header).paddingInlineStart);
    return { device: select.offsetWidth, title: title.offsetWidth, limit: Math.min(contentWidth * .4, 9 * parseFloat(getComputedStyle(document.documentElement).fontSize)), fits: select.getBoundingClientRect().right <= header.getBoundingClientRect().right };
  })()`;
  await run(`(() => { const select = document.querySelector('.topbar select'); select.value = 'remote'; select.dispatchEvent(new Event('change', {bubbles:true})); })()`);
  for (const width of [1440,390,320]) {
    await command('Emulation.setDeviceMetricsOverride',{width,height:800,deviceScaleFactor:1,mobile:false});
    await wait(`innerWidth === ${width}`); await new Promise(r=>setTimeout(r,150));
    const topbar = await run(deviceGeometry);
    assert.ok(topbar.fits && topbar.device <= topbar.limit + 1 && topbar.title >= 64, `${width}px 设备选择器挤占标题栏: ${JSON.stringify(topbar)}`);
    const geometry=await run(`(() => { const c=document.querySelector('.composer').getBoundingClientRect();const send=document.querySelector('[aria-label="发送"]').getBoundingClientRect();const meter=document.querySelector('.meter').getBoundingClientRect();const compress=[...document.querySelectorAll('button')].find(x=>x.textContent==='压缩').getBoundingClientRect();return {width:innerWidth,body:document.documentElement.scrollWidth,composer:[c.left,c.right],send:[send.left,send.right],ring:[meter.left,meter.right],compress:[compress.left,compress.right]};})()`);
    assert.ok(geometry.body <= width && geometry.composer[0] <= geometry.ring[0] && geometry.ring[1] <= geometry.compress[0] && geometry.compress[1] <= geometry.send[0] && geometry.send[1] <= geometry.composer[1]+1, `${width}px 输入区布局不正确: ${JSON.stringify(geometry)}`);
    await run("document.querySelector('.picker button').click()");
    await wait("!!document.querySelector('.panel')");
    const panel=await run("(() => {const r=document.querySelector('.panel').getBoundingClientRect();const c=document.querySelector('.composer').getBoundingClientRect();return {left:r.left,right:r.right,width:r.width,composer:c.width,top:r.top,bottom:r.bottom}})()");
    assert.ok(panel.left>=15 && panel.right<=width-15 && panel.width < panel.composer && panel.top>=0 && panel.bottom<=800, `${width}px 模型浮层越界: ${JSON.stringify(panel)}`);
    await command('Input.dispatchKeyEvent',{type:'keyDown',key:'Escape',code:'Escape',windowsVirtualKeyCode:27});
    await wait('!document.querySelector(".panel")');
  }
  await run(`(() => { const select = document.querySelector('.topbar select'); select.value = ''; select.dispatchEvent(new Event('change', {bubbles:true})); })()`);
  await run("(() => {const t=document.querySelector('#chat-prompt');t.value='测试消息';t.dispatchEvent(new Event('input',{bubbles:true}));})()");
  await wait(`!document.querySelector('[aria-label="发送"]').disabled`);
  await run(`document.querySelector('[aria-label="发送"]').click()`);
  await wait("document.querySelector('.log')?.textContent.includes('测试消息')");
  assert.equal(current?.model,'测试模型');
  await run("document.querySelector('.picker button').click()");
  await wait("!!document.querySelector('.panel')");
  await run("document.querySelectorAll('.model-option')[1].click()");
  await wait("document.querySelector('.picker button')?.textContent.includes('极长极长') && !document.querySelector('.panel')");
  assert.equal(current?.model,models[1]);
  await run("document.querySelector('.picker button').click()");
  await wait("!!document.querySelector('.panel')");
  await run("document.querySelectorAll('.model-option')[0].click()");
  await wait("document.querySelector('.picker button')?.textContent.includes('测试模型') && !document.querySelector('.panel')");
  await run("document.querySelector('.picker button').click()");
  await wait("!!document.querySelector('.panel')");
  await run("(() => {const el=document.querySelector('#chat-level');el.value='high';el.dispatchEvent(new Event('change',{bubbles:true}));})()");
  await wait("document.querySelector('.picker button')?.textContent.includes('高')");
  assert.equal(current?.level,'high');
  await wait("!document.querySelector('#chat-speed').disabled");
  await run("(() => {const el=document.querySelector('#chat-speed');el.value='priority';el.dispatchEvent(new Event('change',{bubbles:true}));})()");
  await wait("document.querySelector('.picker button')?.textContent.includes('Fast')");
  assert.equal(current?.priority,true);
  await command('Page.reload');
  await wait("document.querySelector('.picker button')?.textContent.includes('Fast')");
  assert.ok((await run("document.querySelector('.meter').getAttribute('aria-label')")).includes('18k/250k'));
  await command('Emulation.setDeviceMetricsOverride',{width:390,height:800,deviceScaleFactor:1,mobile:false});
  await wait('innerWidth === 390');
  const openDrawer = async () => {
    await run(`document.querySelector('[aria-label="打开会话侧栏"]').click()`);
    await wait("document.querySelector('.drawer:modal aside')?.offsetHeight === innerHeight");
  };
  await openDrawer();
  assert.equal(await run("document.querySelector('aside .main').offsetHeight >= 44"),true);
  await run("document.documentElement.style.fontSize='200%'");
  assert.equal(await run("document.querySelector('aside').scrollWidth <= document.querySelector('aside').clientWidth"),true);
  await run("document.documentElement.style.fontSize=''");
  await command('Input.dispatchKeyEvent',{type:'keyDown',key:'Escape',windowsVirtualKeyCode:27});
  await wait(`!document.querySelector('.drawer').open && document.activeElement.getAttribute('aria-label') === '打开会话侧栏'`);
  await openDrawer();
  assert.equal(await run('document.documentElement.scrollWidth <= innerWidth'),true,'移动侧栏不能造成横向滚动');
  await run("[...document.querySelectorAll('button')].find(x=>x.getAttribute('aria-label')==='添加工作区').click()");
  await wait("document.querySelector('dialog[open]')?.textContent.includes('添加工作区')");
  const explorer = 'dialog[aria-label="选择服务器目录"]';
  const click = (label, selector = 'dialog[open]') => run(`Array.from(document.querySelectorAll(${JSON.stringify(selector + ' button')})).find(button => button.textContent.trim() === ${JSON.stringify(label)}).click()`);
  await click('浏览目录');
  await wait(`document.querySelector(${JSON.stringify(explorer + ' [role=alert]')})?.textContent.includes('无法读取目录')`);
  await click('重试', explorer);
  await wait(`!!document.querySelector(${JSON.stringify(explorer + ' li button')})`);
  await click('项目', explorer);
  await wait(`document.querySelector(${JSON.stringify(explorer + ' [role=status]')})?.textContent.includes('没有可显示')`);
  await click('上一级', explorer);
  await wait(`!!document.querySelector(${JSON.stringify(explorer + ' li button')})`);
  await click('项目', explorer);
  await wait(`document.querySelector(${JSON.stringify(explorer + ' [role=status]')})?.textContent.includes('没有可显示')`);
  await click('选用此目录', explorer);
  await wait("document.querySelector('#workspace-root')?.value === '/server/home/项目' && document.activeElement?.textContent.trim() === '浏览目录'");
  assert.equal(workspaces.length,0,'选择目录不应直接保存工作区');
  await run("document.querySelector('dialog[open] form').requestSubmit()");
  await wait("document.querySelector('aside')?.textContent.includes('项目') && !document.querySelector('dialog[open]')");
  await openDrawer();
  await run("[...document.querySelectorAll('button')].find(x=>x.getAttribute('aria-label')==='编辑工作区：项目').click()");
  await wait("document.querySelector('#workspace-root')?.value === '/server/home/项目'");
  await run("document.querySelector('dialog[open] button[aria-label^=关闭]').click()");
  await wait('!document.querySelector("dialog[open]")');
  current.messages.push({role:'assistant',text:'**粗体** <img src=x onerror=alert(1)> [危险](javascript:alert(1))'});
  current.messages.push({role:'tool',name:'process_start',task:{session:1,execution_id:42,status:'background',command:'echo test'}});
  await command('Page.reload');
  await wait("!!document.querySelector('.text strong')");
  assert.equal(await run("!!document.querySelector('.text img, .text a[href^=javascript]')"),false,'Markdown 不应产生危险 HTML 或链接');
  await run("document.querySelector('details.info summary').click();document.querySelector('details.info button').click()");
  await wait("document.querySelector('dialog[open]')?.textContent.includes('测试输出')");
  assert.equal(await run("document.querySelector('dialog[open]')?.textContent.includes('echo test')"),true,'执行记录应显示命令');
  current.messages.push(...Array.from({length:60}, () => ({role:'assistant',text:'长对话滚动测试'})));
  await command('Page.navigate',{url:'http://127.0.0.1:5173/app.html?view=chat'});
  await wait("document.querySelectorAll('.app-panels article').length >= 60");
  for (const width of [1440,390,320]) {
    await command('Emulation.setDeviceMetricsOverride',{width,height:800,deviceScaleFactor:1,mobile:false});
    await wait(`innerWidth === ${width}`);
    const layout = await run(`(() => {
      const list = document.querySelector('main .scroll');
      const fixed = () => ['.topbar','.composer'].map(s => document.querySelector(s).getBoundingClientRect().top);
      list.scrollTop = 0;
      const before = fixed();
      list.scrollTop = list.scrollHeight;
      return {before,after:fixed(),top:list.scrollTop,height:document.documentElement.scrollHeight};
    })()`);
    assert.equal(layout.height,800,`${width}px 长对话不能撑高页面`);
    assert.ok(layout.top > 0, '消息区可独立滚动');
    assert.deepEqual(layout.after,layout.before,'滚动消息时标题和输入框位置不变');
  }
  console.log('对话预览浏览器检查通过：模拟 API、工作区、执行记录、Markdown、发送、恢复生成设置、1440/390/320 输入区与浮层。');
} finally {
  ws?.close(); child.kill(); await rm(profile,{recursive:true,force:true,maxRetries:5,retryDelay:100});
}
