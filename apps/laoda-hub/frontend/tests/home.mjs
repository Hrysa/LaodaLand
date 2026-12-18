import { spawn } from 'node:child_process';
import { mkdtemp, readFile, rm } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import path from 'node:path';
import assert from 'node:assert/strict';

const chrome = process.env.CHROME_PATH || 'C:\\Program Files\\Google\\Chrome\\Application\\chrome.exe';
const profile = await mkdtemp(path.join(tmpdir(),'hub-home-test-'));
const child = spawn(chrome,['--headless=new','--no-first-run','--no-default-browser-check','--disable-gpu','--remote-debugging-port=0',`--user-data-dir=${profile}`,'about:blank'],{stdio:'ignore'});
let ws;
try {
  let port;
  for(let i=0;i<100;i++){try{port=Number((await readFile(path.join(profile,'DevToolsActivePort'),'utf8')).split('\n')[0]);break;}catch{await new Promise(r=>setTimeout(r,100));}}
  assert.ok(port,'Chrome 未启动');
  const tabs=await(await fetch(`http://127.0.0.1:${port}/json/list`)).json();
  ws=new WebSocket(tabs[0].webSocketDebuggerUrl);
  await new Promise((resolve,reject)=>{ws.addEventListener('open',resolve,{once:true});ws.addEventListener('error',reject,{once:true});});
  let serial=0;const pending=new Map();
  function command(method,params={}){const id=++serial;return new Promise((resolve,reject)=>{pending.set(id,{resolve,reject});ws.send(JSON.stringify({id,method,params}));});}
  let runCount=0, decisionCount=0, cancelCount=0, syncCount=0, authorizeCount=0, activeId='';
  ws.addEventListener('message',event=>{
    const msg=JSON.parse(event.data);
    if(msg.method==='Fetch.requestPaused'){
      const req=msg.params.request;
      const url=new URL(req.url).pathname;
      let response,code=200;
      if(url==='/api/state') response={home:{mode:'demo',miot:true}};
      else if(url==='/api/harness') response={current:null,chats:[],workspaces:[],models:[],levels:{},context_windows:{}};
      else if(url==='/api/home/homes') response={homes:[{id:'demo-home',name:'测试家庭'}]};
      else if(url==='/api/home/v1/agent/models') response={models:['model-one'],selected:'model-one'};
      else if(url==='/api/family/v1/devices') response={devices:[{name:'<img src=x onerror=alert(1)>',room:'客厅',state:'打开'}]};
      else if(url.endsWith('/authorize')) {authorizeCount++;response={url:'https://example.test/authorize?test=1'};}
      else if(url.endsWith('/sync')) {syncCount++;response={ok:true};}
      else if(url==='/api/home/v1/agent/runs' && req.method==='POST') {
        const body=JSON.parse(req.postData);
        assert.equal(body.home_id,'demo-home');assert.equal(body.model,'model-one');assert.equal(body.instruction,'查询客厅灯');
        activeId=body.id;runCount++;response={choices:['查询天气']};
      }
      else if(url.endsWith('/decision')) {const body=JSON.parse(req.postData);assert.equal(body.revision,3);assert.equal(body.accept,true);decisionCount++;response={ok:true};}
      else if(url.endsWith('/cancel')) {cancelCount++;response={ok:true};}
      else if(url.endsWith(activeId) && activeId) response={id:activeId,status:cancelCount?'cancelled':decisionCount?'completed':'waiting',revision:3,text:'查询结果',approval:decisionCount?null:{on:true,target:'测试灯'}};
      else {code=404;response={error:`未模拟 ${url}`};}
      command('Fetch.fulfillRequest',{requestId:msg.params.requestId,responseCode:code,responseHeaders:[{name:'Content-Type',value:'application/json'}],body:Buffer.from(JSON.stringify(response)).toString('base64')}).catch(console.error);
    }
    const p=pending.get(msg.id);if(p){pending.delete(msg.id);msg.error?p.reject(Error(msg.error.message)):p.resolve(msg.result);}
  });
  async function run(expression){const x=await command('Runtime.evaluate',{expression,returnByValue:true,awaitPromise:true});if(x.exceptionDetails)throw Error(x.exceptionDetails.text);return x.result.value;}
  async function wait(expression){for(let i=0;i<60;i++){if(await run(expression))return;await new Promise(r=>setTimeout(r,100));}throw Error(`未出现预期状态: ${expression}`);}
  await command('Page.enable');await command('Fetch.enable',{patterns:[{urlPattern:'http://127.0.0.1:5173/api/*',requestStage:'Request'}]});
  await command('Page.navigate',{url:'http://127.0.0.1:5173/home.html'});
  await wait("document.querySelector('#home-select')?.value === 'demo-home'");
  await wait("document.querySelector('li')?.textContent.includes('客厅')");
  assert.equal(await run("!!document.querySelector('li img')"),false,'设备名必须当作文本呈现');
  for(const width of [1440,390,320]){
    await command('Emulation.setDeviceMetricsOverride',{width,height:800,deviceScaleFactor:1,mobile:false});
    await wait(`innerWidth === ${width}`);
    assert.equal(await run('document.documentElement.scrollWidth <= innerWidth'),true,`${width}px 不能横向溢出`);
  }
  await run("[...document.querySelectorAll('button')].find(x=>x.textContent==='登录米家').click()");
  await wait("document.querySelector('a[href^=\"https://example.test/\"]')");
  assert.equal(authorizeCount,1);
  await run("[...document.querySelectorAll('button')].find(x=>x.textContent==='同步家庭').click()");
  await wait("[...document.querySelectorAll('[role=status]')].some(x=>x.textContent.includes('同步完成'))");
  assert.equal(syncCount,1);
  await run("(() => {const x=document.querySelector('#home-input');x.value='查询客厅灯';x.dispatchEvent(new Event('input',{bubbles:true}));document.querySelector('form').requestSubmit();})()");
  await wait("document.querySelector('.approval')?.textContent.includes('测试灯')");
  assert.equal(runCount,1);
  await run("[...document.querySelectorAll('button')].find(x=>x.textContent==='确认操作').click()");
  await wait("document.querySelector('.result h3')?.textContent.includes('已完成')");
  assert.equal(decisionCount,1);
  await command('Page.navigate',{url:'http://127.0.0.1:5173/app.html?view=home'});
  await wait("document.querySelector('#home-select')?.value === 'demo-home'");
  await run("(() => {const x=document.querySelector('#home-input');x.value='未发送的草稿';x.dispatchEvent(new Event('input',{bubbles:true}));document.querySelector('a[href=\"?view=chat\"]').click();})()");
  await wait("location.search === '?view=chat' && document.querySelector('a[aria-current=page]')?.textContent==='对话'");
  await wait("document.querySelector('.shell .reading')");
  await run("history.back()");
  await wait("location.search === '?view=home' && document.querySelector('a[aria-current=page]')?.textContent==='家庭'");
  assert.equal(await run("document.querySelector('#home-input').value"),'未发送的草稿','切换导航须保留草稿');
  console.log('家庭预览浏览器检查通过：模拟设备、米家登录/同步、任务审批、1440/390/320 宽度；统一导航与草稿保留。');
}finally{ws?.close();child.kill();await rm(profile,{recursive:true,force:true,maxRetries:5,retryDelay:100});}
