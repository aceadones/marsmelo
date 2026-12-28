/* First-launch flow. Loaded before app.js; reaches the app through window.MMApp. */
(()=>{
'use strict';
const A=()=>window.MMApp;
const STEPS=(window.MMPlat&&MMPlat.win)?['welcome','connect','try']:['welcome','perms','connect','try'];
const AUTO0=()=>({done:false,ok:false,granted:0,total:0,denied:[],pending:[]});
const OB={step:0,mic:'unknown',micAsked:false,poll:null,checking:null,granting:false,connected:false,choice:null,finishing:false,auto:AUTO0()};

const active=id=>!!document.querySelector('.ob-m')&&STEPS[OB.step]===id;
const kbd=hk=>(window.MMPlat&&MMPlat.win)?String(hk||'Ctrl+Alt+Space'):String(hk||'Alt+Space').split('+').map(k=>({alt:'Option',option:'Option',cmd:'Command',ctrl:'Control'}[k.toLowerCase()]||k)).join(' + ');
const connected=()=>{
  const {S}=A(),s=S.settings;
  return s.provider!=='demo'&&(!!(S.st&&S.st.has_key)||
    (s.provider==='openai-compatible'&&/^https?:\/\/(localhost|127\.0\.0\.1|\[::1\])([:/]|$)/.test(s.base_url)));
};

function open(){
  OB.step=0;OB.mic='unknown';OB.micAsked=false;OB.connected=connected();OB.choice=null;OB.finishing=false;OB.auto=AUTO0();
  try{const n=Number(localStorage.getItem('mm-auto-ok'));if(n>0)OB.auto={...OB.auto,done:true,ok:true,granted:n,total:n};}catch(e){}
  MMConnect.reset();
  document.getElementById('app').inert=true;
  render();
}

async function readPerms(){
  if(OB.checking||OB.granting||!active('perms'))return;
  const {inv,ERR,S,updateFoot}=A();
  OB.checking=(async()=>{
    const s=await inv('app_state');
    if(s!==ERR&&S.st)S.st.permissions=s.permissions;
    await MMPerm.refresh(false);
    OB.mic=MMPerm.state.mic;
    if(active('perms'))paintPerms();
    updateFoot();
  })();
  try{await OB.checking;}finally{OB.checking=null;}
}

function permissions(){
  const p=(A().S.st&&A().S.st.permissions)||{};
  return {accessibility:!!p.accessibility,screen:!!p.screen_recording,mic:OB.mic==='authorized',automation:!!OB.auto.ok};
}
function finderHelp(ok){
  if(window.MMPlat&&MMPlat.win)return '';
  return `<span class="perm-finder" ${ok?'hidden':''}>Not in the list? Click + in System Settings, then drag Marsmelo from the Finder window that opens (or pick it from Applications). <button type="button" class="perm-finder-link" data-perm-reveal>Show Marsmelo in Finder</button></span>`;
}
function micHelp(){
  if(OB.mic==='denied'||(OB.mic==='notDetermined'&&OB.micAsked))return 'Microphone is switched off for Marsmelo. If Marsmelo is not in the list, quit Marsmelo and open it again, or tell us: this is a bug.';
  if(OB.mic==='restricted')return 'This Mac restricts microphone access.';
  return 'Allow microphone access when macOS asks.';
}
function autoLabel(ok){
  const a=OB.auto;
  if(ok)return `Granted · ${a.granted} app${a.granted===1?'':'s'}`;
  if(a.done&&a.denied.length)return `Off for ${a.denied.slice(0,2).join(', ')}${a.denied.length>2?` +${a.denied.length-2}`:''}`;
  return 'Not granted';
}
function autoHelp(){
  const a=OB.auto;
  if(a.done&&a.denied.length)return `Switched off for ${a.denied.join(', ')}. Turn them on in System Settings → Privacy & Security → Automation → Marsmelo.`;
  if(a.done&&a.pending.length)return `${a.pending.join(', ')} did not answer in time. Click Grant to ask again.`;
  return 'macOS asks once for each app you have. Marsmelo opens each one for a moment to ask, then closes the ones it opened.';
}
function permRow(title,sub,key){
  const ok=permissions()[key];
  const plain=key==='mic'||key==='automation';
  return `<div class="row ob-perm" data-perm="${key}" ${key==='mic'?`title="${A().esc(OB.mic)}"`:''}>
    <div class="lbl"><b>${title}</b><small>${sub}</small><small class="ob-perm-help" ${ok?'hidden':''}>${key==='mic'?micHelp():key==='automation'?autoHelp():'Respond to the macOS prompt. If Settings does not open, click Grant again.'}${plain?'':finderHelp(ok)}</small></div>
    <span class="badge ob-status" aria-live="polite">${key==='automation'?autoLabel(ok):ok?'Granted':'Not granted'}</span>
    <button class="btn sm" data-ob="grant" data-k="${key}" aria-label="Grant ${title}" ${ok?'hidden':''}>Grant</button>
  </div>`;
}

function stepHtml(){
  const {S,esc}=A();
  switch(STEPS[OB.step]){
    case 'welcome':return `<div class="ob"><img class="ob-logo" src="logo.png" alt=""><h3 id="ob-title">Welcome to Marsmelo</h3><p>Tell Marsmelo what you want done, and it clicks, types and works in your apps for you.</p></div>`;
    case 'perms':return `<div class="ob"><h3 id="ob-title">Allow permissions</h3><p>Grant access in System Settings → Privacy &amp; Security. You can try practice mode without any permissions.</p>
      <p class="ob-note"><button class="btn sm primary" data-ob="grant-all" ${OB.granting?'disabled':''}>Allow everything</button> Asks for all of these now, so nothing pops up in the middle of a task. Accessibility and Screen Recording still need their switch turned on in System Settings. macOS may ask you to restart Marsmelo.</p>
      <div class="card rows ob-perms">
        ${permRow('Accessibility','Needed to click and type in your apps.','accessibility')}
        ${permRow('Screen Recording','Optional · for screenshots when apps can’t be read directly.','screen')}
        ${permRow('Microphone and speech','Optional · for voice input. Speech is turned into text on this Mac.','mic')}
        ${window.MMPlat&&MMPlat.win?'':permRow('Control other apps','Optional · lets Marsmelo use Mail, Safari, Music and more without stopping to ask later.','automation')}
      </div></div>`;
    case 'connect':return `<div class="ob"><h3 id="ob-title">Connect a model</h3>
      <div class="plans" role="radiogroup" aria-label="How Marsmelo gets its models">
        <div class="plan on" role="radio" aria-checked="true"><b>Use your own key</b><small>Free. Paste a key from OpenRouter, OpenAI or Gemini, or use a model on your own computer. You pay the provider directly.</small></div>
        <div class="plan soon" role="radio" aria-checked="false" aria-disabled="true" title="Coming soon"><b>Marsmelo Plus <span class="badge">Coming soon</span></b><small>One subscription with the models included. No keys to set up.</small></div>
      </div>
      <p>We recommend OpenRouter. <a class="ob-link" href="https://openrouter.ai/keys" data-ob="key-link">Get a key</a> and paste it below, or try practice mode for free.</p>
      <div class="card pad cm cm-ob" id="ob-cm"></div>
      <div class="ob-fit" id="ob-fit" hidden></div>
      <p class="ob-note" id="ob-connected" aria-live="polite">${OB.connected?'Model connected. You can continue.':'Connect, then select Save and use to finish setting up your key.'}</p></div>`;
    case 'try':{
      const practice=OB.choice==='practice'||S.settings.practice;
      const needsAccess=STEPS.includes('perms')&&!permissions().accessibility;
      return `<div class="ob"><h3 id="ob-title">Try it</h3><p>${OB.choice==='practice'?'Practice mode is ready. Your first tasks use a pretend Mail window and work offline.':practice?'Practice mode is on. Tasks use a pretend Mail window.':needsAccess?'Grant Accessibility before asking Marsmelo to work in your apps.':'You’re ready to ask Marsmelo for help.'}</p>
        <div class="ob-tip"><span class="ob-key">${esc(kbd(S.settings.hotkey))}</span><div><b>Ask from anywhere</b><small>Press the shortcut, type your request, then press Return.</small></div></div>
        <p class="ob-note">${practice?'Try either of these asks.':'Turn on Practice mode on the Home screen to try these asks safely.'}</p>
        <div class="card rows ob-examples"><div class="row">Click New Message</div><div class="row">Click New Message, then type hello</div></div></div>`;
    }
  }
}

function render(){
  const {modal}=A();
  clearInterval(OB.poll);
  const id=STEPS[OB.step],last=id==='try';
  const dots=`<div class="dots" aria-label="Step ${OB.step+1} of ${STEPS.length}">${STEPS.map((_,i)=>`<i class="${i===OB.step?'on':''}"></i>`).join('')}</div>`;
  const foot=`${dots}<span class="sp"></span>${OB.step>0?'<button class="btn ghost" data-ob="back">Back</button>':''}
    ${id==='connect'?'<button class="btn" data-ob="practice">Skip: try practice mode first</button>':''}
    <button class="btn primary" data-ob="${last?'finish':'next'}" ${id==='connect'&&!OB.connected?'disabled':''}>${last?'Start using Marsmelo':'Continue'}</button>`;
  const inner=`<div class="modal-b">${stepHtml()}</div><div class="modal-f">${foot}</div>`;
  let ex=document.querySelector('#modal-root .modal.ob-m');
  if(ex)ex.innerHTML=inner;else{modal(inner,'ob-m wide');ex=document.querySelector('.ob-m');}
  ex.setAttribute('role','dialog');ex.setAttribute('aria-modal','true');ex.setAttribute('aria-labelledby','ob-title');
  if(id==='connect'){
    const {S,cmCtx,updateFoot}=A(),root=document.getElementById('ob-cm');
    root.classList.toggle('ob-unconnected',!OB.connected);
    OB.cm={...cmCtx(),saved:o=>{
      if(o&&o.settings)S.settings=o.settings;
      if(S.st&&o)S.st.has_key=!!o.has_key;
      OB.connected=true;updateFoot();
      if(active('connect')){
        OB.choice='connected';
        root.classList.remove('ob-unconnected');
        document.getElementById('ob-connected').textContent='Model connected. You can continue.';
        ex.querySelector('[data-ob="next"]').disabled=false;
      }
    }};
    MMConnect.mount(root,OB.cm);
    A().inv('local_fit').then(f=>{
      const box=document.getElementById('ob-fit');if(!box||!f||f===A().ERR||f.verdict==='not_for_this')return;
      const {esc}=A();
      box.innerHTML=`<div><b>${esc(f.headline)}</b><small>${esc(f.name)}, ${f.disk_gb} GB. ${esc(f.speed)} on this ${esc(f.chip)}. Free, private, no key.</small></div><button class="btn sm" data-ob="local">Set it up</button>`;
      box.hidden=false;
    });
    (root.querySelector('#cm-key, #cm-url')||ex.querySelector('[data-ob="practice"]')).focus();
  }else{
    ex.querySelector('[data-ob="next"], [data-ob="finish"]').focus();
  }
  if(id==='perms'){
    readPerms();
    OB.poll=setInterval(readPerms,2000);
  }
}

function paintPerms(){
  const states=permissions();
  document.querySelectorAll('.ob-perm').forEach(row=>{
    const ok=states[row.dataset.perm];
    const status=row.querySelector('.ob-status'),label=ok?'Granted':'Not granted';
    if(status.textContent!==label)status.textContent=label;
    const btn=row.querySelector('[data-ob="grant"]'),help=row.querySelector('.ob-perm-help');
    btn.hidden=ok;btn.disabled=OB.granting;
    help.hidden=ok;
    if(row.dataset.perm==='mic'){
      row.title=OB.mic;
      help.textContent=micHelp();
    }else if(row.dataset.perm==='automation'){
      const label=autoLabel(ok);
      if(status.textContent!==label)status.textContent=label;
      help.textContent=autoHelp();
    }else{
      row.querySelector('.perm-finder').hidden=ok;
    }
  });
}

async function grant(k){
  if(OB.granting)return;
  const {inv}=A();
  OB.granting=true;
  paintPerms();
  try{
    await OB.checking;
    if(k==='automation'){
      const r=await inv('automation_permissions',{request:true});
      setAuto(r);
      if(active('perms'))paintPerms();
      // Something was answered "Don't Allow": the only way back is the Automation page in System Settings.
      if(OB.auto.denied.length)await inv('open_privacy',{pane:'automation'});
      return;
    }
    if(k==='mic'){
      OB.micAsked=true;
      OB.mic=(await MMPerm.refresh(true)).mic;
      if(active('perms'))paintPerms();
      if(OB.mic==='authorized')return;
    }
    await inv('open_privacy',{pane:k});
  }finally{
    OB.granting=false;
    if(active('perms'))paintPerms();
  }
  await readPerms();
}

function setAuto(r){
  const apps=(r&&r.apps)||[];
  const granted=apps.filter(a=>a.state==='authorized');
  const denied=apps.filter(a=>a.state==='denied').map(a=>a.name);
  const pending=apps.filter(a=>!['authorized','denied'].includes(a.state)).map(a=>a.name);
  OB.auto={done:true,ok:apps.length>0&&!denied.length&&!pending.length,granted:granted.length,total:apps.length,denied,pending};
  try{if(OB.auto.ok)localStorage.setItem('mm-auto-ok',String(granted.length));}catch(e){}
}

/* Everything in one go: the easy ones first, the two that need a switch in System Settings last. */
async function grantAll(){
  if(OB.granting)return;
  for(const k of ['mic','automation','screen','accessibility']){
    if(!active('perms')||OB.finishing)return;
    if(k==='automation'&&window.MMPlat&&MMPlat.win)continue;
    if(permissions()[k])continue;
    await grant(k);
  }
}

async function finish(){
  if(OB.finishing)return;
  OB.finishing=true;
  const {S,inv,ERR,closeModal,refreshState,renderMain,$}=A();
  const settings={...S.settings,onboarded:true};
  if(OB.choice==='practice'){settings.provider='demo';settings.practice=true;}
  const btn=document.querySelector('[data-ob="finish"]');btn.disabled=true;
  const r=await inv('save_settings',{settings});
  if(r===ERR){OB.finishing=false;btn.disabled=false;return;}
  S.settings=settings;
  clearInterval(OB.poll);MMConnect.reset();
  closeModal();document.getElementById('app').inert=false;
  await refreshState();await renderMain();$('#cin')?.focus();
}

window.addEventListener('focus',readPerms);
document.addEventListener('click',async e=>{
  if(e.target.closest('[data-perm-reveal]')){await A().inv('reveal_app');return;}
  const el=e.target.closest('[data-ob]');if(!el||!active(STEPS[OB.step])||OB.finishing)return;
  switch(el.dataset.ob){
    case 'next':if(active('connect')){if(!OB.connected)return;OB.choice='connected';}OB.step++;render();break;
    case 'back':OB.step--;render();break;
    case 'finish':await finish();break;
    case 'grant':await grant(el.dataset.k);break;
    case 'grant-all':await grantAll();break;
    case 'key-link':e.preventDefault();await A().inv('open_openrouter_keys');break;
    case 'local':{const c=document.getElementById('ob-cm');c.classList.remove('ob-unconnected');c.classList.add('lm');document.getElementById('ob-fit').hidden=true;MMLocal.mount(c,OB.cm);break;}
    case 'practice':OB.choice='practice';OB.step++;render();break;
  }
});

window.MMOnboarding={open,render,steps:STEPS,finderHelp,goto:i=>{if(Number.isInteger(i)&&i>=0&&i<STEPS.length){OB.step=i;render();}}};
})();
