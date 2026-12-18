/* Call mode UI and microphone / speech permission guidance, shared by the main window and the bar.
   Both render into slots:  <div data-slot="perm"> (banner / explainer)  and  <div data-slot="call"> (On call).
   Rust sends "call" events (see app/src-tauri/src/call.rs). Only the main window starts tasks (role 'main'). */
(()=>{
const {invoke}=window.__TAURI__.core,{listen}=window.__TAURI__.event;
const $$=s=>[...document.querySelectorAll(s)];
const esc=MMEsc.esc; /* shared helper: esc.js */
const ICON='<svg class="i" viewBox="0 0 16 16"><path d="M2.5 6.5v3M5.25 4v8M8 2.5v11M10.75 5v6M13.5 6.5v3"/></svg>';

/* ---------------- permissions ---------------- */
const P={mic:'unknown',speech:'unknown',asked:false,role:'main'};
const NAMES={mic:'Microphone',speech:'Speech Recognition'};
const dictationSupported=!window.MMPlat?.win;
const windowsMicHelp='Open Settings → Privacy & Security → Microphone and turn on Let desktop apps access your microphone.';
const bad=k=>P[k]==='denied'||P[k]==='restricted';
const problems=()=>['mic','speech'].filter(bad);
const allOk=()=>P.mic==='authorized'&&P.speech==='authorized';
const seen=()=>{try{return localStorage.getItem('mm-voice-explained')==='1';}catch(e){return false;}};
const markSeen=()=>{try{localStorage.setItem('mm-voice-explained','1');}catch(e){}};

function bannerHTML(){
  const ps=problems();
  if(!ps.length)return '';
  if(!dictationSupported)return P.mic==='denied'?`<div class="permb" role="alert"><div class="pb-t">${windowsMicHelp}</div><div class="pb-a"><button class="btn sm" data-pm="open" data-pane="mic">Open microphone settings</button></div></div>`:'';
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
  if(!dictationSupported)return P;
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
  if(!dictationSupported){say('Dictation and hands-free calls are not available on Windows yet. Type your task instead.','err');return false;}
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
window.MMPerm={state:P,dictationSupported,refresh,gate,fromError,paint:paintPerm,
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
  paintLive();
  $$('[data-slot=call]').forEach(slot=>{
    if(L.on){return;}                                     // the Live section owns the slot
    if(slot.dataset.kind==='live'){slot.innerHTML='';delete slot.dataset.kind;}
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
  $$('.callbtn').forEach(b=>{
    const live=L.mode&&canLive();
    b.classList.toggle('on',C.active||L.on);b.classList.toggle('live',live&&!C.active&&!L.on);
    b.title=L.on?'End the live call':C.active?'End the call':live?'Start a live call: talk and Marsmelo watches your screen':'Start a call: hands-free, Marsmelo keeps listening';
  });
  document.documentElement.classList.toggle('oncall',C.active||L.on);
}
function paintBars(sec){
  const els=(sec||document).querySelectorAll('.cs-wave i');
  els.forEach((el,i)=>{const h=C.hist[i]||0;el.style.height=(3+h*20)+'px';el.style.opacity=(.3+h*.7).toFixed(2);});
}
function say(m,kind){C.opts.onMessage&&C.opts.onMessage(m,kind);}
function reset(){C.active=C.minimized=C.muted=false;C.status='Listening';C.queued=0;C.text='';C.last=null;C.state='';C.hist.fill(0);}


/* ---------------- Live (voice + screen, real time) ---------------- */
const L={on:false,muted:false,state:'',speaking:false,who:'',line:'',err:'',hist:new Array(36).fill(0),support:null,mode:false};
try{L.mode=localStorage.getItem('mm-live-mode')==='1';}catch(e){}
const canLive=()=>!!(L.support&&L.support.available);
const LIVE_WORD={connecting:'Connecting…',connected:'Connected',reconnecting:'Reconnecting…'};
function liveHTML(){
  return `<div class="callsec livesec" data-s="Listening"><div class="cs-top"><span class="cs-dot"></span><b>Live</b><span class="lv-pill" data-st="connecting">Connecting…</span><span class="cs-status"></span><span class="sp"></span>
    <button class="cs-b" data-lv="hush" title="Make Marsmelo stop talking">Hush</button><button class="cs-b" data-lv="mute" title="Mute the microphone (the call stays on)">Mute</button><button class="cs-b end" data-lv="end" title="End the live call">End</button></div>
    <div class="cs-wave">${'<i></i>'.repeat(36)}</div><div class="cs-tx dim"></div></div>`;
}
function paintLive(){
  $$('.livesw').forEach(b=>{
    b.hidden=!(canLive()||L.on);
    b.classList.toggle('on',L.mode||L.on);
    b.setAttribute('aria-pressed',String(L.mode||L.on));
    b.disabled=L.on||C.active;
    b.title=L.on?'A live call is on':L.mode?'Live is on: the call button starts a live call. Click to go back to the hands-free call.':'Live: talk and Marsmelo watches your screen and acts, like a phone call'+(L.support&&L.support.label?` (${L.support.label})`:'');
  });
  if(!L.on)return;
  $$('[data-slot=call]').forEach(slot=>{
    slot.hidden=false;
    if(slot.dataset.kind!=='live'||!slot.firstElementChild){slot.innerHTML=liveHTML();slot.dataset.kind='live';}
    const sec=slot.firstElementChild;
    const st=L.muted?'Muted':L.speaking?'Speaking':'Listening';
    sec.dataset.s=st;
    const pill=sec.querySelector('.lv-pill');pill.dataset.st=L.state||'connecting';pill.textContent=LIVE_WORD[L.state]||'Connecting…';
    sec.querySelector('.cs-status').textContent=L.state==='connected'?st:'';
    const m=sec.querySelector('[data-lv=mute]');m.textContent=L.muted?'Unmute':'Mute';m.classList.toggle('on',L.muted);
    sec.querySelector('[data-lv=hush]').hidden=!L.speaking;
    const tx=sec.querySelector('.cs-tx');
    if(L.err){tx.className='cs-tx warn';tx.textContent=L.err;}
    else if(L.line){tx.className='cs-tx';tx.innerHTML=`<em>${L.who==='you'?'You':'Marsmelo'}</em>${esc(L.line)}`;}
    else{tx.className='cs-tx dim';tx.textContent=L.state!=='connected'?'Getting ready…':L.muted?'The microphone is off.':'Just talk. Marsmelo can see your screen. Say “stop” any time.';}
    sec.querySelectorAll('.cs-wave i').forEach((el,i)=>{const h=L.hist[i]||0;el.style.height=(3+h*20)+'px';el.style.opacity=(.3+h*.7).toFixed(2);});
  });
}
function liveReset(){L.on=L.muted=L.speaking=false;L.state='';L.who='';L.line='';L.err='';L.hist.fill(0);}
async function refreshLive(){
  try{L.support=await invoke('live_support');}catch(e){L.support=null;}
  paintCall();return L.support;
}
let lineTimer=0;
listen('live',e=>{
  const p=e.payload||{};
  switch(p.type){
    case 'ui':{const was=L.on;L.on=!!p.active;L.muted=!!p.muted;if(!L.on)liveReset();else if(!was){L.state='connecting';L.line='';L.err='';}break;}
    case 'state':L.state=p.state;if(p.state==='connected')L.err='';break;
    case 'level':L.hist.shift();L.hist.push(L.muted?0:Math.min(1,(Number(p.rms)||0)*2));paintLive();return;
    case 'transcript':
      if(p.who!==L.who){L.who=p.who;L.line='';}
      L.line=(L.line+p.text).slice(-160);L.err='';
      clearTimeout(lineTimer);lineTimer=setTimeout(()=>{L.line='';paintLive();},7000);break;
    case 'speaking':L.speaking=!!p.on;break;
    case 'muted':L.muted=!!p.on;break;
    case 'error':
      L.err=p.message||'The live call had a problem.';
      if(p.code==='mic_silent')MMPerm.fromError({code:'mic_denied'});
      say(L.err,'err');break;
    case 'ended':{const r=p.reason||'';liveReset();if(r&&r!=='ended')say(r,'err');break;}
    default:return;
  }
  paintCall();
});
async function startLive(){
  const s=await refreshLive();
  if(!s||!s.available){say((s&&s.reason)||'Add a Gemini or OpenAI key in Settings to use Live.','err');return false;}
  await refresh(false);
  if(dictationSupported&&(P.mic==='denied'||P.mic==='restricted')){
    paintPerm();say('Microphone is off for Marsmelo. Open System Settings → Privacy & Security → Microphone and switch Marsmelo on.','err');return false;
  }
  if(!s.screen_recording&&dictationSupported)say('Screen Recording is off, so Marsmelo can hear you but not see your screen. Switch it on in System Settings → Privacy & Security → Screen Recording.','err');
  invoke('speak_stop').catch(()=>{});
  try{await invoke('live_start');return true;}
  catch(err){
    let m=typeof err==='string'?err:(err&&err.message)||'Could not start the live call.';
    if(m.startsWith('[mic]')){m=m.slice(5).trim();if(!dictationSupported)m=m.replace('Open System Settings → Privacy & Security → Microphone and switch Marsmelo on, then try again.',windowsMicHelp);MMPerm.fromError({code:'mic_denied'});}
    say(m,'err');return false;
  }
}
document.addEventListener('click',e=>{
  const sw=e.target.closest('.livesw');
  if(sw){
    if(sw.disabled)return;
    L.mode=!L.mode;try{localStorage.setItem('mm-live-mode',L.mode?'1':'0');}catch(e2){}
    if(L.mode)refreshLive().then(s=>{if(s&&!s.available)say(s.reason,'err');});
    paintCall();return;
  }
  const b=e.target.closest('[data-lv]');if(!b)return;
  switch(b.dataset.lv){
    case 'mute':invoke('live_mute').catch(()=>{});break;
    case 'hush':invoke('live_interrupt').catch(()=>{});break;
    case 'end':invoke('live_stop').catch(()=>{});break;
  }
});
window.addEventListener('focus',()=>{refreshLive();});
listen('settings',()=>{refreshLive();});

listen('call',async e=>{
  const p=e.payload||{};
  if(p.live)return;   // echoes of a Live call for the Island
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
const toggle=()=>{
  if(L.on)return invoke('live_stop').catch(()=>{});
  if(C.active)return invoke('call_stop').catch(()=>{});
  if(L.mode)return startLive();
  return start();
};

window.MMCall={ICON,state:C,live:L,start,toggle,paint:paintCall,
  /* opts: role 'main'|'bar', send(text)->Promise<bool> (main only), onMessage(text, kind) */
  init(o){C.opts=o||{};MMPerm.setRole(C.opts.role||'main');
    invoke('call_state').then(s=>{if(s&&s.active){C.active=true;C.minimized=!!s.minimized;C.muted=!!s.muted;}paintCall();}).catch(()=>{});
    invoke('live_state').then(s=>{if(s&&s.active){L.on=true;L.muted=!!s.muted;L.state='connected';}paintCall();}).catch(()=>{});
    refreshLive();
    refresh(false);paintCall();},
  get chat(){return C.lastChat;}};
})();
