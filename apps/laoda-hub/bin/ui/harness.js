(()=>{

const root=document.querySelector('#harness-view');
const toolbar=document.querySelector('#conversation-toolbar'), sidebar=root.querySelector('#conversation-sidebar')
const sidebarMedia=matchMedia('(max-width:767px)')
const $=s=>root.querySelector(s)||toolbar.querySelector(s), box=$('#prompt'), form=$('#composer'), submit=$('#submit'), scroller=$('#scroll')
let current=null, active=Number(location.hash.slice(1))||null, writing=false, version=0, timer, lastMessages='', connected=false
const drafts=new Map()
let view='chat', spaces=[], blocked=false, editing=null, spaceKey=''
const spaceDialog=$('#spaceDialog')
const workspace=id=>spaces.find(w=>w.id===Number(id))
const scopeOf=c=>c.workspace_id==null?c.kind:String(c.workspace_id)
const draftKey=()=>active??view
const displayPath=w=>w.root.replace(/^\\\\\?\\(?=[A-Za-z]:)/,'')
function editSpace(w){
 editing=w
 const restore=$('#restoreSpace')
 if(!spaceDialog.open){
  const removed=spaces.filter(item=>item.removed)
  $('#restoreField').hidden=!!w||!removed.length
  restore.replaceChildren(new Option('新建工作区',''),...removed.map(item=>new Option(item.name+' · '+displayPath(item),item.id)))
 }
 $('#spaceHeading').textContent=!w?'添加工作区':w.removed?'重新关联工作区':'编辑工作区'
 $('#spaceRoot').value=w?displayPath(w):''
 $('#spaceName').value=w?.name||''
 $('#removeSpace').hidden=!w||w.removed
 $('#spaceError').hidden=true
 if(!spaceDialog.open)spaceDialog.showModal()
}
$('#restoreSpace').onchange=e=>editSpace(workspace(e.target.value)||null)
$('#addSpace').onclick=()=>editSpace(null)
$('#cancelSpace').onclick=()=>spaceDialog.close()
$('#spaceForm').onsubmit=e=>{
 e.preventDefault()
 const path=$('#spaceRoot').value
 if(editing&&path!==displayPath(editing)&&!confirm('该工作区的所有对话都将改用新目录，确定继续？'))return
 request('workspace',{key:editing?.id,root:path,name:$('#spaceName').value.trim()})
}
const explorer=$('#spaceExplorer'), locationLabel=$('#spaceLocation'), directories=$('#spaceDirectories')
const browseStatus=$('#spaceBrowseStatus'), browseError=$('#spaceBrowseError'), retry=$('#spaceRetry')
const homeButton=$('#spaceHome'), parentButton=$('#spaceParent'), chooseButton=$('#chooseSpace')
let browseSerial=0, browsePath=null, listing=null
async function browse(path, focus=false){
 const serial=++browseSerial
 browsePath=path;listing=null
 locationLabel.textContent=path??'服务器主目录'
 directories.replaceChildren();directories.hidden=true;retry.hidden=true
 homeButton.disabled=parentButton.disabled=chooseButton.disabled=true
 browseError.textContent='';browseStatus.textContent='正在读取目录…'
 try{
  const response=await fetch('/api/explorer',{method:'POST',headers:{'Content-Type':'application/json','x-laoda-console':'1'},body:JSON.stringify({path}),signal:AbortSignal.timeout(45000)})
  const result=await response.json().catch(()=>({}))
  if(!response.ok)throw Error(result.error||`请求失败 (${response.status})`)
  if(serial!==browseSerial||!explorer.open)return
  listing=result;locationLabel.textContent=result.path
  parentButton.disabled=!result.parent;chooseButton.disabled=false
  for(const directory of result.directories){
   const li=document.createElement('li'), button=document.createElement('button')
   button.type='button';button.textContent=directory.name;button.onclick=()=>browse(directory.path,true)
   li.append(button);directories.append(li)
  }
  directories.hidden=!result.directories.length
  browseStatus.textContent=result.directories.length?'':'此目录没有可显示的子目录。'
 }catch(error){
  if(serial!==browseSerial||!explorer.open)return
  browseStatus.textContent='';browseError.textContent=error.message;retry.hidden=false
 }finally{
  if(serial===browseSerial&&explorer.open){homeButton.disabled=false;if(focus)locationLabel.focus()}
 }
}
$('#browseSpace').onclick=()=>{explorer.showModal();browse($('#spaceRoot').value||null)}
$('#cancelBrowse').onclick=()=>explorer.close()
explorer.onclose=()=>{$('#browseSpace').focus()}
homeButton.onclick=()=>browse(null,true)
parentButton.onclick=()=>browse(listing.parent,true)
retry.onclick=()=>browse(browsePath,true)
chooseButton.onclick=()=>{if(listing){$('#spaceRoot').value=listing.path;explorer.close()}}
$('#removeSpace').onclick=()=>{
 if(confirm('移除工作区？项目文件不会删除。原对话将保留，可从工作区「＋」恢复。'))request('workspace',{key:editing.id,remove:true})
}
$('#scopes').onclick=e=>{
 const target=e.target.closest('[data-view]')
 if(target)navigate(null,target.dataset.view,true)
}
function renderScopes(data){
 spaces=data.workspaces||[]
 let ws=workspace(current?current.workspace_id:view)
 if(!current&&ws?.removed){drafts.set(view,box.value);view='harness';ws=null;box.value=drafts.get(view)||'';resize()}
 if(current)view=scopeOf(current)
 const plain=view==='chat'
 blocked=!!(current?current.workspace_id:Number(view))&&!ws?.available
 const key=JSON.stringify(spaces)
 if(spaceKey!==key){
  spaceKey=key;const list=$('#spaces');list.replaceChildren()
  for(const w of spaces.filter(w=>!w.removed)){
   const row=el('div','sideItem'),link=el('button','title'),edit=el('button','ul-icon-button','···')
   link.append(el('span','',w.name+(w.available?'':' · 目录失效')))
   link.dataset.view=String(w.id);link.title=displayPath(w)
   edit.title='编辑工作区 '+w.name;edit.setAttribute('aria-label',edit.title);edit.onclick=()=>editSpace(w)
   row.append(link,edit);list.append(row)
  }
 }
 for(const b of $('#scopes').querySelectorAll('[data-view]')){
  if(b.dataset.view===view)b.setAttribute('aria-current','page');else b.removeAttribute('aria-current')
 }
 const status=$('#tool-status')
 status.title=ws?displayPath(ws):''
 status.textContent=plain?'Chat · 无本机工具':blocked?'工作区不可用，请重新关联':(ws?ws.name+' · ':'')+'Harness · '+(data.shell?'文件与 '+data.shell:'工具已关闭')
 $('#welcome h1').textContent=plain?'今天想聊点什么？':'要完成什么任务？'
 $('#processButton').hidden=plain||!data.shell
}

const picker=$('#modelSelect'), effort=$('#effort'), speed=$('#speed')
const generation=$('#generation'), trigger=$('#generation-trigger'), menu=$('#generation-menu'), modelOptions=$('#model-options')
function closeGeneration(){menu.hidden=true;trigger.setAttribute('aria-expanded','false')}
trigger.onclick=()=>{
 if(!menu.hidden){closeGeneration();return}
 const rect=trigger.getBoundingClientRect(), width=Math.min(304,innerWidth-32)
 const above=rect.top-16, below=innerHeight-rect.bottom-16
 const placeBelow=above<300&&below>above
 const space=Math.max(0,placeBelow?below:above)
 menu.style.left=Math.max(16,Math.min(rect.left,innerWidth-width-16))+'px'
 menu.style.top=placeBelow?rect.bottom+8+'px':'auto'
 menu.style.bottom=placeBelow?'auto':innerHeight-rect.top+8+'px'
 menu.style.setProperty('--generation-space',Math.min(440,space)+'px')
 menu.hidden=false;trigger.setAttribute('aria-expanded','true')
 modelOptions.querySelector('[aria-pressed="true"]')?.focus()
}
modelOptions.onclick=e=>{
 const button=e.target.closest('button[data-model]')
 if(!button||button.disabled)return
 picker.value=button.dataset.model
 picker.onchange()
 closeGeneration();trigger.focus()
}
document.addEventListener('pointerdown',e=>{if(!generation.contains(e.target))closeGeneration()})
document.addEventListener('focusin',e=>{if(!generation.contains(e.target))closeGeneration()})
document.addEventListener('scroll',e=>{if(!menu.hidden&&e.target!==menu){closeGeneration();trigger.focus({preventScroll:true})}},true)
window.addEventListener('resize',()=>{if(!menu.hidden){closeGeneration();trigger.focus({preventScroll:true})}})
generation.addEventListener('keydown',e=>{if(e.key==='Escape'&&!menu.hidden){e.stopPropagation();closeGeneration();trigger.focus()}})
const labels={minimal:"\u6781\u4f4e",low:"\u4f4e",medium:"\u4e2d",high:"\u9ad8",xhigh:"\u8d85\u9ad8",max:"\u6700\u9ad8"}
let levels={}, displayedModel
function summary(){const text=[picker.value,effort.value?effort.selectedOptions[0]?.textContent:'',speed.value?'Fast':''].filter(Boolean).join(' \u00b7 ');$('#generation-summary').textContent=text||'\u9009\u62e9\u6a21\u578b';trigger.title=text}
function showGeneration(id,level=''){
 if(displayedModel!==id){
  displayedModel=id
  const keys=Object.keys(levels[id]||{})
  const ordered=[...new Set([...Object.keys(labels),...keys])].filter(k=>keys.includes(k))
  effort.replaceChildren(new Option("\u7531\u4e0a\u6e38\u51b3\u5b9a",""),...ordered.map(k=>new Option(Object.hasOwn(labels,k)?labels[k]:k,k)))
 }
 effort.value=level||''
 if(!effort.value)effort.value=''
 summary()
}
const draftGeneration=(()=>{try{return JSON.parse(localStorage.getItem('hub-generation')||'{}')}catch{return {}}})()
function rememberGeneration(){if(!current){Object.assign(draftGeneration,{model:picker.value,level:effort.value,priority:speed.value==='priority'});try{localStorage.setItem('hub-generation',JSON.stringify(draftGeneration))}catch{}}}
function saveGeneration(){summary();if(current)request('set_generation',{level:effort.value||null,priority:speed.value==='priority'});else rememberGeneration()}
effort.onchange=saveGeneration
speed.onchange=saveGeneration
let newModel='', lastModels=''
let contextWindows={}, older=[], cursor=0, offset=0
$('#compact').onclick=()=>request('send',{text:'/compact',model:picker.value,level:effort.value||undefined,priority:speed.value==='priority'})
function showContext(id){
 const used=current ? (current.model===id ? current.context_tokens??current.estimate : null) : 0
 const limit=contextWindows[id], known=Number.isFinite(used), capped=Number.isFinite(limit)&&limit>0
 const meter=$('.context-meter'), tip=$('#context-tip')
 const percent=known&&capped?Math.min(100,100*used/limit):0
 meter.style.setProperty('--context-fill',String(percent))
 if(known&&capped)meter.setAttribute('aria-valuenow',String(Math.round(percent)));else meter.removeAttribute('aria-valuenow')
 if(capped)meter.setAttribute('aria-valuemax','100');else meter.removeAttribute('aria-valuemax')
 const format=n=>Number((n/1000).toFixed(1))+'k'
 tip.textContent=(known?format(used):'\u2014')+'/'+(capped?format(limit):'\u2014')+' '+(known&&capped?Math.round(100*used/limit)+'%':'\u2014')
 meter.classList.toggle('warn',known&&capped&&used>=limit*0.8)
 meter.setAttribute('aria-valuetext',(current?.estimate!=null?'\u4f30\u7b97\u4e0a\u4e0b\u6587 ':'\u4e0a\u4e0b\u6587 ')+tip.textContent)
 meter.setAttribute('aria-description',current?.estimate!=null?'摘要与保留问答的估算用量，下次模型回复后校正。':(known?'最近一次已完成请求的输入和输出总量。':'暂无当前模型的用量数据。'))
}
function showModel(id,level=''){
 picker.value=id
 for(const button of modelOptions.querySelectorAll('button')){
  const selected=button.dataset.model===id
  button.setAttribute('aria-pressed',String(selected))
  button.querySelector('.model-check').hidden=!selected
 }
 showGeneration(id,level)
 showContext(id)
}
picker.onchange=()=>{
 const model=picker.value
 showModel(model,current?.model===model?current.level:'')
 if(current)request('set_model',{model})
 else {newModel=model;rememberGeneration()}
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
 $('#compact').disabled=writing||!connected||stop||!current||blocked
 trigger.disabled=writing||!connected||stop
 for(const button of modelOptions.querySelectorAll('button'))button.disabled=trigger.disabled
 speed.disabled=trigger.disabled
 effort.disabled=trigger.disabled||effort.options.length<2
 submit.disabled=writing||!connected||(!stop&&(blocked||!box.value.trim()))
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
function navigate(id,next=view,keepOpen=false){
 if(writing)return
 drafts.set(draftKey(),box.value)
 view=next;box.value=drafts.get(id??view)||''
 active=id;current=null;lastMessages='';closeGeneration();if(!keepOpen)showMenu();report()
 $('#messages').replaceChildren()
 $('main').classList.toggle('fresh',!id)
 connected=false;resize()
 request('state')
 if(!id&&!keepOpen)box.focus()
}
function renderHistory(list){
 const nav=$('#history');nav.replaceChildren()
 if(!list.length)nav.append(el('div','empty','暂无对话'))
 for(const c of list){
  const row=el('div','row sideItem'+(active===c.id?' active':''))
  const button=el('button','title')
  button.append(icon(c.busy?'clock':'bubble'),el('span','',c.title))
  const w=workspace(c.workspace_id)
  button.title=c.title;button.onclick=()=>navigate(c.id)
  row.append(button)
  if(w?.removed){const restore=el('button','','恢复');restore.onclick=()=>editSpace(w);row.append(restore)}
  if(!c.busy){
   const del=el('button','ul-icon-button remove');del.append(icon('trash'));del.title='删除对话';del.setAttribute('aria-label',del.title)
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
 if(previous!==active)box.value=drafts.get(draftKey())||''
 if(location.hash!==(active?'#'+active:''))history.replaceState(null,'',location.pathname+location.search+(active?'#'+active:''))
 $('#provider').textContent=data.provider
 $('#unsaved').hidden=!data.unsaved
 renderScopes(data)
 contextWindows=data.context_windows||{}
 levels=data.levels||{}
 const ids=JSON.stringify([data.models,levels])
 if(lastModels!==ids){
  displayedModel=undefined
  picker.replaceChildren(...data.models.map(id=>new Option(id,id)))
  modelOptions.replaceChildren(...data.models.map(id=>{
   const button=el('button','model-option')
   button.type='button';button.dataset.model=id
   button.append(el('span','model-name',id),el('span','model-check','✓'))
   button.lastChild.setAttribute('aria-hidden','true')
   return button
  }))
  lastModels=ids
 }
 const model=current?.model||(data.models.includes(newModel)?newModel:data.models.includes(draftGeneration.model)?draftGeneration.model:data.model)
 speed.value=current?.priority||!current&&draftGeneration.priority?'priority':''
 showModel(model,current?current.level:(draftGeneration.model===model?draftGeneration.level:''))
 $('#title').textContent=current?.title||'新对话'
 $('#title').title=$('#title').textContent
 const progress=$('#progress')
 progress.hidden=!current?.run
 progress.textContent=current?.compacting?'正在压缩…':current?.run ? '模型请求 '+current.requests+' / '+current.max_steps : ''
 $('main').classList.toggle('fresh',!current)
 const historyKey=JSON.stringify([active,view,spaceKey,data.chats])
 if(historyKey!==lastHistory){renderHistory(data.chats.filter(c=>scopeOf(c)===view));lastHistory=historyKey}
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
 if(action==='send'&&!active)Object.assign(extra,{kind:view==='chat'?'chat':'harness',workspace_id:Number(view)||null})
 if(action==='workspace')$('#saveSpace').disabled=true
 try{
  const r=await fetch('/api/harness',{method:'POST',headers:{'Content-Type':'application/json','x-laoda-console':'1'},body:JSON.stringify({action,id:active,...extra}),signal:AbortSignal.timeout(10000)})
  const text=await r.text()
  if(version!==seq)return
  if(!r.ok){
   if(action==='workspace'){
    const error=$('#spaceError');error.hidden=false
    try{error.textContent=JSON.parse(text).error||text}catch{error.textContent=text}
    return
   }
   if(action==='set_model'&&current)showModel(current.model,current.level)
   if(action==='set_generation'&&current){speed.value=current.priority?'priority':'';showGeneration(current.model,current.level)}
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
  if(action==='workspace'){
   spaceDialog.close()
   if(!extra.key||extra.remove||editing?.removed){
    drafts.set(draftKey(),box.value);view=extra.remove?'harness':String(data.edited)
    active=null;data.current=null;box.value=drafts.get(view)||'';lastMessages='';resize()
   }
  }
  if(action==='send'){
   if(box.value.trim()===extra.text)box.value=''
   drafts.delete(draftKey());lastMessages='';resize();box.focus()
  }
  if(action==='delete'){
   for(const [id,t] of finished)if(t.session===extra.id)finished.delete(id)
   drafts.delete(extra.id)
   if(active!==extra.id&&current)data.current=current
  }
  render(data)
 }catch(err){
  if(version!==seq)return
  if(action==='workspace'){const error=$('#spaceError');error.hidden=false;error.textContent='无法确认保存结果，请检查连接后重试。'}
  connected=false;report('无法连接本地服务，正在重试…')
 }finally{
  if(version===seq){
   $('#saveSpace').disabled=false;writing=false;controls()
   $('#connection').textContent=connected?'本地服务在线':'连接中断'
   root.classList.toggle('offline',!connected)
   timer=setTimeout(()=>request('state'),!connected?2500:current?.run?320:jobs.size?1200:5000)
  }
 }
}
$('#menu').onclick=()=>{
 root.classList.toggle(sidebarMedia.matches?'menu':'collapsed');syncSidebar()
 if(sidebarMedia.matches&&root.classList.contains('menu'))$('#closeMenu').focus()
}
$('#overlay').onclick=$('#closeMenu').onclick=()=>showMenu(true)
$('#new').onclick=()=>navigate(null)
document.addEventListener('keydown',e=>{if(e.key==='Escape'&&!spaceDialog.open)showMenu(true)})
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
