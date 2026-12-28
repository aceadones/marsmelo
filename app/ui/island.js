/* The Island page: what Marsmelo is doing, and its answers. The app decides when the window is on screen;
   this page decides what the capsule says and how big it is.
   Listens to "mm" (run events), "call", "pill-listen", "island" and "settings". */
(()=>{
const {invoke}=window.__TAURI__.core,{listen}=window.__TAURI__.event;
const $=s=>document.querySelector(s),root=document.documentElement;
const cap=$('#cap'),inner=$('#in'),word=$('#word'),sub=$('#sub'),txt=$('#txt'),q=$('#q'),card=$('#card'),body=$('#body'),opts=$('#opts');
const B=Object.fromEntries(['chip','cancel','now','copy','mute','call','stop','close'].map(k=>[k,$('#'+k)]));
const KEEP=/[?&]keep/.test(location.search);/* preview: nothing disappears by itself */
const reduce=matchMedia('(prefers-reduced-motion: reduce)').matches;
const MS=reduce?0:360,TOP=24,H=44;
const SPEEDS={deliberate:'Careful',balanced:'Balanced',fast:'Fast'};
const later=ms=>KEEP?1e8:ms;

const S={run:false,live:false,instant:false,task:'',label:'',working:false,progress:null,paused:false,ask:null,confirm:null,left:0,fin:null,answer:null,question:false,
  call:{active:false,status:'Listening',muted:false,queued:0},ptt:false,watches:[],fired:null,bots:[],botEnd:null,speed:'balanced',notice:false,queued:0,hover:false};

const TYPE='Type an answer';
const clip=(t,n)=>{t=String(t||'').replace(/\s+/g,' ').trim();return t.length>n?t.slice(0,n-1).trimEnd()+'…':t;};
/* Models write Markdown; the card shows plain text. */
const plain=t=>String(t||'').replace(/\r/g,'').replace(/^\s*#{1,6}\s+/gm,'').replace(/^(\s*)[-*]\s+/gm,'$1• ').replace(/\*\*(.+?)\*\*/g,'$1').replace(/`([^`\n]+)`/g,'$1').replace(/\n{3,}/g,'\n\n').trim();

/* What to show right now: a state, a line, a small note, which buttons, and maybe a card. */
function derive(){
  const c=S.confirm,on=S.call.active,busy=S.run||on;
  /* Stop while a task runs. On a call: mute and hang up. Off a call: the call button shows on hover. */
  const act=(...x)=>[...x,...(on?['mute','call']:S.hover?['call']:[]),...(S.run?['stop']:[])];
  if(S.notice)return {s:'notice',w:'Ignored an instruction on screen',a:[]};
  if(c)return c.needs_click?{s:'confirm',hold:true,w:`${c.action||'Go ahead'}?`,a:['cancel','now'],ok:'OK'}
    :{s:'confirm',w:S.left>0?`${c.action||'Going ahead'} in ${S.left}`:(c.action||'Going ahead'),a:['cancel','now'],ok:'Now'};
  if(S.ask)return {s:'ask',w:'Quick question',card:S.ask.q,options:S.ask.o.length?S.ask.o:[TYPE],pick:t=>{if(t===TYPE)invoke('open_page',{page:'bar'}).catch(()=>{});else reply(t);},a:act()};
  const b=S.bots[0];
  if(b){
    const yes=b.ask.confirm!=null,say=a=>{S.bots.shift();paint();invoke('bot_answer',{id:b.id,answer:a}).catch(()=>{});};
    return {s:'ask',w:yes?'A bot needs a yes':'A bot has a question',t:clip(b.task,28),card:b.ask.text,options:yes?['Yes, do it','No']:[...(b.ask.options||[]),TYPE],
      pick:t=>{if(t===TYPE)invoke('open_page',{page:'bots'}).catch(()=>{});else say(yes?{type:t==='No'?'cancel':'approve',id:b.ask.confirm}:{type:'answer',text:t});},a:act()};
  }
  if(S.answer)return {s:'answer',w:S.answer.title||'Answer',card:S.answer.text,a:['copy',...(busy?act():[]),'close']};
  if(S.botEnd)return {s:S.botEnd.ok?'done':'error',w:S.botEnd.ok?'Bot done':'A bot could not finish',t:clip(S.botEnd.task,32),card:S.botEnd.line,a:[...(busy?act():[]),'close']};
  if(S.paused)return {s:'paused',w:'Paused while you use the mouse',a:act()};
  if(S.run){
    const speed=S.hover&&!S.instant?['chip']:[],p=S.progress;
    if(S.working||S.instant)return {s:'working',w:clip(S.label||S.task,44),t:p&&p[1]>1?`${p[0]} of ${p[1]}`:'',a:act(...speed)};
    return {s:'thinking',w:'Thinking',a:act(...speed)};
  }
  if(S.fin){
    const f=S.fin;
    if(f.status==='stopped')return {s:'paused',w:'Stopped',a:act()};
    if(f.status==='failed'||f.status==='gave_up')return {s:'error',w:'Could not finish',card:f.summary||'',a:[...(on?act():[]),'close']};
    return {s:'done',w:'Done',a:act()};
  }
  if(S.fired)return {s:'done',w:`${S.fired.app}: ${clip(S.fired.line,60)}`,a:act()};
  if(on){
    if(S.call.muted||S.call.status==='Muted')return {s:'paused',w:'Muted',a:act()};
    return {s:'listening',w:S.call.status==='Speaking'?'Speaking':'Listening',a:act()};
  }
  if(S.ptt)return {s:'listening',w:'Listening',a:[]};
  if(S.watches.length){const w=S.watches[0],n=S.watches.length;return {s:'watching',w:n>1?`Watching ${n} things`:`Watching ${w.app}`,t:n>1?'':clip(w.rule,30),a:act()};}
  return null;
}

/* ---- size: the page moves its box, the app moves the glass, with the same time and curve ---- */
let room={min:0,max:innerWidth},box=null,shrinkT=0;
function place(w,h,ms){
  const x=Math.round(Math.max(room.min,Math.min((innerWidth-w)/2,room.max-w)));
  if(box&&box.x===x&&box.w===w&&box.h===h)return;
  box={x,w,h};
  cap.classList.toggle('now',!ms);
  cap.style.setProperty('--ms',ms+'ms');
  cap.style.width=w+'px';cap.style.height=h+'px';cap.style.transform=`translate(${x}px,${TOP}px)`;
  invoke('island_shape',{x,y:TOP,w,h,ms}).catch(()=>{});
}
function fit(){
  if(!shown)return;
  clearTimeout(shrinkT);
  const w=Math.ceil(inner.offsetWidth),h=Math.ceil(inner.offsetHeight);
  /* Words change several times a second while it works: grow at once, shrink only when it has settled. */
  if(box&&w<box.w&&h===box.h&&S.run){place(box.w,h,MS);shrinkT=setTimeout(()=>place(Math.ceil(inner.offsetWidth),Math.ceil(inner.offsetHeight),MS),700);return;}
  place(w,h,MS);
}

let pick=()=>{};
let shown=false,hideT=0,last='',lastCard='';
function paint(){
  const d=derive();
  if(!d){hideSoon();return;}
  clearTimeout(hideT);hideT=0;
  cap.dataset.s=d.s;cap.classList.toggle('hold',!!d.hold);
  if(last!==d.w){last=d.w;word.textContent=d.w;if(shown&&!reduce&&d.s!=='confirm'){txt.classList.remove('in-new');void txt.offsetWidth;txt.classList.add('in-new');}}
  sub.textContent=d.t||'';
  for(const k in B)B[k].hidden=!d.a.includes(k);
  if(d.ok)B.now.textContent=d.ok;
  B.chip.textContent=SPEEDS[S.speed]||SPEEDS.balanced;
  B.mute.classList.toggle('on',S.call.muted);B.mute.title=S.call.muted?'Unmute the microphone':'Mute the microphone';
  B.call.classList.toggle('end',S.call.active);B.call.title=S.call.active?'End the call':'Start a call';
  const n=Math.max(S.queued,S.call.queued||0);q.hidden=!n;q.textContent='+'+n;
  cap.classList.toggle('has-acts',d.a.length>0);
  pick=d.pick||(()=>{});
  const text=plain(d.card),key=text+'|'+(d.options||[]).join('|');
  card.hidden=!text;cap.classList.toggle('card-on',!!text);
  if(key!==lastCard){
    lastCard=key;body.textContent=text;body.scrollTop=0;
    opts.replaceChildren(...(d.options||[]).map(o=>{const b=document.createElement('button');b.className='o';b.textContent=o;b.onclick=()=>pick(o);return b;}));
  }
  if(!shown){
    shown=true;box=null;place(H,H,0);
    requestAnimationFrame(()=>requestAnimationFrame(fit));
  }else fit();
}
function hideSoon(){
  if(!shown||hideT)return;
  hideT=setTimeout(()=>{
    hideT=0;if(derive())return;
    shown=false;last='';lastCard='';clearTimeout(shrinkT);
    place(H,H,reduce?0:240);
    invoke('island_hide').catch(()=>{});
  },60);
}
function reply(text){invoke('follow_up',{text}).catch(()=>{});S.ask=null;paint();}

/* ---- things that go away by themselves, but never while the pointer is on them ---- */
const timers={};
function fade(name,ms,clear){
  clearTimeout(timers[name]);
  timers[name]=setTimeout(()=>{if(S.hover){fade(name,1200,clear);return;}clear();paint();},later(ms));
}
/* Time to read it: about 14 characters a second, from 6 to 40 seconds. */
function answer(text,title){
  text=plain(text);if(!text)return;
  S.answer={text,title};fade('answer',Math.max(6000,Math.min(40000,3000+text.length*70)),()=>{S.answer=null;});
}

let cdT=0;
function countdown(p){
  clearInterval(cdT);S.confirm=p;S.left=p.seconds;
  cap.style.setProperty('--secs',p.seconds+'s');cap.dataset.s='';void cap.offsetWidth;/* restart the ring */
  if(!p.needs_click)cdT=setInterval(()=>{S.left=Math.max(0,S.left-1);paint();if(!S.left)clearInterval(cdT);},1000);
}
function endCountdown(){clearInterval(cdT);S.confirm=null;}
function finish(p){
  const f=S.question&&p.status==='done'&&p.summary?{...p,status:'answered'}:p;
  Object.assign(S,{run:false,working:false,ask:null,paused:false,label:'',progress:null});endCountdown();
  /* The answer is the end of it: no "Done" on top. An answer already on the card stays as it is. */
  if(f.status==='answered'){if(!S.answer)answer(f.summary);return;}
  S.fin=f;
  const bad=f.status==='failed'||f.status==='gave_up';
  fade('fin',bad?Math.min(14000,4500+String(f.summary||'').length*60):f.status==='stopped'?700:1200,()=>{S.fin=null;});
}

listen('mm',e=>{
  const p=e.payload||{};
  switch(p.type){
    case 'run_started':
      /* A Live call is one long "run": show it as a call, not as a task that thinks forever. */
      if(p.task==='Live voice call'){S.live=true;break;}
      Object.assign(S,{run:true,instant:/^instant/i.test(p.brain||''),task:p.task||'',label:'',progress:null,working:false,paused:false,ask:null,fin:null,answer:null});endCountdown();
      break;
    case 'thinking':S.working=false;S.ask=null;break;
    case 'status':if(S.run){S.label=p.text||'';S.working=true;}break;
    case 'step':
      if(Array.isArray(p.progress))S.progress=p.progress;
      if(p.status==='running'){S.working=true;S.label=p.pill||p.label||'';S.ask=null;}
      else if(p.status==='ok'||p.status==='failed')S.ask=null;
      break;
    case 'say':answer(p.text);break;
    case 'paused':S.paused=true;break;
    case 'resumed':S.paused=false;break;
    case 'ask_user':S.ask={q:p.question||'',o:p.options||[]};S.answer=null;break;
    case 'confirm':countdown(p);break;
    case 'confirm_resolved':endCountdown();break;
    case 'ignored':S.notice=true;fade('notice',3000,()=>{S.notice=false;});break;
    case 'bot':{
      const b=p.bot;S.bots=S.bots.filter(x=>x.id!==b.id);
      if(b.state==='needs_you')S.bots.push(b);
      if(b.state!=='done'&&b.state!=='failed'){if(!S.bots.length&&!shown)return;break;}
      S.botEnd={ok:b.state==='done',task:b.task,line:b.line};
      fade('bot',Math.max(7000,Math.min(30000,3000+String(b.line).length*70)),()=>{S.botEnd=null;});
      break;
    }
    case 'watch_started':S.watches=S.watches.filter(w=>w.id!==p.id).concat([{id:p.id,app:p.app,rule:p.rule}]);break;
    case 'watch_fired':S.watches=S.watches.filter(w=>w.id!==p.id);S.fired={app:p.app,line:p.line};fade('fired',6000,()=>{S.fired=null;});break;
    case 'watch_stopped':S.watches=S.watches.filter(w=>w.id!==p.id);break;
    case 'finished':if(S.live){S.live=false;S.run=false;break;}finish(p);break;
    default:return;
  }
  paint();
});
listen('mm-error',e=>{finish({status:'failed',summary:String(e.payload||'Something went wrong')});paint();});

const bars=[...document.querySelectorAll('.bars i')];let lvlRaf=0,lvl=0;
listen('call',e=>{
  const p=e.payload||{};
  switch(p.type){
    case 'ui':S.call.active=!!p.active;S.call.muted=!!p.muted;break;
    case 'status':S.call.status=p.status;S.call.queued=p.queued||0;break;
    case 'level':
      lvl=S.call.muted?0:Math.min(1,(Number(p.rms)||0)*2);
      if(!lvlRaf)lvlRaf=requestAnimationFrame(()=>{lvlRaf=0;bars.forEach((b,i)=>{b.style.transform=cap.dataset.s==='listening'?`scaleY(${(.24+lvl*[.55,1,.8,.45][i]*.76).toFixed(3)})`:'';});});
      return;
    case 'ended':S.call.active=false;S.call.queued=0;break;
    default:return;
  }
  paint();
});
listen('pill-listen',e=>{S.ptt=!!e.payload;paint();});
listen('island',e=>{
  const p=e.payload||{};
  switch(p.type){
    case 'queued':S.queued=p.count||0;break;
    /* The app watches the pointer: a page gets no hover events while another app is in front. */
    case 'hover':S.hover=!!p.on;break;
    case 'question':S.question=!!p.on;return;
    /* Where the screen's edges are, counted from this window's left. */
    case 'room':room={min:p.min,max:p.max};break;
    default:return;
  }
  paint();
});
function settings(s){
  if(!s)return;
  if(s.theme==='light'||s.theme==='dark')root.dataset.theme=s.theme;else delete root.dataset.theme;
  if(s.action_speed)S.speed=s.action_speed;
  paint();
}
listen('settings',e=>settings(e.payload));
invoke('bar_glass').then(on=>root.classList.toggle('nv',!!on)).catch(()=>{});
invoke('app_state').then(s=>settings(s&&s.settings)).catch(()=>{});
invoke('bots_list').then(l=>{if(Array.isArray(l)){S.bots=l.filter(b=>b.state==='needs_you');if(S.bots.length)paint();}}).catch(()=>{});
invoke('watch_list').then(l=>{if(Array.isArray(l)&&l.length){S.watches=l.map(w=>({id:w.id,app:w.app,rule:w.rule}));paint();}}).catch(()=>{});

/* ---- buttons ---- */
const control=c=>invoke('control',{c}).catch(()=>{});
B.stop.onclick=()=>control({type:'stop'});
B.cancel.onclick=()=>{if(S.confirm)control({type:'cancel',id:S.confirm.id});};
B.now.onclick=()=>{if(S.confirm)control({type:'approve',id:S.confirm.id});};
B.chip.onclick=()=>invoke('set_action_speed',{}).then(r=>{if(r&&r.speed){S.speed=r.speed;paint();}}).catch(()=>{});
B.mute.onclick=()=>invoke('call_mute').catch(()=>{});
B.call.onclick=()=>(S.call.active?invoke('call_stop'):invoke('call_start')).catch(()=>{});
B.close.onclick=()=>{S.botEnd=null;S.answer=null;S.fin=null;paint();};
B.copy.onclick=()=>{if(S.answer)invoke('copy_text',{text:S.answer.text}).then(()=>{S.answer.title='Copied';paint();}).catch(()=>{});};

/* ---- drag: the system runs it, so the page may never see mouseup: save on the first mouse event after it ---- */
let down=0;
document.querySelectorAll('[data-tauri-drag-region]').forEach(el=>el.addEventListener('mousedown',()=>{down=Date.now();}));
['mouseup','mousemove','mouseenter'].forEach(t=>document.addEventListener(t,()=>{
  if(down&&Date.now()-down>250){down=0;invoke('island_saved').catch(()=>{});}else if(t==='mouseup')down=0;}));
$('#logo').addEventListener('dblclick',()=>invoke('island_reset').catch(()=>{}));
window.__island={S,paint,derive,plain};
})();
