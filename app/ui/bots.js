/* The Bots page: give a bot a job and carry on. Up to three work at the same time, behind the person's
   windows. Loaded after app.js. */
(()=>{
'use strict';
const X=window.MMX,{S,esc,ic,inv,ERR,toast,view}=X;
/* What is typed survives leaving the page. */
const F={task:'',worker:'apps',folder:''};
const L={bots:[],drafts:{}};
const LIVE=['waiting','working','needs_you'];
const live=()=>L.bots.filter(b=>LIVE.includes(b.state));
const NAME={apps:'',claude:'Claude Code',codex:'Codex'};
const IDEAS=[['Tidy my mail','Go through today’s unread mail and give me a short list: what needs an answer, what can wait.'],
  ['Look something up','Find three good options for a weekend trip nearby and compare the prices.'],
  ['Watch a build','Open Terminal, wait until the build is finished, and tell me if anything failed.']];

const since=t=>{const s=Math.max(0,Math.round(Date.now()/1000-t));return s<60?s+' s':s<3600?Math.floor(s/60)+' min':Math.floor(s/3600)+' h';};
function mark(b){return `<span class="bt-mark ${b.state}" aria-hidden="true">${{done:ic('check'),failed:ic('x'),stopped:ic('stop')}[b.state]||''}</span>`;}

function ask(b){
  const a=b.ask;if(!a)return '';
  const yes=a.confirm!=null;
  return `<div class="bt-ask"><b>${yes?'Go ahead?':'Question'}</b><p>${esc(a.text)}</p>
    ${yes?`<div class="bt-btns"><button class="btn sm primary" data-bt="yes" data-id="${b.id}">Yes, do it</button><button class="btn sm" data-bt="no" data-id="${b.id}">No</button></div>`
    :`${(a.options||[]).length?`<div class="bt-btns">${a.options.map(o=>`<button class="btn sm" data-bt="opt" data-id="${b.id}" data-t="${esc(o)}">${esc(o)}</button>`).join('')}</div>`:''}
    <div class="bt-btns"><input class="input" data-bt-in="${b.id}" placeholder="Type an answer" value="${esc(L.drafts[b.id]||'')}"><button class="btn sm primary" data-bt="send" data-id="${b.id}">Send</button></div>`}</div>`;
}
function row(b){
  const on=LIVE.includes(b.state),who=NAME[b.worker]||b.app||'';
  const meta=[who,on?(b.state==='waiting'?'':since(b.started_at)):'',b.steps?b.steps+(b.steps===1?' step':' steps'):'',b.cost_usd>=.0005?'$'+b.cost_usd.toFixed(3):''].filter(Boolean).join(' · ');
  return `<div class="bt ${b.state}" data-bot="${b.id}">${mark(b)}<div class="bt-b"><div class="bt-t">${esc(b.task)}</div>
    ${b.ask?'':`<div class="bt-l">${esc(b.line)}</div>`}${ask(b)}${meta?`<div class="bt-m">${esc(meta)}</div>`:''}</div>
    ${on?`<button class="btn sm" data-bt="stop" data-id="${b.id}">Stop</button>`:`<button class="icon-btn" data-bt="clear" data-id="${b.id}" title="Remove from this list">${ic('x')}</button>`}</div>`;
}
function lists(){
  const on=live(),over=L.bots.filter(b=>!LIVE.includes(b.state)).reverse();
  if(!on.length&&!over.length)return `<div class="bt-ideas">${IDEAS.map(([t,d],i)=>`<button class="bt-idea" data-bt="idea" data-i="${i}"><b>${t}</b><span>${esc(d)}</span></button>`).join('')}</div>`;
  return (on.length?`<div class="bt-h"><h2>Working</h2>${on.length>1?`<button class="btn sm ghost" data-bt="stop-all">Stop all</button>`:''}</div><div class="card bt-list">${on.map(row).join('')}</div>`:'')
    +(over.length?`<div class="bt-h"><h2>Finished</h2><button class="btn sm ghost" data-bt="clear-all">Clear</button></div><div class="card bt-list">${over.map(row).join('')}</div>`:'');
}
function workers(){
  const a=(S.st&&S.st.agents)||[],has=k=>a.some(x=>x.kind===k);
  const l=[['apps','My apps']];if(has('claude-code'))l.push(['claude','Claude Code']);if(has('codex'))l.push(['codex','Codex']);
  if(!l.some(([k])=>k===F.worker))F.worker='apps';
  return l;
}
async function page(){
  const l=await inv('bots_list');if(l===ERR)return '';
  L.bots=l;const w=workers();
  return `<div class="page"><h1>Bots</h1><p class="sub">Give a bot a job and carry on. Up to three work at the same time, behind your windows. They ask before anything is sent, deleted or paid.</p>
  <div class="card bt-new"><textarea class="textarea" id="bt-task" rows="2" placeholder="What should it do?">${esc(F.task)}</textarea>
    <div class="bt-foot">${w.length>1?`<div class="seg" role="group" aria-label="Who does it">${w.map(([k,n])=>`<button data-bt="worker" data-k="${k}" class="${F.worker===k?'on':''}">${n}</button>`).join('')}</div>`:''}
    <input class="input mono" id="bt-folder" placeholder="Project folder, like ~/code/site" value="${esc(F.folder)}" ${F.worker==='apps'?'hidden':''} spellcheck="false" autocomplete="off"><span class="sp"></span><button class="btn primary" data-bt="start">Start</button></div></div>
  <div id="bt-lists">${lists()}</div>
  <p class="bt-tip">You can also say it: “In the background, find the invoice from May.”</p></div>`;
}
/* Only the lists are redrawn, so typing a new job is never interrupted. */
function redraw(){
  count();
  const box=S.page==='bots'&&view.querySelector('#bt-lists');if(!box)return;
  const at=document.activeElement&&document.activeElement.dataset.btIn,html=lists();
  if(box.__h===html)return;box.__h=html;box.innerHTML=html;
  if(at){const i=box.querySelector(`[data-bt-in="${at}"]`);if(i){i.focus();i.setSelectionRange(i.value.length,i.value.length);}}
}
function count(){
  const n=live().length,b=document.querySelector('#nav [data-p="bots"]');if(!b)return;
  let t=b.querySelector('.bt-n');
  if(!n){t&&t.remove();return;}
  if(!t){t=document.createElement('span');t.className='bt-n';b.append(t);}
  t.textContent=n;t.classList.toggle('need',L.bots.some(x=>x.state==='needs_you'));
}
function got(b){const i=L.bots.findIndex(x=>x.id===b.id);if(i<0)L.bots.push(b);else L.bots[i]=b;if(b.state!=='needs_you')delete L.drafts[b.id];redraw();}
async function reload(){const l=await inv('bots_list');if(l!==ERR){L.bots=l;redraw();}}

async function start(){
  const task=F.task.trim();if(!task){const t=view.querySelector('#bt-task');t&&t.focus();return;}
  const r=await inv('bot_start',{task,worker:F.worker,folder:F.worker==='apps'?null:F.folder.trim()||null});
  if(r===ERR)return;
  F.task='';const t=view.querySelector('#bt-task');if(t)t.value='';got(r);
}
const say=(id,text)=>inv('bot_answer',{id,answer:{type:'answer',text}}).then(ok=>{if(ok===false)toast('It is not waiting for that any more','err');});

document.addEventListener('click',async e=>{
  const el=e.target.closest('[data-bt]');if(!el)return;
  const id=Number(el.dataset.id),b=L.bots.find(x=>x.id===id);
  switch(el.dataset.bt){
    case 'start':start();break;
    case 'idea':F.task=IDEAS[el.dataset.i][1];{const t=view.querySelector('#bt-task');t.value=F.task;t.focus();}break;
    case 'worker':F.worker=el.dataset.k;view.querySelectorAll('[data-bt="worker"]').forEach(x=>x.classList.toggle('on',x===el));view.querySelector('#bt-folder').hidden=F.worker==='apps';break;
    case 'stop':await inv('bot_stop',{id});break;
    case 'stop-all':await inv('bot_stop',{id:null});break;
    case 'clear':await inv('bot_clear',{id});reload();break;
    case 'clear-all':await inv('bot_clear',{id:null});reload();break;
    case 'yes':case 'no':if(b&&b.ask)await inv('bot_answer',{id,answer:{type:el.dataset.bt==='yes'?'approve':'cancel',id:b.ask.confirm}});break;
    case 'opt':say(id,el.dataset.t);break;
    case 'send':{const t=(L.drafts[id]||'').trim();if(t)say(id,t);break;}
  }
});
document.addEventListener('input',e=>{
  const t=e.target;
  if(t.id==='bt-task')F.task=t.value;else if(t.id==='bt-folder')F.folder=t.value;else if(t.dataset&&t.dataset.btIn)L.drafts[t.dataset.btIn]=t.value;
});
document.addEventListener('keydown',e=>{
  if(e.key!=='Enter'||e.isComposing||e.shiftKey)return;
  if(e.target.id==='bt-task'){e.preventDefault();start();}
  else if(e.target.dataset&&e.target.dataset.btIn){const id=Number(e.target.dataset.btIn),t=(L.drafts[id]||'').trim();if(t)say(id,t);}
});
/* The minutes move while a bot works. */
setInterval(()=>{if(S.page==='bots'&&live().length)redraw();},5000);
X.pages.bots=page;X.AFTER.bots=()=>count();
window.MMBots={got,count};
window.__TAURI__.event.listen('mm',e=>{const p=e.payload||{};if(p.type==='bot'&&p.bot)got(p.bot);});
reload();
if(S.page==='bots')X.renderMain();
})();
