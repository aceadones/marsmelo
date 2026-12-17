/* Updates: the sidebar pill, the update sheet, and the one-time "What's new" card.
   Self-contained: talks to the backend with update_status / update_skip / update_apply /
   update_launched and listens for update-status, update-progress and update-open. */
(()=>{
'use strict';
const T=window.__TAURI__;if(!T)return;
const inv=(c,a)=>T.core.invoke(c,a);
const $=(s,r=document)=>r.querySelector(s);
const esc=MMEsc.esc; /* shared helper: esc.js */
const errText=e=>typeof e==='string'?e:(e&&e.message)||JSON.stringify(e);

let status=null,phase=null,busy=false,root=null;

function toast(msg,err){
  const box=$('#toasts');if(!box)return;
  const t=document.createElement('div');t.className='toast'+(err?' err':'');
  const sp=document.createElement('span');sp.textContent=msg;t.appendChild(sp);box.appendChild(t);
  setTimeout(()=>{t.classList.add('out');setTimeout(()=>t.remove(),300);},err?5000:2600);
}

/* ---------- safe markdown ----------
   Release notes are untrusted text. Everything is HTML-escaped first, then a small set of
   markdown shapes is turned into fixed tags. No raw HTML survives, links are never clickable
   (they show their text), and nothing is ever passed to innerHTML unescaped. */
function inline(s){
  s=esc(s);
  s=s.replace(/(?:`|&#96;)((?:(?!&#96;|`).)+?)(?:`|&#96;)/g,'<code>$1</code>'); /* esc() turns a backtick into &#96;, so match both */
  s=s.replace(/\*\*([^*]+)\*\*/g,'<b>$1</b>');
  s=s.replace(/\[([^\]]+)\]\((?:[^()]|\([^)]*\))*\)/g,'<span class="md-link">$1</span>');
  s=s.replace(/(^|[\s(])https?:\/\/[^\s<)]+/g,'$1<span class="md-link">link</span>');
  return s;
}
function renderMarkdown(md){
  const lines=String(md||'').replace(/\r\n?/g,'\n').split('\n');
  let out='',list=null,para=[],code=null;
  const flushP=()=>{if(para.length){out+='<p>'+inline(para.join(' '))+'</p>';para=[];}};
  const flushL=()=>{if(list){out+=`</${list}>`;list=null;}};
  for(const raw of lines){
    if(/^```/.test(raw)){
      if(code===null){flushP();flushL();code=[];}else{out+='<pre>'+esc(code.join('\n'))+'</pre>';code=null;}
      continue;
    }
    if(code!==null){code.push(raw);continue;}
    const line=raw.trimEnd();
    let m;
    if(!line.trim()){flushP();flushL();continue;}
    if((m=/^(#{1,6})\s+(.*)$/.exec(line))){flushP();flushL();const n=Math.min(4,m[1].length+1);out+=`<h${n}>${inline(m[2])}</h${n}>`;continue;}
    if((m=/^\s*[-*+]\s+(.*)$/.exec(line))){flushP();if(list!=='ul'){flushL();out+='<ul>';list='ul';}out+='<li>'+inline(m[1])+'</li>';continue;}
    if((m=/^\s*\d+[.)]\s+(.*)$/.exec(line))){flushP();if(list!=='ol'){flushL();out+='<ol>';list='ol';}out+='<li>'+inline(m[1])+'</li>';continue;}
    flushL();para.push(line.trim());
  }
  if(code!==null)out+='<pre>'+esc(code.join('\n'))+'</pre>';
  flushP();flushL();
  return out||'<p class="muted">No release notes were written for this version.</p>';
}

/* ---------- pill ---------- */
const arrow='<svg class="i" viewBox="0 0 16 16"><path d="M8 13V3M3.5 7.5 8 3l4.5 4.5"/></svg>';
function ensurePill(){
  if($('#upd-pill'))return;
  const side=$('.sidebar .side-foot');if(!side)return;
  const p=document.createElement('button');p.id='upd-pill';p.className='upd-pill';p.hidden=true;p.type='button';
  p.addEventListener('click',()=>openSheet());
  side.parentNode.insertBefore(p,side);
  // When the sidebar is hidden the same pill is shown in the title bar.
  const top=$('.main-top #top-right');
  if(top){const q=p.cloneNode(false);q.id='upd-pill-top';q.className='upd-pill top';q.addEventListener('click',()=>openSheet());top.parentNode.insertBefore(q,top);}
}
function paintPill(){
  ensurePill();
  const show=!!(status&&status.update_available&&!status.skipped&&status.latest);
  for(const id of ['upd-pill','upd-pill-top']){
    const p=$('#'+id);if(!p)continue;p.hidden=!show;
    if(show)p.innerHTML=`<span class="upd-dot"></span>${status.latest.prerelease?'Update':'Update available'} · v${esc(status.latest.version)}${status.latest.prerelease?'<span class="upd-tag">Beta</span>':''}`;
  }
}

/* ---------- sheet ---------- */
function close(){if(busy)return;if(root){root.remove();root=null;}}
function sheet(inner){
  if(!root){root=document.createElement('div');root.className='scrim upd-scrim';document.body.appendChild(root);
    root.addEventListener('click',e=>{if(e.target===root)close();});}
  root.innerHTML=`<div class="modal wide upd-modal" role="dialog">${inner}</div>`;
  return root.firstElementChild;
}
function fmtDate(s){const d=new Date(s);return isNaN(d)?'':d.toLocaleDateString([],{month:'long',day:'numeric',year:'numeric'});}

function paintSheet(){
  if(!root)return;
  const s=status,r=s&&s.latest;
  if(!r||!s.update_available){
    const off=s&&s.offline;
    sheet(`<div class="modal-h">${off?'Could not check for updates':'You are up to date'}</div>
      <div class="modal-b"><p>${off?'GitHub could not be reached. Marsmelo will try again later.':`Marsmelo ${esc(s?s.current:'')} is the latest ${s&&s.channel==='beta'?'beta':'stable'} version.`}</p>${s&&s.note?`<p class="upd-note">${esc(s.note)}</p>`:''}</div>
      <div class="modal-f"><span class="sp"></span><button class="btn primary" id="u-close">OK</button></div>`);
    $('#u-close').onclick=close;return;
  }
  const running=phase!==null;
  const m=sheet(`<div class="modal-h">Marsmelo ${esc(r.version)} is available${r.prerelease?' <span class="upd-tag">Beta</span>':''}</div>
    <div class="upd-sub">You have ${esc(s.current)}${r.published_at?' · released '+esc(fmtDate(r.published_at)):''}</div>
    <div class="modal-b upd-notes md">${renderMarkdown(r.body)}</div>
    <div class="upd-prog" id="u-prog" ${running?'':'hidden'}>
      <div class="upd-steps" id="u-steps"></div>
      <div class="upd-bar"><i id="u-bar"></i></div>
      <div class="upd-msg" id="u-msg"></div>
    </div>
    <div class="modal-f">
      <button class="btn ghost" id="u-skip" ${running?'disabled':''}>Skip this version</button><span class="sp"></span>
      <button class="btn" id="u-later" ${running?'disabled':''}>Later</button>
      <button class="btn primary" id="u-go" ${running?'disabled':''}>Update now</button>
    </div>`);
  $('#u-later',m).onclick=close;
  $('#u-skip',m).onclick=async()=>{await inv('update_skip',{version:r.version}).catch(()=>{});toast('Skipped v'+r.version+'. You will hear about the next one.');close();};
  $('#u-go',m).onclick=go;
  paintProgress();
}

const STEPS=[['downloading','Downloading'],['verifying','Verifying'],['installing','Installing'],['relaunching','Relaunching']];
function paintProgress(msg,isErr){
  const steps=$('#u-steps');if(!steps)return;
  const cur=STEPS.findIndex(s=>phase&&s[0]===phase.phase);
  steps.innerHTML=STEPS.map((s,i)=>`<span class="${i<cur?'done':i===cur?'on':''}">${i<cur?'✓ ':''}${s[1]}</span>`).join('');
  let pct=0;
  if(phase&&phase.phase==='downloading')pct=phase.total>0?Math.min(100,phase.done*100/phase.total):4;
  else if(cur>0)pct=100;
  $('#u-bar').style.width=pct+'%';
  const mb=n=>(n/1048576).toFixed(1);
  $('#u-msg').className='upd-msg'+(isErr?' err':'');
  $('#u-msg').textContent=msg||(phase&&phase.phase==='downloading'&&phase.total?`${mb(phase.done)} of ${mb(phase.total)} MB`:phase?'':'');
  $('#u-prog').hidden=!phase&&!msg;
}

async function go(){
  if(busy)return;
  busy=true;phase={phase:'downloading',done:0,total:0};
  for(const id of ['u-go','u-later','u-skip']){const b=$('#'+id);if(b)b.disabled=true;}
  paintProgress();
  try{await inv('update_apply');}   // returns only if relaunching did not exit us
  catch(e){
    busy=false;phase=null;paintSheet();paintProgress(errText(e),true);
    const g=$('#u-go');if(g)g.textContent='Try again';
    $('#u-prog').hidden=false;
  }
}

/* ---------- what's new ---------- */
function showWhatsNew(card){
  const m=sheet(`<div class="modal-h">What’s new in v${esc(card.version)}</div>
    <div class="upd-sub">Marsmelo updated and restarted. Nothing else changed on your Mac.</div>
    <div class="modal-b upd-notes md">${renderMarkdown(card.notes)}</div>
    <div class="modal-f"><span class="sp"></span><button class="btn primary" id="u-ok">Got it</button></div>`);
  $('#u-ok',m).onclick=close;
}

/* ---------- public ---------- */
async function openSheet(checkNow){
  if(checkNow){
    try{status=await inv('update_status',{check:true});}catch(e){toast(errText(e),true);return;}
    paintPill();
  }
  sheet('<div class="modal-b">Checking…</div>');
  if(!status)try{status=await inv('update_status',{check:false});}catch(_){}
  paintSheet();
}

async function init(){
  ensurePill();
  try{status=await inv('update_status',{check:false});paintPill();}catch(_){}
  try{const card=await inv('update_launched');if(card&&card.version){toast('Updated to v'+card.version);showWhatsNew(card);}}catch(_){}
  T.event.listen('update-status',e=>{status=e.payload;paintPill();if(root&&!busy)paintSheet();});
  T.event.listen('update-progress',e=>{phase=e.payload;paintProgress();});
  T.event.listen('update-open',()=>openSheet());
}
/* Ask GitHub again (after the channel changed) and repaint the pill. */
async function refresh(){try{status=await inv('update_status',{check:true});paintPill();if(root&&!busy)paintSheet();}catch(_){}return status;}
window.MMUpdate={openSheet,renderMarkdown,refresh};
if(document.readyState==='loading')document.addEventListener('DOMContentLoaded',init);else init();
})();
