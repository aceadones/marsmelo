/* Watch page: "tell me when it's done". Lists the active watches (rule in plain words, Stop) and a
   form to start one. Grayscale app-window style. Everything here is on this Mac: no model is called. */
(()=>{
'use strict';
const X=window.MMX;if(!X)return;
const {esc,ic,inv,ERR,toast,ago}=X;
const {listen}=window.__TAURI__.event;
const $=(s,r=document)=>r.querySelector(s);
const W={list:[],apps:[],kind:'contains',app:'',value:'',quiet:10,then:'',busy:false};
const KINDS=[['contains','Says'],['reaches','Reaches'],['settles','Stops changing'],['changes','Changes']];
const HINT={
  contains:'Fires when the window shows these words (capitals do not matter).',
  reaches:'Fires when a number in the window gets to this value, going up or down: 87%, 3/10, 1,204.5.',
  settles:'Fires when the window has changed and then stayed the same for this long. A ticking clock is ignored.',
  changes:'Fires the first time the text in the window changes. A ticking clock is ignored.'
};

const ruleWords=w=>w.rule||'';
function listBody(){
  if(!W.list.length)return `<div class="empty">${ic('eye')}<b>Nothing is being watched</b>Start one below, or say “tell me when Safari says Done”.</div>`;
  return W.list.map(w=>{
    const hidden=w.state==='hidden';
    const sub=[hidden?'Window hidden or screen locked: still watching':'Waiting',w.running_secs>=60?'for '+Math.round(w.running_secs/60)+' min':'just started',w.then_task?'Then: '+w.then_task:''].filter(Boolean).join(' · ');
    return `<div class="item wt-item"><span class="wt-dot ${hidden?'hid':''}"></span><div class="body"><div class="tt">${esc(w.app)} <span class="wt-rule">${esc(ruleWords(w))}</span></div><div class="ss">${esc(sub)}</div></div><button class="btn sm" data-act="wt-stop" data-id="${w.id}">${ic('stop')}Stop</button></div>`;
  }).join('');
}
function valueField(){
  if(W.kind==='contains')return `<input class="input" id="wt-val" placeholder="Done" value="${esc(W.value)}" autocomplete="off">`;
  if(W.kind==='reaches')return `<input class="input" id="wt-val" placeholder="100" inputmode="decimal" value="${esc(W.value)}" autocomplete="off">`;
  if(W.kind==='settles')return `<div class="wt-quiet"><input class="input" id="wt-quiet" type="number" min="2" max="3600" value="${W.quiet}"><span>seconds without a change</span></div>`;
  return '<span class="wt-none">Any change in the window</span>';
}
function appOptions(){
  const names=W.apps.slice();
  if(W.app&&!names.includes(W.app))names.unshift(W.app);
  return `<option value="">The app in front</option>`+names.map(n=>`<option value="${esc(n)}" ${n===W.app?'selected':''}>${esc(n)}</option>`).join('');
}
async function load(){
  const [l,a]=await Promise.all([inv('watch_list'),inv('watch_apps')]);
  if(l!==ERR)W.list=l;
  if(a!==ERR)W.apps=a;
}
async function pWatch(){
  await load();
  return `<div class="page"><h1>Watch</h1>
  <p class="sub">Tell me when it’s done. Marsmelo re-reads an app’s window every couple of seconds and speaks up once, then stops.</p>
  <div class="card pad tr-lock">${ic('shield')}<div><b>Stays on this Mac</b><small>Watching never calls a model and never takes a screenshot. The text it reads stays in memory and is dropped as soon as it has been compared; only the one line that matched is shown. Up to 3 watches at once; each ends by itself after 6 hours.</small></div></div>
  <h2>Watching now</h2><div class="card" id="wt-list">${listBody()}</div>
  <h2>New watch</h2><div class="card rows" id="wt-form">
    <div class="row"><div class="lbl"><b>App</b><small>Pick one that is running.</small></div><div class="wt-ctl"><select class="input" id="wt-app">${appOptions()}</select><button class="btn sm" data-act="wt-refresh" title="Refresh the list">${ic('refresh')}</button></div></div>
    <div class="row"><div class="lbl"><b>Tell me when it</b><small id="wt-hint">${esc(HINT[W.kind])}</small></div><div class="seg" id="wt-kind">${KINDS.map(([v,l])=>`<button data-act="wt-kind" data-v="${v}" class="${W.kind===v?'on':''}">${l}</button>`).join('')}</div></div>
    <div class="row"><div class="lbl"><b id="wt-vl">${W.kind==='contains'?'The words':W.kind==='reaches'?'The number':W.kind==='settles'?'Quiet for':'Anything'}</b></div><div class="wt-ctl" id="wt-valbox">${valueField()}</div></div>
    <div class="row col"><div class="lbl"><b>Then do <span class="wt-opt">optional</span></b><small>A task to run afterwards. It goes through your rules and the usual countdown.</small></div><input class="input" id="wt-then" placeholder="Open Mail and draft a note to Sam" value="${esc(W.then)}" autocomplete="off"></div>
    <div class="row"><div class="lbl"><small>${W.list.length>=3?'You already have 3 watches. Stop one to add another.':'Starts at once.'}</small></div><button class="btn primary" data-act="wt-start" ${W.list.length>=3?'disabled':''}>${ic('eye')}Start watching</button></div>
  </div></div>`;
}
function repaintList(){const l=$('#wt-list');if(l)l.innerHTML=listBody();const b=$('[data-act="wt-start"]');if(b)b.disabled=W.list.length>=3;}
async function reload(){const l=await inv('watch_list');if(l!==ERR){W.list=l;repaintList();}}

function register(id,title,icon,fn,beforeId){
  X.pages[id]=fn;X.TITLES[id]=title;
  const at=X.PAGES.findIndex(p=>p[0]===beforeId);
  X.PAGES.splice(at<0?X.PAGES.length:at,0,[id,title,icon]);
}
register('watch','Watch','eye',pWatch,'routines');
X.renderNav();

document.addEventListener('input',e=>{
  if(e.target.id==='wt-val')W.value=e.target.value;
  else if(e.target.id==='wt-quiet')W.quiet=Math.max(2,Math.min(3600,parseInt(e.target.value,10)||10));
  else if(e.target.id==='wt-then')W.then=e.target.value;
});
document.addEventListener('change',e=>{if(e.target.id==='wt-app')W.app=e.target.value;});
function condition(){
  if(W.kind==='contains'){const t=W.value.trim();if(!t)return null;return {kind:'contains',text:t};}
  if(W.kind==='reaches'){const n=parseFloat(W.value.replace(/,/g,''));if(!isFinite(n))return null;return {kind:'reaches',value:n};}
  if(W.kind==='settles')return {kind:'settles',quiet_secs:W.quiet||10};
  return {kind:'changes'};
}
document.addEventListener('click',async e=>{
  const el=e.target.closest('[data-act]');if(!el||!el.dataset.act.startsWith('wt-'))return;
  const a=el.dataset.act;
  if(a==='wt-kind'){W.kind=el.dataset.v;X.renderMain();}
  else if(a==='wt-refresh'){const r=await inv('watch_apps');if(r!==ERR){W.apps=r;const s=$('#wt-app');if(s)s.innerHTML=appOptions();}}
  else if(a==='wt-stop'){const r=await inv('watch_stop',{id:Number(el.dataset.id)});if(r!==ERR){toast('Stopped watching');reload();}}
  else if(a==='wt-start'){
    if(W.busy)return;
    const c=condition();
    if(!c){toast(W.kind==='reaches'?'Type a number':'Type the words to wait for','err');return;}
    W.busy=true;
    const r=await inv('watch_start',{app:W.app,condition:c,thenTask:W.then.trim()||null,windowTitle:null});
    W.busy=false;
    if(r!==ERR){toast('Watching '+r.app);W.value='';W.then='';await reload();X.renderMain();}
  }
});
listen('mm',ev=>{
  const p=ev.payload||{};
  if(p.type==='watch_fired')toast(p.app+': '+p.line);
  if(p.type==='watch_started'||p.type==='watch_stopped'||p.type==='watch_fired'){if(X.S.page==='watch')reload();}
});
setInterval(()=>{if(X.S.page==='watch'&&W.list.length)reload();},15000);
})();
