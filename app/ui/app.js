(()=>{
'use strict';
const _inv=MMSave.confirmable(window.__TAURI__.core.invoke),{listen}=window.__TAURI__.event;
const ERR=Symbol('err');
const $=(s,r=document)=>r.querySelector(s);
const $$=(s,r=document)=>[...r.querySelectorAll(s)];
const esc=MMEsc.esc; /* shared helper: esc.js */
const errText=e=>typeof e==='string'?e:(e&&e.message)||JSON.stringify(e);
const inv=(c,a)=>_inv(c,a).catch(e=>{toast(errText(e),'err');return ERR;});

/* ---------- icons ---------- */
const P={
  chat:'<path d="M3 4.5A1.5 1.5 0 0 1 4.5 3h7A1.5 1.5 0 0 1 13 4.5v5a1.5 1.5 0 0 1-1.5 1.5H7.2L4 13.3V11a1.5 1.5 0 0 1-1-1.4z"/>',
  clock:'<circle cx="8" cy="8" r="5.5"/><path d="M8 5v3.2l2.1 1.3"/>',
  layers:'<path d="M8 2.5 13.5 5 8 7.5 2.5 5z"/><path d="m2.5 8 5.5 2.5L13.5 8M2.5 11 8 13.5 13.5 11"/>',
  cloud:'<path d="M5 12.5h6.2a2.8 2.8 0 0 0 .5-5.55A3.7 3.7 0 0 0 4.6 6.4 3.05 3.05 0 0 0 5 12.5z"/>',
  plug:'<path d="M6 2.5v3M10 2.5v3M4.5 5.5h7V8a3.5 3.5 0 0 1-7 0zM8 11.5v2"/>',
  chart:'<path d="M3.5 13V8.5M8 13V3M12.5 13V6"/>',
  sliders:'<path d="M2.5 5h6M12 5h1.5M2.5 11H4M7.5 11h6"/><circle cx="10" cy="5" r="1.6"/><circle cx="5.7" cy="11" r="1.6"/>',
  x:'<path d="m4 4 8 8M12 4l-8 8"/>',
  check:'<path d="m3.5 8.5 3 3 6-7"/>',
  dash:'<path d="M4.5 8h7"/>',
  plus:'<path d="M8 3v10M3 8h10"/>',
  up:'<path d="M8 13V3M3.5 7.5 8 3l4.5 4.5"/>',
  stop:'<rect x="4" y="4" width="8" height="8" rx="1.8"/>',
  edit:'<path d="M9.5 3.5l3 3M3 13l.6-2.9 7.7-7.7 2.3 2.3-7.7 7.7z"/>',
  trash:'<path d="M3 4.5h10M6.5 4.5V3h3v1.5M4.5 4.5l.5 8h6l.5-8"/>',
  search:'<circle cx="7" cy="7" r="4"/><path d="m10 10 3 3"/>',
  shield:'<path d="M8 2.5 3.5 4v4c0 2.6 1.8 4.4 4.5 5.5 2.7-1.1 4.5-2.9 4.5-5.5V4z"/>',
  hand:'<path d="M5.5 8V4.5a1 1 0 0 1 2 0V7M7.5 7V3.5a1 1 0 0 1 2 0V7m0 0V4.5a1 1 0 0 1 2 0V9a4 4 0 0 1-4 4h-.3A3 3 0 0 1 4.5 11.4L3 9.2a1 1 0 0 1 1.6-1.1L5.5 9"/>',
  spark:'<path d="M8 2.5v3M8 10.5v3M2.5 8h3M10.5 8h3M4.5 4.5l1.8 1.8M9.7 9.7l1.8 1.8M11.5 4.5 9.7 6.3M6.3 9.7l-1.8 1.8"/>',
  refresh:'<path d="M13 8a5 5 0 1 1-1.6-3.7M13 2.8v2.5h-2.5"/>',
  slash:'<circle cx="8" cy="8" r="5"/><path d="m4.5 11.5 7-7"/>',
  term:'<path d="m4 5.5 3 2.5-3 2.5M8.5 11h3.5"/>',
  mem:'<path d="M5 3.5h6a1 1 0 0 1 1 1V13l-4-2.5L4 13V4.5a1 1 0 0 1 1-1z"/>',
  cursor:'<path d="M4.2 3.4l.9 8.2c.1.6.6.7 1 .3l1.7-1.8c.3-.3.6-.4 1-.3l2.6.4c.7.1.9-.4.4-.8L4.9 3.2c-.5-.4-.8-.2-.7.2z"/>',
  eye:'<path d="M1.8 8S4 3.8 8 3.8 14.2 8 14.2 8 12 12.2 8 12.2 1.8 8 1.8 8z"/><circle cx="8" cy="8" r="1.8"/>',
  list:'<path d="M5.5 4h8M5.5 8h8M5.5 12h8"/><circle cx="2.8" cy="4" r=".6"/><circle cx="2.8" cy="8" r=".6"/><circle cx="2.8" cy="12" r=".6"/>',
  chev:'<path d="m6 4 4 4-4 4"/>',
  mic:'<rect x="5.9" y="1.8" width="4.2" height="7.6" rx="2.1"/><path d="M3.6 7.6a4.4 4.4 0 0 0 8.8 0M8 12v2.2"/>'
};
const ic=n=>`<svg class="i" viewBox="0 0 16 16">${P[n]||''}</svg>`;

/* ---------- format ---------- */
const nf=n=>{n=Number(n)||0;const a=Math.abs(n);if(a>=1e9)return(n/1e9).toFixed(1).replace(/\.0$/,'')+'B';if(a>=1e6)return(n/1e6).toFixed(1).replace(/\.0$/,'')+'M';if(a>=1e4)return Math.round(n/1e3)+'k';if(a>=1e3)return(n/1e3).toFixed(1).replace(/\.0$/,'')+'k';return String(Math.round(n));};
const money=n=>{n=Number(n)||0;return '$'+(n===0?'0.00':n<0.01?n.toFixed(4):n<1?n.toFixed(3):n.toFixed(2));};
const dur=s=>{s=Math.max(0,Math.round(s));const h=Math.floor(s/3600),m=Math.floor(s%3600/60),r=s%60;return h?`${h}h ${m}m`:m?`${m}m ${String(r).padStart(2,'0')}s`:`${r}s`;};
const until=ts=>{if(!ts)return '';const d=ts-Date.now()/1000;if(d<=0)return 'now';const h=Math.floor(d/3600),m=Math.floor(d%3600/60);return h>=24?`${Math.floor(h/24)}d ${h%24}h`:h?`${h}h ${m}m`:`${Math.max(1,m)}m`;};
const ago=ts=>{if(!ts)return 'never';const d=Date.now()/1000-ts;if(d<60)return 'just now';if(d<3600)return Math.floor(d/60)+'m ago';if(d<86400)return Math.floor(d/3600)+'h ago';return Math.floor(d/86400)+'d ago';};
const when=ts=>ts?new Date(ts*1000).toLocaleString([],{weekday:'short',month:'short',day:'numeric',hour:'numeric',minute:'2-digit'}):'—';
const cap=s=>String(s||'').replace(/^./,c=>c.toUpperCase());
const provName=p=>({claude:'Claude',codex:'Codex',openrouter:'OpenRouter'}[p]||cap(p));

/* ---------- state ---------- */
const S={drafts:{},st:null,settings:{},chats:[],page:'home',chatId:null,msgs:[],R:null,pending:false,collapsed:false,tok:0};
const PAGES=[['home','Chats','chat'],['timeline','Timeline','list'],['routines','Routines','clock'],['memory','Memory','layers'],['connectors','Plugins','plug'],['bots','Bots','cloud'],['usage','Usage','chart'],['settings','Settings','sliders']];
const TITLES={timeline:'Timeline',routines:'Routines',memory:'Memory',connectors:'Plugins',bots:'Bots',usage:'Usage',settings:'Settings'};
const view=$('#view');

/* ---------- toast / modal ---------- */
function toast(msg,kind,action){
  const t=document.createElement('div');t.className='toast'+(kind==='err'?' err':'')+(action?' act':'');
  const sp=document.createElement('span');sp.textContent=msg;t.appendChild(sp);
  if(action){const b=document.createElement('button');b.className='btn sm';b.textContent=action.label;b.onclick=()=>{t.remove();action.run();};t.appendChild(b);}
  $('#toasts').appendChild(t);
  setTimeout(()=>{t.classList.add('out');setTimeout(()=>t.remove(),300);},kind==='err'?5000:action?7000:2200);
}
function modal(html,cls=''){
  const root=$('#modal-root');
  root.innerHTML=`<div class="scrim" data-act="scrim"><div class="modal ${cls}">${html}</div></div>`;
  return root.firstElementChild;
}
function closeModal(){$('#modal-root').innerHTML='';clearInterval(S.obPoll);}

/* ---------- theme / foot ---------- */
function applyTheme(){const t=S.settings.theme;if(t==='light'||t==='dark')document.documentElement.dataset.theme=t;else delete document.documentElement.dataset.theme;}
function updateFoot(){
  const run=S.R&&!S.R.fin;
  const need=S.st&&S.st.permissions&&!S.st.permissions.accessibility&&!S.settings.practice;
  const d=$('#st-dot');
  d.className='dot '+(run?'pulse':need?'warn':'ok');
  $('#st-text').textContent=run?'Working':need?'Needs permission':'Ready';
  $('#st-practice').hidden=!S.settings.practice;
  window.MMTimeline&&MMTimeline.paintChip();
}
async function refreshState(){
  const fresh=SV.asking(),s=await inv('app_state');if(s===ERR)return;
  S.st=s;if(fresh())S.settings=s.settings;applyTheme();updateFoot();
  if(s.running&&!S.R)S.R=newR({run_id:0,chat_id:S.chatId,task:'',brain:s.settings.brain_model,desktop:'mac'});
}

/* ---------- sidebar ---------- */
function renderNav(){
  $('#nav').innerHTML=PAGES.map(([p,l,i,tag])=>`<button data-act="nav" data-p="${p}" class="${S.page===p&&(p!=='home'||S.chatId==null)?'on':''}">${ic(i)}${l}${tag?`<span class="soon-tag">${tag}</span>`:''}</button>`).join('');
  window.MMBots&&MMBots.count();
}
function renderChats(){
  const el=$('#chats');
  if(!S.chats.length){el.innerHTML='<div class="empty-mini">No tasks yet.</div>';return;}
  el.innerHTML=S.chats.map(c=>`<div class="chat-item ${S.page==='home'&&S.chatId===c.id?'on':''}" data-act="chat" data-id="${c.id}" title="${esc(c.title)}"><span class="t">${esc(c.title||'Untitled')}</span><button class="x" data-act="chat-del" data-id="${c.id}" title="Delete">${ic('x')}</button></div>`).join('');
}
async function loadChats(){const c=await inv('chats');if(c!==ERR){S.chats=c.slice().sort((a,b)=>b.updated_at-a.updated_at);renderChats();}}
function setTitle(){
  const t=$('#title');
  if(S.page!=='home')t.textContent=TITLES[S.page]||'';
  else{const c=S.chats.find(c=>c.id===S.chatId);t.textContent=c?c.title:'';}
}

/* ---------- routing ---------- */
async function navigate(page,chatId=null){
  S.page=page;S.chatId=page==='home'?chatId:null;
  if(page==='home'){S.msgs=[];if(chatId!=null)await refreshMsgs();}
  renderNav();renderChats();renderMain();
}
let pollT;
async function renderMain(){
  const tok=++S.tok;setTitle();clearInterval(pollT);if(S.page!=='settings'&&window.MMConnect&&!$('.ob-m'))MMConnect.reset();
  view.style.overflow=(S.page==='home'&&hasThread())?'hidden':'';
  view.scrollTop=0;
  const fn={home:pHome,timeline:()=>MMTimeline.page(),routines:pRoutines,memory:pMemory,connectors:pConnectors,usage:pUsage,settings:pSettings}[S.page]||MMX.pages[S.page];
  /* A page that takes a moment to collect its numbers says so, instead of leaving the old page there. */
  const slow=S.drawn===S.page?0:setTimeout(()=>{if(tok===S.tok)view.innerHTML='<div class="empty">Loading…</div>';},250);
  let html;try{html=await fn(tok);}finally{clearTimeout(slow);}
  if(tok!==S.tok||html==null)return;
  S.drawn=S.page;
  if(typeof html==='string')view.innerHTML=html;
  const after=AFTER[S.page];if(after)after(tok);
}
const AFTER={};
const MMX=window.MMX={pages:{}};
const hasThread=()=>S.chatId!=null||S.msgs.length>0||!!S.R;

/* ---------- composer ---------- */
const running=()=>!!(S.R&&!S.R.fin);
function compBox(ph){
  return `<div data-slot="perm" hidden></div><div data-slot="call" hidden></div><div class="comp-box"><textarea id="cin" rows="1" placeholder="${esc(ph)}" spellcheck="true"></textarea><span class="vpill">${MMVoice.BARS}<span>Listening</span></span><button class="callbtn" data-act="call">${MMCall.ICON}</button><button class="mic" data-act="mic" title="Speak (click to start, click again to finish)">${ic('mic')}</button><button class="send" id="send" data-act="send" title="Send">${ic('up')}</button></div>`;
}
/* ---------- voice ---------- */
const V=MMVoice.create({
  target:'main',
  getText:()=>{const t=$('#cin');return t?t.value:'';},
  setText:x=>{const t=$('#cin');if(t){t.value=x;autogrow();updateSend();}},
  onState:st=>{const b=$('.comp-box');if(b)b.classList.toggle('hearing',st!=='idle');},
  onFinal:()=>{S.byVoice=true;if(S.settings.voice_auto_send!==false)doSend();else{const t=$('#cin');t&&t.focus();}},
  onError:m=>toast(m,'err'),
  // Dictation belongs to the chat it started in: if you moved elsewhere it becomes that chat's draft.
  getContext:()=>({page:S.page,chatId:S.chatId}),
  sameContext:c=>!!c&&S.page===c.page&&S.chatId===c.chatId&&!!$('#cin'),
  stash:(c,text)=>{if(c&&c.page==='home')S.drafts[c.chatId==null?'new':c.chatId]=text;}
});
/* Call mode (hands-free): the section, banners and driver live in call.js. Hooks only. */
MMCall.init({role:'main',
  onMessage:(m,k)=>toast(m,k),
  // Start a spoken task in the open chat; null makes the backend continue the one active conversation.
  send:async text=>{
    const r=await inv('run_task',{task:text,chatId:S.page==='home'?S.chatId:null,byVoice:true});
    return r!==ERR;
  }});
function draftKey(){return S.chatId==null?'new':S.chatId;}
function bindComposer(){
  const t=$('#cin');if(!t)return;
  V.paintMics();MMCall.paint();MMPerm.paint();
  t.addEventListener('input',()=>{autogrow();updateSend();});
  t.addEventListener('keydown',e=>{
    if(e.isComposing)return;
    if(e.key==='Enter'&&(!e.shiftKey||e.metaKey)){e.preventDefault();doSend();}
    else if(e.key==='ArrowUp'&&!t.value&&!e.shiftKey&&!e.metaKey&&!e.altKey)recallLast(t,e);
  });
  const d=S.drafts[draftKey()];
  if(d&&!t.value){t.value=d;delete S.drafts[draftKey()];autogrow();}
  updateSend();t.focus();
}
async function recallLast(t,e){
  e.preventDefault();
  let q=S.lastTask||[...S.msgs].reverse().find(m=>m.role==='user'&&!m.tmp)?.content;
  if(!q){const r=await _inv('runs').catch(()=>[]);q=r&&r[0]&&r[0].task;}
  if(q&&!t.value){t.value=q;autogrow();updateSend();t.setSelectionRange(q.length,q.length);}
}
function autogrow(){const t=$('#cin');if(!t)return;t.style.height='auto';t.style.height=Math.min(t.scrollHeight,220)+'px';}
function updateSend(){
  const b=$('#send'),t=$('#cin');if(!b||!t)return;
  const has=t.value.trim().length>0,run=running();
  t.placeholder=run?(S.R.askEl?'Type your answer… (Enter to send)':'Steer the task… (Enter to send)'):(S.chatId!=null?'Reply or give a new task…':'Describe a task…');
  if(run&&!has){b.className='send stop';b.dataset.act='stop';b.innerHTML=ic('stop');b.title='Stop';b.disabled=false;}
  else{b.className='send';b.dataset.act='send';b.innerHTML=ic('up');b.title=run?'Steer':'Send';b.disabled=!has;}
}
async function doSend(){
  const t=$('#cin');if(!t)return;const text=t.value.trim();if(!text)return;
  if(running()){
    // While Marsmelo is asking something, what you type here is the answer. A plain "stop" stops.
    const asked=S.R.askEl,stop=/^(stop|cancel|stop it|abort)[.!]*$/i.test(text);
    const r=await inv('control',{c:stop?{type:'stop'}:{type:asked?'answer':'steer',text}});
    if(r===ERR)return;
    if(S.R&&!stop){if(asked){asked.remove();S.R.askEl=null;}S.R.lines.push({k:'steer',text});paintRun();}
    t.value='';autogrow();updateSend();return;
  }
  if(S.pending)return; // a start is already in flight (double click)
  // A blank "new" screen while a conversation is active (started from the bar): continue it.
  if(S.chatId==null&&!hasThread()){
    const ac=await inv('active_chat');
    if(ac!=null&&ac!==ERR){S.chatId=ac;await refreshMsgs();renderMain();await new Promise(r=>setTimeout(r,0));}
  }
  S.lastTask=text;
  t.value='';autogrow();
  const req={failed:null};S.pending=req;
  const wasGreeting=!hasThread();
  const tmpId='tmp'+Date.now();
  S.msgs.push({id:tmpId,role:'user',content:text,created_at:Date.now()/1000,tmp:true});
  if(!wasGreeting)renderThread(true);
  const byVoice=!!S.byVoice;S.byVoice=false;
  const r=await inv('run_task',{task:text,chatId:S.chatId,byVoice});
  const failed=r===ERR||req.failed;
  if(failed){
    // Only undo what this request did; never touch a different run, or a draft typed meanwhile.
    if(S.pending===req)S.pending=false;
    S.msgs=S.msgs.filter(m=>m.id!==tmpId);
    if(req.failed&&r!==ERR)toast(req.failed,'err');
    if(wasGreeting)renderMain();else renderThread();
    setTimeout(()=>{const t2=$('#cin');if(t2&&!t2.value){t2.value=text;autogrow();updateSend();}else if(t2)S.drafts[draftKey()]=text;},60);
    return;
  }
  if(S.chatId==null)S.chatId=r;
  if(!S.R)S.R=newR({run_id:0,chat_id:r,task:text,brain:S.settings.brain_model,desktop:S.settings.practice?'practice':'mac'});
  if(!$('#thread'))renderMain();else{renderThread(true);updateSend();}
  loadChats().then(()=>{renderNav();setTitle();});
  updateFoot();
}

/* ---------- home / chat ---------- */
const GREET=()=>{const h=new Date().getHours();return h<5?'Good evening':h<12?'Good morning':h<18?'Good afternoon':'Good evening';};
const CHIPS=['Write a new email to sam@example.com saying hi','Open Safari and go to apple.com','Remember that I prefer short replies'];
function modelLabel(){const s=S.settings;if(s.provider==='demo')return 'Offline demo';return (s.brain_model||'No model').replace(/^.*\//,'');}
async function pHome(){
  if(!hasThread()){
    return `<div class="home"><div class="greet">${GREET()}<small>What should I do?</small></div>
      <div class="composer">${compBox('Describe a task…')}</div>
      <div class="chips-row">${CHIPS.map(c=>`<button class="chip btnlike" data-act="chip" data-t="${esc(c)}">${esc(c)}</button>`).join('')}</div>
      <div class="home-meta">
        <button class="pill" data-act="nav" data-p="settings" title="Change model">${ic('spark')}<span class="tx">${esc(modelLabel())}</span></button>
        <button class="pill ${S.settings.practice?'on':''}" data-act="toggle-practice" title="Run in a safe practice desktop instead of your Mac">${ic('shield')}<span>Practice mode</span></button>
        <span>⌥Space opens the command bar anywhere</span>
      </div></div>`;
  }
  return `<div class="chat-wrap"><div class="view-in" id="scroller"><div class="thread" id="thread"></div></div><div class="composer">${compBox('Reply or give a new task…')}</div></div>`;
}
AFTER.home=()=>{bindComposer();if(!hasThread())return;renderThread(true);};

async function refreshMsgs(){
  if(S.chatId==null)return;
  const m=await inv('messages',{chatId:S.chatId});
  if(m!==ERR)S.msgs=m;
}
function msgHTML(m){
  if(m.role==='user')return `<div class="msg user">${esc(m.content)}</div>`;
  const me=m.meta;let meta='';
  if(me){
    const bits=[`<span class="sd ${esc(me.status)}"></span><span>${esc(cap(String(me.status).replace('_',' ')))}</span>`];
    if(me.steps!=null)bits.push(`${me.steps} step${me.steps===1?'':'s'}`);
    if(me.ms!=null)bits.push((me.ms/1000).toFixed(1)+'s');
    if(me.cost_usd)bits.push(money(me.cost_usd));
    meta=`<div class="meta-line">${bits.join('<span>·</span>')}</div>`;
  }
  return `<div class="msg-wrap"><div class="msg asst">${esc(m.content)}</div>${meta}</div>`;
}
function renderThread(forceBottom){
  const th=$('#thread');if(!th)return;
  const sc=$('#scroller');
  const near=forceBottom||sc.scrollHeight-sc.scrollTop-sc.clientHeight<140;
  const keep=S.R&&S.R.el;if(keep&&keep.parentNode)keep.remove();
  th.innerHTML=S.msgs.map(msgHTML).join('');
  if(S.R&&(S.R.chatId===S.chatId||S.R.chatId==null||S.chatId==null)){th.appendChild(runEl());paintRun(true);}
  if(near)sc.scrollTop=sc.scrollHeight;
}

/* ---------- run state ---------- */
function newR(p){
  const live=p.task==='Live voice call'; // no rounds and no "thinking": the call panel shows its state
  return {runId:p.run_id,chatId:p.chat_id,task:p.task,brain:p.brain,live,desktop:p.desktop,t0:Date.now(),steps:[],idx:{},app:'',win:'',status:live?'':'Starting…',lines:[],openText:false,cost:0,delegates:{},fin:null,el:null};
}
function runEl(){
  const R=S.R;if(R.el)return R.el;
  const el=document.createElement('div');el.className='run';
  el.innerHTML='<div class="rc-head"></div><div class="rc-seen"></div><div class="rc-steps"></div><div class="rc-status"></div><div class="rc-lines"></div><div class="rc-del"></div><div class="rc-block"></div>';
  R.el=el;return el;
}
let paintQ=0;
function paintRun(now){
  if(now){doPaint();return;}
  if(paintQ)return;paintQ=requestAnimationFrame(()=>{paintQ=0;doPaint();});
}
const STEP_IC={ok:'check',failed:'x',skipped:'dash',cancelled:'slash'};
function doPaint(){
  const R=S.R;if(!R||!R.el)return;
  const el=R.el;el.classList.toggle('practice',R.desktop==='practice');
  const sc=$('#scroller');const near=sc?sc.scrollHeight-sc.scrollTop-sc.clientHeight<160:false;
  $('.rc-head',el).innerHTML=`<div class="spin"></div><b>${esc(R.live?R.brain:modelLabel())}</b><span>· ${R.desktop==='practice'?'Practice desktop':'Your Mac'}</span><span class="sp"></span><span class="tm">${dur((Date.now()-R.t0)/1000)}</span><span>${money(R.cost)}</span>`;
  $('.rc-seen',el).innerHTML=R.app?`${ic('eye')}<span>Seeing <b style="color:var(--text);font-weight:500">${esc(R.app)}</b>${R.win?' — '+esc(R.win):''}${R.elements?` <span style="color:var(--text-3)">· ${R.elements} elements</span>`:''}</span>`:'';
  $('.rc-steps',el).innerHTML=R.steps.map(s=>`<div class="stp ${esc(s.status)}"><div class="ic">${s.status==='running'?'<div class="spin"></div>':ic(STEP_IC[s.status]||'dash')}</div><div class="lb"><span>${esc(s.label)}</span>${s.detail?`<div class="dt">${esc(s.detail)}</div>`:''}</div></div>`).join('');
  $('.rc-status',el).innerHTML=R.status&&!R.steps.some(s=>s.status==='running')?`<div class="spin"></div><span>${esc(R.status)}</span>`:'';
  $('.rc-status',el).style.display=$('.rc-status',el).innerHTML?'':'none';
  $('.rc-lines',el).innerHTML=R.lines.map(l=>l.k==='mem'?`<div class="ln note">${esc(l.text)}<button class="btn sm" data-act="mem-undo" data-id="${l.mid}">Undo</button></div>`:`<div class="ln ${l.k}">${esc(l.text)}</div>`).join('');
  const dl=$('.rc-del',el);const keys=Object.keys(R.delegates);
  dl.innerHTML=keys.map(k=>`<details class="delegate" ${R.delegates[k].open?'open':''} data-k="${esc(k)}"><summary>${ic('term')}<span>${esc(cap(k))} output</span></summary><pre>${esc(R.delegates[k].text)}</pre></details>`).join('');
  if(near&&sc)sc.scrollTop=sc.scrollHeight;
}
setInterval(()=>{const R=S.R;if(R&&R.el&&!R.fin){const t=$('.tm',R.el);if(t)t.textContent=dur((Date.now()-R.t0)/1000);}},500);
document.addEventListener('toggle',e=>{const d=e.target;if(d.classList&&d.classList.contains('delegate')&&S.R&&S.R.delegates[d.dataset.k])S.R.delegates[d.dataset.k].open=d.open;},true);

function blockAdd(node){const R=S.R;runEl();$('.rc-block',R.el).appendChild(node);const sc=$('#scroller');if(sc&&sc.scrollHeight-sc.scrollTop-sc.clientHeight<260)requestAnimationFrame(()=>sc.scrollTop=sc.scrollHeight);}
function showConfirm(p){
  const R=S.R;const auto=!(p.needs_click??S.settings.always_ask);
  const d=document.createElement('div');d.className='confirm';d.dataset.id=p.id;
  d.innerHTML=`<div class="lead">${auto?'Going ahead in '+p.seconds+'s':'Needs your approval'}</div><div class="why">${esc(p.reason)}</div>${auto?`<div class="c-bar"><i style="animation-duration:${p.seconds}s"></i></div>`:''}<div class="c-actions"><button class="btn sm primary" data-act="approve" data-id="${p.id}">${auto?'Do it now':'Approve'}</button><button class="btn sm" data-act="cancel" data-id="${p.id}">Cancel</button></div>`;
  R.confirmEl=d;blockAdd(d);
}
function showAsk(p){
  const R=S.R;const d=document.createElement('div');d.className='ask';
  d.innerHTML=`<div class="q">${esc(p.question)}</div>${(p.options||[]).length?`<div class="row2 opts">${p.options.map(o=>`<button class="btn sm" data-act="answer-opt" data-t="${esc(o)}">${esc(o)}</button>`).join('')}</div>`:''}<div class="row2"><input class="input" id="ask-in" placeholder="Your answer…" autocomplete="off"><button class="btn sm primary" data-act="answer">Send</button></div>`;
  R.askEl=d;blockAdd(d);updateSend();setTimeout(()=>{const i=$('#ask-in');i&&i.focus();},50);
}
const tclip=t=>String(t).length>70?String(t).slice(0,70)+'…':t;
async function undoMemory(mid){
  const r=await inv('delete_memory',{id:mid});
  if(r===ERR)return;
  const R=S.R;if(R){const l=R.lines.find(l=>l.mid===mid);if(l){l.k='note';l.text='Forgot: '+l.text.replace(/^Remembered: /,'');l.mid=null;paintRun();}}
  toast('Forgotten');
}
function onMM(p){
  if(p.type==='finished'&&p.run_id===0){
    // The task never started. Only the request that is still waiting is affected.
    if(S.pending&&typeof S.pending==='object'&&S.pending.failed==null)S.pending.failed=p.summary||'Could not start the task';
    else if(!S.pending)toast(p.summary||'Could not start the task','err');
    return;
  }
  if(p.type==='run_started'){
    const mineHere=!!S.pending;S.pending=false;
    const prev=S.R;S.R=newR(p);
    if(prev&&prev.el&&!prev.fin)S.R.el=prev.el;
    updateFoot();
    if(S.page==='home'&&(S.chatId==null||S.chatId===p.chat_id||!mineHere)){
      const changed=S.chatId!==p.chat_id;
      S.chatId=p.chat_id;
      if(changed&&!mineHere)S.msgs=[{id:'tmp',role:'user',content:p.task,created_at:Date.now()/1000,tmp:true}];
      loadChats().then(()=>{renderNav();setTitle();});
      if(!$('#thread'))renderMain();else renderThread(true);
      if(changed&&!mineHere)refreshMsgs().then(()=>{if(!S.msgs.some(m=>m.role==='user'&&m.content===p.task))S.msgs.push({id:'tmp',role:'user',content:p.task,tmp:true});renderThread(true);});
    }
    return;
  }
  const R=S.R;
  if(!R){
    // What a task taught Marsmelo is worked out after the task has finished.
    if(p.type==='remembered')toast('Remembered: '+tclip(p.content),null,p.id!=null?{label:'Undo',run:()=>undoMemory(p.id)}:undefined);
    return;
  }
  switch(p.type){
    case 'status':R.status=p.text;break;
    case 'screen':R.app=p.app;R.win=p.window;R.elements=p.elements;break;
    case 'thinking':R.status='Thinking…';break;
    case 'brain_reply':R.status='';break;
    case 'text':{
      const last=R.lines[R.lines.length-1];
      if(R.openText&&last&&last.k==='text')last.text+=p.text;else R.lines.push({k:'text',text:p.text});
      R.openText=true;break;}
    case 'say':R.lines.push({k:'say',text:p.text});R.openText=false;break;
    case 'step':{
      let s=R.steps[R.idx[p.index]];
      if(!s){s={};R.idx[p.index]=R.steps.length;R.steps.push(s);}
      Object.assign(s,{label:p.progress?`Step ${p.progress[0]} of ${p.progress[1]} · ${p.label}`:p.label,status:p.status,detail:p.detail,tool:p.tool});
      R.openText=false;if(p.status==='running')R.status='';
      else if(R.askEl){R.askEl.remove();R.askEl=null;updateSend();} /* answered, maybe in the bar or on the phone */
      break;}
    case 'confirm':showConfirm(p);break;
    case 'confirm_resolved':
      if(R.confirmEl){R.confirmEl.remove();R.confirmEl=null;}
      R.lines.push({k:'note',text:p.approved?'Approved — continuing':'Cancelled'});break;
    case 'ask_user':showAsk(p);break;
    case 'paused':{
      const d=document.createElement('div');d.className='paused';d.innerHTML=`<div class="spin"></div><span>Paused${p.reason?' — '+esc(p.reason):''}. Marsmelo will continue when you stop.</span>`;
      R.pausedEl=d;blockAdd(d);break;}
    case 'resumed':if(R.pausedEl){R.pausedEl.remove();R.pausedEl=null;}break;
    case 'remembered':{
      if(p.id!=null){
        R.lines.push({k:'mem',text:'Remembered: '+p.content,mid:p.id});
        toast('Remembered: '+tclip(p.content),null,{label:'Undo',run:()=>undoMemory(p.id)});
      }else toast('Remembered: '+tclip(p.content));
      break;}
    case 'dreamed':toast('Tidied memory: '+p.merged+' merged, '+p.deleted+' forgotten');if(S.page==='memory')renderMain();break;
    case 'learned':toast('Learned a routine: '+((p.skill&&p.skill.name)||p.skill||''));break;
    case 'delegate':{const d=R.delegates[p.agent]||(R.delegates[p.agent]={text:'',open:true});d.text+=(d.text?'\n':'')+p.text;break;}
    case 'usage':R.cost=p.cost_usd||0;break;
    case 'finished':return onFinished(p);
  }
  paintRun();
}
async function onFinished(p){
  const R=S.R;if(!R)return;
  R.fin=p;R.confirmEl&&R.confirmEl.remove();R.askEl&&R.askEl.remove();R.pausedEl&&R.pausedEl.remove();
  const cid=R.chatId;
  updateFoot();updateSend();
  if(S.page==='home'&&S.chatId===cid){
    await refreshMsgs();
    const last=S.msgs[S.msgs.length-1];
    if(!last||last.role!=='assistant'||last.tmp)S.msgs.push({id:'tmp-a',role:'assistant',content:p.summary||({stopped:'Stopped.',failed:'The task failed.',gave_up:'I could not finish this.'}[p.status]||'Done.'),meta:{status:p.status,steps:p.steps,cost_usd:p.cost_usd,ms:p.ms},created_at:Date.now()/1000});
    else if(last&&!last.meta)last.meta={status:p.status,steps:p.steps,cost_usd:p.cost_usd,ms:p.ms};
  }
  // A waiting request may have started while the messages were loading: that one is not finished.
  if(S.R===R)S.R=null;
  if(S.page==='home'&&S.chatId===cid){renderThread(true);updateSend();const ci=$('#cin');ci&&ci.focus();}
  loadChats().then(()=>setTitle());updateFoot();
  refreshState();
}

/* ---------- pages: routines ---------- */
const schDot=t=>/^(done|answered)$/.test(t)?'ok':/^(failed|gave_up)/.test(t)?'bad':/^(interrupted|stopped)$/.test(t)?'warn':t==='running'?'pulse':'';
async function pRoutines(){
  const list=await inv('schedules');if(list===ERR)return '';
  return `<div class="page"><h1>Routines</h1><p class="sub">Have Marsmelo do a task on a schedule — every morning, every Monday, or once in 20 minutes.</p>
  <div class="card pad"><div class="field"><label>Name</label><input class="input" id="sc-name" placeholder="Morning news"></div>
  <div class="field"><label>When</label><input class="input" id="sc-spec" placeholder="every day at 9am" autocomplete="off"><div class="hint" id="sc-prev">Try “every monday at 10am”, “every 2h”, “in 20m” or “tomorrow 8am”.</div></div>
  <div class="field"><label>What to do</label><textarea class="textarea" id="sc-task" placeholder="Open Safari and read me the top headlines"></textarea></div>
  <button class="btn primary" data-act="sch-add">${ic('plus')}Add routine</button></div>
  <h2>Scheduled</h2>
  <div class="card">${list.length?list.map(s=>`<div class="item"><div class="body"><div class="tt">${esc(s.name)} <span class="badge">${esc(s.human||s.spec)}</span></div><div class="ss">${esc(s.task)}</div><div class="ss" style="color:var(--text-3)">${s.enabled?'Next '+esc(when(s.next_run)):'Paused'} · Last ${esc(s.last_run?ago(s.last_run):'never')}${s.last_status?` · <span class="dot ${schDot(s.last_status)}" style="display:inline-block;vertical-align:middle;margin:0 2px 1px"></span>${esc(s.last_status)}`:''}</div></div>
    <button class="btn sm" data-act="sch-run" data-id="${s.id}" title="Run this routine now">Run now</button>
    <label class="switch"><input type="checkbox" data-chg="sch-toggle" data-id="${s.id}" ${s.enabled?'checked':''}><i></i></label>
    <button class="icon-btn" data-act="sch-del" data-id="${s.id}" title="Delete">${ic('trash')}</button></div>`).join(''):`<div class="empty">${ic('clock')}<b>No routines yet</b>Add one above and it will run on its own.</div>`}</div></div>`;
}
let prevT;
function previewSpec(){
  const v=$('#sc-spec').value.trim(),p=$('#sc-prev'),i=$('#sc-spec');
  clearTimeout(prevT);
  if(!v){p.textContent='Try “every monday at 10am”, “every 2h”, “in 20m” or “tomorrow 8am”.';p.className='hint';i.classList.remove('bad');return;}
  prevT=setTimeout(async()=>{
    try{const r=await _inv('preview_schedule',{spec:v});if($('#sc-spec').value.trim()!==v)return;p.className='hint';p.textContent=`${r.human} · next run ${when(r.next)}`;i.classList.remove('bad');}
    catch(e){if($('#sc-spec').value.trim()!==v)return;p.className='hint bad';p.textContent=errText(e);i.classList.add('bad');}
  },250);
}

/* ---------- memory ---------- */
/* Apps: what Marsmelo has learned by working in them. Apps it has only noticed are counted, not listed. */
function appsKnown(l){
  const used=l.filter(a=>a.habits.length||a.traps.length||a.has_menus),fresh=Date.now()/1000-7*86400,first=Math.min(...l.map(a=>a.first_seen)),
    added=l.filter(a=>a.first_seen>fresh&&a.first_seen>first+3600&&!used.includes(a));
  const one=a=>`<div class="item"><div class="body"><div class="tt">${esc(a.name)}</div><div class="ss">${a.tasks?`Worked in it ${a.tasks===1?'once':a.tasks+' times'}`:'Knows its menus'}${a.last_used?', last '+esc(ago(a.last_used)):''}</div>
    ${a.habits.length?`<div class="chips">${a.habits.map(([h,n])=>`<span class="chip" title="Used ${n}×">${esc(h)}</span>`).join('')}</div>`:''}${a.traps.map(t=>`<div class="ss">Avoids: ${esc(t.trap)}${t.way_out?`. Does this instead: ${esc(t.way_out)}`:''}</div>`).join('')}</div>
    <div class="acts"><button class="icon-btn" data-act="app-forget" data-n="${esc(a.name)}" title="Forget what was learned here">${ic('trash')}</button></div></div>`;
  return `<h2>Apps</h2><p class="sub" style="margin:-2px 2px 10px">Marsmelo gets better at an app each time it works in it. It learns from its own work only, never by watching you, and it stays on this Mac.</p>
  <div class="card">${used.length?used.slice(0,30).map(one).join(''):`<div class="empty" style="padding:22px"><b>Nothing learned yet</b>${l.length?`It has noticed ${l.length} apps on this Mac.`:''}</div>`}${added.length?`<div class="item"><div class="body"><div class="ss">New this week: ${esc(added.slice(0,8).map(a=>a.name).join(', '))}</div></div></div>`:''}</div>`;
}
async function pMemory(){
  const [mem,sk,sf,dr,ka]=await Promise.all([inv('memories'),inv('skills'),inv('list_skill_files'),inv('dream_status'),inv('known_apps')]);if([mem,sk,sf,dr,ka].includes(ERR))return '';
  const sect=(kind,title,ph)=>{const l=mem.filter(m=>m.kind===kind);return `<h2>${title}</h2><div class="card">${l.length?l.map(m=>`<div class="item" data-mid="${m.id}"><div class="body"><div class="tt mc">${esc(m.content)}</div><div class="ss">${m.uses?`Used ${m.uses}×`:'Not used yet'}${m.source?` · from ${esc(m.source)}`:''}</div></div><div class="acts"><button class="icon-btn" data-act="mem-edit" data-id="${m.id}" title="Edit">${ic('edit')}</button><button class="icon-btn" data-act="mem-del" data-id="${m.id}" title="Delete">${ic('trash')}</button></div></div>`).join(''):`<div class="empty" style="padding:22px"><b>Nothing here yet</b></div>`}
    <div class="addrow"><input class="input" data-addk="${kind}" placeholder="${ph}"><button class="btn" data-act="mem-add" data-k="${kind}">${ic('plus')}Add</button></div></div>`;};
  return `<div class="page"><h1>Memory</h1><p class="sub">What Marsmelo knows about you. It also learns by itself from finished tasks: facts you mention and routines that worked are saved here, and you can edit or delete anything.</p>
  <div class="card pad" style="display:flex;align-items:center;gap:12px;margin-bottom:6px"><div style="flex:1"><b style="font-weight:500">${dr.last?'Last tidied: '+esc(ago(dr.last.at))+', '+dr.last.merged+' merged'+(dr.last.deleted?', '+dr.last.deleted+' forgotten':''):'Not tidied yet'}</b><div class="ss">${dr.enabled?'When Marsmelo has been idle for a while it merges repeats and drops stale notes it wrote itself. Anything you wrote is left alone.':'Automatic tidying is off (Settings).'}</div>${dr.last&&dr.last.changes.length?`<div class="chips">${dr.last.changes.slice(0,4).map(c=>`<span class="chip">${esc(c)}</span>`).join('')}</div>`:''}</div><button class="btn" data-act="dream-now">${ic('spark')}Tidy now</button></div>
  ${sect('user','About you','e.g. I prefer short replies')}${sect('note','Notes','e.g. Sam’s email is sam@example.com')}
  ${appsKnown(ka)}
  <h2>Skills</h2><p class="sub" style="margin:-2px 2px 10px">Instruction files (SKILL.md) Marsmelo reads when a task fits. The two most relevant are used for each task. Imported skills stay off until you open them, read them and press Save.</p><div class="card">${sf.length?sf.map(k=>`<div class="item"><div class="body"><div class="tt">${esc(k.name)}${k.trusted?'':' <span class="chip" title="Imported or changed outside Marsmelo. Open it, read it, and press Save to let Marsmelo use it.">Not approved</span>'}</div><div class="ss">${esc(k.description)}</div>${(k.apps.length||k.triggers.length)?`<div class="chips">${k.apps.map(a=>`<span class="chip">${esc(a)}</span>`).join('')}${k.triggers.map(a=>`<span class="chip">${esc(a)}</span>`).join('')}</div>`:''}</div><div class="acts"><button class="icon-btn" data-act="skf-edit" data-n="${esc(k.name)}" title="Edit">${ic('edit')}</button><button class="icon-btn" data-act="skf-del" data-n="${esc(k.name)}" title="Delete">${ic('trash')}</button></div></div>`).join(''):`<div class="empty">${ic('layers')}<b>No skill files</b>Create one or import a folder with a SKILL.md.</div>`}
    <div class="addrow"><button class="btn" data-act="skf-new">${ic('plus')}New</button><button class="btn" data-act="skf-import">Import…</button><button class="btn ghost" data-act="skf-reveal">Show folder</button></div></div>
  <h2>Learned routines</h2><div class="card">${sk.length?sk.map(s=>{let steps=[];try{steps=JSON.parse(s.steps_json)||[];}catch{}return `<div class="item"><div class="body"><div class="tt">${esc(s.name)}</div><div class="ss">When: ${esc(s.trigger)} · used ${s.uses}×${s.uses?`, ${s.successes} worked`:''}</div><div class="chips">${steps.map((t,i)=>`<span class="chip">${i+1}. ${esc(t)}</span>`).join('')}</div></div> <div class="acts"><button class="btn sm" data-act="skill-export" data-id="${s.id}" title="Save as a skill file you can edit and share">Export as skill file</button><button class="icon-btn" data-act="skill-del" data-id="${s.id}" title="Forget">${ic('trash')}</button></div></div>`;}).join(''):`<div class="empty">${ic('spark')}<b>No routines learned yet</b>After a task goes well, Marsmelo can remember how it did it and reuse it next time.</div>`}</div></div>`;
}
function skillEditor(name,content){
  modal(`<div class="modal-h">${name?'Edit skill':'New skill'}</div><div class="modal-b"><div class="field"><label>Name</label><input class="input mono" id="skf-name" value="${esc(name)}" ${name?'readonly':''} placeholder="mail-write-and-send"></div>
    <div class="field"><label>SKILL.md</label><textarea class="textarea mono" id="skf-text" spellcheck="false" style="min-height:260px">${esc(content)}</textarea></div></div>
    <div class="modal-f"><button class="btn ghost" data-act="close-modal">Cancel</button><button class="btn primary" data-act="skf-save">Save</button></div>`);
}
function inlineEdit(el,init,save){
  const i=document.createElement('input');i.className='input';i.value=init;
  el.replaceWith(i);i.focus();i.select();
  let done=false;const fin=ok=>{if(done)return;done=true;if(ok&&i.value.trim()&&i.value.trim()!==init)save(i.value.trim());else save(null);};
  i.addEventListener('keydown',e=>{if(e.key==='Enter')fin(true);if(e.key==='Escape')fin(false);});
  i.addEventListener('blur',()=>fin(true));
}

/* ---------- plugins (the page id stays "connectors") ---------- */
const PL_CATS=['Work','Code','Search and web','Design','Files','Data','Money','Home and media'];
/* What is typed and picked, and what is happening, survive leaving the page. */
const PL={q:'',cat:'',busy:{},err:{}};
const plEntry=id=>((S.conn&&S.conn.catalogue.servers)||[]).find(e=>e.id===id);
const plSaved=e=>S.conn.stored.find(c=>c.name===e.name||(e.kind==='remote'&&c.command===e.url));
const plStat=id=>(S.conn.status||[]).find(s=>s.id===id)||{};
const plTile=n=>`<span class="pl-tile">${esc(String(n).trim().charAt(0).toUpperCase())}</span>`;
/* An error in plain words: a program's own log is kept for the tooltip. */
const plPlain=(name,m)=>{m=String(m||'');return /server stderr|initialize failed/.test(m)?name+' started but did not answer. Check that it is set up, then try again.':m.length>160?m.slice(0,157)+'…':m;};
const plErr=(name,m)=>`<div class="pl-err" title="${esc(m)}">${esc(plPlain(name,m))}</div>`;
const plWaiting=(label='Connecting…')=>`<div class="pl-wait"><button class="btn sm" disabled>${esc(label)}</button><button class="btn sm ghost" data-act="pl-cancel">Cancel</button></div>`;

async function pConnectors(){
  const r=await inv('connectors');if(r===ERR)return '';
  S.conn=r;
  return `<div class="page"><h1>Plugins</h1><p class="sub">Connect the apps and services you use, so Marsmelo can work with them directly.</p>
  <input class="input" id="pl-q" type="search" placeholder="Search plugins" aria-label="Search plugins" autocomplete="off" spellcheck="false" value="${esc(PL.q)}">
  <div class="pl-cats" id="pl-cats">${plCats()}</div>
  <div id="pl-on">${plOn()}</div>
  <div id="pl-list">${plList()}</div>
  <h2>Add your own</h2><div class="card pad"><div class="grid g2"><div class="field"><label>Name</label><input class="input" id="cc-name" placeholder="My server"></div><div class="field"><label>Address or command</label><input class="input mono" id="cc-cmd" placeholder="https://example.com/mcp or npx"></div></div>
  <div class="field" id="cc-web" hidden><label>Key (only if it needs one)</label><input class="input mono" type="password" id="cc-key" autocomplete="off"><div class="hint">Leave empty to sign in with your browser, if the server asks.</div></div>
  <div id="cc-local"><div class="field"><label>Arguments (space-separated)</label><input class="input mono" id="cc-args" placeholder="-y my-mcp-server --flag"></div>
  <div class="field"><label>Environment (one KEY=VALUE per line)</label><textarea class="textarea mono" id="cc-env" style="min-height:64px" placeholder="API_KEY=…"></textarea></div></div>
  <button class="btn primary" data-act="custom-save" ${PL.busy.own?'disabled':''}>${ic('plus')}${PL.busy.own?'Connecting…':'Add plugin'}</button>${PL.busy.own?' <button class="btn ghost" data-act="pl-cancel">Cancel</button>':''}</div></div>`;
}
const plCats=()=>['',...PL_CATS].map(c=>`<button class="chip btnlike ${PL.cat===c?'on':''}" data-act="pl-cat" data-pl="${esc(c)}" aria-pressed="${PL.cat===c}">${esc(c||'All')}</button>`).join('');
function plOn(){
  if(!S.conn.stored.length)return '';
  return `<h2>Connected</h2><div class="card">${S.conn.stored.map(c=>{
    const s=plStat(c.id),busy=PL.busy['c'+c.id],tools=s.tools||[];
    const error=PL.err['c'+c.id]||(c.enabled&&s.error)||'';
    const dot=!c.enabled?'':error?'bad':s.running?'ok':'warn';
    const state=!c.enabled?'Off':busy?'Connecting…':error?'Not connected':s.running?tools.length+(tools.length===1?' tool':' tools'):'Starting…';
    const where=c.kind==='mcp-http'?c.command.replace(/^https?:\/\//,'').split(/[/?]/)[0]:[c.command,...(c.args||[])].join(' ');
    const again=busy?plWaiting():error?`<button class="btn sm" data-act="conn-restart" data-id="${c.id}">${/sign in/i.test(error)?'Sign in':'Try again'}</button>`:'';
    return `<div class="item pl-row"><span class="dot ${dot}"></span><div class="body"><div class="tt">${esc(c.name)}</div><div class="ss" title="${esc(tools.join(', '))}">${esc(state)} · <span class="mono">${esc(where)}</span></div>${error?plErr(c.name,error):''}</div>
    ${again}<label class="switch" title="${c.enabled?'Turn off':'Turn on'}"><input type="checkbox" data-chg="conn-toggle" data-id="${c.id}" ${c.enabled?'checked':''}><i></i></label><button class="btn sm ghost" data-act="conn-del" data-id="${c.id}">Remove</button></div>`;}).join('')}</div>`;
}
function plList(){
  const q=PL.q.trim().toLowerCase();
  const found=S.conn.catalogue.servers.filter(e=>(!PL.cat||e.category===PL.cat)&&(!q||[e.name,e.description,e.category].join(' ').toLowerCase().includes(q)));
  if(!found.length)return `<div class="empty">${ic('search')}<b>No plugin matches</b>You can add any MCP server below.</div>`;
  return PL_CATS.filter(k=>found.some(e=>e.category===k)).map(k=>`<h2>${esc(k)}</h2><div class="pl-grid">${found.filter(e=>e.category===k).map(plCard).join('')}</div>`).join('');
}
function plCard(e){
  const c=plSaved(e),s=c?plStat(c.id):{},busy=PL.busy[e.id]||(c&&PL.busy['c'+c.id]);
  const error=!c&&PL.err[e.id]||'';
  const action=busy?plWaiting():c?`<button class="btn sm" disabled>${!c.enabled?'Off':s.running?'Connected':'Added'}</button>`
    :`<button class="btn sm" data-act="pl-connect" data-pl="${esc(e.id)}">${error?'Try again':'Connect'}</button>`;
  return `<div class="card pl-card"><div class="pl-head">${plTile(e.name)}<b>${esc(e.name)}</b></div><p>${esc(e.description)}</p>${e.note&&!c?`<p class="pl-note">${esc(e.note)}</p>`:''}${error?plErr(e.name,error):''}<div class="pl-foot">${action}</div></div>`;
}
/* Repaint the two lists only, so the search box and the form keep what is typed in them. */
async function plRefresh(fetch=true){
  if(fetch){const r=await inv('connectors');if(r===ERR)return;S.conn=r;}
  if(S.page!=='connectors'||!$('#pl-list'))return;
  $('#pl-cats').innerHTML=plCats();$('#pl-on').innerHTML=plOn();$('#pl-list').innerHTML=plList();
}
/* One connect, from a card, a row or the form: waiting, then done or the reason it was not. */
async function plRun(key,call,done){
  if(PL.busy[key])return false;
  PL.busy[key]=true;delete PL.err[key];await plRefresh(false);
  let ok=false;
  try{await call();ok=true;if(done)toast(done);}
  catch(e){const m=errText(e);if(!/cancelled/i.test(m)){PL.err[key]=m;if(key==='own')toast(plPlain('It',m),'err');}}
  delete PL.busy[key];await plRefresh();
  return ok;
}
const plSend=connector=>()=>_inv('save_connector',{connector});
const plNew=(name,kind,command,args,env)=>plSend({id:0,name,kind,command,args,env,enabled:true,created_at:0});
/* A plugin that needs a key or a folder asks for just that; the others connect at once. */
function plConnect(id){
  const e=plEntry(id);if(!e)return;
  const folder=(e.args||[]).some(a=>a.includes('{path}'));
  const keys=e.kind==='local'?(e.env_keys||[]):e.auth.type==='key'?['API_KEY']:[];
  if(!folder&&!keys.length){plSave(e,'',{});return;}
  modal(`<div class="modal-h">Connect ${esc(e.name)}</div><div class="modal-b">
    ${folder?`<div class="field"><label>Folder path</label><input class="input mono" id="pr-path" placeholder="/Users/you/Documents" autocomplete="off"></div>`:''}
    ${keys.map(k=>`<div class="field"><label>${esc(e.auth.label||(e.kind==='local'?k:'Key'))}</label><input class="input mono" type="password" data-env="${esc(k)}" autocomplete="off"></div>`).join('')}
    ${e.auth.page?`<button class="btn sm ghost" data-act="pl-key" data-pl="${esc(e.id)}">Get a key</button>`:''}</div>
    <div class="modal-f"><button class="btn ghost" data-act="close-modal">Cancel</button><button class="btn primary" data-act="pl-save" data-pl="${esc(e.id)}">Connect</button></div>`);
}
function plSave(e,folder,env){
  const a=e.auth;
  const args=e.kind==='local'?(e.args||[]).map(x=>x.replace('{path}',()=>folder)):a.type!=='key'?[]:a.query?['query',a.query]:['header',a.header,a.prefix||''];
  return plRun(e.id,plNew(e.name,e.kind==='local'?'mcp-stdio':'mcp-http',e.kind==='local'?e.command:e.url,args,env),e.name+' connected');
}

/* ---------- usage ---------- */
async function pUsage(){
  const [u,runs]=await Promise.all([inv('usage'),inv('runs')]);if(u===ERR||runs===ERR)return '';
  const L=u.local||{},M=u.marsmelo||{},O=u.openrouter;
  const wins=(L.windows||[]).map(w=>`<div class="card pad"><div style="display:flex;justify-content:space-between;align-items:baseline;margin-bottom:10px"><b style="font-weight:500">${esc(provName(w.provider))} <span style="color:var(--text-2);font-weight:400">· ${esc(w.label)}</span></b><span style="font-size:20px;font-weight:600;letter-spacing:-.02em">${Math.round(w.used_percent)}%</span></div><div class="bar-track"><i style="width:${Math.min(100,w.used_percent)}%"></i></div><div style="margin-top:8px;color:var(--text-3);font-size:12.5px">${w.resets_at?'Resets in '+until(w.resets_at):'No reset time'}</div></div>`).join('');
  const toks=L.tokens||[];
  const spend=['today','week','month'].map(k=>{const m=M[k]||{};return `<div class="card pad stat"><span>${cap(k==='today'?'Today':k==='week'?'This week':'This month')}</span><b>${money(m.cost_usd)}</b><span>${m.runs||0} run${m.runs===1?'':'s'} · ${nf(m.tokens_in)} in / ${nf(m.tokens_out)} out</span></div>`;}).join('');
  const orBox=O?`<div class="card pad"><div style="display:flex;justify-content:space-between;align-items:baseline"><b style="font-weight:500">OpenRouter credit ${O.label?`<span style="color:var(--text-3);font-weight:400">· ${esc(O.label)}</span>`:''}</b><span style="font-size:20px;font-weight:600;letter-spacing:-.02em">${O.limit_remaining!=null?money(O.limit_remaining)+' left':O.limit==null?'No limit':''}</span></div>${O.limit?`<div class="bar-track" style="margin-top:10px"><i style="width:${Math.min(100,(O.usage||0)/O.limit*100)}%"></i></div>`:''}<div style="margin-top:8px;color:var(--text-3);font-size:12.5px">Used ${money(O.usage)}${O.limit?' of '+money(O.limit):''}</div></div>`:'';
  return `<div class="page"><div style="display:flex;align-items:center;gap:12px"><h1 style="flex:1">Usage</h1><button class="btn sm" data-act="usage-refresh">${ic('refresh')}Refresh</button></div><p class="sub">Your limits and spend, in one place.</p>
  <div id="budget-slot"></div>
  <h2>Limits</h2>${wins?`<div class="grid g2">${wins}</div>`:`<div class="card"><div class="empty">${ic('chart')}<b>No limit data yet</b>Limits appear once Claude Code or Codex has been used on this Mac.</div></div>`}
  <h2>Marsmelo spend</h2><div class="grid g3">${spend}</div>
  ${orBox?`<h2>Credit</h2>${orBox}`:''}
  <h2>Tokens</h2><div class="card" style="overflow:hidden">${toks.length?`<table class="table"><tr><th>Provider</th><th>Period</th><th class="n">Input</th><th class="n">Output</th><th class="n">Cache read</th><th class="n">Cache write</th><th class="n">Sessions</th></tr>${toks.map(t=>`<tr><td class="tx">${esc(provName(t.provider))}</td><td>${esc(t.period)}</td><td class="n">${nf(t.input)}</td><td class="n">${nf(t.output)}</td><td class="n">${nf(t.cache_read)}</td><td class="n">${nf(t.cache_write)}</td><td class="n">${t.sessions}</td></tr>`).join('')}</table>`:`<div class="empty"><b>No token data</b></div>`}</div>
  ${(L.notes||[]).length?`<div style="margin-top:10px;color:var(--text-3);font-size:12.5px">${L.notes.map(n=>`<div>${esc(n)}</div>`).join('')}</div>`:''}
  <h2>Recent runs</h2><div class="card" style="overflow:hidden">${runs.length?`<table class="table"><tr><th>Task</th><th>Status</th><th>Model</th><th class="n">Steps</th><th class="n">Cost</th><th>When</th></tr>${runs.slice(0,25).map(r=>`<tr><td class="tx" title="${esc(r.task)}">${esc(r.task)}</td><td><span class="badge ${r.status==='done'||r.status==='answered'?'ok':r.status==='failed'||r.status==='gave_up'?'bad':r.status==='interrupted'?'warn':''}" ${r.status==='interrupted'?'title="Marsmelo closed or crashed while this was running"':''}>${esc(r.status==='interrupted'?'Interrupted':String(r.status).replace('_',' '))}</span></td><td class="tx" style="max-width:160px;color:var(--text-2)">${esc((r.model||'').replace(/^.*\//,''))}</td><td class="n">${r.steps}</td><td class="n">${money(r.cost_usd)}</td><td>${esc(ago(r.started_at))}</td></tr>`).join('')}</table>`:`<div class="empty"><b>No runs yet</b></div>`}</div></div>`;
}

/* ---------- settings ---------- */
const sw=(k,on)=>`<label class="switch"><input type="checkbox" data-s="${k}" ${on?'checked':''}><i></i></label>`;
const seg=(k,opts,cur)=>`<div class="seg" data-seg="${k}">${opts.map(([v,l])=>`<button data-v="${v}" class="${cur===v?'on':''}">${l}</button>`).join('')}</div>`;
const row=(t,sub,ctl,col)=>`<div class="row ${col?'col':''}"><div class="lbl"><b>${t}</b>${sub?`<small>${sub}</small>`:''}</div>${ctl||''}</div>`;
/* Settings -> Instant: early start switch, phrases that could be shortcuts, saved shortcuts. */
function instantSection(s,ii){
  const sug=(ii.suggestions||[]).map(x=>row(`“${esc(x.phrase)}”`,`${esc(x.label)} · heard ${x.count}×. Save it to run instantly, with no AI call.`,`<button class="btn sm primary" data-act="inst-save" data-id="${x.id}">Save as shortcut</button><button class="btn sm" data-act="inst-dismiss" data-id="${x.id}">Dismiss</button>`)).join('');
  const sc=(ii.shortcuts||[]).map(x=>row(`“${esc(x.phrase)}”`,esc(x.label),`<button class="btn sm" data-act="inst-delete" data-id="${x.id}">Remove</button>`)).join('');
  return `<h2>Instant</h2><div class="card rows">
    ${row('Start while I’m still talking','Simple, safe steps (open an app, scroll, switch tabs, volume) begin as soon as the words are clear, and the screen is read ahead for longer tasks. Anything that sends, deletes or pays still waits for the full sentence.',sw('early_start',s.early_start!==false))}
    ${sug||row('No suggestions yet','When a request goes to the AI but turns out to be one simple action, it shows up here.','')}
    ${sc?`<div class="row col"><b>Your shortcuts</b></div>${sc}`:''}</div>`;
}
/* Settings -> Voice: where speech becomes text. The Mac's own dictation, or an OpenAI-compatible speech server. */
function sttRows(s){
  const server=s.stt_provider==='server';
  let h=row('Speech to text','Who turns your voice into text for the mic button and push-to-talk. The Mac’s own dictation runs on this Mac. A speech server (whisper.cpp, faster-whisper, LM Studio, LocalAI) can do it instead.',seg('stt_provider',[['mac','Mac dictation'],['server','Speech server']],server?'server':'mac'));
  if(!server)return h;
  h+=row('Server address','Any server with <span class="mono">/v1/audio/transcriptions</span>. Not sent anywhere else.',`<input class="input mono" data-s="stt_base_url" value="${esc(s.stt_base_url||'')}" placeholder="http://127.0.0.1:8080/v1" style="width:260px" spellcheck="false" autocomplete="off">`);
  h+=row('Model','The model name the server expects.',`<input class="input mono" data-s="stt_model" value="${esc(s.stt_model||'whisper-1')}" placeholder="whisper-1" style="width:260px" spellcheck="false" autocomplete="off">`);
  h+=row('Check it','Sends one second of silence to the server.',`<div style="display:flex;gap:8px;align-items:center"><span class="dim" id="stt-res"></span><button class="btn sm" data-act="stt-test">Test</button></div>`);
  h+=`<div class="row col" id="stt-presets"><div class="lbl"><b>Common servers</b><small>Click one to fill in its address. A filled dot means something is listening there.</small></div></div>`;
  return h;
}
const STT_FALLBACK=[['LM Studio','http://127.0.0.1:1234/v1','whisper-1'],['whisper.cpp','http://127.0.0.1:8080/v1','whisper-1'],['faster-whisper (Speaches)','http://127.0.0.1:8000/v1','Systran/faster-whisper-small'],['LocalAI','http://127.0.0.1:8080/v1','whisper-1']];
async function sttFind(){
  const box=$('#stt-presets');if(!box)return;
  const l=await inv('stt_find');const list=l===ERR?STT_FALLBACK.map(([name,base_url,model])=>({name,base_url,model,listening:false})):l;
  box.insertAdjacentHTML('beforeend',`<div class="stt-list">${list.map(p=>`<button class="btn sm" data-act="stt-preset" data-url="${esc(p.base_url)}" data-model="${esc(p.model)}" title="${esc(p.how||'')}"><span class="dot ${p.listening?'ok':''}"></span> ${esc(p.name)}</button>`).join('')}</div>`);
}
async function pSettings(){
  await refreshState();await MMPerm.refresh(false);
  S.rm=await _inv('remote_status').catch(()=>null);
  S.tg=await _inv('telegram_status').catch(()=>null);
  const s=S.settings,st=S.st||{},p=st.permissions||{};
  const ch=s.update_channel==='beta'?'beta':'stable',chLabel=ch==='beta'?'Beta':'Stable';
  const us=await _inv('update_status',{check:false}).catch(()=>null);
  const ii=await _inv('instant_info').catch(()=>null)||{suggestions:[],shortcuts:[]};
  const instSec=instantSection(s,ii);
  const chanNote=ch==='beta'||(us&&us.note)?`<div class="row col chan-note">${ch==='beta'?'<p>You’re on the <b>Beta</b> channel. You’ll be offered prerelease builds, which can be rough around the edges. You can switch back any time; switching back never installs an older version.</p>':''}${us&&us.note?`<p>${esc(us.note)}</p>`:''}</div>`:'';
  const perm=(ok,label,sub,pane)=>row(label,sub+MMOnboarding.finderHelp(ok),`<span class="badge ${ok?'ok':'warn'}">${ok?'Granted':'Needed'}</span>${ok?'':`<button class="btn sm primary" data-act="perm-grant" data-pane="${pane}">Grant</button>`}<button class="btn sm" data-act="perm-open" data-pane="${pane}">Open Settings</button>`);
  const vperm=(k,label,sub)=>{const v=MMPerm.state[k],ok=v==='authorized';return row(label,sub+(v==='restricted'?' This Mac restricts it.':''),`<span class="badge ${ok?'ok':'warn'}">${ok?'Granted':'Needed'}</span>${ok?'':`<button class="btn sm primary" data-act="perm-voice">${v==='notDetermined'||v==='unknown'?'Grant':'Try again'}</button>`}<button class="btn sm" data-act="perm-open" data-pane="${k}">Open Settings</button><button class="btn sm" data-act="perm-voice-check">Check again</button>`);};
  const agents=(st.agents||[]).map(a=>row(a.kind==='codex'?'Codex':'Claude Code',`${esc(a.path)}`,`<span class="badge">${esc(a.version||'')}</span><span class="badge ${a.signed_in?'ok':'warn'}">${a.signed_in?'Signed in':'Not signed in'}</span>`)).join('')||row('No agents found','Install Codex or Claude Code to let Marsmelo delegate coding work to them.','');
  return `<div class="page"><h1>Settings</h1><p class="sub">Changes save automatically.</p>
  <h2>Local models</h2><div class="card pad cm lm" id="lm"></div>
  <h2>Model</h2><div class="card pad cm" id="cm"></div>
  <div class="card rows plus-card" aria-disabled="true">${row('Marsmelo Plus','One subscription with the models included, no keys to set up. Your own key stays free.','<span class="badge">Coming soon</span>')}</div>
  <h2 class="sub-h">Manual setup</h2><div class="card rows">
    ${row('Provider','Where Marsmelo’s thinking comes from.',seg('provider',[['openrouter','OpenRouter'],['openai-compatible','Custom API'],['demo','Offline demo']],s.provider))}
    ${s.provider!=='demo'?row('API key',st.key_notice?esc(st.key_notice):st.has_key?'A key is saved in your Keychain.':'Paste a key to get started.',`<div style="display:flex;gap:8px;align-items:center"><input class="input" id="keyin" type="password" placeholder="${st.has_key?'••••••••••••':'sk-or-…'}" style="width:200px" autocomplete="off"><button class="btn sm primary" data-act="key-save">Save</button>${st.has_key?'<button class="btn sm" data-act="key-remove">Remove</button><button class="btn sm" data-act="key-test">Test</button>':''}</div>`)+`<div class="row" id="key-res" hidden></div>`:''}
    ${s.provider==='openai-compatible'?row('Base URL','Any OpenAI-compatible endpoint.',`<input class="input mono" data-s="base_url" value="${esc(s.base_url)}" style="width:260px">`):''}
    ${s.provider!=='demo'?row('Brain model','The main model that decides what to do.',`<div style="display:flex;gap:8px"><input class="input mono" data-s="brain_model" id="brain" value="${esc(s.brain_model)}" style="width:240px">${s.provider==='openrouter'?`<button class="btn sm" data-act="browse-models">${ic('search')}Browse</button>`:''}</div>`):''}
    ${row('Fast mode','Prefer speed over depth: fewer checks, quicker replies.',sw('fast_mode',s.fast_mode))}
    ${s.provider!=='demo'?`<details class="row col" style="padding:0"><summary style="padding:13px 18px;cursor:pointer;color:var(--text-2);list-style:none;display:flex;gap:8px;align-items:center">${ic('chev')}More models (optional)</summary><div style="padding:0 18px 16px;display:grid;grid-template-columns:1fr 1fr 1fr;gap:10px">${[['checker_model','Checker'],['grounder_model','Grounder'],['locator_model','Locator']].map(([k,l])=>`<div class="field" style="margin:0"><label>${l}</label><input class="input mono" data-s="${k}" value="${esc(s[k])}" placeholder="default"></div>`).join('')}</div></details>`:''}
  </div>
  <h2>Behaviour</h2><div class="card rows">
    ${row('Mouse speed','How fast Marsmelo’s pointer moves.',seg('mouse_speed',[['slow','Slow'],['normal','Normal'],['fast','Fast'],['instant','Instant']],s.mouse_speed))}
    ${row('Speed','How deliberately Marsmelo acts: pointer glide, pause between steps, and the countdown before risky steps (5, 3 or 2 seconds). Say “faster” or “slow down” any time.',seg('action_speed',[['deliberate','Deliberate'],['balanced','Balanced'],['fast','Fast']],s.action_speed||'balanced'))}
    ${row('Old pills','Use the small cursor pill, countdown pill and call pill instead of the Island at the top of the screen.',sw('legacy_pills',!!s.legacy_pills))}
    ${row('Mode',s.mode==='visual'?'Visual: uses the real mouse and keyboard with a glowing cursor, and brings the app to the front. Moving your mouse takes over.':'Background: works inside the app without moving your pointer or taking focus, so you can keep working.',seg('mode',[['background','Background'],['visual','Visual']],s.mode==='visual'?'visual':'background'))}
    ${row('Confirm countdown','Seconds to wait before risky actions go ahead.',`<div style="display:flex;gap:10px;align-items:center"><input class="range" type="range" min="1" max="10" step="1" data-s="confirm_seconds" data-num="1" value="${s.confirm_seconds}"><b id="cs-v" style="width:28px">${s.confirm_seconds}s</b></div>`)}
    ${row('Always ask first','Never auto-proceed: risky actions wait for your approval.',sw('always_ask',s.always_ask))}
    ${row('Pause when I move the mouse','Take-over protection: your hand always wins.',sw('takeover',s.takeover))}
    ${row('Practice mode','Work in a safe practice desktop instead of your Mac.',sw('practice',s.practice))}
    ${row('Away mode','Routines keep running on schedule; anything that needs you at the screen is skipped and saved as a question in Timeline. The Mac must stay awake and unlocked.',sw('away',!!s.away))}
    ${row('Notify when done','A macOS notification when a task finishes or needs you while Marsmelo is in the background.',sw('notify',s.notify!==false))}
    ${row('Tidy memory when idle','Merge repeats and drop stale notes Marsmelo wrote, at most every 6 hours.',sw('dream',s.dream!==false))}
    ${row('Learn from tasks','Remember facts and routines after tasks finish.',sw('learn',s.learn))}
    ${row('Max rounds','Upper limit of think-and-act cycles per task.',`<input class="input" type="number" min="1" max="200" data-s="max_rounds" data-num="1" value="${s.max_rounds}" style="width:84px">`)}
  </div>
  <h2>Instructions</h2><div class="card pad"><textarea class="textarea" data-s="custom_instructions" maxlength="2000" placeholder="Anything Marsmelo should always keep in mind — tone, apps you prefer, things to avoid.">${esc(s.custom_instructions)}</textarea><div class="ins-foot"><span class="ins-count" id="ins-count">${(s.custom_instructions||'').length} / 2000</span><span style="flex:1"></span><button class="btn sm" data-act="tr-reset-memory">${ic('trash')}Reset memory</button></div></div>
  <h2>Phone</h2><div class="card rows" id="phone">
    ${row('Control from your phone','Send tasks, approve risky actions and watch progress from your phone. Everything is encrypted end to end.',sw('remote_enabled',s.remote_enabled))}
    ${s.remote_enabled?`<div class="row"><div class="lbl"><b>Connection</b><small id="rm-txt">Checking…</small></div><span class="dot" id="rm-dot"></span></div>
    <div class="row" id="rm-warn" hidden><div class="lbl"><b style="color:var(--bad)">This address is plain http</b><small>Messages stay end-to-end encrypted, but anyone on the same network can alter the phone page while it loads, and that page holds your pairing. Use https instead: a Cloudflare Tunnel or <span class="mono">tailscale serve</span>, then paste its https address as the relay. Plain http is fine only on a network you trust.</small></div></div>
    <div class="row" id="rm-local" hidden><div class="lbl"><b>Only this Mac can open the link right now</b><small>A phone cannot reach it yet. Paste an https address (tunnel) as the relay, or turn on “Let phones on my Wi-Fi connect” below.</small></div></div>
    ${row('Relay','The address your phone opens. Leave it as it is unless you use an https tunnel address.',`<input class="input mono" data-s="relay_url" value="${esc(s.relay_url)}" style="width:230px" spellcheck="false" autocomplete="off">`)}
    ${row('Run the relay in Marsmelo','Turn off to use a relay you host yourself.',sw('relay_embedded',s.relay_embedded))}
    ${s.relay_embedded?row('Let phones on my Wi-Fi connect','Off: the relay stays on this Mac only. On: everyone on your Wi-Fi can reach it over plain http (not https) and could change the phone page while it loads to steal your pairing. Turn on only on a network you trust, like home. An https tunnel is safer.',sw('relay_lan',!!s.relay_lan)):''}
    ${row('Let remote tasks use plugins','Off by default. On lets text from your phone or Telegram reach your connected services. Coding agents stay off for remote tasks either way.',sw('remote_can_use_connectors',!!s.remote_can_use_connectors))}
    <div class="row col" style="align-items:center;text-align:center"><div class="qr" id="rm-qr" hidden></div><div class="hint" style="color:var(--text-3);font-size:12.5px">Reveal the pairing code, then scan with your phone’s camera.</div>
      <div style="display:flex;gap:8px;flex-wrap:wrap;justify-content:center"><button class="btn sm" data-act="rm-reveal">Reveal pairing code</button><button class="btn sm" data-act="rm-copy">Copy link</button><button class="btn sm danger" data-act="rm-reset">New pairing (disconnects phones)</button></div></div>
    <div class="row"><div class="lbl"><small>Away from home Wi-Fi? Use a Cloudflare Tunnel (<span class="mono">cloudflared tunnel --url http://127.0.0.1:8787</span>) or Tailscale, then paste its https address as the relay.</small></div></div>`:''}
  </div>
  <h2>Telegram</h2><div class="card rows" id="tg">${tgHtml(S.tg)}</div>
  <div class="card rows" id="tg-conn">${row('Let remote tasks use plugins','Off by default. On lets text from your phone or Telegram reach your connected services. Coding agents stay off for remote tasks either way.',sw('remote_can_use_connectors',!!s.remote_can_use_connectors))}</div>
  <h2>Agents</h2><div class="card rows">${agents}${row('Let delegated agents edit files','Off means they can only read and report back.',sw('delegate_writes',s.delegate_writes))}
    ${row('When the quick model is stuck','A stronger model, or Claude Code or Codex if they are on this Mac, can take over the hard part.',seg('stronger',[['ask','Ask first'],['always','Take over'],['never','Never']],s.stronger||'ask'))}
    ${row('Stronger model','Leave it empty to use the best one your provider has.',`<input class="input mono" data-s="strong_model" value="${esc(s.strong_model||'')}" placeholder="Best available" style="width:240px" spellcheck="false" autocomplete="off">`)}</div>
  <h2>Permissions</h2><div class="card rows" id="perms">
    ${perm(p.accessibility,'Accessibility','Lets Marsmelo click and type for you.','accessibility')}
    ${perm(p.screen_recording,'Screen Recording','Lets Marsmelo see what is on screen. After switching it on, quit and reopen Marsmelo.','screen')}
    ${MMPerm.dictationSupported?vperm('mic','Microphone','Lets Marsmelo hear you. Speech is turned into text on this Mac.')+vperm('speech','Speech Recognition','Turns what you say into text, on this Mac.'):''}
    ${row('Automation','Lets Marsmelo use Mail, Notes, Calendar, Music, Finder and other apps directly, without clicking. Press Ask for all apps once so macOS does not interrupt a task later. If an app is off, Marsmelo falls back to clicking.',`<button class="btn sm primary" data-act="perm-automation">Ask for all apps</button><button class="btn sm" data-act="perm-open" data-pane="automation">Open Settings</button>`)}
    ${row('Switched on but still says Needed?','This happens after an update. Reset Marsmelo’s permissions, press Grant, switch both on, then restart Marsmelo.',`<button class="btn sm" data-act="perm-reset">Reset permissions</button>`)}</div>
  <h2>Shortcut</h2><div class="card rows">${row('Command bar','Open the command bar from anywhere.',`<input class="input mono" data-s="hotkey" value="${esc(s.hotkey)}" style="width:150px">`)}</div>
  <h2>Voice</h2><div class="card rows">
    ${MMPerm.dictationSupported?`${row('Call shortcut','Press to start or end a hands-free call. Leave empty to turn it off.',`<input class="input mono" data-s="call_hotkey" value="${esc(s.call_hotkey||'')}" placeholder="Alt+Shift+C" style="width:150px">`)}
    ${row('Wake phrase','Say it and Marsmelo starts listening, no click needed. The words are checked on this Mac and thrown away; the orange microphone dot stays on in the menu bar while it waits. You can also just tell it: “wake up when I say hey Mars”.',`<div style="display:flex;gap:10px;align-items:center"><input class="input" data-s="wake_phrase" value="${esc(s.wake_phrase||'Hey Mellow')}" placeholder="Hey Mellow" maxlength="40" style="width:150px">${sw('wake',!!s.wake)}</div>`)}
    ${row('Talk back during calls','Speak replies while on a call, even if “Speak replies” below is off.',sw('call_speak_replies',!!s.call_speak_replies))}
    ${row('Live calls','The call button uses a realtime voice model that hears you and watches your screen (Gemini, OpenAI or OpenRouter). It costs more and talks in its own voice. Off uses this Mac’s speech recognition and your model.',sw('call_live',!!s.call_live))}
    ${row('Send when I stop talking','Start the task as soon as push-to-talk finishes. Off means the words wait in the box for you.',sw('voice_auto_send',s.voice_auto_send!==false))}
    ${sttRows(s)}
    ${row('Language','Speech language, like en-US or de-DE. Leave empty to use your Mac’s language.',`<input class="input mono" data-s="voice_locale" value="${esc(s.voice_locale||'')}" placeholder="System language" style="width:150px">`)}
    ${row('Push-to-talk shortcut','Hold to talk, let go to finish. Leave empty to turn it off.',`<input class="input mono" data-s="push_to_talk_hotkey" value="${esc(s.push_to_talk_hotkey||'')}" placeholder="Alt+Shift+Space" style="width:150px">`)}`:row('Voice input','Dictation and hands-free calls are not available on Windows yet. Use typed commands.', '')}
    ${row('Speak replies','Answers are shown on the pill. Turn this on to hear them too, in your Mac’s own voice. Nothing leaves your Mac.',seg('speak_replies',[['off','Off'],['when_asked','When I use voice'],['always','Always']],s.speak_replies||'off'))}
    ${row('Voice','Any voice installed on this Mac.',`<div style="display:flex;gap:8px"><select class="input" id="voice-sel" data-s="speech_voice" style="width:200px"><option value="">System default</option>${s.speech_voice?`<option value="${esc(s.speech_voice)}" selected>${esc(s.speech_voice)}</option>`:''}</select><button class="btn sm" data-act="speak-test">Try it</button></div>`)}
    ${row('Speaking speed','','<div style="display:flex;gap:10px;align-items:center"><input class="range" type="range" min="0.6" max="1.6" step="0.1" data-s="speech_rate" data-num="1" value="'+(s.speech_rate||1)+'"><b id="sr-v" style="width:36px">'+Number(s.speech_rate||1).toFixed(1)+'×</b></div>')}
    <div data-slot="perm" hidden></div>
  </div>
  ${instSec}
  <h2>Appearance</h2><div class="card rows">${row('Theme','',seg('theme',[['system','System'],['light','Light'],['dark','Dark']],s.theme||'system'))}</div>
  <h2>About</h2><div class="card rows">${row('Marsmelo',`<span class="sel">v${esc(st.version||'')} · ${chLabel}</span>`,'')}${row('Release channel','<b class="chan-line">Stable</b>: tested releases. <b class="chan-line">Beta</b>: new features first, may have rough edges.',seg('update_channel',[['stable','Stable'],['beta','Beta']],ch))}${chanNote}${row('Check for updates','Looks at GitHub Releases when Marsmelo opens and every 6 hours. Updates never install while a task is running.',sw('auto_check_updates',s.auto_check_updates!==false)+`<button class="btn sm" data-act="upd-check">Check now</button>`)}${row('Welcome tour','Permissions, model setup and practice mode.',`<button class="btn sm" data-act="ob-open">Open</button>`)}${row('Data folder',`<span class="mono sel">${esc(st.data_dir||'')}</span>`,`<button class="btn sm" data-act="reveal-data">Show in Finder</button>`)}</div>
  <h2>Danger zone</h2><div class="card rows">${row('Reset Marsmelo','Delete your saved data and start setup again.','<button class="btn danger" data-act="tr-reset-all">Delete all my data…</button>')}</div></div>`;
}
function tgHtml(t){
  if(!t)return row('Telegram','Not available.','');
  const chats=(t.chats||[]).map(c=>`<div class="row"><div class="lbl"><b>${esc(c.name)}</b><small>Chat ${c.id}</small></div><button class="btn sm danger" data-act="tg-remove" data-id="${c.id}">Remove</button></div>`).join('');
  const pair=(t.pairings&&t.pairings.length)?t.pairings.map(p=>`<div class="row col" style="align-items:center;text-align:center"><div class="hint" style="color:var(--text-3);font-size:12.5px">${esc(p.name)}${p.username?' (@'+esc(p.username)+')':''} · chat ${esc(p.chat_id)} asked to pair. Only if that is you, send in that chat:</div><div class="mono" style="font-size:22px;letter-spacing:.04em;user-select:all">/pair ${esc(p.code)}</div></div>`).join(''):(t.enabled&&t.has_token&&!(t.chats||[]).length?`<div class="row"><div class="lbl"><small>Open your bot in Telegram and send /start. A pairing code appears here.</small></div></div>`:'')+(t.pairing_paused>0?`<div class="row"><div class="lbl"><b style="color:var(--bad)">Pairing is paused</b><small>Too many wrong codes were sent. It opens again in about ${Math.ceil(t.pairing_paused/60)} min.</small></div></div>`:'');
  return `${row('Control from Telegram','Send tasks to your Mac from a Telegram bot. Off by default. Risky steps always wait for a tap on Do it.',`<label class="switch"><input type="checkbox" data-chg="tg-toggle" ${t.enabled?'checked':''}><i></i></label>`)}
    ${row('Bot token',t.has_token?'Saved in your Mac’s Keychain.':'Create a bot with @BotFather and paste its token.',t.has_token?`<button class="btn sm danger" data-act="tg-token-remove">Remove</button>`:`<input class="input mono" id="tg-token" type="password" placeholder="123456:ABC…" style="width:210px" autocomplete="off" spellcheck="false"><button class="btn sm primary" data-act="tg-token-save">Save</button>`)}
    ${t.enabled?`<div class="row"><div class="lbl"><b>Status</b><small>${esc(t.error||(t.running?'Listening':'Not running'))}</small></div><span class="dot ${t.error?'bad':t.running?'ok':'warn'}"></span></div>`:''}
    ${pair}${chats}`;
}
function paintTg(t){S.tg=t;const b=$('#tg');if(b&&!document.activeElement.matches('#tg input'))b.innerHTML=tgHtml(t);}
function paintPhone(rm){
  if(rm&&!rm.pairing_link&&S.rm&&S.rm.pairing_link){rm={...rm,pairing_link:S.rm.pairing_link,qr_svg:S.rm.qr_svg};}
  S.rm=rm;if(!rm||!S.settings.remote_enabled)return;
  const d=$('#rm-dot'),t=$('#rm-txt');
  if(d&&t){
    const [cls,txt]=rm.error?['bad',rm.error]:rm.note?['bad',rm.note]:!rm.connected?['warn','Connecting to the relay…']:rm.phones>0?['ok',rm.phones+(rm.phones>1?' phones':' phone')+' connected']:['ok',rm.local_only?'Ready on this Mac only.':'Ready. Scan the code below with your phone.'];
    d.className='dot '+cls;t.textContent=txt;
  }
  const w=$('#rm-warn');if(w)w.hidden=!rm.insecure_http;
  const lo=$('#rm-local');if(lo)lo.hidden=!rm.local_only;
  const q=$('#rm-qr');
  if(q&&q.dataset.link!==(rm.pairing_link||'')){q.dataset.link=rm.pairing_link||'';q.innerHTML=rm.qr_svg||'';q.hidden=!rm.qr_svg;}
}
const cmCtx=()=>({raw:_inv,toast,settings:()=>S.settings,hasKey:()=>!!(S.st&&S.st.has_key),
  saved:o=>{if(o&&o.settings)S.settings=o.settings;if(S.st&&o)S.st.has_key=!!o.has_key;updateFoot();if(S.page==='settings'){const y=view.scrollTop;renderMain().then(()=>{view.scrollTop=y;});}}});
AFTER.settings=tok=>{
  const cm=$('#cm');if(cm&&!$('.ob-m'))MMConnect.mount(cm,cmCtx());
  const lm=$('#lm');if(lm&&window.MMLocal)MMLocal.mount(lm,cmCtx());
  if(S.settings.stt_provider==='server')sttFind();
  MMPerm.paint();
  paintPhone(S.rm);
  if(S.hlChannel){S.hlChannel=false;const r=$('[data-seg="update_channel"]');const row=r&&r.closest('.row');
    if(row){row.scrollIntoView({block:'center',behavior:'smooth'});row.classList.add('flash');setTimeout(()=>row.classList.remove('flash'),2600);}}
  inv('voices').then(l=>{const sel=$('#voice-sel');if(!sel||l===ERR||!Array.isArray(l))return;const cur=S.settings.speech_voice||'';
    sel.innerHTML='<option value="">System default</option>'+l.map(v=>`<option value="${esc(v.name)}" ${v.name===cur?'selected':''}>${esc(v.name)} · ${esc(v.locale)}</option>`).join('');
    if(cur&&!l.some(v=>v.name===cur))sel.insertAdjacentHTML('beforeend',`<option value="${esc(cur)}" selected>${esc(cur)}</option>`);});
  pollT=setInterval(async()=>{if(S.page!=='settings')return;_inv('remote_status').then(paintPhone).catch(()=>{});_inv('telegram_status').then(paintTg).catch(()=>{});const s=await _inv('app_state').catch(()=>null);if(!s)return;
    const old=JSON.stringify(S.st&&S.st.permissions);S.st=s;if(JSON.stringify(s.permissions)!==old&&!document.activeElement.matches('input,textarea'))renderMain();updateFoot();},3000);
};
async function setChannel(v){
  if(S.settings.update_channel===v)return;
  S.settings.update_channel=v;
  const r=await inv('save_settings',{settings:S.settings});if(r===ERR)return;
  toast(v==='beta'?'Beta channel on':'Stable channel on');
  if(window.MMUpdate)await window.MMUpdate.refresh();
  if(S.page==='settings'){const y=view.scrollTop;await renderMain();view.scrollTop=y;}
}
/* One save at a time, see save.js. */
const SV=MMSave.saver({
  get:()=>S.settings,
  set:(v,redraw)=>{S.settings=v;applyTheme();updateFoot();if(redraw&&(S.page==='settings'||S.page==='privacy')){const y=view.scrollTop;renderMain().then(()=>{view.scrollTop=y;});}},
  send:async settings=>(await inv('save_settings',{settings}))!==ERR,
  reload:async()=>{const s=await _inv('app_state').catch(()=>null);return s&&s.settings;},
  toast,after:updateFoot
});
const queueSave=m=>SV.queue(m),flushSave=()=>SV.flush();
const SETTING_MSG={practice:on=>on?'Practice mode is on':'Practice mode is off'};
async function setSetting(k,v,rerender){
  S.settings[k]=v;if(k==='theme')applyTheme();
  queueSave(SETTING_MSG[k]&&SETTING_MSG[k](v));
  if(rerender){await flushSave();const y=view.scrollTop;await renderMain();view.scrollTop=y;}
}
async function openModels(){
  const m=modal(`<div class="modal-h">Choose a model</div><div class="modal-b" style="padding-bottom:6px"><input class="input" id="mq" placeholder="Search models…" autocomplete="off"><div class="model-list" id="ml"><div class="empty">Loading…</div></div></div><div class="modal-f"><span style="color:var(--text-3);font-size:12px">Prices per million tokens</span><span class="sp"></span><button class="btn" data-act="close-modal">Close</button></div>`,'wide');
  const load=async q=>{
    const l=await inv('list_models',{filter:q||''});const box=$('#ml');if(!box)return;
    if(l===ERR){box.innerHTML='<div class="empty"><b>Could not load models</b></div>';return;}
    box.innerHTML=l.length?l.slice(0,200).map(x=>`<div class="model-row ${x.id===S.settings.brain_model?'sel':''}" data-act="pick-model" data-id="${esc(x.id)}"><div class="nm"><b>${esc(x.name||x.id)}</b><small>${esc(x.id)}${x.context?' · '+nf(x.context)+' ctx':''}</small></div>${x.free?'<span class="badge inv">Free</span>':`<span class="badge">$${x.prompt_per_m} / $${x.completion_per_m}</span>`}${x.image_input?'<span class="badge">Vision</span>':''}${x.tools?'<span class="badge">Tools</span>':''}</div>`).join(''):'<div class="empty"><b>No matches</b></div>';
  };
  let t;$('#mq').addEventListener('input',e=>{clearTimeout(t);t=setTimeout(()=>load(e.target.value),220);});
  $('#mq').focus();load('');
}

/* ---------- onboarding (see onboarding.js) ---------- */
const openOnboarding=()=>MMOnboarding.open();

/* ---------- events ---------- */
async function newTask(){
  // Explicitly start a new conversation: the next request opens a fresh chat.
  if(!running())await inv('new_conversation');
  if(S.page==='home'&&S.chatId==null&&!hasThread()){const t=$('#cin');t&&t.focus();return;}
  await navigate('home',null);
}
// A new conversation started elsewhere (the command bar): the next request is a fresh chat.
// The top-left Marsmelo menu: Settings… and Permissions….
listen('wake',e=>{const m=e.payload&&e.payload.error;if(m)toast('Wake phrase: '+m,'err');});
listen('menu-nav',async e=>{const o=e.payload||{};await navigate(o.page||'settings');if(!o.section)return;
  for(let i=0;i<40;i++){const h=[...document.querySelectorAll('#view h2')].find(x=>x.textContent.trim()===o.section);if(h){h.scrollIntoView({block:'start',behavior:'smooth'});return;}await new Promise(r=>setTimeout(r,50));}});
listen('conversation',()=>{if(S.page==='home'&&!running()&&S.chatId!=null){navigate('home',null);}});
document.addEventListener('click',async e=>{
  const el=e.target.closest('[data-act]');if(!el)return;
  const a=el.dataset.act,id=el.dataset.id!=null?Number(el.dataset.id):null;
  if(a==='scrim'){if(e.target===el&&!$('.ob'))closeModal();return;}
  switch(a){
    case 'toggle-side':S.collapsed=!S.collapsed;$('#app').classList.toggle('collapsed',S.collapsed);break;
    case 'new':newTask();break;
    case 'nav':navigate(el.dataset.p,null);break;
    case 'chat':if(e.target.closest('input'))break;navigate('home',id);break;
    case 'chat-del':{e.stopPropagation();const c=S.chats.find(c=>c.id===id);
      if(el.dataset.arm!=='1'){el.dataset.arm='1';el.style.color='var(--bad)';setTimeout(()=>{el.dataset.arm='';el.style.color='';},2200);toast('Click × again to delete “'+(c?c.title:'')+'”');break;}
      const r=await inv('delete_chat',{chatId:id});if(r===ERR)break;
      if(S.chatId===id){S.msgs=[];S.chatId=null;}
      await loadChats();renderNav();renderMain();break;}
    case 'send':doSend();break;
    case 'inst-save':case 'inst-dismiss':case 'inst-delete':{const cmd={'inst-save':'instant_save','inst-dismiss':'instant_dismiss','inst-delete':'instant_delete'}[a];const r=await inv(cmd,{id});if(r!==ERR){toast(a==='inst-save'?'Saved. It now runs instantly.':'Done');const y=view.scrollTop;await renderMain();view.scrollTop=y;}break;}
    case 'stt-test':{const r=$('#stt-res');if(r)r.textContent='Testing…';const o=await inv('stt_test',{url:S.settings.stt_base_url||'',model:S.settings.stt_model||''});
      if(r)r.textContent=o===ERR?'':`Works · ${o.ms} ms${o.local?' · on this Mac':' · not on this Mac'}`;if(o!==ERR)toast('Speech server works');break;}
    case 'stt-preset':{S.settings.stt_base_url=el.dataset.url;S.settings.stt_model=el.dataset.model;queueSave();await flushSave();const y=view.scrollTop;await renderMain();view.scrollTop=y;break;}
    case 'speak-test':inv('speak_test',{voice:S.settings.speech_voice||'',rate:Number(S.settings.speech_rate)||1});break;
    case 'mic':inv('speak_stop');if(V.active)V.toggle();else MMPerm.gate().then(ok=>{if(ok)V.toggle();});break;
    case 'call':MMCall.toggle();break;
    case 'perm-voice':{if(!MMPerm.dictationSupported)break;await MMPerm.gate();await MMPerm.refresh(true);const st=MMPerm.state;const miss=st.mic!=='authorized'?'mic':st.speech!=='authorized'?'speech':null;if(miss){await inv('open_privacy',{pane:miss});toast(miss==='mic'?'Switch Marsmelo on under Microphone, then restart it.':'Switch Marsmelo on under Speech Recognition, then restart it.');}S.page==='settings'&&renderMain();break;}
    case 'perm-automation':{if(window.__autoBusy)break;window.__autoBusy=true;try{toast('macOS will ask once for each app. Click Allow each time.');const r=await inv('automation_permissions',{request:true});const bad=((r&&r!==ERR&&r.apps)||[]).filter(a=>a.state==='denied').map(a=>a.name);if(bad.length){await inv('open_privacy',{pane:'automation'});toast('Switched off for '+bad.join(', ')+'. Turn them on under Automation.');}else toast('Done. macOS will not ask again for these apps.');}finally{window.__autoBusy=false;}break;}
    case 'perm-voice-check':await MMPerm.refresh(false);S.page==='settings'&&renderMain();break;
    case 'stop':inv('control',{c:{type:'stop'}});break;
    case 'chip':{const t=$('#cin');if(t){t.value=el.dataset.t;autogrow();updateSend();t.focus();}break;}
    case 'toggle-practice':{S.settings.practice=!S.settings.practice;queueSave(SETTING_MSG.practice(S.settings.practice));flushSave();renderMain();updateFoot();break;}
    case 'approve':inv('control',{c:{type:'approve',id}});break;
    case 'cancel':inv('control',{c:{type:'cancel',id}});break;
    case 'answer-opt':{const i=$('#ask-in');if(i){i.value=el.dataset.t;$('[data-act=answer]').click();}break;}
    case 'answer':{const i=$('#ask-in');if(i&&i.value.trim()){const t=i.value.trim();const R=S.R;await inv('control',{c:{type:'answer',text:t}});/* the run may have ended meanwhile */if(R&&R===S.R){R.askEl&&R.askEl.remove();R.askEl=null;updateSend();R.lines.push({k:'steer',text:t});paintRun();}}break;}
    case 'close-modal':closeModal();break;
    case 'upd-check':window.MMUpdate&&window.MMUpdate.openSheet(true);break;
    case 'perm-grant':{const r=await inv('open_privacy',{pane:el.dataset.pane});if(r!==ERR&&S.page==='settings'){const y=view.scrollTop;await renderMain();view.scrollTop=y;}break;}
    case 'perm-open':inv('open_privacy',{pane:el.dataset.pane});break;
    case 'perm-reset':{try{localStorage.removeItem('mm-auto-ok');}catch(e){}await inv('reset_permissions');toast('Permissions reset. Press Grant to be asked again, then restart Marsmelo.');const r=await inv('request_permissions');if(r!==ERR){S.st.permissions=r;updateFoot();S.page==='settings'&&renderMain();}break;}
    case 'key-save':{const v=$('#keyin').value.trim();if(!v){toast('Paste a key first','err');break;}const r=await inv('set_api_key',{key:v});if(r!==ERR){toast('Key saved');renderMain();}break;}
    case 'key-remove':{const r=await inv('set_api_key',{key:null});if(r!==ERR){toast('Key removed');renderMain();}break;}
    case 'key-test':{const r=await inv('test_key');if(r===ERR)break;const d=(r&&r.data)||r||{};const b=$('#key-res');
      b.hidden=false;b.innerHTML=`<div class="lbl"><b>Key works</b><small>${d.limit_remaining!=null?money(d.limit_remaining)+' credit remaining':d.limit==null?'No spending limit':''}${d.usage!=null?' · '+money(d.usage)+' used':''}</small></div>`;break;}
    case 'browse-models':openModels();break;
    case 'pick-model':{setSetting('brain_model',el.dataset.id);const b=$('#brain');if(b)b.value=el.dataset.id;closeModal();break;}
    case 'mem-add':{const i=$(`[data-addk="${el.dataset.k}"]`);if(!i.value.trim())break;const r=await inv('add_memory',{kind:el.dataset.k,content:i.value.trim()});if(r!==ERR)renderMain();break;}
    case 'mem-edit':{const it=el.closest('.item');const tt=$('.mc',it);inlineEdit(tt,tt.textContent,async v=>{if(v){const r=await inv('update_memory',{id,content:v});if(r!==ERR)toast('Saved');}renderMain();});break;}
    case 'mem-undo':undoMemory(id);break;
    case 'app-forget':{const r=await inv('forget_app',{name:el.dataset.n});if(r!==ERR){toast('Forgot what it learned about '+el.dataset.n);const y=view.scrollTop;await renderMain();view.scrollTop=y;}break;}
    case 'mem-del':{const r=await inv('delete_memory',{id});if(r!==ERR)renderMain();break;}
    case 'dream-now':{el.disabled=true;el.textContent='Tidying…';const r=await inv('dream_now');if(r!==ERR)toast(r.changes.length?'Tidied: '+r.merged+' merged, '+r.deleted+' forgotten':'Nothing to tidy');renderMain();break;}
    case 'skf-new':skillEditor('','---\nname: \ndescription: \napps: []\ntriggers: []\n---\n# Title\n\n1. First step\n2. Second step\n');break;
    case 'skf-edit':{const l=await inv('list_skill_files');const k=l!==ERR&&l.find(x=>x.name===el.dataset.n);if(k)skillEditor(k.name,k.content);break;}
    case 'skf-save':{const name=$('#skf-name').value.trim()||(($('#skf-text').value.match(/^name:\s*(.+)$/m)||[])[1]||'').trim();const r=await inv('save_skill_file',{name,content:$('#skf-text').value});if(r!==ERR){closeModal();toast('Skill saved');renderMain();}break;}
    case 'skf-del':{const r=await inv('delete_skill_file',{name:el.dataset.n});if(r!==ERR)renderMain();break;}
    case 'skf-reveal':inv('reveal_skills_dir');break;
    case 'skf-import':modal(`<div class="modal-h">Import a skill</div><div class="modal-b"><div class="field"><label>Path to a skill folder or a .md file</label><input class="input mono" id="skf-path" placeholder="/Users/you/Downloads/my-skill" autocomplete="off"></div></div><div class="modal-f"><button class="btn ghost" data-act="close-modal">Cancel</button><button class="btn primary" data-act="skf-import-go">Import</button></div>`);break;
    case 'skf-import-go':{const r=await inv('import_skill_file',{path:$('#skf-path').value});if(r!==ERR){closeModal();toast('Skill imported');renderMain();}break;}
    case 'skill-export':{const r=await inv('export_skill_file',{id});if(r!==ERR){toast('Saved as skill file: '+r.name);renderMain();}break;}
    case 'tg-token-save':{const v=$('#tg-token').value.trim();if(!v){toast('Paste the bot token first','err');break;}const r=await inv('set_telegram_token',{token:v});if(r!==ERR){toast('Token saved to the Keychain');paintTg(r);}break;}
    case 'tg-token-remove':{const r=await inv('set_telegram_token',{token:null});if(r!==ERR)paintTg(r);break;}
    case 'tg-remove':{const r=await inv('remove_telegram_chat',{id});if(r!==ERR)paintTg(r);break;}
    case 'skill-del':{const r=await inv('delete_skill',{id});if(r!==ERR)renderMain();break;}
    case 'sch-add':{
      const name=$('#sc-name').value.trim(),spec=$('#sc-spec').value.trim(),task=$('#sc-task').value.trim();
      if(!name||!spec||!task){toast('Fill in name, when and what to do','err');break;}
      const r=await inv('add_schedule',{name,spec,task});if(r!==ERR){toast('Routine added');renderMain();}break;}
    case 'sch-run':{const r=await inv('run_schedule_now',{id});if(r!==ERR){await loadChats();navigate('home',r);}break;}
    case 'sch-del':{const r=await inv('delete_schedule',{id});if(r!==ERR)renderMain();break;}
    case 'pl-cat':PL.cat=el.dataset.pl;plRefresh(false);break;
    case 'pl-connect':plConnect(el.dataset.pl);break;
    case 'pl-key':inv('open_plugin_page',{id:el.dataset.pl});break;
    case 'pl-cancel':inv('cancel_sign_in');break;
    case 'pl-save':{
      const p=plEntry(el.dataset.pl);if(!p)break;const pe=$('#pr-path');
      const env={};$$('#modal-root [data-env]').forEach(i=>{if(i.value.trim())env[i.dataset.env]=i.value.trim();});
      if($$('#modal-root [data-env]').some(i=>!i.value.trim())){toast('Paste the key first','err');break;}
      const folder=pe?pe.value.trim():'';
      /* The folder is handed to a program as an argument: a full path only (so it can never read as an option). */
      if(pe&&!/^(\/|~\/)/.test(folder)){toast('Use the full folder path, starting with / or ~/','err');break;}
      closeModal();plSave(p,folder,env);break;}
    case 'custom-save':{
      const name=$('#cc-name').value.trim(),command=$('#cc-cmd').value.trim();if(!name||!command){toast('Give it a name and an address or command','err');break;}
      let args=[],env={},kind='mcp-stdio';
      if(/^https?:\/\//i.test(command)){kind='mcp-http';const k=$('#cc-key').value.trim();if(k){env={API_KEY:k};args=['header','Authorization','Bearer '];}}
      else{args=$('#cc-args').value.trim().split(/\s+/).filter(Boolean);
        $('#cc-env').value.split('\n').forEach(l=>{const i=l.indexOf('=');if(i>0)env[l.slice(0,i).trim()]=l.slice(i+1).trim();});}
      const btn=el;btn.disabled=true;btn.textContent='Connecting…';
      btn.insertAdjacentHTML('afterend',' <button class="btn ghost" data-act="pl-cancel">Cancel</button>');
      const ok=await plRun('own',plNew(name,kind,command,args,env),name+' connected');
      if(S.page==='connectors'){if(ok)renderMain();else{btn.disabled=false;btn.textContent='Add plugin';btn.nextElementSibling&&btn.nextElementSibling.remove();}}
      break;}
    case 'rm-reveal':{const r=await inv('remote_status',{reveal:true});if(r!==ERR)paintPhone(r);break;}
    case 'rm-copy':{const l=S.rm&&S.rm.pairing_link;if(!l){toast('No link yet','err');break;}
      try{await navigator.clipboard.writeText(l);toast('Link copied');}catch(_){const t=document.createElement('textarea');t.value=l;document.body.appendChild(t);t.select();document.execCommand('copy');t.remove();toast('Link copied');}break;}
    case 'rm-reset':{S.rm=null;
      if(el.dataset.arm!=='1'){el.dataset.arm='1';setTimeout(()=>{el.dataset.arm='';},2600);toast('Click again to disconnect all phones and make a new code');break;}
      const r=await inv('remote_reset_pairing');if(r!==ERR){toast('New pairing ready');renderMain();}break;}
    case 'reveal-data':{await inv('reveal_data_dir');break;}
    case 'conn-restart':plRun('c'+id,()=>_inv('restart_connector',{id}),'Connected');break;
    case 'conn-del':{const r=await inv('delete_connector',{id});if(r!==ERR){delete PL.err['c'+id];plRefresh();}break;}
    case 'usage-refresh':renderMain();break;
    case 'ob-open':MMOnboarding.open();break;
  }
});
document.addEventListener('change',async e=>{
  const el=e.target;
  if(LATE.has(el.dataset.s))setSetting(el.dataset.s,el.value.trim());
  if(el.dataset.chg==='tg-toggle'){const r=await inv('set_telegram_enabled',{enabled:el.checked});if(r!==ERR)paintTg(r);}
  if(el.dataset.chg==='sch-toggle'){const r=await inv('toggle_schedule',{id:Number(el.dataset.id),enabled:el.checked});if(r!==ERR)renderMain();else el.checked=!el.checked;}
  if(el.dataset.chg==='conn-toggle'){const c=S.conn.stored.find(c=>c.id===Number(el.dataset.id));await plRun('c'+c.id,plSend({...c,enabled:el.checked}));}
  if(el.dataset.s&&el.type==='checkbox'){
    const k=el.dataset.s;
    if(k==='remote_enabled'||k==='relay_embedded'||k==='relay_lan'){S.settings[k]=el.checked;queueSave();await flushSave();renderMain();return;}
    setSetting(k,el.checked,k==='practice');
  }
});
/* Addresses are saved when you leave the field: half an address is refused, and each change asks you in a system alert. */
const LATE=new Set(['base_url','stt_base_url','relay_url']);
document.addEventListener('input',e=>{
  const el=e.target;
  if(el.id==='sc-spec')previewSpec();
  if(el.id==='pl-q'){PL.q=el.value;plRefresh(false);}
  if(el.id==='cc-cmd'){const web=/^https?:/i.test(el.value.trim());$('#cc-web').hidden=!web;$('#cc-local').hidden=web;}
  if(el.dataset&&el.dataset.s&&el.type!=='checkbox'&&!LATE.has(el.dataset.s)){
    const v=el.dataset.num?Number(el.value):el.value;
    if(el.dataset.s==='confirm_seconds'){const o=$('#cs-v');if(o)o.textContent=v+'s';}
    if(el.dataset.s==='speech_rate'){const o=$('#sr-v');if(o)o.textContent=v.toFixed(1)+'×';}
    setSetting(el.dataset.s,v);
  }
});
document.addEventListener('click',e=>{
  const b=e.target.closest('.seg button');if(!b)return;
  const k=b.parentNode.dataset.seg;if(k==='update_channel'){setChannel(b.dataset.v);return;}
  setSetting(k,b.dataset.v,k==='provider'||k==='theme'||k==='stt_provider'?true:false);
  if(k==='action_speed'){const c={deliberate:5,balanced:3,fast:2}[b.dataset.v];S.settings.confirm_seconds=c;const r=document.querySelector('[data-s=confirm_seconds]'),o=$('#cs-v');if(r)r.value=c;if(o)o.textContent=c+'s';}
  if(k!=='provider'&&k!=='theme'&&k!=='stt_provider')$$('button',b.parentNode).forEach(x=>x.classList.toggle('on',x===b));
});
document.addEventListener('keydown',e=>{
  if($('.ob-m'))return;
  const mod=e.metaKey||e.ctrlKey;
  if(mod&&e.key==='n'){e.preventDefault();newTask();}
  else if(mod&&e.key==='k'){e.preventDefault();if(S.page!=='home')navigate('home',S.chatId).then(()=>$('#cin')&&$('#cin').focus());else{const t=$('#cin');t&&t.focus();}}
  else if(mod&&e.key===','){e.preventDefault();navigate('settings');}
  else if(e.key==='Escape'){
    inv('speak_stop');
    if($('.scrim')&&!$('.ob')){closeModal();return;}
    const n=Date.now();if(running()&&n-(S.lastEsc||0)<600){inv('control',{c:{type:'stop'}});toast('Stopping…');}S.lastEsc=n;
  }
  if(e.key==='Enter'&&e.target.id==='ask-in'){e.preventDefault();$('[data-act=answer]').click();}
  if(e.key==='Enter'&&e.target.matches('[data-addk]')){$(`[data-act=mem-add][data-k="${e.target.dataset.addk}"]`).click();}
});
document.addEventListener('dblclick',e=>{
  const it=e.target.closest('.chat-item');if(!it||e.target.closest('.x'))return;
  const id=Number(it.dataset.id),c=S.chats.find(c=>c.id===id);if(!c)return;
  const sp=$('.t',it);if(!sp)return;
  inlineEdit(sp,c.title,async v=>{if(v){const r=await inv('rename_chat',{chatId:id,title:v});if(r!==ERR)c.title=v;}renderChats();setTitle();});
});
window.addEventListener('focus',()=>{if(S.page==='settings')return;refreshState();});

/* ---------- shared with timeline.js and onboarding.js ---------- */
window.MMApp={S,inv,ERR,toast,modal,closeModal,esc,ic,ago,when,money,dur,cap,nf,navigate,renderMain,updateFoot,refreshState,cmCtx,listen,$,$$};

/* ---------- boot ---------- */
listen('mm',e=>onMM(e.payload||{}));
Object.assign(MMX,{S,PAGES,TITLES,AFTER,inv,ERR,toast,modal,closeModal,esc,ic,money,nf,ago,sw,seg,row,setSetting,renderNav,renderMain,refreshState,view});
listen('mm-error',e=>{toast(errText(e.payload),'err');if(S.R&&!S.R.fin){S.R.lines.push({k:'note',text:errText(e.payload)});paintRun();}});
listen('settings',e=>{SV.incoming(e.payload);applyTheme();updateFoot();});
(async()=>{
  await refreshState();await loadChats();
  // One ongoing conversation: open on it (unless it went idle or was closed).
  const ac=S.st&&S.st.active_chat;
  if(ac!=null&&S.chats.some(c=>c.id===ac)){await navigate('home',ac);}else{renderNav();await renderMain();}
  if(S.st&&S.st.running&&S.R)updateFoot();
  if(S.st&&!S.settings.onboarded)openOnboarding();
})();
})();
