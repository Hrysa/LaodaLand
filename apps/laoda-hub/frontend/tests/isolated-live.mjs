// Isolated same-origin browser integration: real Hub binary, temporary data, simulated home; no user credentials/devices.
import { spawn } from 'node:child_process';
import { mkdtemp, readFile, writeFile, rm } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import path from 'node:path';
import net from 'node:net';
import assert from 'node:assert/strict';

const temp=await mkdtemp(path.join(tmpdir(),'hub-app-integration-'));
const chrome=process.env.CHROME_PATH||'C:\\Program Files\\Google\\Chrome\\Application\\chrome.exe';
let server, browser, ws;
try {
  await writeFile(path.join(temp,'settings.json'),JSON.stringify({harness:{enabled:false},proxy:{enabled:false}}));
  const reserve=net.createServer();await new Promise(resolve=>reserve.listen(0,'127.0.0.1',resolve));const port=reserve.address().port;await new Promise(resolve=>reserve.close(resolve));
  const origin=`http://127.0.0.1:${port}`;
  server=spawn(path.resolve('target/debug/laoda-hub.exe'),[],{env:{...process.env,LAODA_DATA_DIR:temp,LAODA_BIND:'127.0.0.1:0',LAODA_ADMIN_BIND:`127.0.0.1:${port}`,LAODA_AGENT:'demo',MIOT_PROFILE:'disabled',CODEX_HOME:path.join(temp,'codex')},stdio:'ignore'});
  let ready=false;
  for(let i=0;i<120;i++){if(server.exitCode!==null)throw Error(`隔离 Hub 意外退出: ${server.exitCode}`);try{const r=await fetch(`${origin}/api/state`);if(r.ok){ready=true;break;}}catch{}await new Promise(r=>setTimeout(r,100));}
  assert.ok(ready,'隔离 Hub 未启动');
  const preview=await fetch(`${origin}/app.html`);
  assert.equal(preview.status,200,'真实 Hub 未内嵌预览入口');
  assert.match(await preview.text(),/assets\/app-/,'入口未引用构建资源');
  assert.equal((await fetch(`${origin}/assets/nonexistent.js`)).status,404,'非构建资源不应被公开');
  const root=await fetch(`${origin}/`);
  assert.equal(root.status,200,'新生产入口不可用');
  assert.match(await root.text(),/assets\/app-/,'生产根入口未切换到 Svelte');
  const legacy=await (await fetch(`${origin}/legacy.html`)).text();
  assert.match(legacy,/home-view/,'旧版回退入口不可用');
  browser=spawn(chrome,['--headless=new','--no-first-run','--no-default-browser-check','--disable-gpu','--remote-debugging-port=0',`--user-data-dir=${path.join(temp,'chrome')}`,'about:blank'],{stdio:'ignore'});
  let debug;
  for(let i=0;i<100;i++){try{debug=Number((await readFile(path.join(temp,'chrome','DevToolsActivePort'),'utf8')).split('\n')[0]);break;}catch{await new Promise(r=>setTimeout(r,100));}}
  assert.ok(debug,'Chrome 未启动');
  const tabs=await(await fetch(`http://127.0.0.1:${debug}/json/list`)).json();ws=new WebSocket(tabs[0].webSocketDebuggerUrl);
  await new Promise((resolve,reject)=>{ws.addEventListener('open',resolve,{once:true});ws.addEventListener('error',reject,{once:true});});
  let serial=0;const pending=new Map();const responses=[];
  function command(method,params={}){const id=++serial;return new Promise((resolve,reject)=>{pending.set(id,{resolve,reject});ws.send(JSON.stringify({id,method,params}));});}
  ws.addEventListener('message',event=>{
    const msg=JSON.parse(event.data);
    if(msg.method==='Network.responseReceived'&&msg.params.response.url.startsWith(`${origin}/`))responses.push([new URL(msg.params.response.url).pathname,msg.params.response.status]);
    const p=pending.get(msg.id);if(p){pending.delete(msg.id);msg.error?p.reject(Error(msg.error.message)):p.resolve(msg.result);}
  });
  async function run(expression){const x=await command('Runtime.evaluate',{expression,returnByValue:true,awaitPromise:true});if(x.exceptionDetails)throw Error(x.exceptionDetails.text);return x.result.value;}
  async function wait(expression){for(let i=0;i<100;i++){if(await run(expression))return;await new Promise(r=>setTimeout(r,100));}throw Error(`未出现预期状态: ${expression}`);}
  await command('Page.enable');await command('Network.enable');
  await command('Page.navigate',{url:`${origin}/?view=home`});
  await wait("document.querySelector('#home-select')?.value");
  assert.ok(responses.some(([p,s])=>p==='/'&&s===200),'浏览器未收到新首页');
  assert.ok(responses.some(([p,s])=>p.startsWith('/assets/')&&s===200),'浏览器未从真实 Hub 收到内嵌 JS/CSS');
  assert.equal(await run("document.querySelector('#home-select').selectedOptions[0].textContent"),'模拟家庭');
  await run("(() => {let x=document.querySelector('#home-input');x.value='查询客厅灯';x.dispatchEvent(new Event('input',{bubbles:true}));document.querySelector('form').requestSubmit();})()");
  await wait("document.querySelector('.result h3')?.textContent === '已完成'");
  assert.ok(await run("document.querySelector('.result pre').textContent.length > 0"),'真实任务结果为空');
  await run("document.querySelector('a[href=\"?view=settings\"]').click()");
  await wait("document.querySelector('#settings-theme')?.value === 'system'");
  await run("(() => {let x=document.querySelector('#settings-theme');x.value='dark';x.dispatchEvent(new Event('change',{bubbles:true}));})()");
  await wait("document.documentElement.dataset.theme === 'dark'");
  await wait("document.querySelector('#settings-theme')?.value === 'dark' && !document.querySelector('#settings-theme').disabled");
  const validity=await run("[...document.querySelectorAll('.app-panels > div:not([hidden]) form :invalid')].map(x => [x.id,x.validationMessage])");
  assert.deepEqual(validity,[],'设置表单存在未通过校验的字段');
  await run("document.querySelector('.app-panels > div:not([hidden]) form').requestSubmit()");
  try { await wait("document.querySelector('.save-row')?.textContent.includes('已保存')"); } catch(cause) { throw Error(`${cause.message}; UI=${await run("document.querySelector('.app-panels > div:not([hidden]) main')?.innerText.slice(-500)")}`); }
  const saved=JSON.parse(await readFile(path.join(temp,'settings.json'),'utf8'));
  assert.equal(saved.theme,'dark');
  await run("document.querySelector('a[href=\"?view=chat\"]').click()");
  await wait("!!document.querySelector('#chat-prompt')");
  assert.equal(await run("!!document.querySelector('#chat-theme')"),false,'对话页不提供外观快捷入口');
  assert.equal(await run("document.documentElement.dataset.theme"),'dark');
  await run("document.querySelector('a[href=\"?view=settings\"]').click()");
  await wait("document.querySelector('#settings-theme')?.value === 'dark'");
  assert.ok(responses.some(([p,s])=>p==='/api/home/v1/agent/runs'&&s>=200&&s<300),`真实任务提交未成功: ${JSON.stringify(responses)}`);
  assert.ok(responses.some(([p,s])=>p==='/api/settings'&&s===200),'真实设置提交未成功');
  console.log('隔离生产入口检查通过：真实 Hub 根路径直接提供 Svelte；旧界面仍可通过 /legacy.html 回退；临时数据上的家庭任务、外观与设置持久化通过。');
}finally{ws?.close();browser?.kill();server?.kill();await new Promise(r=>setTimeout(r,150));await rm(temp,{recursive:true,force:true,maxRetries:8,retryDelay:200});}
