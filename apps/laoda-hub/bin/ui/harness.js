(()=>{

const root=document.querySelector('#harness-view');
const toolbar=document.querySelector('#conversation-toolbar'), sidebar=root.querySelector('#conversation-sidebar')
const sidebarMedia=matchMedia('(max-width:767px)')
const $=s=>root.querySelector(s)||toolbar.querySelector(s), box=$('#prompt'), form=$('#composer'), submit=$('#submit'), scroller=$('#scroll')
let current=null, active=Number(location.hash.slice(1))||null, writing=false, version=0, timer, lastMessages='', connected=false
const drafts=new Map()
const picker=$('#modelSelect')
const effort=$("#effort"), speed=$("#speed")
const labels={minimal:"极低",low:"低",medium:"中",high:"高",xhigh:"超高",max:"最高"}
const selections=new Map()
let levels={}, displayedModel
function showGeneration(id){
 if(displayedModel===id)return
 displayedModel=id
 const keys=Object.keys(levels[id]||{})
 const ordered=[...new Set([...Object.keys(labels),...keys])].filter(k=>keys.includes(k))
 effort.replaceChildren(new Option("由上游决定",""),...ordered.map(k=>new Option(Object.hasOwn(labels,k)?labels[k]:k,k)))
 effort.value=selections.get(id)||""
 effort.disabled=!keys.length||!!current?.run
}
effort.onchange=()=>selections.set(displayedModel,effort.value)
let newModel='', lastModels=''
let contextWindows={}, older=[], cursor=0, offset=0
$('#compact').onclick=()=>request('send',{text:'/compact',model:picker.value})
function showContext(id){
 const used=current ? (current.model===id ? current.context_tokens??current.estimate : null) : 0
 const limit=contextWindows[id], known=Number.isFinite(used), capped=Number.isFinite(limit)&&limit>0
 const meter=$('#context progress'), info=$('#context')
 meter.hidden=!(known&&capped)
 let text=(current?.estimate!=null?'上下文 ≈':'上下文 ')+(known?used.toLocaleString():'—')+(capped?' / '+limit.toLocaleString():'')+' tokens'
 if(!meter.hidden){
  meter.max=limit
  meter.value=used
  text+=' · '+(100*used/limit).toFixed(1)+'%'
 }
 info.classList.toggle('warn',known&&capped&&used>=limit*0.8)
 info.title=current?.estimate!=null?'摘要与保留问答的估算用量，下次模型回复后校正。':(known?'最近一次已完成请求的输入和输出总量，不含尚未发送的内容。':'暂无当前模型的用量数据。')+(capped?'':'未配置 contextWindow。')
 $('#context span').textContent=text
}
function showModel(id){
 showContext(id)
 showGeneration(id)
 picker.value=id
 picker.setAttribute('aria-label','切换模型，当前：'+id)
 $('#model span').textContent=id
 $('#model').title=current?.run?'生成结束后可切换模型':$('#provider').textContent+' / '+id
}
picker.onchange=()=>{
 const model=picker.value
 showModel(model)
 if(current)request('set_model',{model})
 else newModel=model
}
function el(tag,cls='',text=''){
 const n=document.createElement(tag); n.className=cls; n.textContent=text; return n
}
function icon(id){
 const ns='http://www.w3.org/2000/svg', s=document.createElementNS(ns,'svg'), u=document.createElementNS(ns,'use')
 u.setAttribute('href','#'+id);s.append(u); if(id==='brand')s.classList.add('mark');return s
}
function report(message=''){$('#error').hidden=!message;$('#error').textContent=message}
function controls(){
 const stop=!!current?.run
 $('#compact').disabled=writing||!connected||stop||!current
 picker.disabled=writing||!connected||stop
 speed.disabled=picker.disabled
 effort.disabled=picker.disabled||effort.options.length<2
 submit.disabled=writing||!connected||(!stop&&!box.value.trim())
 submit.setAttribute('aria-label',stop?'停止生成':'发送')
 submit.title=submit.getAttribute('aria-label')
 submit.querySelector('use').setAttribute('href',stop?'#stop':'#arrow')
}
function resize(){
 box.style.height='auto';box.style.height=box.scrollHeight+'px';controls()
}
function syncSidebar(){
 const expanded=sidebarMedia.matches?root.classList.contains('menu'):!root.classList.contains('collapsed')
 $('#menu').setAttribute('aria-expanded',String(expanded))
 $('#menu').setAttribute('aria-label',expanded?'收起会话侧栏':'展开会话侧栏')
 $('#menu').title=$('#menu').getAttribute('aria-label')
 sidebar.inert=!expanded
 $('main').inert=sidebarMedia.matches&&expanded
}
function showMenu(restoreFocus=false){
 const wasOpen=root.classList.contains('menu')
 root.classList.remove('menu');syncSidebar()
 if(wasOpen&&(restoreFocus||sidebar.contains(document.activeElement)))$('#menu').focus()
}
function navigate(id){
 if(writing)return
 drafts.set(active,box.value)
 box.value=drafts.get(id)||''
 active=id;current=null;lastMessages='';showMenu();report()
 $('#messages').replaceChildren()
 $('main').classList.toggle('fresh',!id)
 connected=false;resize()
 request('state')
 if(!id)box.focus()
}
function renderHistory(list){
 const nav=$('#history');nav.replaceChildren()
 if(!list.length)nav.append(el('div','empty','暂无对话'))
 for(const c of list){
  const row=el('div','row'+(active===c.id?' active':''))
  const button=el('button','title')
  button.append(icon(c.busy?'clock':'bubble'),el('span','',c.title))
  button.title=c.title;button.onclick=()=>navigate(c.id)
  row.append(button)
  if(!c.busy){
   const del=el('button','icon remove');del.append(icon('trash'));del.title='删除对话';del.setAttribute('aria-label',del.title)
   del.onclick=()=>{if(confirm('删除这段对话及其全部消息？'))request('delete',{id:c.id})}
   row.append(del)
  }
  nav.append(row)
 }
}
const jobs=new Map(), finished=new Map(), expanded=new Set()
const states={starting:'启动中',running:'运行中',background:'后台运行',success:'已结束',failed:'失败',timeout:'超时',stopped:'已停止',lost:'状态未知'}
async function processApi(action,{session,execution_id},logs=false){
 const r=await fetch('/api/harness',{method:'POST',headers:{'Content-Type':'application/json','x-laoda-console':'1'},body:JSON.stringify({action,session,execution_id,logs}),signal:AbortSignal.timeout(8000)})
 if(!r.ok)throw Error(await r.text())
 return r.json()
}
function execution(task,panel=false){
 const id=task.execution_id,key=(panel?'panel':'chat')+id
 const row=el('details','execution'),head=el('summary'),status=el('b'),cmd=el('code','',task.command.split('\n')[0]),meta=el('div','meta'),out=el('pre'),stop=el('button','','停止进程树')
 head.append(status,cmd);row.append(head,meta,stop,out)
 row.open=expanded.has(key)
 let loading=false,done=false
 function paint(t){
  const duration=Math.max(0,t.duration_ms??Date.now()-t.started)
  const live=jobs.has(id)
  status.textContent=(live?'● ':'')+(states[t.status]||t.status)+(t.status==='lost'?'':` · ${(duration/1000).toFixed(1)}s`)+(t.ports?.length?' · :'+t.ports.join(' :'):'')
  status.className=live?'live':['failed','timeout'].includes(t.status)?'error':''
  meta.textContent=[new Date(t.started).toLocaleString(),t.cwd,t.pid&&`Shell PID ${t.pid}`,t.pids?.length?`活动 PID / 组 ${t.pids.join(', ')}`:'',t.programs?.length?`运行中 ${t.programs.join(", ")}`:t.observed?.length?`曾观察到 ${t.observed.join(", ")}`:"",t.exit_code!=null?`Shell 退出码 ${t.exit_code}`:'',t.error].filter(Boolean).join(' · ')
  stop.hidden=!live
  if(t.stdout!=null){
   const text=`${t.command}\n\nstdout${t.stdout_truncated?'（已截断）':''}\n${t.stdout}\n\nstderr${t.stderr_truncated?'（已截断）':''}\n${t.stderr}`
   if(out.textContent!==text)out.textContent=text
  }
 }
 row.refresh=async()=>{
  const t=jobs.get(id)||finished.get(id)
  paint(t||task)
  if(loading||done||t&&!row.open)return
  loading=true
  try{
   const info=await processApi('process_info',task,row.open)
   if(info.duration_ms!=null||info.status==='lost'){
    const {stdout,stderr,...summary}=info
    finished.set(id,summary);done=stdout!=null
   }
   paint(info)
  }catch(e){status.textContent='记录不可用';meta.textContent=e.message}
  finally{loading=false}
 }
 row.ontoggle=()=>{if(row.open){expanded.add(key);row.refresh()}else expanded.delete(key)}
 stop.onclick=async()=>{
  if(!confirm(`停止此任务及其子进程？\n${task.command}`))return
  try{await processApi('process_stop',task);stop.disabled=true;request('state')}catch(e){alert(e.message)}
 }
 row.refresh();return row
}
const panel=$('#processPanel')
$('#processButton').onclick=()=>{panel.showModal();updatePanel()}
$('#closePanel').onclick=()=>panel.close()
panel.onclose=()=>$("#processRows").replaceChildren()
function updatePanel(){
 const list=$('#processRows')
 if(!panel.open)return
 const existing=new Map(Array.from(list.children,n=>[n.taskId,n]))
 for(const t of jobs.values()){
  const id=t.execution_id
  if(existing.has(id)){existing.delete(id);continue}
  const item=el('div'),link=el('button','source','来源：'+(t.title||t.session)+' ↗')
  item.taskId=id;link.onclick=()=>{panel.close();navigate(t.session)}
  item.append(link,execution(t,true));list.append(item)
 }
 existing.forEach(n=>n.remove());$('#noProcesses').hidden=!!jobs.size
}
function syncJobs(data){
 jobs.clear()
 for(const t of data.processes||[]){t.title=data.chats.find(c=>c.id===t.session)?.title;jobs.set(t.execution_id,t)}
 $('#processButton').hidden=!data.shell
 $('#process-count').textContent=jobs.size
 $('#processButton').title='运行中的程序：'+jobs.size+' 个'
 $('#processButton').setAttribute('aria-label',$('#processButton').title)
 updatePanel()
 root.querySelectorAll('.execution').forEach(row=>row.refresh())
}
// Never interpret chat text as HTML or fetch remote images from messages.
const md=window.markdownit({html:false,breaks:true}).disable('image')
md.validateLink=url=>/^(https?:\/\/|mailto:)/i.test(url)
function markdown(text,body=el('div','chat-md')){
 const template=document.createElement('template')
 template.innerHTML=md.render(text)
 // Keep completed blocks in place while the last paragraph streams in.
 let old=body.firstChild
 for(const node of Array.from(template.content.childNodes)){
  if(!old){body.append(node);continue}
  const next=old.nextSibling
  if(!old.isEqualNode(node))old.replaceWith(node)
  old=next
 }
 while(old){const next=old.nextSibling;old.remove();old=next}
 return body
}
function message(m){
 if(m.task)return execution(m.task)
 if(m.role==='compact'){
  const c=m.checkpoint, row=el('details','compact')
  row.append(el('summary','',`第 ${c.count} 次压缩 · ≈${c.before.toLocaleString()} → ≈${c.after.toLocaleString()} tokens · 查看摘要`),markdown(c.summary))
  return row
 }
 const row=el('div',m.role)
 if(m.role==='tool'){
  const label=({list_directory:'列出目录',read_file:'读取文件',search_files:'搜索文件',write_file:'写入文件',apply_patch:'修改文件',shell:'执行命令'})[m.name]||m.name
  row.append(el('b','',label),el('code','',m.path),el('span',m.error?'error':'',m.error|| (m.bytes!=null?m.bytes+' 字节':'完成')))
 }else if(m.role==='assistant'){
  row.classList.add('message');row.append(icon('brand'),markdown(m.text))
  if(m.model)row.title=m.model
 }else if(m.role==='user'){
  row.classList.add('message');row.append(markdown(m.text))
 }else row.textContent=m.text
 return row
}
function renderLog(){
 const log=$('#messages'), rows=new Map(Array.from(log.children,n=>[n.logKey,n]))
 const nodes=[]
 function add(key,m){
  const signature=JSON.stringify(m)
  let row=rows.get(key)
  if(row?.signature!==signature){
   if(m.role==='assistant'&&row?.classList.contains('assistant')){
    markdown(m.text,row.lastElementChild);row.title=m.model||''
   }else row=m.role==='thinking'?el('div','thinking',m.text):message(m)
   row.logKey=key;row.signature=signature
  }
  nodes.push(row)
 }
 if(cursor||offset){
  const button=rows.get('older')||el('button','','加载更早的消息')
  button.logKey=button.id='older'
  button.onclick=()=>request('older',{before:cursor,offset});nodes.push(button)
 }
 const all=older.concat(current?.messages||[]), first=all[0]
 if(first?.role==='compact'&&first.pending)add('pending',{role:'user',text:first.pending})
 // Positions stay stable when the server's 50-message window advances.
 const prefix=`${active}:${current?.before}:`, start=(current?.offset||0)-older.length
 all.forEach((m,i)=>add(prefix+(start+i),m))
 if(current?.run)add(prefix+(start+all.length),current.preview?
  {role:'assistant',text:current.preview}:{role:'thinking',text:current.compacting?'正在压缩上下文…':'正在思考…'})
 const keep=new Set(nodes)
 for(const row of rows.values())if(!keep.has(row))row.remove()
 nodes.forEach((row,i)=>{if(log.children[i]!==row)log.insertBefore(row,log.children[i]||null)})
}
let lastHistory=''
function render(data){
 const follow=!lastMessages||active!==data.current?.id||scroller.scrollHeight-scroller.scrollTop-scroller.clientHeight<=4
 if(!current||current.id!==data.current?.id||current.before!==data.current?.before){
  older=[];cursor=data.current?.before||0;offset=data.current?.offset||0
 }else if(current.offset!==data.current.offset){
  const moved=data.current.offset-current.offset
  if((older.length||!follow)&&moved>0&&moved<=current.messages.length)older.push(...current.messages.slice(0,moved))
  else{older=[];cursor=data.current.before;offset=data.current.offset}
 }
 const previous=active
 current=data.current;active=current?.id||null
 if(previous!==active)box.value=drafts.get(active)||''
 if(location.hash!==(active?'#'+active:''))history.replaceState(null,'',location.pathname+location.search+(active?'#'+active:''))
 $('#provider').textContent=data.provider
 $('#unsaved').hidden=!data.unsaved
 $('#tool-status').textContent=data.shell?'已启用本机文件与 '+data.shell+' 工具':'纯对话 · 本机工具已关闭'
 contextWindows=data.context_windows||{}
 levels=data.levels||{}
 const ids=JSON.stringify([data.models,levels])
 if(lastModels!==ids){
  displayedModel=undefined
  picker.replaceChildren(...data.models.map(id=>new Option(id,id)))
  lastModels=ids
 }
 showModel(current?.model||(data.models.includes(newModel)?newModel:data.model))
 $('#title').textContent=current?.title||'新对话'
 $('#title').title=$('#title').textContent
 const progress=$('#progress')
 progress.hidden=!current?.run
 progress.textContent=current?.compacting?'正在压缩…':current?.run ? '模型请求 '+current.requests+' / '+current.max_steps : ''
 $('main').classList.toggle('fresh',!current)
 const historyKey=JSON.stringify([active,data.chats])
 if(historyKey!==lastHistory){renderHistory(data.chats);lastHistory=historyKey}
 syncJobs(data)
 const state=JSON.stringify([active,current?.before,current?.offset,current?.messages,current?.run,current?.preview,current?.compacting])
 if(state!==lastMessages){
  renderLog()
  lastMessages=state
  if(previous!==active)resize()
  if(follow)scroller.scrollTop=scroller.scrollHeight
 }
}
async function request(action,extra={}){
 if(writing)return
 clearTimeout(timer)
 const seq=++version
 writing=action!=='state'
 if(writing)report()
 controls()
 try{
  const r=await fetch('/api/harness',{method:'POST',headers:{'Content-Type':'application/json','x-laoda-console':'1'},body:JSON.stringify({action,id:active,...extra}),signal:AbortSignal.timeout(10000)})
  const text=await r.text()
  if(version!==seq)return
  if(!r.ok){
   if(action==='set_model'&&current)showModel(current.model)
   connected=false;try{report(JSON.parse(text).error||text)}catch{report(text)};return
  }
  const data=JSON.parse(text)
  if(action==='older'){
   const height=scroller.scrollHeight, top=scroller.scrollTop
   older=data.messages.concat(older);cursor=data.before;offset=data.offset||0;renderLog()
   scroller.scrollTop=top+scroller.scrollHeight-height;return
  }
  if(!connected)report()
  connected=true
  if(action==='send'){
   if(box.value.trim()===extra.text)box.value=''
   drafts.delete(active);lastMessages='';resize();box.focus()
  }
  if(action==='delete'){
   for(const [id,t] of finished)if(t.session===extra.id)finished.delete(id)
   drafts.delete(extra.id)
   if(active!==extra.id&&current)data.current=current
  }
  render(data)
 }catch(err){
  if(version!==seq)return
  connected=false;report('无法连接本地服务，正在重试…')
 }finally{
  if(version===seq){
   writing=false;controls()
   $('#connection').textContent=connected?'本地服务在线':'连接中断'
   root.classList.toggle('offline',!connected)
   timer=setTimeout(()=>request('state'),!connected?2500:current?.run?320:jobs.size?1200:5000)
  }
 }
}
$('#menu').onclick=()=>{
 root.classList.toggle(sidebarMedia.matches?'menu':'collapsed');syncSidebar()
 if(sidebarMedia.matches&&root.classList.contains('menu'))$('#new').focus()
}
$('#overlay').onclick=$('#closeMenu').onclick=()=>showMenu(true)
$('#new').onclick=()=>navigate(null)
document.addEventListener('keydown',e=>{if(e.key==='Escape')showMenu(true)})
sidebarMedia.addEventListener('change',()=>{
 showMenu()
 if(sidebar.inert&&sidebar.contains(document.activeElement))$('#menu').focus()
})
window.addEventListener('hub-module-menu-opening',()=>showMenu())
window.addEventListener('hub-module-changed',()=>showMenu())
syncSidebar()
box.oninput=resize
box.onkeydown=e=>{
 if(e.key==='Enter'&&!e.shiftKey&&!e.isComposing){e.preventDefault();if(!current?.run&&!submit.disabled)form.requestSubmit()}
}
form.onsubmit=e=>{
 e.preventDefault()
 if(submit.disabled)return
 if(current?.run)request('stop',{run:current.run})
 else request('send',{text:box.value.trim(),model:picker.value,level:effort.value||undefined,priority:speed.value==="priority"})
}
window.addEventListener('hub-modules-changed',()=>{connected=false;request('state')});
request('state')

})();
