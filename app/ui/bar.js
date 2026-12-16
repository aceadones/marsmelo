(()=>{
const {invoke}=window.__TAURI__.core,{listen}=window.__TAURI__.event;
const $=s=>document.querySelector(s);
const esc=s=>String(s??'').replace(/[&<>"']/g,c=>({'&':'&amp;','<':'&lt;','>':'&gt;','"':'&quot;',"'":'&#39;'}[c]));
const inp=$('#inp'),go=$('#go'),run=$('#run');
const I={ok:'<svg class="i" viewBox="0 0 16 16"><path d="m3.5 8.5 3 3 6-7"/></svg>',x:'<svg class="i" viewBox="0 0 16 16"><path d="m4 4 8 8M12 4l-8 8"/></svg>',dash:'<svg class="i" viewBox="0 0 16 16"><path d="M4 8h8"/></svg>'};
let st=null,lastEsc=0,theme='system',byVoice=false;
function applyTheme(t){theme=t||'system';if(t==='light'||t==='dark')document.documentElement.dataset.theme=t;else delete document.documentElement.dataset.theme;}
invoke('app_state').then(s=>applyTheme(s.settings.theme)).catch(()=>{});
listen('settings',e=>applyTheme(e.payload&&e.payload.theme));

function fresh(){return {steps:[],map:{},label:'Starting…',cost:0,confirm:null,ask:null,fin:null,paused:null};}
function setRunning(on){
  go.classList.toggle('stop',on);
  go.innerHTML=on?'<svg class="i" viewBox="0 0 16 16"><rect x="4" y="4" width="8" height="8" rx="1.8"/></svg>':'<svg class="i" viewBox="0 0 16 16"><path d="M8 13V3M3.5 7.5 8 3l4.5 4.5"/></svg>';
  go.title=on?'Stop':'Send';
}
/* ⌘D: switch between talking and typing. */
document.addEventListener('keydown',e=>{if((e.metaKey||e.ctrlKey)&&!e.shiftKey&&!e.altKey&&e.key==='d'){e.preventDefault();mic.click();}});
function paint(){
  if(!st){run.hidden=true;run.innerHTML='';return;}
  run.hidden=false;
  let h='';
  if(st.fin){
    const f=st.fin;
    h+=`<div class="sum">${esc(f.summary||({stopped:'Stopped.',failed:'Something went wrong.',gave_up:'I could not finish this.'}[f.status]||'Done.'))}</div>`;
    h+=`<div class="foot"><span>${esc(f.status)} · ${f.steps??0} steps · ${((f.ms||0)/1000).toFixed(1)}s${f.cost_usd?' · $'+Number(f.cost_usd).toFixed(4):''}</span><span class="sp"></span><button class="btn sm" data-a="open">Open in Marsmelo</button></div>`;
  }else{
    if(st.note)h+=`<div class="hist"><div>${esc(st.note)}</div></div>`;
    h+=`<div class="cur"><div class="spin"></div><span>${esc(st.paused?'Paused · '+st.paused:st.label)}</span><em class="cost">${st.cost?'$'+st.cost.toFixed(4):''}</em></div>`;
    const last=st.steps.slice(-5,-1);
    if(last.length)h+=`<div class="hist">${last.map(s=>`<div class="${s.status}">${s.status==='ok'?I.ok:s.status==='failed'?I.x:I.dash}<span>${esc(s.label)}</span></div>`).join('')}</div>`;
    if(st.confirm){
      const c=st.confirm;
      h+=`<div class="confirm"><div class="why">${esc(c.reason)}</div>${c.auto?`<div class="c-bar"><i style="animation-duration:${c.seconds}s"></i></div>`:''}<div class="c-actions"><button class="btn sm primary" data-a="approve">${c.auto?'Do it now':'Approve'}</button><button class="btn sm" data-a="cancel">Cancel</button></div></div>`;
    }
    if(st.ask){
      h+=`<div class="ask"><div class="q">${esc(st.ask)}</div><div class="row2"><input class="input" id="ask-in" placeholder="Your answer…" autocomplete="off"><button class="btn sm primary" data-a="answer">Send</button></div></div>`;
    }
  }
  // preserve ask input value/focus across repaints
  const ai=$('#ask-in'),av=ai&&ai.value,hadFocus=ai&&document.activeElement===ai;
  run.innerHTML=h;
  const ni=$('#ask-in');if(ni){if(av)ni.value=av;if(hadFocus||!ai)ni.focus();}
}
/* ---------- mode switch ---------- */
const modeEl=$('#mode');
function showMode(m){modeEl.querySelectorAll('button').forEach(b=>b.classList.toggle('on',b.dataset.m===(m==='visual'?'visual':'background')));}
invoke('app_state').then(s=>showMode(s.settings.mode)).catch(()=>{});
listen('settings',e=>{if(e.payload)showMode(e.payload.mode);});
modeEl.addEventListener('click',e=>{
  const b=e.target.closest('button');if(!b||(st&&!st.fin))return;
  showMode(b.dataset.m);invoke('set_mode',{mode:b.dataset.m}).catch(()=>{});
});
/* ---------- voice ---------- */
let autoSend=true;
invoke('app_state').then(s=>{autoSend=s.settings.voice_auto_send!==false;}).catch(()=>{});
listen('settings',e=>{if(e.payload)autoSend=e.payload.voice_auto_send!==false;});
const mic=$('#mic');
mic.innerHTML=MMVoice.MIC;$('#vpill').innerHTML=MMVoice.BARS+'<span>Listening</span>';
const V=MMVoice.create({
  target:'bar',
  getText:()=>inp.value,
  setText:t=>{inp.value=t;},
  canStart:()=>true,
  onState:s=>{$('.in-row').classList.toggle('hearing',s!=='idle');inp.placeholder=s==='idle'?'Tell Marsmelo what to do…':'Listening…';},
  onFinal:text=>{
    if(st&&!st.fin){followUp(text);inp.value='';return;}
    byVoice=true;
    if(autoSend)submit();else inp.focus();
  },
  onError:m=>{inp.placeholder=m;setTimeout(()=>{if(!V.active)inp.placeholder='Tell Marsmelo what to do…';},4000);}
});
mic.onclick=()=>{invoke('speak_stop').catch(()=>{});if(V.active)V.toggle();else MMPerm.gate().then(ok=>{if(ok)V.toggle();});};
/* ---------- call mode (hands-free): see call.js. Hooks only. ---------- */
const callBtn=$('#callbtn');callBtn.innerHTML=MMCall.ICON;
MMCall.init({role:'bar',onMessage:(m)=>{inp.placeholder=m;setTimeout(()=>{if(!V.active)inp.placeholder='Tell Marsmelo what to do…';},5000);}});
callBtn.onclick=()=>MMCall.toggle();
let openedAt=0;
/* Clicking away (focus goes to another app) shrinks the call into the small pill. */
window.addEventListener('blur',()=>{if(MMCall.state.active&&Date.now()-openedAt>500)invoke('call_minimize').catch(()=>{});});
let alwaysAsk=false;
invoke('app_state').then(s=>{alwaysAsk=!!s.settings.always_ask;}).catch(()=>{});
listen('settings',e=>{if(e.payload)alwaysAsk=!!e.payload.always_ask;});

/* ---------- the one ongoing conversation ---------- */
const th=$('#thread');
const NEW_I='<svg class="i" viewBox="0 0 16 16"><path d="M8 3v10M3 8h10"/></svg>';
async function loadThread(){
  if(st&&!st.fin){th.hidden=true;return;}
  const t=await invoke('bar_thread').catch(()=>null);
  if(!t||!t.last||!t.last.length){th.hidden=true;th.innerHTML='';return;}
  const who=r=>r==='user'?'You':'Marsmelo';
  th.innerHTML=`<div class="th-h" data-tauri-drag-region><span class="ttl">${esc(t.title||'Conversation')}</span><button class="nc" id="nc" title="Start a new conversation (⌘N)">${NEW_I}New conversation</button></div>`+
    t.last.map(m=>`<div class="ln" data-a="open"><b>${who(m.role)}</b><span>${esc(String(m.content||'').replace(/\s+/g,' '))}</span></div>`).join('');
  th.hidden=false;
}
async function newConversation(){
  if(st&&!st.fin)return;
  await invoke('new_conversation').catch(()=>{});
  th.hidden=true;th.innerHTML='';inp.value='';inp.focus();
}
th.addEventListener('click',e=>{
  if(e.target.closest('#nc'))newConversation();
  else if(e.target.closest('[data-a=open]'))invoke('show_main');
});
listen('conversation',()=>loadThread());
$('#grip').addEventListener('dblclick',()=>invoke('bar_reset_pos').catch(()=>{}));
invoke('bar_glass').then(on=>document.documentElement.classList.toggle('nv',!!on)).catch(()=>{});
document.addEventListener('keydown',e=>{if((e.metaKey||e.ctrlKey)&&!e.shiftKey&&!e.altKey&&e.key==='n'){e.preventDefault();newConversation();}});

/* Typed (or spoken) while a run is going: steer it, answer it, or queue it for after. */
function followUp(text){
  invoke('follow_up',{text}).then(r=>{
    if(!st||st.fin)return;
    st.note={steer:'Sent to the task',answer:'Answered',queued:`Queued (${r.queued} waiting)`,stop:'Stopping…',ignored:''}[r.kind]||'';paint();
    clearTimeout(st.noteT);st.noteT=setTimeout(()=>{if(st){st.note='';paint();}},2600);
  }).catch(()=>{});
}
function syncGo(){
  const running=st&&!st.fin,typed=!!inp.value.trim();
  go.classList.toggle('stop',running&&!typed);
  go.innerHTML=running&&!typed?'<svg class="i" viewBox="0 0 16 16"><rect x="4" y="4" width="8" height="8" rx="1.8"/></svg>':'<svg class="i" viewBox="0 0 16 16"><path d="M8 13V3M3.5 7.5 8 3l4.5 4.5"/></svg>';
  go.title=running&&!typed?'Stop':running?'Send follow-up':'Send';
}
inp.addEventListener('input',syncGo);
function submit(){
  const t=inp.value.trim();
  if(!t)return;
  if(st&&!st.fin){followUp(t);inp.value='';syncGo();return;}
  inp.value='';
  st=fresh();setRunning(true);inp.placeholder='Add a follow-up…';th.hidden=true;paint();
  const bv=byVoice;byVoice=false;
  invoke('run_task',{task:t,chatId:null,byVoice:bv}).catch(e=>{
    st={...fresh(),fin:{status:'failed',summary:String(e),steps:0,ms:0}};setRunning(false);paint();
  });
}
go.onclick=()=>{if(st&&!st.fin&&!inp.value.trim())invoke('control',{c:{type:'stop'}});else submit();};
inp.addEventListener('keydown',e=>{if(e.key==='Enter'&&!e.isComposing){e.preventDefault();submit();}});
document.addEventListener('keydown',e=>{
  if(e.key!=='Escape')return;
  invoke('speak_stop').catch(()=>{});
  const running=st&&!st.fin;
  if(!running){invoke('hide_bar');return;}
  const n=Date.now();if(n-lastEsc<600)invoke('control',{c:{type:'stop'}});lastEsc=n;
});
run.addEventListener('click',e=>{
  const b=e.target.closest('[data-a]');if(!b)return;
  const a=b.dataset.a;
  if(a==='open')invoke('show_main');
  if(a==='approve'&&st.confirm)invoke('control',{c:{type:'approve',id:st.confirm.id}});
  if(a==='cancel'&&st.confirm)invoke('control',{c:{type:'cancel',id:st.confirm.id}});
  if(a==='answer')sendAnswer();
});
run.addEventListener('keydown',e=>{if(e.key==='Enter'&&e.target.id==='ask-in')sendAnswer();});
function sendAnswer(){const i=$('#ask-in');if(!i||!i.value.trim())return;invoke('control',{c:{type:'answer',text:i.value.trim()}});st.ask=null;paint();}

listen('bar-open',()=>{
  openedAt=Date.now();if(MMCall.state.active&&MMCall.state.minimized)invoke('call_expand',{openBar:false}).catch(()=>{});
  if(st&&st.fin){st=null;setRunning(false);inp.value='';paint();}
  loadThread();
  inp.focus();if(!V.active)inp.select();
});
listen('mm',e=>{
  const p=e.payload||{};
  if(p.type==='run_started'){
    if(!st||st.fin)st=fresh();
    setRunning(true);inp.placeholder='Add a follow-up…';if(inp.value===p.task)inp.value='';syncGo();
  }
  if(!st)return;
  switch(p.type){
    case 'status':st.label=p.text;break;
    case 'thinking':st.label='Thinking…';break;
    case 'step':{
      let s=st.map[p.index];
      if(!s){s={};st.map[p.index]=s;st.steps.push(s);}
      const lab=p.progress?`Step ${p.progress[0]} of ${p.progress[1]} · ${p.label}`:p.label;
      Object.assign(s,{label:lab,status:p.status});
      if(p.status==='running')st.label=lab;
      break;}
    case 'confirm':st.confirm={id:p.id,reason:p.reason,seconds:p.seconds,auto:!(p.needs_click??alwaysAsk)};break;
    case 'confirm_resolved':st.confirm=null;break;
    case 'ask_user':st.ask=p.question;break;
    case 'paused':st.paused=p.reason||'paused';break;
    case 'resumed':st.paused=null;break;
    case 'usage':st.cost=p.cost_usd||0;break;
    case 'finished':
      st.fin=p;st.confirm=null;st.ask=null;setRunning(false);inp.placeholder='Tell Marsmelo what to do…';inp.value='';break;
  }
  paint();
});
listen('mm-error',e=>{
  if(st&&!st.fin){st.fin={status:'failed',summary:String(e.payload),steps:0,ms:0};setRunning(false);paint();}
});
new ResizeObserver(()=>invoke('bar_resize',{height:Math.ceil(document.body.scrollHeight)}).catch(()=>{})).observe(document.body);
setRunning(false);loadThread();inp.focus();
})();
