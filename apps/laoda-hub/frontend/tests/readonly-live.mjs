// Read-only browser smoke test against a running local Hub admin service.
// Only the HTML/CSS/JS responses are supplied from dist; all /api requests go to the real, same-origin service.
import { spawn } from 'node:child_process';
import { mkdtemp, readFile, rm } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import path from 'node:path';
import assert from 'node:assert/strict';

const origin = process.env.HUB_ADMIN_ORIGIN || 'http://127.0.0.1:8790';
const chrome = process.env.CHROME_PATH || 'C:\\Program Files\\Google\\Chrome\\Application\\chrome.exe';
const dist = path.resolve(import.meta.dirname,'../dist');
const profile = await mkdtemp(path.join(tmpdir(),'hub-same-origin-'));
const child = spawn(chrome,['--headless=new','--no-first-run','--no-default-browser-check','--disable-gpu','--remote-debugging-port=0',`--user-data-dir=${profile}`,'about:blank'],{stdio:'ignore'});
let ws;
try {
  let port;
  for(let i=0;i<100;i++){try{port=Number((await readFile(path.join(profile,'DevToolsActivePort'),'utf8')).split('\n')[0]);break;}catch{await new Promise(r=>setTimeout(r,100));}}
  assert.ok(port,'Chrome 未启动');
  const tabs=await(await fetch(`http://127.0.0.1:${port}/json/list`)).json();
  ws=new WebSocket(tabs[0].webSocketDebuggerUrl);
  await new Promise((resolve,reject)=>{ws.addEventListener('open',resolve,{once:true});ws.addEventListener('error',reject,{once:true});});
  let serial=0;const pending=new Map();const statuses=[];
  function command(method,params={}){const id=++serial;return new Promise((resolve,reject)=>{pending.set(id,{resolve,reject});ws.send(JSON.stringify({id,method,params}));});}
  ws.addEventListener('message',event=>{
    const msg=JSON.parse(event.data);
    if(msg.method==='Network.responseReceived' && msg.params.response.url.startsWith(`${origin}/api/`)) statuses.push([new URL(msg.params.response.url).pathname,msg.params.response.status]);
    if(msg.method==='Fetch.requestPaused') {
      const url=new URL(msg.params.request.url);
      const file=url.pathname==='/app.html' ? 'app.html' : /^\/assets\/[\w.-]+$/.test(url.pathname) ? url.pathname.slice(1) : null;
      (async()=>{
        if (!file) throw Error(`意外静态资源：${url.pathname}`);
        const body=await readFile(path.join(dist,file));
        const contentType=file.endsWith('.html')?'text/html; charset=utf-8':file.endsWith('.css')?'text/css; charset=utf-8':'text/javascript; charset=utf-8';
        await command('Fetch.fulfillRequest',{requestId:msg.params.requestId,responseCode:200,responseHeaders:[{name:'Content-Type',value:contentType}],body:body.toString('base64')});
      })().catch(async cause=>{console.error(cause);await command('Fetch.failRequest',{requestId:msg.params.requestId,errorReason:'Failed'}).catch(()=>{});});
    }
    const p=pending.get(msg.id);if(p){pending.delete(msg.id);msg.error?p.reject(Error(msg.error.message)):p.resolve(msg.result);}
  });
  async function run(expression){const x=await command('Runtime.evaluate',{expression,returnByValue:true,awaitPromise:true});if(x.exceptionDetails)throw Error(x.exceptionDetails.text);return x.result.value;}
  async function wait(expression){for(let i=0;i<80;i++){if(await run(expression))return;await new Promise(r=>setTimeout(r,100));}throw Error(`未出现预期状态: ${expression}`);}
  await command('Page.enable');await command('Network.enable');
  await command('Fetch.enable',{patterns:[{urlPattern:`${origin}/app.html*`,requestStage:'Request'},{urlPattern:`${origin}/assets/*`,requestStage:'Request'}]});
  await command('Page.navigate',{url:`${origin}/app.html?view=chat`});
  await wait("document.querySelector('.connection')?.textContent.includes('在线')");
  for(const [view,expected] of [['home','家庭任务'],['proxy','接入配置'],['settings','Harness']]){
    await run(`document.querySelector('a[href="?view=${view}"]').click()`);
    await wait(`location.search === '?view=${view}' && document.querySelector('a[aria-current=page]')?.textContent === ${JSON.stringify({home:'家庭',proxy:'模型代理',settings:'模块设置'}[view])}`);
    await wait(`document.querySelector('.app-panels > div:not([hidden]) main')?.textContent.includes(${JSON.stringify(expected)})`);
  }
  await wait("document.querySelector('#settings-theme')?.value");
  for(const width of [1440,390,320]){
    await command('Emulation.setDeviceMetricsOverride',{width,height:800,deviceScaleFactor:1,mobile:false});
    await wait(`innerWidth === ${width}`);
    for(const view of ['chat','home','proxy','settings']){
      await run(`document.querySelector('a[href="?view=${view}"]').click()`);
      await wait(`location.search === '?view=${view}'`);
      assert.equal(await run('document.documentElement.scrollWidth <= innerWidth'),true,`${view} 在 ${width}px 不能横向溢出`);
    }
  }
  await run("document.documentElement.dataset.theme = 'dark'");
  assert.equal(await run("getComputedStyle(document.body).color !== getComputedStyle(document.body).backgroundColor"),true,'深色主题需有可读对比');
  await run("document.documentElement.style.fontSize = '200%'");
  for(const width of [390,320]) {
    await command('Emulation.setDeviceMetricsOverride',{width,height:800,deviceScaleFactor:1,mobile:false});
    await wait(`innerWidth === ${width}`);
    for(const view of ['chat','home','proxy','settings']) {
      await run(`document.querySelector('a[href="?view=${view}"]').click()`);
      assert.equal(await run('document.documentElement.scrollWidth <= innerWidth'),true,`${view} 在 ${width}px、200% 字号不能横向溢出`);
    }
  }
  assert.ok(statuses.some(([p,s])=>p==='/api/harness'&&s===200),'真实同源 Harness POST 未成功');
  assert.ok(statuses.some(([p,s])=>p==='/api/state'&&s===200),'真实同源状态接口未成功');
  console.log('同源只读浏览器检查通过：四模块真实 GET / Harness state POST、导航、深色主题、1440/390/320px，390/320px 的 200% 字号。未调用写入接口或切换生产入口。');
}finally{ws?.close();child.kill();await rm(profile,{recursive:true,force:true,maxRetries:5,retryDelay:100});}
