/* Call mode UI and microphone / speech permission guidance, shared by the main window and the bar.
   Both render into slots:  <div data-slot="perm"> (banner / explainer)  and  <div data-slot="call"> (On call).
   Rust sends "call" events (see app/src-tauri/src/call.rs). Only the main window starts tasks (role 'main'). */
(()=>{
const {invoke}=window.__TAURI__.core,{listen}=window.__TAURI__.event;
const $$=s=>[...document.querySelectorAll(s)];
const esc=s=>String(s??'').replace(/[&<>"']/g,c=>({'&':'&amp;','<':'&lt;','>':'&gt;','"':'&quot;',"'":'&#39;'}[c]));
const ICON='<svg class="i" viewBox="0 0 16 16"><path d="M2.5 6.5v3M5.25 4v8M8 2.5v11M10.75 5v6M13.5 6.5v3"/></svg>';

/* ---------------- permissions ---------------- */
const P={mic:'unknown',speech:'unknown',asked:false,role:'main'};
const NAMES={mic:'Microphone',speech:'Speech Recognition'};
const bad=k=>P[k]==='denied'||P[k]==='restricted';
const problems=()=>['mic','speech'].filter(bad);
const allOk=()=>P.mic==='authorized'&&P.speech==='authorized';
const seen=()=>{try{return localStorage.getItem('mm-voice-explained')==='1';}catch(e){return false;}};
const markSeen=()=>{try{localStorage.setItem('mm-voice-explained','1');}catch(e){}};

function bannerHTML(){
  const ps=problems();
  if(!ps.length)return '';
  const text=ps.map(k=>`<div class="pb-t"><b>${NAMES[k]} is off for Marsmelo.</b> ${P[k]==='restricted'?`This Mac restricts ${NAMES[k]} (a profile or Screen Time rule), so ask whoever manages it.`:`Open System Settings → Privacy &amp; Security → ${NAMES[k]} and switch Marsmelo on, then restart Marsmelo.`}</div>`).join('');
  const btns=ps.filter(k=>P[k]==='denied').map(k=>`<button class="btn sm" data-pm="open" data-pane="${k}">Open ${NAMES[k]} settings</button>`).join('')+`<button class="btn sm" data-pm="check">Check again</button>`;
  return `<div class="permb" role="alert">${text}<div class="pb-a">${btns}</div></div>`;
}
function explainerCard(){
  return `<div class="permb"><div class="pb-t"><b>Marsmelo needs your microphone and Speech Recognition to hear you.</b> macOS will ask — press Allow. Speech is turned into text on this Mac and never leaves it.</div><div class="pb-a"><button class="btn sm primary" data-pm="go">Continue</button><button class="btn sm" data-pm="later">Not now</button></div></div>`;
}
let explaining=null;   // {resolve}
function paintPerm(){
  const html=explaining&&P.role!=='main'?explainerCard():bannerHTML();
  $$('[data-slot=perm]').forEach(el=>{if(el.innerHTML!==html)el.innerHTML=html;el.hidden=!html;});
}
async function refresh(request){
  try{
    const r=await invoke('voice_permissions',{request:!!request});
    if(r&&r.mic){P.mic=r.mic;P.speech=r.speech;}
  }catch(e){}
  paintPerm();return P;
}
function explain(){
  return new Promise(res=>{
    explaining={resolve:res};
    if(P.role==='main'){
      const sc=document.createElement('div');sc.className='pm-scrim';
      sc.innerHTML=`<div class="pm-sheet" role="dialog" aria-label="Microphone and Speech Recognition"><h3>Let Marsmelo hear you</h3><p>Marsmelo needs your microphone and Speech Recognition to hear you. macOS will ask — press Allow.</p><p>Speech is turned into text on this Mac and never leaves it.</p><div class="pm-f"><button class="btn" data-pm="later">Not now</button><button class="btn primary" data-pm="go">Continue</button></div></div>`;
      document.body.appendChild(sc);
      explaining.el=sc;
    }
    paintPerm();
  });
}
function closeExplainer(ok){
  const e=explaining;if(!e)return;explaining=null;
  e.el&&e.el.remove();paintPerm();e.resolve(ok);
}
/* Call before any voice use. Resolves true when the microphone and speech recognition may be used. */
async function gate(){
  await refresh(false);
  if(allOk())return true;
  if(problems().length)return false;                       // banner already shows what to do
  if(!seen()){const ok=await explain();if(!ok)return false;markSeen();}
  await refresh(true);                                       // triggers the system prompts
  if(!allOk()&&!problems().length){                          // macOS only asks once: go to the page where it is switched on
    const pane=P.mic!=='authorized'?'mic':'speech';
    invoke('open_privacy',{pane}).catch(()=>{});
  }
  return allOk();
}
/* A sidecar error that names a permission: show the banner. */
function fromError(p){
  const c=p&&p.code||'';
  if(/^mic_/.test(c)){P.mic=c==='mic_restricted'?'restricted':'denied';paintPerm();return true;}
  if(/^speech_(denied|restricted)/.test(c)){P.speech=c==='speech_restricted'?'restricted':'denied';paintPerm();return true;}
  return false;
}
document.addEventListener('click',async e=>{
  const b=e.target.closest('[data-pm]');if(!b)return;
  switch(b.dataset.pm){
    case 'open':invoke('open_privacy',{pane:b.dataset.pane}).catch(()=>{});break;
    case 'check':await refresh(false);break;
    case 'go':closeExplainer(true);break;
    case 'later':closeExplainer(false);break;
  }
});
window.MMPerm={state:P,refresh,gate,fromError,paint:paintPerm,
  ok:allOk,get problems(){return problems();},
  setRole:r=>{P.role=r;}};

/* ---------------- call mode ---------------- */
const C={active:false,minimized:false,muted:false,status:'Listening',queued:0,text:'',last:null,state:'',hist:new Array(36).fill(0),lastChat:null,opts:{}};
let lastTimer=0;
function sectionHTML(){
  return `<div class="callsec" data-s="Listening"><div class="cs-top"><span class="cs-dot"></span><b>On call</b><span class="cs-status"></span><span class="cs-q" hidden></span><span class="sp"></span>
    <button class="cs-b" data-cc="mute" title="Mute the microphone (the call stays on)">Mute</button><button class="cs-b" data-cc="min" title="Shrink to a small pill">Minimise</button><button class="cs-b end" data-cc="end" title="End the call">End</button></div>
    <div class="cs-wave">${'<i></i>'.repeat(36)}</div><div class="cs-tx dim"></div></div>`;
}
const ACTION_WORD={send:'Sent',queue:'Queued',steer:'Told it',answer:'Answered',stop:'Stopping',end:'Ending call',ignored:'Ignored'};
function paintCall(){
  $$('[data-slot=call]').forEach(slot=>{
    if(!C.active){slot.hidden=true;slot.innerHTML='';return;}
    slot.hidden=false;
    if(!slot.firstElementChild)slot.innerHTML=sectionHTML();
    const sec=slot.firstElementChild;
    const st=C.muted?'Muted':C.status;
    sec.dataset.s=st;
    sec.querySelector('.cs-status').textContent=C.state==='starting'?'Starting…':C.state==='restarting'?'Reconnecting…':st;
    const q=sec.querySelector('.cs-q');q.hidden=!C.queued;q.textContent=C.queued+' waiting';
    const m=sec.querySelector('[data-cc=mute]');m.textContent=C.muted?'Unmute':'Mute';m.classList.toggle('on',C.muted);
    const tx=sec.querySelector('.cs-tx');
    if(C.text){tx.className='cs-tx';tx.textContent=C.text;}
    else if(C.last){tx.className='cs-tx dim';tx.innerHTML=`<em>${esc(ACTION_WORD[C.last.action]||'')}</em>${esc(C.last.text)}`;}
    else{tx.className='cs-tx dim';tx.textContent=C.muted?'The microphone is off.':'Just talk. Say “stop” to stop, “end call” to hang up.';}
    paintBars(sec);
  });
  $$('.callbtn').forEach(b=>{b.classList.toggle('on',C.active);b.title=C.active?'End the call':'Start a call: hands-free, Marsmelo keeps listening';});
  document.documentElement.classList.toggle('oncall',C.active);
}
function paintBars(sec){
  const els=(sec||document).querySelectorAll('.cs-wave i');
  els.forEach((el,i)=>{const h=C.hist[i]||0;el.style.height=(3+h*20)+'px';el.style.opacity=(.3+h*.7).toFixed(2);});
}
function say(m,kind){C.opts.onMessage&&C.opts.onMessage(m,kind);}
function reset(){C.active=C.minimized=C.muted=false;C.status='Listening';C.queued=0;C.text='';C.last=null;C.state='';C.hist.fill(0);}

listen('call',async e=>{
  const p=e.payload||{};
  switch(p.type){
    case 'ui':{
      const was=C.active;C.active=!!p.active;C.minimized=!!p.minimized;C.muted=!!p.muted;
      if(!C.active)reset();else if(!was){C.status='Listening';C.state='starting';}
      break;}
    case 'state':C.state=p.state;if(p.state==='unavailable')say(p.detail||'Speech recognition is unavailable.','err');break;
    case 'level':C.hist.shift();C.hist.push(C.muted?0:Math.min(1,(Number(p.rms)||0)));paintBars();return;
    case 'transcript':C.text=p.text||'';if(C.text)C.last=null;break;
    case 'utterance':
      C.text='';C.last={text:p.text,action:p.action};
      clearTimeout(lastTimer);lastTimer=setTimeout(()=>{C.last=null;paintCall();},4500);break;
    case 'status':C.status=p.status;C.queued=p.queued||0;if(C.state!=='listening'&&p.status)C.state='listening';break;
    case 'error':
      if(!MMPerm.fromError(p))say(p.message||'Call mode failed.','err');
      else say(p.message,'err');
      break;
    case 'ended':reset();if(p.reason&&/error|unexpected/.test(p.reason))say('The call ended.','err');break;
    case 'send':
      if(C.opts.role==='main'&&C.opts.send){
        const ok=await C.opts.send(p.text);
        if(ok===false)invoke('call_requeue',{text:p.text}).catch(()=>{});
      }
      return;
  }
  paintCall();
});
listen('mm',e=>{const p=e.payload||{};if(p.type==='run_started'&&p.chat_id!=null)C.lastChat=p.chat_id;});

document.addEventListener('click',e=>{
  const b=e.target.closest('[data-cc]');if(!b)return;
  switch(b.dataset.cc){
    case 'mute':invoke('call_mute').catch(()=>{});break;
    case 'min':invoke('call_minimize').catch(()=>{});break;
    case 'end':invoke('call_stop').catch(()=>{});break;
  }
});

async function start(){
  if(!await MMPerm.gate())return false;
  invoke('speak_stop').catch(()=>{});
  try{await invoke('call_start');return true;}catch(err){say(typeof err==='string'?err:(err&&err.message)||'Could not start the call.','err');return false;}
}
const toggle=()=>C.active?invoke('call_stop').catch(()=>{}):start();

window.MMCall={ICON,state:C,start,toggle,paint:paintCall,
  /* opts: role 'main'|'bar', send(text)->Promise<bool> (main only), onMessage(text, kind) */
  init(o){C.opts=o||{};MMPerm.setRole(C.opts.role||'main');
    invoke('call_state').then(s=>{if(s&&s.active){C.active=true;C.minimized=!!s.minimized;C.muted=!!s.muted;}paintCall();}).catch(()=>{});
    refresh(false);paintCall();},
  get chat(){return C.lastChat;}};
})();
