import { spawn } from 'node:child_process';
import { mkdtemp, readFile, rm } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import path from 'node:path';
import http from 'node:http';
import assert from 'node:assert/strict';
const root = new URL('../ui/', import.meta.url);
let admin = false;
const server = http.createServer(async (req,res) => {
  if (req.url === '/api/state') { res.setHeader('Content-Type','application/json');res.end(JSON.stringify(admin ? {admin:true,user:'admin',accounts:[{name:'admin',enabled:true,sessions:1}],routes:[]} : {admin:false,user:null}));return; }
  try {
    const file=req.url === '/universal.css' ? new URL('../../../../docs/design/universal-language-v2-ios/universal.css',import.meta.url) : new URL(req.url === '/' ? 'index.html' : req.url.slice(1),root);
    res.setHeader('Content-Type',req.url.endsWith('.css')?'text/css':req.url.endsWith('.js')?'text/javascript':req.url.endsWith('.png')?'image/png':'text/html');
    res.end(await readFile(file));
  } catch {res.statusCode=404;res.end();}
});
await new Promise(resolve=>server.listen(0,'127.0.0.1',resolve));
const origin=`http://127.0.0.1:${server.address().port}`;
const chrome = process.env.CHROME_PATH || 'C:\\Program Files\\Google\\Chrome\\Application\\chrome.exe';
const profile = await mkdtemp(path.join(tmpdir(), 'hub-chat-test-'));
const child = spawn(chrome, ['--headless=new','--no-first-run','--no-default-browser-check','--disable-gpu','--remote-debugging-port=0',`--user-data-dir=${profile}`,'about:blank'], { stdio:'ignore' });
let ws;
try {
  let port;
  for(let i=0;i<100;i++){try{port=Number((await readFile(path.join(profile,'DevToolsActivePort'),'utf8')).split('\n')[0]);break;}catch{await new Promise(r=>setTimeout(r,100));}}
  assert.ok(port);
  const tabs=await(await fetch(`http://127.0.0.1:${port}/json/list`)).json();
  ws=new WebSocket(tabs[0].webSocketDebuggerUrl);
  await new Promise(resolve=>ws.addEventListener('open',resolve,{once:true}));
  let serial=0;const pending=new Map();
  function command(method,params={}){const id=++serial;return new Promise((resolve,reject)=>{pending.set(id,{resolve,reject});ws.send(JSON.stringify({id,method,params}));});}
  ws.addEventListener('message',event=>{const d=JSON.parse(event.data),p=pending.get(d.id);if(p){pending.delete(d.id);d.error?p.reject(Error(d.error.message)):p.resolve(d.result);}});
  async function run(expression){const x=await command('Runtime.evaluate',{expression,returnByValue:true,awaitPromise:true});if(x.exceptionDetails)throw Error(JSON.stringify(x.exceptionDetails));return x.result.value;}
  async function wait(expression){for(let i=0;i<80;i++){if(await run(expression))return;await new Promise(r=>setTimeout(r,100));}throw Error(expression);}
  await command('Page.enable');
  await command('Emulation.setFocusEmulationEnabled',{enabled:true});
  for (const loggedIn of [false,true]) {
    admin=loggedIn;
    await command('Page.navigate',{url:origin});
    await wait(loggedIn ? '!document.querySelector("#dashboard").hidden' : '!document.querySelector("#welcome").hidden');
    await wait('[...document.images].every(i=>i.complete && i.naturalWidth>0)');
    assert.equal(await run('!!document.querySelector("#logo,.tunnel")'),false);
    for (const theme of ['light','dark']) {
      await run(`document.documentElement.dataset.theme='${theme}'`);
      assert.equal(await run('getComputedStyle(document.body).color'),theme==='light'?'rgb(28, 28, 30)':'rgb(242, 242, 247)');
      for(const width of [1440,390,320]) {
        await command('Emulation.setDeviceMetricsOverride',{width,height:900,deviceScaleFactor:1,mobile:false});
        await wait(`innerWidth===${width}`);
        assert.equal(await run('document.documentElement.scrollWidth<=innerWidth'),true,`${loggedIn}/${theme}/${width} overflow`);
      }
    }
    if(loggedIn){
      await run('document.querySelector("[data-tab=accounts]").click()');
      await wait('document.querySelector("#title").textContent==="账号管理"');
      await run('document.querySelector("#add").click()');
      await wait('document.querySelector("dialog").open');
      await run('document.querySelector("dialog input").focus()');
      await wait('getComputedStyle(document.querySelector("dialog input")).borderTopColor === "rgb(116, 174, 255)"');
      await command('Input.dispatchKeyEvent',{type:'keyDown',key:'Escape',code:'Escape',windowsVirtualKeyCode:27});
      await wait('!document.querySelector("dialog").open');
    }
  }
  console.log('Gateway 浏览器检查通过：品牌图片、登录/管理/空状态、浅深主题、1440/390/320、输入焦点与 Esc。');
} finally { ws?.close();child.kill();await new Promise(resolve=>server.close(resolve));await rm(profile,{recursive:true,force:true,maxRetries:5,retryDelay:100}); }

