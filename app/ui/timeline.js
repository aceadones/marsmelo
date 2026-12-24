/* Timeline page (runs by day, steps, undo, export) and Away mode status.
   Loaded before app.js; it reaches the app through window.MMApp, set by app.js. */
(()=>{
'use strict';
const A=()=>window.MMApp;
const T={q:'',status:'all',open:new Set(),detail:{},runs:[],qs:[],away:null,exported:{}};
const FILTERS=[['all','All'],['done','Done'],['failed','Failed'],['stopped','Stopped'],['needs-you','Needs you']];
const STATUS={done:['Done','ok'],answered:['Answered','ok'],stopped:['Stopped',''],interrupted:['Interrupted','warn'],failed:['Failed','bad'],gave_up:['Gave up','bad'],running:['Running','']};
const ORIGIN={scheduled:'Routine',phone:'Phone',telegram:'Telegram'};
const STEP_ICON={ok:'check',failed:'x',skipped:'dash',cancelled:'slash',running:'clock'};

const dayKey=ts=>{const d=new Date(ts*1000);return d.getFullYear()+'-'+d.getMonth()+'-'+d.getDate();};
function dayLabel(ts){
  const d=new Date(ts*1000),t=new Date(),y=new Date(Date.now()-864e5);
  if(dayKey(ts)===dayKey(t/1000))return 'Today';
  if(dayKey(ts)===dayKey(y/1000))return 'Yesterday';
  return d.toLocaleDateString([],{weekday:'long',month:'long',day:'numeric'});
}
const clock=ts=>new Date(ts*1000).toLocaleTimeString([],{hour:'numeric',minute:'2-digit'});
const secs=n=>{n=Math.max(0,Math.round(n));return n<60?n+'s':Math.floor(n/60)+'m '+String(n%60).padStart(2,'0')+'s';};

async function load(){
  const {inv,ERR}=A();
  const [runs,qs]=await Promise.all([inv('timeline_runs',{filter:{query:T.q,status:T.status,limit:300}}),inv('questions',{openOnly:true})]);
  T.runs=runs===ERR?[]:runs;T.qs=qs===ERR?[]:qs;
  await Promise.all([...T.open].map(async id=>{const d=await inv('timeline_detail',{id});if(d!==ERR)T.detail[id]=d;}));
}

function awayCard(){
  const {S,esc,ic}=A();const on=!!S.settings.away,locked=!!S.awayLocked;
  const warn=on&&locked?`<div class="tl-warn bad">${ic('shield')}<span><b>The screen is locked.</b> Routines cannot click or type while the Mac is locked. Unlock it, or turn Away mode off.</span></div>`:'';
  return `<div class="card rows tl-away">
    <div class="row"><div class="lbl"><b>Away mode</b><small>Routines keep running on schedule. Anything that needs you at the screen (a question, a risky step waiting for your OK) is skipped and saved below, and you get a notification.</small></div><label class="switch"><input type="checkbox" data-tl="away" ${on?'checked':''}><i></i></label></div>
    <div class="row"><div class="lbl"><small>${ic('hand')} <b style="display:inline;color:var(--text)">The Mac must be awake and unlocked.</b> Marsmelo uses the real screen, so it cannot work while the Mac sleeps or the lock screen is up. If routines miss their time, check System Settings, Lock Screen and Battery for the sleep and lock timers.</small></div></div>
    ${warn?`<div class="row col">${warn}</div>`:''}
  </div>`;
}

function questionsCard(){
  const {esc,ic,ago}=A();
  if(!T.qs.length)return '';
  return `<h2>Waiting for you</h2><div class="card">${T.qs.map(q=>`<div class="item"><div class="body"><div class="tt">${esc(q.question)}</div><div class="ss">${esc(q.reason||'')} · ${esc(ago(q.created_at))}${q.run_id?` · <a class="tl-link" data-tl="goto" data-id="${q.run_id}">Show the run</a>`:''}</div></div><button class="btn sm" data-tl="dismiss" data-id="${q.id}">Dismiss</button></div>`).join('')}</div>`;
}

function stepRow(r,s){
  const {esc,ic}=A();
  const off=s.started_at-r.started_at;
  const undo=s.undo&&!s.undone_at?`<button class="btn sm" data-tl="undo" data-run="${r.id}" data-idx="${s.idx}" title="Moves the file back from the Trash">Put back</button>`:s.undone_at?`<span class="tl-done">Put back</span>`:'';
  return `<div class="tl-step ${esc(s.status)}"><span class="si">${ic(STEP_ICON[s.status]||'dash')}</span><div class="sb"><div class="st">${esc(s.label)}</div>${s.detail?`<div class="sd">${esc(s.detail)}</div>`:''}</div><span class="stm">+${secs(off)}</span>${undo}</div>`;
}

function runBody(id){
  const {esc,money,ic,when}=A();
  const d=T.detail[id];if(!d)return `<div class="tl-open"><div class="empty-mini">Loading…</div></div>`;
  const r=d.run,steps=d.steps;
  const dur=r.finished_at?secs(r.finished_at-r.started_at):'—';
  const chips=[
    r.mode_intent==='show'?'Show me run':r.mode_intent==='do'?'Do it run':'',
    r.early?'Started early, while you were talking':''
  ].filter(Boolean).map(c=>`<span class="badge">${esc(c)}</span>`).join('');
  return `<div class="tl-open">
    <div class="tl-meta"><div><small>Started</small><span>${esc(when(r.started_at))}</span></div><div><small>Model</small><span>${esc(r.model)}</span></div><div><small>Cost</small><span>${money(r.cost_usd)}</span></div><div><small>Duration</small><span>${esc(dur)}</span></div></div>
    ${chips?`<div class="tl-chips">${chips}</div>`:''}
    ${r.summary?`<div class="tl-sec"><small>Result</small><p>${esc(r.summary)}</p></div>`:''}
    ${r.saw&&r.saw.length?`<div class="tl-sec"><small>What it saw</small><ul class="tl-saw">${r.saw.map(l=>`<li>${esc(l)}</li>`).join('')}</ul></div>`:''}
    <div class="tl-sec"><small>Steps</small>${steps.length?`<div class="tl-steps">${steps.map(s=>stepRow(r,s)).join('')}</div>`:`<p class="tl-none">No steps were recorded for this run.</p>`}</div>
    ${d.questions&&d.questions.length?`<div class="tl-sec"><small>Questions it saved</small>${d.questions.map(q=>`<p>${esc(q.question)} <span class="badge ${q.resolved_at?'':'warn'}">${q.resolved_at?'Handled':'Waiting'}</span></p>`).join('')}</div>`:''}
    <div class="tl-acts"><button class="btn sm" data-tl="copy" data-id="${r.id}">Copy as markdown</button><button class="btn sm" data-tl="save" data-id="${r.id}">Save as file</button>${T.exported[r.id]?`<span class="tl-path">${esc(T.exported[r.id])}</span>`:''}</div>
  </div>`;
}

function runItem(r){
  const {esc,money,ic}=A();
  const [lab,cls]=STATUS[r.status]||[r.status,''];
  const open=T.open.has(r.id);
  const dur=r.finished_at?secs(r.finished_at-r.started_at):'';
  const org=r.origin&&r.origin!=='local'?`<span class="badge">${esc(ORIGIN[r.origin]||r.origin)}</span>`:'';
  return `<div class="tl-run ${open?'open':''}" data-run="${r.id}"><button class="tl-head" data-tl="toggle" data-id="${r.id}"><span class="chev">${ic('chev')}</span><span class="tl-task">${esc(r.task)}</span>${org}<span class="badge ${cls}">${esc(lab)}</span><span class="tl-sm">${esc(clock(r.started_at))}${dur?' · '+esc(dur):''} · ${r.steps} step${r.steps===1?'':'s'} · ${money(r.cost_usd)}</span></button>${open?runBody(r.id):''}</div>`;
}

function listHtml(){
  const {ic}=A();
  if(!T.runs.length)return `<div class="card"><div class="empty">${ic('clock')}<b>${T.q||T.status!=='all'?'No runs match':'Nothing here yet'}</b>${T.q||T.status!=='all'?'Try a different search or filter.':'Every task Marsmelo does will be listed here, with each step and what it cost.'}</div></div>`;
  let out='',cur='';
  for(const r of T.runs){
    const k=dayKey(r.started_at);
    if(k!==cur){if(cur)out+='</div>';cur=k;out+=`<h2>${A().esc(dayLabel(r.started_at))}</h2><div class="card tl-day">`;}
    out+=runItem(r);
  }
  return out+'</div>';
}

function bodyHtml(){return awayCard()+questionsCard()+listHtml();}

async function page(){
  A().S.awayLocked=A().S.awayLocked||false;
  await Promise.all([load(),refreshAway(true)]);
  const {esc}=A();
  return `<div class="page tl"><h1>Timeline</h1><p class="sub">Everything Marsmelo has done: each step, what it saw, what it cost. Search it, export a run, or put back a file it moved to the Trash.</p>
  <div class="tl-bar"><div class="tl-search"><input class="input" id="tl-q" placeholder="Search tasks, results and steps" value="${esc(T.q)}" autocomplete="off" spellcheck="false"></div><div class="seg" data-tl-seg>${FILTERS.map(([v,l])=>`<button data-v="${v}" class="${T.status===v?'on':''}">${l}</button>`).join('')}</div></div>
  <div id="tl-body">${bodyHtml()}</div></div>`;
}

async function repaint(){
  await load();
  const b=document.getElementById('tl-body');if(b)b.innerHTML=bodyHtml();
}

async function refreshAway(quiet){
  const {S,inv,ERR}=A();
  if(!S.settings.away){S.awayLocked=false;paintChip();return;}
  const r=await inv('away_status');if(r===ERR)return;
  S.awayLocked=!!r.locked;paintChip();
  if(!quiet&&S.page==='timeline'){const b=document.getElementById('tl-body');if(b&&!T.busy)b.innerHTML=bodyHtml();}
}
function paintChip(){
  const {S}=A();const c=document.getElementById('st-away');if(!c)return;
  c.hidden=!S.settings.away;
  c.className='badge away'+(S.awayLocked?' warn':'');
  c.textContent=S.awayLocked?'Away · locked':'Away';
  c.title=S.awayLocked?'The screen is locked: routines cannot run until you unlock it.':'Away mode is on. The Mac must stay awake and unlocked.';
}

async function copyText(t){
  try{await navigator.clipboard.writeText(t);}catch(_){const x=document.createElement('textarea');x.value=t;document.body.appendChild(x);x.select();document.execCommand('copy');x.remove();}
}

document.addEventListener('click',async e=>{
  const el=e.target.closest('[data-tl]');if(!el||!A())return;
  const {S,inv,ERR,toast,navigate}=A();const a=el.dataset.tl,id=el.dataset.id!=null?Number(el.dataset.id):null;
  if(a==='toggle'){
    if(T.open.has(id)){T.open.delete(id);}else{T.open.add(id);const d=await inv('timeline_detail',{id});if(d!==ERR)T.detail[id]=d;}
    const b=document.getElementById('tl-body');if(b)b.innerHTML=bodyHtml();
  }else if(a==='goto'){
    T.open.add(id);const d=await inv('timeline_detail',{id});if(d!==ERR)T.detail[id]=d;
    const b=document.getElementById('tl-body');if(b){b.innerHTML=bodyHtml();const r=b.querySelector(`[data-run="${id}"]`);r&&r.scrollIntoView({block:'center'});}
  }else if(a==='dismiss'){
    const r=await inv('question_resolve',{id,answer:'dismissed'});if(r!==ERR)repaint();
  }else if(a==='undo'){
    const r=await inv('timeline_undo',{runId:Number(el.dataset.run),idx:Number(el.dataset.idx)});
    if(r!==ERR){toast('Put back: '+r.path);const d=await inv('timeline_detail',{id:Number(el.dataset.run)});if(d!==ERR)T.detail[el.dataset.run]=d;const b=document.getElementById('tl-body');if(b)b.innerHTML=bodyHtml();}
  }else if(a==='copy'||a==='save'){
    const r=await inv('timeline_export',{id});if(r===ERR)return;
    T.exported[id]=r.path;
    if(a==='copy'){await copyText(r.markdown);toast('Copied. Also saved to '+r.path.split('/').slice(-2).join('/'));}
    else toast('Saved to '+r.path);
    const b=document.getElementById('tl-body');if(b)b.innerHTML=bodyHtml();
  }
});
document.addEventListener('change',async e=>{
  const el=e.target;if(el.dataset.tl!=='away'||!A())return;
  const {S,inv,ERR}=A();
  const r=await inv('set_away',{on:el.checked});if(r===ERR){el.checked=!el.checked;return;}
  S.settings.away=el.checked;await refreshAway(false);
});
document.addEventListener('input',e=>{
  if(e.target.id!=='tl-q'||!A())return;
  T.q=e.target.value;clearTimeout(T.qt);T.qt=setTimeout(repaint,200);
});
document.addEventListener('click',e=>{
  const b=e.target.closest('[data-tl-seg] button');if(!b||!A())return;
  T.status=b.dataset.v;[...b.parentNode.children].forEach(x=>x.classList.toggle('on',x===b));repaint();
});

// Live: a finished run, a queued question or a changed setting refreshes the page.
function boot(){
  const g=window.__TAURI__;if(!g||!g.event)return;
  g.event.listen('mm',e=>{
    const p=e.payload||{};if(!A())return;
    if(p.type==='finished'||p.type==='queued'||p.type==='step'&&A().S.page==='timeline'){
      clearTimeout(T.live);T.live=setTimeout(()=>{if(A().S.page==='timeline'&&document.activeElement!==document.getElementById('tl-q'))repaint();},p.type==='step'?900:250);
    }
  });
  g.event.listen('settings',()=>{if(!A())return;paintChip();refreshAway(false);});
  setInterval(()=>{if(A()&&A().S.settings&&A().S.settings.away)refreshAway(false);},8000);
  setTimeout(()=>{if(A()&&A().S.settings)refreshAway(true);},1200);
}
window.MMTimeline={page,boot,paintChip};
boot();
})();
