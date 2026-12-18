import { spawn } from 'node:child_process';
import { mkdtemp, readFile, rm } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import path from 'node:path';
import assert from 'node:assert/strict';

const chrome = process.env.CHROME_PATH || 'C:\\Program Files\\Google\\Chrome\\Application\\chrome.exe';
const profile = await mkdtemp(path.join(tmpdir(), 'hub-proxy-test-'));
const child = spawn(chrome, ['--headless=new','--no-first-run','--no-default-browser-check','--disable-gpu','--remote-debugging-port=0',`--user-data-dir=${profile}`,'about:blank'], { stdio:'ignore' });
let ws;
try {
  let port;
  for (let i=0; i<100; i++) { try { port=Number((await readFile(path.join(profile,'DevToolsActivePort'),'utf8')).split('\n')[0]); break; } catch { await new Promise(r=>setTimeout(r,100)); } }
  assert.ok(port,'Chrome 未启动');
  const tabs=await (await fetch(`http://127.0.0.1:${port}/json/list`)).json();
  ws=new WebSocket(tabs[0].webSocketDebuggerUrl);
  await new Promise((resolve,reject)=>{ ws.addEventListener('open',resolve,{once:true});ws.addEventListener('error',reject,{once:true}); });
  let serial=0;
  const pending=new Map();
  function command(method,params={}) {const id=++serial;return new Promise((resolve,reject)=>{pending.set(id,{resolve,reject});ws.send(JSON.stringify({id,method,params}));});}
  let settingsCalls=0;
  const data={proxy:{running:true,address:'0.0.0.0:8789',error:''},settings:{proxy:{enabled:true,bind:'0.0.0.0:8789',key:'secret-token',options:{}},harness:{enabled:true},theme:'system'}};
  const modelList=[{id:'gpt-5',name:'GPT 5'},{id:'gpt-5-mini',name:'GPT 5 Mini'}];
  ws.addEventListener('message',event=>{
    const msg=JSON.parse(event.data);
    if(msg.method==='Fetch.requestPaused') {
      const req=msg.params.request;
      let response,code=200;
      if(req.url.endsWith('/api/state')) response=data;
      else if(req.url.endsWith('/api/proxy/catalog')) response={models:modelList};
      else if(req.url.endsWith('/api/settings')) {
        settingsCalls++;
        const body=JSON.parse(req.postData);
        assert.equal(body.proxy.key,'secret-token');
        assert.equal(req.headers['x-laoda-console'],'1');
        if(settingsCalls===2) {code=400;response={error:'设置未能保存'};}
        else {data.proxy.running=body.proxy.enabled;data.settings=body;response=data;}
      } else {code=404;response={error:'unknown'};}
      command('Fetch.fulfillRequest',{requestId:msg.params.requestId,responseCode:code,responseHeaders:[{name:'Content-Type',value:'application/json'}],body:Buffer.from(JSON.stringify(response)).toString('base64')}).catch(console.error);
    }
    const p=pending.get(msg.id);if(p){pending.delete(msg.id);msg.error?p.reject(Error(msg.error.message)):p.resolve(msg.result);}
  });
  async function run(expression) {const x=await command('Runtime.evaluate',{expression,returnByValue:true,awaitPromise:true});if(x.exceptionDetails)throw Error(x.exceptionDetails.text);return x.result.value;}
  async function wait(expression) {for(let i=0;i<60;i++){if(await run(expression))return;await new Promise(r=>setTimeout(r,100));}throw Error(`未出现预期状态: ${expression}`);}
  await command('Page.enable');
  await command('Fetch.enable',{patterns:[{urlPattern:'http://127.0.0.1:5173/api/*',requestStage:'Request'}]});
  await command('Page.navigate',{url:'http://127.0.0.1:5173/proxy.html'});
  await wait("document.querySelector('.preview')?.value.includes('gpt-5')");
  assert.equal(await run("document.querySelector('#proxy-address').value"),'http://127.0.0.1:8789/v1');
  assert.ok((await run("document.querySelector('.preview').value")).includes('secret-token'));
  for(const width of [1440,390,320]){
    await command('Emulation.setDeviceMetricsOverride',{width,height:800,deviceScaleFactor:1,mobile:false});
    await wait(`innerWidth === ${width}`);
    assert.equal(await run('document.documentElement.scrollWidth <= innerWidth'),true,`${width}px 不能横向溢出`);
  }
  await run("(() => {const c=document.querySelector('#proxy-client');c.value='pi';c.dispatchEvent(new Event('change',{bubbles:true}));const m=document.querySelector('#proxy-models');m.options[1].selected=true;m.dispatchEvent(new Event('change',{bubbles:true}));})()");
  await wait("document.querySelector('.preview')?.value.includes('gpt-5-mini')");
  await run("(() => {const m=document.querySelector('#manual-model');m.value='bad model';m.dispatchEvent(new Event('input',{bubbles:true}));})()");
  await wait("document.querySelector('[role=alert]')?.textContent.includes('有效的模型 ID')");
  await run("(() => {const m=document.querySelector('#manual-model');m.value='custom/model';m.dispatchEvent(new Event('input',{bubbles:true}));})()");
  await wait("document.querySelector('.preview')?.value.includes('custom/model')");
  await run("[...document.querySelectorAll('button')].find(x=>x.textContent==='停用代理').click()");
  await wait("document.querySelector('header [role=status]')?.textContent.includes('代理未运行')");
  assert.equal(settingsCalls,1);
  await run("[...document.querySelectorAll('button')].find(x=>x.textContent==='启用代理').click()");
  await wait("document.querySelector('[role=alert]')?.textContent.includes('设置未能保存')");
  assert.equal(await run("document.querySelector('[role=status]')?.textContent.includes('代理未运行')"),true,'失败后应保留原状态');
  console.log('模型代理预览浏览器检查通过：目录、配置生成/校验、启停失败回滚、1440/390/320 宽度。');
} finally {ws?.close();child.kill();await rm(profile,{recursive:true,force:true,maxRetries:5,retryDelay:100});}

