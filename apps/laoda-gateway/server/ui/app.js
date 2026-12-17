'use strict';
const $ = id => document.getElementById(id);
const icons = {
  routes:'M3 6h6v6H3z M15 12h6v6h-6z M9 9h4q5 0 5 3 M6 12q0 4 5 4h4',
  accounts:'M15 21v-2a5 5 0 0 0-5-5H7a5 5 0 0 0-5 5v2 M12 7a3.5 3.5 0 1 1-7 0 3.5 3.5 0 1 1 7 0 M17 4a3.5 3.5 0 0 1 0 7 M17 14q5 0 5 6',
  lock:'M5 10h14v11H5z M8 10V7a4 4 0 0 1 8 0v3 M12 15v2',
  globe:'M22 12a10 10 0 1 1-20 0 10 10 0 1 1 20 0 M2 12h20 M12 2q-8 10 0 20 8-10 0-20',
  tcp:'M2 12h5l3-8 4 16 3-8h5',
  copy:'M8 8h12v13H8z M4 16H3V3h12v1',
  search:'M18 10a7.5 7.5 0 1 1-15 0 7.5 7.5 0 1 1 15 0 M16 16l5 5',
  refresh:'M21 10a9 9 0 0 0-16-4L3 9m0-6v6h6 M3 14a9 9 0 0 0 16 4l2-3m0 6v-6h-6',
  plus:'M5 12h14 M12 5v14',close:'M6 6l12 12M18 6 6 18',chevron:'M6 9l6 6 6-6',
  eye:'M2 12q10-16 20 0-10 16-20 0 M15 12a3 3 0 1 1-6 0 3 3 0 0 1 6 0',
  hidden:'M2 2l20 20 M3 10l-1 2q6 9 13 7 M9 5q7-2 13 7l-3 4',
  arrow:'M4 12h16m-6-6 6 6-6 6',
};
const icon = name => `<svg class="icon" aria-hidden="true" viewBox="0 0 24 24" stroke="currentColor" stroke-width="1.8" stroke-linejoin="round" stroke-linecap="round" fill="none"><path d="${icons[name]}"/></svg>`;
const esc = value => String(value).replace(/[&<>"']/g,c=>({'&':'&amp;','<':'&lt;','>':'&gt;','"':'&quot;',"'":'&#39;'})[c]);
const badge = (label,kind='')=>`<span class="badge ${kind}">${label}</span>`;
const metric = (label,n,glyph)=>`<div class="metric"><span class="tile">${icon(glyph)}</span><div><small>${label}</small><strong>${n}</strong></div></div>`;
const action = (cmd,title,danger=false)=>`<button data-action="${cmd}" class="${danger?'danger':''}">${title}</button>`;
const routeTab=()=>location.hash!=='#accounts';
let state, filter=0, timer, pending, serial=0;
const dialog=$('dialog');
for (const el of document.querySelectorAll('[data-host]')) el.textContent=location.host;
for (const el of document.querySelectorAll('[data-tab]')) el.insertAdjacentHTML('afterbegin',icon(el.dataset.tab));
$('refresh').innerHTML=icon('refresh');
$('magnify').innerHTML=icon('search');
$('chevron').innerHTML=icon('chevron');
$('cancelX').innerHTML=icon('close');
$('show').innerHTML=icon('eye');
$('submitLogin').innerHTML+=icon('arrow');
$('add').insertAdjacentHTML('afterbegin',icon('plus'));
if (location.search.startsWith('?flow=')) $('intro').textContent='登录后将自动返回你访问的服务';
if (location.search==='?expired') $('intro').textContent='授权已过期，请重新打开隧道链接。';
$('show').onclick=()=>{
  const input=$('login').elements.password, show=input.type==='password';
  input.type=show?'text':'password';
  $('show').innerHTML=icon(show?'hidden':'eye');
  $('show').ariaLabel=show?'隐藏密码':'显示密码';
};
function notify(text){
  clearTimeout(timer);
  $('toast').textContent=text;
  $('toast').hidden=false;
  timer=setTimeout(()=>$('toast').hidden=true,3500);
}
async function api(path,body){
  const res=await fetch('/api/'+path,body?{method:'POST',headers:{'Content-Type':'application/json'},body:JSON.stringify(body)}:{});
  const data=await res.json();
  if(!res.ok) {
    if(res.status===401 && path!=='login') location.replace('/');
    throw new Error(data.error||'操作失败');
  }
  return data;
}
function duration(s){
  if(s<60) return s+' 秒';
  if(s<3600) return Math.floor(s/60)+' 分钟';
  if(s<86400) return Math.floor(s/3600)+' 小时 '+Math.floor(s%3600/60)+' 分';
  return Math.floor(s/86400)+' 天 '+Math.floor(s%86400/3600)+' 小时';
}
function render(){
  if(!state?.admin) return;
  const routes=routeTab(), {accounts,routes:list}=state;
  const http=list.filter(r=>r.kind!=='tcp').length;
  const enabled=accounts.filter(a=>a.enabled).length;
  const labels=routes?['全部','HTTP','TCP','需登录','已关闭']:['全部','已启用','已停用'];
  const columns=routes?['公网地址','协议','访问方式','客户端 IP','在线时长','操作']:['账号','角色','状态','有效会话','操作'];
  $('add').hidden=routes;
  $('title').textContent=routes?'隧道管理':'账号管理';
  document.title=$('title').textContent+' · Laoda Gateway';
  document.querySelectorAll('nav button').forEach(el=>el.classList.toggle('active',routes===(el.dataset.tab==='routes')));
  $('metrics').innerHTML=(routes?[
    metric('在线隧道',list.length,'routes'),metric('HTTP 隧道',http,'globe'),metric('TCP 隧道',list.length-http,'tcp'),
    metric('需登录',list.filter(r=>r.kind==='http-auth').length,'lock')]:[
    metric('全部账号',accounts.length,'accounts'),metric('已启用',enabled,'globe'),metric('已停用',accounts.length-enabled,'lock'),
    metric('有效会话',accounts.reduce((n,a)=>n+a.sessions,0),'tcp')]).join('');
  $('filters').innerHTML=labels.map((l,i)=>`<button data-index="${i}" class="${filter===i?'active':''}">${l}</button>`).join('');
  $('search').placeholder=routes?'搜索地址或客户端 IP':'搜索账号';
  $('thead').innerHTML='<tr>'+columns.map(c=>'<th>'+c+'</th>').join('')+'</tr>';
  const q=$('search').value.trim().toLowerCase();
  const items=(routes?list:accounts).filter(x=>{
    if(routes) return [true,x.kind!=='tcp',x.kind==='tcp',x.kind==='http-auth',!x.enabled][filter] && (x.address+' '+x.peer).toLowerCase().includes(q);
    return [true,x.enabled,!x.enabled][filter] && x.name.toLowerCase().includes(q);
  });
  $('rows').innerHTML=items.map(x=>{
    const tcp=x.kind==='tcp', addr=esc(x.address),name=esc(x.name);
    const cells=routes?[
      `<div class="cell">${tcp||!x.enabled?`<span class="addr">${addr}</span>`:`<a class="addr" target="_blank" rel="noopener noreferrer" href="${addr}">${addr}</a>`}<button class="copy" data-action="copy" title="复制地址" aria-label="复制地址">${icon('copy')}</button></div>`,
      tcp?badge('TCP','tcp'):badge('HTTP','http'),
      !x.enabled?badge('已关闭','off'):x.kind==='http-auth'?badge(icon('lock')+'需登录','good'):badge('公开','good'),
      esc(x.peer),duration(x.uptime),action('toggle',x.enabled?'关闭入口':'开启入口')+action('disconnect','断开',true)
    ]:[
      `<div class="cell"><span class="avatar">${name[0].toUpperCase()}</span>${name}</div>`,
      name==='admin'?'管理员':'普通用户',x.enabled?badge('已启用','good'):badge('已停用'),x.sessions,
      name==='admin'?action('change','修改密码'):action('reset','重置密码')+action('enable',x.enabled?'停用':'启用')+action('delete','删除',true)
    ];
    return `<tr data-id="${esc(x.id||x.name)}">${cells.map((c,i)=>`<td data-title="${columns[i]}">${i===cells.length-1?`<div class="controls">${c}</div>`:c}</td>`).join('')}</tr>`;
  }).join('');
  $('count').textContent='共 '+items.length+(routes?' 条隧道':' 个账号');
  $('empty').hidden=!!items.length;
  if(!items.length){
    const searching=q||filter;
    $('empty').innerHTML=`<span class="tile">${icon(searching?'search':'routes')}</span><h2>${searching?'没有匹配的结果':'暂无在线隧道'}</h2><p>${searching?'请调整搜索条件或筛选项。':'客户端连接成功后，隧道将自动出现在这里。'}</p>`;
  }
}
async function refresh(){
  const request=++serial;
  try {
    const next=await api('state');
    if(request!==serial) return;
    state=next;
    $('dashboard').hidden=!state.admin;
    $('welcome').hidden=state.admin;
    $('profile').hidden=!state.user;
    $('loginBox').hidden=!!state.user;
    $('greeting').textContent=state.user||'';
    $('loading').hidden=true;
    if(!state.user && dialog.open) dialog.close();
    $('last').textContent='更新于 '+new Date().toLocaleTimeString('zh-CN',{hour12:false});
    render();
  }catch(e){
    if(!state) $('loading').textContent='无法连接网关，请刷新重试';
    else $('last').textContent='刷新失败，显示上次结果';
    notify(e.message);
  }
}
function field(label,name,auto='new-password'){
  const kind=name==='name'?'text':'password';
  const attrs=kind==='text'?'maxlength="48" pattern="[a-zA-Z0-9_.@\\-]+"':name==='current'?'':'minlength="12" placeholder="至少 12 个字符"';
  return `<label>${label}<input name="${name}" autocomplete="${auto}" type="${kind}" ${attrs} required></label>`;
}
function edit(cmd,item){
  const name=esc(item?.name);
  const password=field('新密码','password')+field('确认密码','confirm');
  const options={
    create:['添加账号',field('账号','name','username')+password,'创建'],
    change:['修改密码',field('当前密码','current','current-password')+password,'保存并重新登录'],
    reset:['重置密码',`<p>将注销 ${name} 的所有会话。</p>`+password,'重置密码'],
    delete:['删除账号',`<p>确定删除账号 ${name} 并注销全部会话？此操作无法撤销。</p>`,'删除',true],
    enable:item?.enabled?['停用账号',`<p>停用 ${name} 后将注销所有会话，该账号将无法登录。</p>`,'停用',true]:['启用账号',`<p>允许 ${name} 登录并访问受保护的隧道？</p>`,'启用'],
    toggle:item?.enabled
      ?['关闭公网入口',`<p>${esc(item?.address)}</p><p>将中断现有连接并阻止新访问。客户端保持在线，地址保留。</p>`,'关闭入口',true]
      :['开启公网入口',`<p>${esc(item?.address)}</p><p>${item?.kind==='http-auth'?'访客登录网关后即可访问。':item?.kind==='tcp'?'任何人都可以连接此 TCP 端口，登录验证由本地服务负责。':'任何人都可以访问此服务。'}</p>`,'开启入口'],
    disconnect:['断开隧道',`<p>${esc(item?.address)}</p><p>将中断此隧道上的连接并释放公网地址。</p>`,'断开',true],
  };
  const [title,html,save,danger]=options[cmd];
  pending={cmd,item};
  dialog.querySelector('h2').textContent=title;
  $('fields').innerHTML=html;
  dialog.querySelector('.error').textContent='';
  $('save').textContent=save;
  $('save').className=danger?'danger':'primary';
  dialog.showModal();
  dialog.querySelector('input')?.focus();
}
$('cancel').onclick=$('cancelX').onclick=()=>dialog.close();
dialog.onclose=()=>{ $('fields').replaceChildren(); };
$('edit').onsubmit=async e=>{
  e.preventDefault();
  const values=Object.fromEntries(new FormData(e.currentTarget));
  const {cmd,item}=pending;
  $('save').disabled=true;
  try{
    if(values.password!==values.confirm) throw new Error('两次输入的密码不一致');
    delete values.confirm;
    if(cmd==='disconnect') await api('disconnect',{id:item.id});
    else if(cmd==='toggle') await api('tunnels/enabled',{id:item.id,enabled:!item.enabled});
    else await api('accounts',{action:cmd,name:item?.name,enabled:cmd==='enable'?!item.enabled:undefined,...values});
    dialog.close();
    if(cmd==='change') return location.replace('/');
    notify('操作成功');
    await refresh();
  }catch(e){dialog.querySelector('.error').textContent=e.message;}
  finally{$('save').disabled=false;}
};
$('login').onsubmit=async e=>{
  e.preventDefault();
  $('submitLogin').disabled=true;
  try {
    await api('login',Object.fromEntries(new FormData(e.currentTarget)));
    location.reload();
  }catch(e){
    $('login').querySelector('.error').textContent=e.message;
    $('submitLogin').disabled=false;
  }
};
document.addEventListener('click',async e=>{
  const btn=e.target.closest('button'),menu=$('userMenu');
  if(!menu.contains(e.target)||btn) menu.open=false;
  if(!btn) return;
  const {action:cmd,index,tab}=btn.dataset;
  if(index!==undefined){filter=+index;render();return;}
  if(tab){location.hash=tab;return;}
  if(!cmd) return;
  const id=btn.closest('tr')?.dataset.id;
  const item=id && (routeTab()?state.routes.find(x=>x.id===id):state.accounts.find(x=>x.name===id));
  try {
    if(cmd==='logout'){await api('logout',{});location.replace('/');}
    else if(cmd==='copy'){await navigator.clipboard.writeText(item.address);notify('地址已复制');}
    else edit(cmd,item);
  } catch(e){notify(e.message);}
});
window.onhashchange=()=>{filter=0;$('search').value='';render();};
$('search').oninput=render;
$('refresh').onclick=refresh;
setInterval(()=>{if(state?.user&&!document.hidden&&!dialog.open) refresh();},10000);
refresh();
