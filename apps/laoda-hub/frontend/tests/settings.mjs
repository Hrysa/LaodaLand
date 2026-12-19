import { spawn } from 'node:child_process';
import { mkdtemp, readFile, rm } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import path from 'node:path';
import assert from 'node:assert/strict';

const chrome = process.env.CHROME_PATH || 'C:\\Program Files\\Google\\Chrome\\Application\\chrome.exe';
const profile = await mkdtemp(path.join(tmpdir(), 'hub-settings-test-'));
const child = spawn(chrome, ['--headless=new','--no-first-run','--no-default-browser-check','--disable-gpu','--remote-debugging-port=0',`--user-data-dir=${profile}`,'about:blank'],{stdio:'ignore'});
let ws;
try {
  let port;
  for(let i=0;i<100;i++){try{port=Number((await readFile(path.join(profile,'DevToolsActivePort'),'utf8')).split('\n')[0]);break;}catch{await new Promise(r=>setTimeout(r,100));}}
  assert.ok(port,'Chrome 未启动');
  const tabs=await(await fetch(`http://127.0.0.1:${port}/json/list`)).json();
  ws=new WebSocket(tabs[0].webSocketDebuggerUrl);
  await new Promise((resolve,reject)=>{ws.addEventListener('open',resolve,{once:true});ws.addEventListener('error',reject,{once:true});});
  let serial=0;
  const pending=new Map();
  function command(method,params={}){const id=++serial;return new Promise((resolve,reject)=>{pending.set(id,{resolve,reject});ws.send(JSON.stringify({id,method,params}));});}
  let settingsCalls=0,appearanceCalls=0;
  const state={settings:{theme:'system',proxy:{enabled:false,bind:'127.0.0.1:8789',key:'secret-token-12345678',options:{codex_home:'',codex_bin:'codex',profile:null,timeout_seconds:300}},harness:{enabled:false,model:null,max_steps:64}},proxy:{running:false,error:null},harness:{running:false,error:null},paths:{data:'C:/test'},home:{mode:'off',miot:false}};
  ws.addEventListener('message',event=>{
    const msg=JSON.parse(event.data);
    if(msg.method==='Fetch.requestPaused'){
      const req=msg.params.request;
      let response=state,code=200;
      if(req.url.endsWith('/api/appearance')){
        appearanceCalls++;
        const body=JSON.parse(req.postData);
        if(appearanceCalls===1){code=500;response={error:'外观设置保存失败'};}
        else{state.settings.theme=body.theme;response={theme:body.theme};}
      }
      if(req.url.endsWith('/api/settings')){
        settingsCalls++;
        const body=JSON.parse(req.postData);
        assert.equal(req.headers['x-laoda-console'],'1');
        assert.equal(body.proxy.options.profile,null);
        assert.deepEqual(Object.keys(body.harness).sort(), ['enabled','max_steps','model']);
        if(settingsCalls===1){code=409;response={error:'配置失败'};}
        else{state.settings=body;response={settings:body,proxy:state.proxy,harness:state.harness};}
      }
      command('Fetch.fulfillRequest',{requestId:msg.params.requestId,responseCode:code,responseHeaders:[{name:'Content-Type',value:'application/json'}],body:Buffer.from(JSON.stringify(response)).toString('base64')}).catch(console.error);
    }
    const p=pending.get(msg.id);if(p){pending.delete(msg.id);msg.error?p.reject(Error(msg.error.message)):p.resolve(msg.result);}
  });
  async function run(expression){const x=await command('Runtime.evaluate',{expression,returnByValue:true,awaitPromise:true});if(x.exceptionDetails)throw Error(x.exceptionDetails.text);return x.result.value;}
  async function wait(expression){for(let i=0;i<60;i++){if(await run(expression))return;await new Promise(r=>setTimeout(r,100));}throw Error(`未出现预期状态: ${expression}`);}
  await command('Page.enable');
  await command('Fetch.enable',{patterns:[{urlPattern:'http://127.0.0.1:5173/api/*',requestStage:'Request'}]});
  await command('Page.navigate',{url:'http://127.0.0.1:5173/settings.html'});
  await wait("document.querySelector('#settings-theme')?.value === 'system'");
  assert.equal(await run("!document.querySelector('#set-source, #set-provider, #model-config-path, #set-tools') && !!document.querySelector('#set-model') && !!document.querySelector('#set-steps')"),true);
  for(const width of [1440,390,320]){
    await command('Emulation.setDeviceMetricsOverride',{width,height:800,deviceScaleFactor:1,mobile:false});
    await wait(`innerWidth === ${width}`);
    assert.equal(await run('document.documentElement.scrollWidth <= innerWidth'),true,`${width}px 不能横向溢出`);
  }
  await run("(() => {const x=document.querySelector('#settings-theme');x.value='dark';x.dispatchEvent(new Event('change',{bubbles:true}));})()");
  await wait("document.querySelector('[role=alert]')?.textContent.includes('外观设置保存失败')");
  assert.equal(await run("document.documentElement.dataset.theme"),'system','保存失败后应恢复外观');
  await run("(() => {const x=document.querySelector('#settings-theme');x.value='dark';x.dispatchEvent(new Event('change',{bubbles:true}));})()");
  await wait("document.documentElement.dataset.theme === 'dark' && document.querySelector('#settings-theme').value === 'dark'");
  await wait("!document.querySelector('#settings-theme').disabled");
  await run("(() => {const x=document.querySelector('#set-proxy-bind');x.value='127.0.0.1:9999';x.dispatchEvent(new Event('input',{bubbles:true}));document.querySelector('form').requestSubmit();})()");
  await wait("document.querySelector('[role=alert]')?.textContent.includes('配置失败')");
  assert.equal(await run("document.querySelector('#set-proxy-bind').value"),'127.0.0.1:9999','失败时保留输入');
  await run("document.querySelector('form').requestSubmit()");
  await wait("[...document.querySelectorAll('[role=status]')].some(x=>x.textContent.includes('已保存'))");
  assert.equal(settingsCalls,2);
  console.log('设置预览浏览器检查通过：外观回滚、失败保留草稿、提交保存、1440/390/320 宽度。');
}finally{ws?.close();child.kill();await rm(profile,{recursive:true,force:true,maxRetries:5,retryDelay:100});}
