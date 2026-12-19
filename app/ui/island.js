/* The Island page. It only draws: the Rust side decides when the window is shown and where it sits.
   Listens to "mm" (run events), "call", "pill-listen", "island" and "settings". */
(()=>{
const {invoke}=window.__TAURI__.core,{listen}=window.__TAURI__.event;
const $=s=>document.querySelector(s);
const cap=$('#cap'),word=$('#word'),title=$('#title'),txt=$('#txt'),chip=$('#chip'),btns=$('#btns'),stop=$('#stop'),q=$('#q'),now=$('#now'),cancel=$('#cancel');
const KEEP=/[?&]keep/.test(location.search);/* dev preview: hold Done/notice on screen for a screenshot */
const reduce=matchMedia('(prefers-reduced-motion: reduce)').matches;
const SPEEDS={deliberate:'Deliberate',balanced:'Balanced',fast:'Fast'};

const S={run:false,brain:'',task:'',title:'',working:false,progress:null,paused:false,ask:'',confirm:null,left:0,fin:null,
  call:{active:false,status:'Listening',muted:false,queued:0},ptt:false,watches:[],watchFire:null,speed:'balanced',notice:null,queued:0,thinkAt:0};
let watchT=0,finT=0,noticeT=0,cdT=0,hideT=0,shown=false,shownKey='',lvl=0,lvlRaf=0;

/* Same rule as the Rust fallback: the first three words of the request. */
function fallback(task){
  let t=String(task||'').trim().split(/\s+/).slice(0,3).join(' ').replace(/[,.:;!?]+$/,'');
  return t.length>34?t.slice(0,33).trimEnd()+'…':t;
}
const clip=(t,n)=>{t=String(t||'').replace(/\s+/g,' ').trim();return t.length>n?t.slice(0,n-1).trimEnd()+'…':t;};
const taskTitle=()=>S.title||fallback(S.task);

/* What the capsule shows right now: one state, one word, one title. */
function derive(){
  const c=S.confirm;
  if(S.notice)return {s:'notice',w:'Ignored an instruction on screen',t:'Read it as content only',stop:false,chip:false};
  if(c){
    if(c.needs_click)return {s:'confirm',hold:true,w:'Waiting for you',t:`${c.action||'Going ahead'}?`,btns:true,ok:'OK'};
    return {s:'confirm',w:S.left>0?`${c.action||'Going ahead'} in ${S.left}`:(c.action||'Going ahead'),t:taskTitle(),btns:true,ok:'Now'};
  }
  if(S.ask)return {s:'ask',w:'Waiting for you',t:clip(S.ask,60),stop:true,chip:true};
  if(S.paused)return {s:'paused',w:'Paused',t:taskTitle(),stop:true,chip:true};
  if(S.run){
    const instant=/^instant/i.test(S.brain);
    const w=S.working||instant?'Working':'Thinking';
    const pr=S.progress,t=taskTitle();
    return {s:w==='Working'?'working':'thinking',w,t:pr?`${t} · Step ${pr[0]} of ${pr[1]}`:t,stop:true,chip:true};
  }
  if(S.fin){
    const f=S.fin,bad=f.status==='failed'||f.status==='gave_up';
    if(f.status==='stopped')return {s:'paused',w:'Stopped',t:taskTitle()};
    if(bad)return {s:'error',w:'Could not finish',t:clip(f.summary,60)};
    return {s:'done',w:'Done',t:taskTitle()};
  }
  if(S.watchFire){const f=S.watchFire;return {s:'done',w:'Heads up',t:`${f.app}: ${clip(f.line,46)}`};}
  if(S.call.active){
    const st=S.call.status;
    /* Stop here ends the call (the Rust side hangs up when no task is running, and always on Live). */
    if(S.call.muted||st==='Muted')return {s:'paused',w:'Muted',t:'On a call',stop:true,call:true};
    if(st==='Speaking')return {s:'working',w:'Speaking',t:'On a call',stop:true,call:true};
    return {s:'listening',w:'Listening',t:st==='Hearing you'?'Hearing you':'On a call',stop:true,call:true};
  }
  if(S.ptt)return {s:'listening',w:'Listening',t:''};
  /* Watch mode: a quiet reminder that Marsmelo is keeping an eye on something. */
  if(S.watches.length){const w=S.watches[0],n=S.watches.length;return {s:'watching',w:n>1?`Watching ${n}`:'Watching',t:`${w.app}: ${clip(w.rule,40)}${n>1?` +${n-1}`:''}`};}
  return null;
}

let last='';
function paint(){
  const d=derive();
  if(!d){hideSoon();return;}
  clearTimeout(hideT);hideT=0;
  const key=d.s+'|'+d.w+'|'+d.t;
  if(key!==last){
    const first=!last;last=key;
    const apply=()=>{
      const hold=!!d.hold;
      if(cap.dataset.s!==d.s){cap.dataset.s=d.s;}
      cap.classList.toggle('hold',hold);
      word.textContent=d.w;title.textContent=d.t||'';
      txt.classList.remove('swap');
    };
    if(first||reduce||!shown)apply();else{txt.classList.add('swap');setTimeout(apply,90);}
  }
  const q_=Math.max(S.queued,S.call.queued||0);
  q.hidden=!q_;q.textContent='+'+q_;
  chip.hidden=!d.chip;chip.textContent=SPEEDS[S.speed]||'Balanced';
  stop.hidden=!d.stop;
  btns.hidden=!d.btns;
  cap.classList.toggle('has-b',!!(d.stop||d.btns||d.chip));
  if(d.btns)now.textContent=d.ok||'Now';
  appear();
}
function appear(){
  if(shown&&!cap.classList.contains('out'))return;
  shown=true;cap.classList.remove('out');
  requestAnimationFrame(()=>requestAnimationFrame(()=>cap.classList.add('in')));
}
/* Nothing to show: fade out, then ask the window to hide itself. */
function hideSoon(){
  if(!shown||hideT)return;
  hideT=setTimeout(()=>{
    hideT=0;if(derive())return;
    cap.classList.remove('in');cap.classList.add('out');shown=false;last='';
    setTimeout(()=>{if(!derive())invoke('island_hide').catch(()=>{});},reduce?140:300);
  },60);
}

/* ---- countdown ---- */
function startCountdown(p){
  clearInterval(cdT);
  S.confirm={id:p.id,needs_click:!!p.needs_click,action:p.action||'Going ahead',seconds:p.seconds};
  cap.style.setProperty('--secs',p.seconds+'s');
  /* restart the ring animation */
  cap.dataset.s='';void cap.offsetWidth;
  last='';
  if(!p.needs_click){
    S.left=p.seconds;
    cdT=setInterval(()=>{S.left=Math.max(0,S.left-1);paint();if(S.left<=0)clearInterval(cdT);},1000);
  }
  paint();
}
function endCountdown(){clearInterval(cdT);S.confirm=null;}

/* ---- the notice ("Ignored an instruction on screen") ---- */
function showNotice(){
  clearTimeout(noticeT);S.notice=true;paint();
  noticeT=setTimeout(()=>{S.notice=null;paint();},KEEP?1e7:3000);
}
function finish(p){
  S.run=false;S.working=false;S.ask='';S.paused=false;endCountdown();
  S.fin=p;clearTimeout(finT);
  const bad=p.status==='failed'||p.status==='gave_up';
  finT=setTimeout(()=>{S.fin=null;paint();},KEEP?1e7:p.status==='stopped'?700:bad?2400:1200);
  paint();
}

listen('mm',e=>{
  const p=e.payload||{};
  switch(p.type){
    case 'run_started':
      /* A Live call is one long "run": show it as a call, not as a task that thinks forever. */
      if(p.task==='Live voice call'){S.live=true;break;}
      clearTimeout(finT);S.fin=null;S.run=true;S.brain=p.brain||'';S.task=p.task||'';S.title='';S.progress=null;S.working=false;S.paused=false;S.ask='';endCountdown();
      break;
    case 'title':S.title=p.text||'';break;
    case 'thinking':S.working=false;S.ask='';break;
    case 'step':if(Array.isArray(p.progress))S.progress=p.progress;if(p.status==='running')S.working=true;else if(p.status==='ok'||p.status==='failed'){S.working=false;S.ask='';}break;
    case 'paused':S.paused=true;break;
    case 'resumed':S.paused=false;break;
    case 'ask_user':S.ask=p.question||'Question';break;
    case 'confirm':startCountdown(p);return;
    case 'confirm_resolved':endCountdown();break;
    case 'ignored':showNotice();return;
    case 'watch_started':S.watches=S.watches.filter(w=>w.id!==p.id).concat([{id:p.id,app:p.app,rule:p.rule}]);break;
    case 'watch_fired':
      S.watches=S.watches.filter(w=>w.id!==p.id);
      S.watchFire={app:p.app,line:p.line};clearTimeout(watchT);
      watchT=setTimeout(()=>{S.watchFire=null;paint();},KEEP?1e7:6000);
      break;
    case 'watch_stopped':S.watches=S.watches.filter(w=>w.id!==p.id);break;
    case 'finished':if(S.live){S.live=false;S.run=false;break;}finish(p);return;
    default:return;
  }
  paint();
});
listen('mm-error',e=>finish({status:'failed',summary:String(e.payload||'Something went wrong')}));
listen('call',e=>{
  const p=e.payload||{};
  switch(p.type){
    case 'ui':S.call.active=!!p.active;S.call.muted=!!p.muted;break;
    case 'status':S.call.status=p.status;S.call.queued=p.queued||0;break;
    case 'level':{
      lvl=Math.min(1,(Number(p.rms)||0)*1.6);
      if(!lvlRaf&&!reduce)lvlRaf=requestAnimationFrame(()=>{lvlRaf=0;
        const on=cap.dataset.s==='listening'&&!S.call.muted;
        cap.style.setProperty('--lvl-scale',on?(1+lvl*.42).toFixed(3):'1');});
      return;}
    case 'ended':S.call.active=false;S.call.queued=0;break;
    default:return;
  }
  paint();
});
listen('pill-listen',e=>{S.ptt=!!e.payload;paint();});
listen('island',e=>{const p=e.payload||{};if(p.type==='queued'){S.queued=p.count||0;paint();}});
listen('settings',e=>{const s=e.payload;if(s&&s.action_speed){S.speed=s.action_speed;paint();}});
invoke('app_state').then(s=>{if(s&&s.settings&&s.settings.action_speed){S.speed=s.settings.action_speed;paint();}}).catch(()=>{});
invoke('watch_list').then(l=>{if(Array.isArray(l)&&l.length){S.watches=l.map(w=>({id:w.id,app:w.app,rule:w.rule}));paint();}}).catch(()=>{});
invoke('bar_glass').then(on=>document.documentElement.classList.toggle('nv',!!on)).catch(()=>{});

/* ---- buttons ---- */
stop.onclick=()=>invoke('control',{c:{type:'stop'}}).catch(()=>{});
cancel.onclick=()=>{if(S.confirm)invoke('control',{c:{type:'cancel',id:S.confirm.id}}).catch(()=>{});};
now.onclick=()=>{if(S.confirm)invoke('control',{c:{type:'approve',id:S.confirm.id}}).catch(()=>{});};
chip.onclick=()=>invoke('set_action_speed',{}).then(r=>{if(r&&r.speed){S.speed=r.speed;paint();}}).catch(()=>{});

/* ---- drag: the OS runs it, so the page may never see mouseup: save on the first mouse event after it ---- */
let down=0;
document.querySelectorAll('[data-tauri-drag-region]').forEach(el=>el.addEventListener('mousedown',()=>{down=Date.now();}));
['mouseup','mousemove','mouseenter'].forEach(t=>document.addEventListener(t,()=>{
  if(down&&Date.now()-down>250){down=0;invoke('island_saved').catch(()=>{});}else if(t==='mouseup')down=0;}));
$('#grip').addEventListener('dblclick',()=>invoke('island_reset').catch(()=>{}));

/* ---- keep the window the size of the capsule plus its padding ---- */
let lw=0,lh=0;
new ResizeObserver(()=>{
  const r=document.body.getBoundingClientRect(),w=Math.ceil(r.width),h=Math.ceil(r.height);
  if(w===lw&&h===lh)return;lw=w;lh=h;invoke('island_resize',{width:w,height:h}).catch(()=>{});
}).observe(document.body);
window.__island={S,paint};
})();
