/* First-launch flow: Welcome, Permissions, Try it in practice mode, Connect a model, Done.
   Loaded before app.js; reaches the app through window.MMApp. */
(()=>{
'use strict';
const A=()=>window.MMApp;
/* Windows has no permission gates for what Marsmelo does, so that step is skipped there. */
const STEPS=(window.MMPlat&&MMPlat.win)?['welcome','practice','connect','done']:['welcome','perms','practice','connect','done'];
const OB={step:0,auto:{mic:'unknown',speech:'unknown',automation:'unknown'},poll:null,timers:[]};

const kbd=hk=>(window.MMPlat&&MMPlat.win)?String(hk||'Ctrl+Alt+Space'):String(hk||'Alt+Space').split('+').map(k=>({alt:'⌥',option:'⌥',shift:'⇧',cmd:'⌘',command:'⌘',ctrl:'⌃',control:'⌃',space:'Space'}[k.toLowerCase()]||k)).join('');
const badge=(ok,warn)=>`<span class="badge ${ok?'ok':'warn'}">${ok?'Granted':warn||'Needed'}</span>`;

function open(){OB.step=0;OB.auto={mic:'unknown',speech:'unknown',automation:'unknown'};render();}

async function readPerms(){
  const {inv,ERR,S}=A();
  const s=await inv('app_state');if(s!==ERR){S.st=s;S.settings=s.settings;}
  if(window.MMPerm){await MMPerm.refresh(false);OB.auto.mic=MMPerm.state.mic;OB.auto.speech=MMPerm.state.speech;}
  const a=await inv('automation_status',{ask:false});if(a!==ERR)OB.auto.automation=a;
}

function permRow(title,sub,ok,key,warn){
  const {esc}=A();
  return `<div class="row"><div class="lbl"><b>${title}</b><small>${sub}</small></div>${badge(ok,warn)}${ok?'':`<button class="btn sm primary" data-ob="grant" data-k="${key}">Grant</button>`}</div>`;
}

function stepHtml(){
  const {S,esc,ic}=A();
  const p=(S.st&&S.st.permissions)||{};
  const s=STEPS[OB.step];
  if(s==='welcome')return `<div class="ob"><img class="ob-logo" src="logo.png" alt=""><h3>Welcome to Marsmelo</h3><p>Tell it what you want, in words or by voice, and it does it on your Mac while you watch: opening apps, clicking, typing, filling in forms.</p>
    <ul><li>${ic('shield')}<span><b style="color:var(--text)">Risky actions wait.</b> Sending, deleting or paying shows a countdown first, and you can cancel or approve it at any moment.</span></li>
    <li>${ic('hand')}<span><b style="color:var(--text)">Your hand always wins.</b> Move your mouse and Marsmelo pauses right away.</span></li>
    <li>${ic('cursor')}<span><b style="color:var(--text)">You can follow along.</b> Marsmelo’s own cursor shows exactly what it is doing.</span></li></ul></div>`;
  if(s==='perms')return `<div class="ob"><h3>Allow what it needs</h3><p>macOS asks you once for each. Marsmelo only uses them while a task is running. Press Grant, or skip any and come back later in Settings.</p><div class="card rows" style="margin-top:12px;color:var(--text)">
    ${permRow('Accessibility','Click and type for you.',!!p.accessibility,'accessibility')}
    ${permRow('Screen Recording','See what is on screen.',!!p.screen_recording,'screen')}
    ${permRow('Microphone','Hear you when you talk.',OB.auto.mic==='authorized','mic')}
    ${permRow('Speech Recognition','Turn your voice into text, on this Mac.',OB.auto.speech==='authorized','speech')}
    ${permRow('Automation','Use Mail, Notes, Finder and other apps directly.',OB.auto.automation==='granted','automation',OB.auto.automation==='denied'?'Off':'Asked later')}</div>
    <p style="margin-top:12px;font-size:12.5px;color:var(--text-3)">Status updates by itself every couple of seconds. Automation is asked per app the first time Marsmelo uses it.</p></div>`;
  if(s==='practice')return `<div class="ob"><h3>Try it in practice mode</h3><p>A pretend Mail window, so nothing real is touched and no key is needed. Watch the glowing cursor do what you would ask.</p>
    <div class="ob-stage" id="ob-stage">${mailMock()}</div>
    <div style="display:flex;gap:8px;margin-top:12px"><button class="btn sm" data-ob="replay">${ic('refresh')}Play again</button></div></div>`;
  if(s==='connect')return `<div class="ob"><h3>Connect a model</h3><p>Paste any API key, or look around first with the offline demo.</p>
    <div class="card pad cm cm-ob" id="cm" style="margin-top:12px"></div>
    <div style="display:flex;gap:8px;flex-wrap:wrap;margin-top:12px"><button class="btn" data-ob="demo">Use offline demo</button><button class="pill ${S.settings.practice?'on':''}" data-ob="practice" style="padding:7px 14px">${ic('shield')}Practice mode: ${S.settings.practice?'on':'off'}</button></div>
    <p style="margin-top:12px;font-size:12.5px;color:var(--text-3)">Practice mode runs tasks in a safe sandbox desktop instead of your Mac.</p></div>`;
  const hk=kbd(S.settings.hotkey);
  return `<div class="ob"><img class="ob-logo" src="logo.png" alt=""><h3>You’re set</h3><p>Marsmelo lives in your menu bar. Close this window and it keeps waiting.</p>
    <div class="ob-tip"><span class="ob-key">${esc(hk)}</span><div><b>Ask from anywhere</b><small>Press ${esc(hk)} in any app, type or say what you want, and press Return.</small></div></div>
    <ul><li>${ic('mic')}<span>Hold <b style="color:var(--text)">${esc(kbd(S.settings.push_to_talk_hotkey||'Alt+Shift+Space'))}</b> to talk, let go to send.</span></li>
    <li>${ic('clock')}<span>Everything it does is kept in <b style="color:var(--text)">Timeline</b>. Reopen this tour any time from Settings, About.</span></li></ul></div>`;
}

function mailMock(){
  return `<div class="mm-win"><div class="mm-bar"><i></i><i></i><i></i><span>Mail</span></div>
    <div class="mm-body"><div class="mm-side"><b>Mailboxes</b><span class="on">Inbox</span><span>Sent</span><span>Drafts</span></div>
    <div class="mm-list"><div class="mm-msg"><b>Anna Rossi</b><small>Lunch on Friday?</small></div><div class="mm-msg"><b>Sam Okafor</b><small>Re: Notes from today</small></div><div class="mm-msg"><b>Billing</b><small>Your receipt</small></div><button class="mm-new" id="mm-new">New Message</button></div>
    <div class="mm-compose" id="mm-compose" hidden><div class="mm-f"><small>To</small><span id="mm-to"></span></div><div class="mm-f"><small>Subject</small><span id="mm-sub"></span></div><div class="mm-f tall"><span id="mm-body"></span></div><button class="mm-send" id="mm-send">Send</button></div></div>
    <div class="mm-ask" id="mm-ask"><span id="mm-ask-t"></span></div>
    <div class="mm-pill" id="mm-pill" hidden></div>
    <svg class="mm-cur" id="mm-cur" style="overflow:visible" viewBox="0 0 44 44" width="44" height="44"><defs><radialGradient id="mmg" cx="30%" cy="30%"><stop offset="0" stop-color="#9db4ff" stop-opacity=".9"/><stop offset=".6" stop-color="#7c6cf2" stop-opacity=".35"/><stop offset="1" stop-color="#7c6cf2" stop-opacity="0"/></radialGradient></defs><circle cx="14" cy="14" r="26" fill="url(#mmg)"/><path d="M12 9.5l.9 11.2c.1.7.7.9 1.2.4l2.3-2.4c.4-.4.8-.5 1.3-.4l3.4.6c.9.2 1.3-.5.6-1.1L13.1 9c-.7-.6-1.2-.4-1.1.5z" fill="#0b2350"/></svg></div>`;
}

const sleep=ms=>new Promise(r=>{const t=setTimeout(r,ms);OB.timers.push(t);});
function stopRun(){OB.timers.forEach(clearTimeout);OB.timers=[];OB.run=(OB.run||0)+1;}

async function type(el,text,run){for(let i=1;i<=text.length;i++){if(OB.run!==run||!el.isConnected)return false;el.textContent=text.slice(0,i);await sleep(22);}return true;}

/* The canned run: type the request, glide to New Message, fill the form, wait for OK, send. */
async function play(){
  stopRun();const run=OB.run;
  const g=id=>document.getElementById(id),stage=g('ob-stage');if(!stage)return;
  const cur=g('mm-cur'),win=stage.querySelector('.mm-win');
  const move=async(el,dx=0.5,dy=0.5,ms=620)=>{if(!el)return;const w=win.getBoundingClientRect(),r=el.getBoundingClientRect();cur.style.transitionDuration=ms+'ms';cur.style.translate=`${r.left-w.left+r.width*dx-12}px ${r.top-w.top+r.height*dy-10}px`;await sleep(ms+80);};
  const click=async()=>{cur.classList.add('tap');await sleep(160);cur.classList.remove('tap');};
  // reset
  g('mm-compose').hidden=true;['mm-to','mm-sub','mm-body'].forEach(i=>g(i).textContent='');g('mm-pill').hidden=true;g('mm-ask-t').textContent='';
  cur.style.transitionDuration='0ms';cur.style.translate='300px 260px';cur.classList.add('on');
  g('mm-ask').classList.add('on');
  if(!await type(g('mm-ask-t'),'Email Sam that I’m running 10 minutes late',run))return;
  await sleep(500);if(OB.run!==run)return;
  g('mm-ask').classList.remove('on');
  await move(g('mm-new'));if(OB.run!==run)return;await click();
  g('mm-compose').hidden=false;await sleep(250);
  await move(g('mm-to'),.2);if(OB.run!==run)return;
  if(!await type(g('mm-to'),'sam@example.com',run))return;
  await move(g('mm-sub'),.2);if(OB.run!==run)return;
  if(!await type(g('mm-sub'),'Running 10 minutes late',run))return;
  await move(g('mm-body'),.2,.3);if(OB.run!==run)return;
  if(!await type(g('mm-body'),'Hi Sam, I’m running about 10 minutes late. See you soon.',run))return;
  await move(g('mm-send'));if(OB.run!==run)return;
  const pill=g('mm-pill');pill.hidden=false;
  for(let n=3;n>0;n--){pill.innerHTML=`Sending to Sam in <b>${n}</b> · <u>Cancel</u> · <u>Now</u>`;await sleep(800);if(OB.run!==run)return;}
  await click();pill.innerHTML='Sent ✓';g('mm-compose').classList.add('sent');
  await sleep(1400);if(OB.run!==run)return;
  cur.classList.remove('on');
}

function render(){
  const {S,modal,ic,$}=A();
  clearInterval(OB.poll);stopRun();
  const dots=`<div class="dots">${STEPS.map((_,i)=>`<i class="${i===OB.step?'on':''}"></i>`).join('')}</div>`;
  const last=OB.step===STEPS.length-1;
  const foot=`${dots}${!last?`<button class="btn ghost sm" data-ob="finish" title="Close the tour. You can reopen it in Settings, About.">Skip tour</button>`:''}<span class="sp"></span>${OB.step>0?`<button class="btn ghost" data-ob="back">Back</button>`:''}${!last&&OB.step>0?`<button class="btn" data-ob="next">Skip</button>`:''}<button class="btn primary" data-ob="${last?'finish':'next'}">${last?'Start using Marsmelo':'Continue'}</button>`;
  const inner=`<div class="modal-b" style="padding-top:22px">${stepHtml()}</div><div class="modal-f">${foot}</div>`;
  const ex=document.querySelector('#modal-root .modal.ob-m');
  if(ex)ex.innerHTML=inner;else modal(inner,'ob-m wide');
  const id=STEPS[OB.step];
  if(id==='connect'&&document.getElementById('cm')){const ctx=A().cmCtx();MMConnect.mount(document.getElementById('cm'),{...ctx,saved:o=>{if(o&&o.settings)S.settings=o.settings;if(S.st&&o)S.st.has_key=!!o.has_key;A().updateFoot();}});}
  if(id==='practice')setTimeout(play,350);
  if(id==='perms'){
    readPerms().then(()=>{if(STEPS[OB.step]==='perms'&&document.querySelector('.ob'))paintPerms();});
    OB.poll=setInterval(async()=>{
      if(!document.querySelector('.ob-m')||STEPS[OB.step]!=='perms'){clearInterval(OB.poll);return;}
      const before=JSON.stringify([A().S.st&&A().S.st.permissions,OB.auto]);await readPerms();
      if(JSON.stringify([A().S.st&&A().S.st.permissions,OB.auto])!==before)paintPerms();
    },2000);
  }
}
function paintPerms(){const b=document.querySelector('.ob-m .modal-b');if(b&&STEPS[OB.step]==='perms'){b.innerHTML=stepHtml();}A().updateFoot();}

async function grant(k){
  const {inv,ERR,toast,S}=A();
  if(k==='accessibility'||k==='screen'){
    const r=await inv('request_permissions');if(r!==ERR){S.st.permissions=r;}
    const miss=k==='accessibility'?!(r&&r.accessibility):!(r&&r.screen_recording);
    if(miss){await inv('open_privacy',{pane:k});toast(k==='screen'?'Switch Marsmelo on under Screen & System Audio Recording, then restart it.':'Switch Marsmelo on under Accessibility.');}
  }else if(k==='mic'||k==='speech'){
    await MMPerm.refresh(true);
    const ok=MMPerm.state[k]==='authorized';
    if(!ok){await inv('open_privacy',{pane:k});toast(k==='mic'?'Switch Marsmelo on under Microphone, then restart it.':'Switch Marsmelo on under Speech Recognition, then restart it.');}
  }else if(k==='automation'){
    const st=await inv('automation_status',{ask:true});
    if(st!==ERR&&st!=='granted'){await inv('open_privacy',{pane:'automation'});toast('Switch the apps you want Marsmelo to use on under Automation.');}
  }
  await readPerms();paintPerms();
}

async function finish(){
  const {S,inv,ERR,closeModal,refreshState,renderMain}=A();
  stopRun();clearInterval(OB.poll);
  S.settings.onboarded=true;const r=await inv('save_settings',{settings:S.settings});if(r===ERR)return;
  closeModal();await refreshState();if(S.page==='home')renderMain();
}

document.addEventListener('click',async e=>{
  const el=e.target.closest('[data-ob]');if(!el||!A())return;
  const {S,inv,ERR,toast,updateFoot}=A();
  switch(el.dataset.ob){
    case 'next':OB.step=Math.min(STEPS.length-1,OB.step+1);render();break;
    case 'back':OB.step=Math.max(0,OB.step-1);render();break;
    case 'finish':finish();break;
    case 'grant':grant(el.dataset.k);break;
    case 'replay':play();break;
    case 'demo':{S.settings.provider='demo';await inv('save_settings',{settings:S.settings});toast('Offline demo on');break;}
    case 'practice':S.settings.practice=!S.settings.practice;render();updateFoot();break;
  }
});

window.MMOnboarding={open,render,steps:STEPS,goto:i=>{OB.step=i;render();}};
})();
