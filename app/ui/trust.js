/* Control and trust: Apps (per-app rules), Privacy (what leaves your Mac), budget in Usage,
   custom-instructions counter and Reset memory. Plain app-window style (grayscale). */
(()=>{
'use strict';
const X=window.MMX;if(!X)return;
const {S,esc,ic,inv,ERR,toast,modal,closeModal,money,ago,sw,row,setSetting}=X;
const {listen}=window.__TAURI__.event;
const $=(s,r=document)=>r.querySelector(s);
const LEVELS=[['allowed','Allowed'],['ask','Ask first'],['never','Never']];
const T={rules:[],q:'',apps:null};

/* ---------- Apps ---------- */
const levelSeg=(key,cur)=>`<div class="seg" data-rule="${esc(key)}">${LEVELS.map(([v,l])=>`<button data-act="tr-level" data-key="${esc(key)}" data-v="${v}" class="${cur===v?'on':''}">${l}</button>`).join('')}</div>`;
const ruleRow=r=>`<div class="item tr-rule"><div class="body"><div class="tt">${esc(r.label||r.key)}${r.is_default?'<span class="badge tr-def">Default</span>':''}</div><div class="ss">${r.kind==='site'?'Website · ':''}${esc(r.key)}</div></div>${levelSeg(r.key,r.level)}<button class="icon-btn" data-act="tr-del" data-key="${esc(r.key)}" title="Remove">${ic('x')}</button></div>`;
function rulesBody(){
  const q=T.q.trim().toLowerCase();
  const ok=r=>!q||(r.label+' '+r.key).toLowerCase().includes(q);
  const apps=T.rules.filter(r=>r.kind==='app'&&ok(r)),sites=T.rules.filter(r=>r.kind==='site'&&ok(r));
  const list=(t,l,empty)=>`<h2>${t}</h2><div class="card">${l.length?l.map(ruleRow).join(''):`<div class="empty"><b>${empty}</b></div>`}</div>`;
  return list('Apps',apps,q?'No matching apps':'No app rules')+list('Websites',sites,q?'No matching websites':'No website rules');
}
async function pApps(){
  const r=await inv('rules_list');if(r===ERR)return '';
  T.rules=r;
  return `<div class="page"><div class="tr-head"><h1 style="flex:1">Apps</h1><button class="btn sm" data-act="tr-add-app">${ic('plus')}Add app</button><button class="btn sm" data-act="tr-add-site">${ic('plus')}Add website</button></div>
  <p class="sub">Decide where Marsmelo may work. <b>Ask first</b> shows the countdown before it acts; <b>Never</b> stops the step and tells you why. Website rules apply while a matching page is in front.</p>
  <div class="card pad tr-lock">${ic('shield')}<div><b>Always off limits</b><small>Password fields and macOS permission or password prompts are never touched, whatever the rules say. Only you answer those.</small></div></div>
  <div class="tr-search"><span>${ic('search')}</span><input class="input" id="tr-q" placeholder="Search apps and websites" value="${esc(T.q)}" autocomplete="off"></div>
  <div id="tr-list">${rulesBody()}</div>
  <div style="margin-top:22px"><button class="btn sm" data-act="tr-reset-rules">${ic('refresh')}Reset to defaults</button></div></div>`;
}
const repaintRules=()=>{const l=$('#tr-list');if(l)l.innerHTML=rulesBody();};
async function reloadRules(){const r=await inv('rules_list');if(r!==ERR){T.rules=r;repaintRules();}}
async function setRule(key,kind,level,label){const r=await inv('rules_set',{key,kind,level,label:label||null});if(r!==ERR)await reloadRules();return r!==ERR;}

async function openAddApp(){
  const m=modal(`<div class="modal-h">Add an app</div><div class="modal-b" style="padding-bottom:6px"><input class="input" id="tr-aq" placeholder="Search installed apps…" autocomplete="off"><div class="model-list" id="tr-al"><div class="empty">Loading…</div></div></div><div class="modal-f"><span style="color:var(--text-3);font-size:12px">New apps start as “Ask first”.</span><span class="sp"></span><button class="btn" data-act="close-modal">Close</button></div>`,'wide');
  if(!T.apps){const a=await inv('installed_apps');T.apps=a===ERR?[]:a;}
  const have=new Set(T.rules.map(r=>r.key.toLowerCase()));
  const paint=q=>{const box=$('#tr-al');if(!box)return;q=(q||'').toLowerCase();
    const l=T.apps.filter(a=>!have.has(a.bundle.toLowerCase())&&(!q||(a.name+' '+a.bundle).toLowerCase().includes(q))).slice(0,120);
    box.innerHTML=l.length?l.map(a=>`<div class="model-row" data-act="tr-pick-app" data-bundle="${esc(a.bundle)}" data-name="${esc(a.name)}"><div class="nm"><b>${esc(a.name)}</b><small>${esc(a.bundle)}</small></div></div>`).join(''):'<div class="empty"><b>No matches</b></div>';};
  paint('');const q=$('#tr-aq');q.addEventListener('input',()=>paint(q.value));q.focus();
}
function openAddSite(){
  modal(`<div class="modal-h">Add a website</div><div class="modal-b"><p style="color:var(--text-2);margin-bottom:12px">A domain covers its subdomains: <span class="mono">chase.com</span> also covers <span class="mono">secure.chase.com</span>. Use <span class="mono">*.example.com</span> for subdomains only.</p><input class="input" id="tr-site" placeholder="example.com" autocomplete="off"><div style="margin-top:14px">${'<div class="seg" id="tr-site-lvl">'+LEVELS.map(([v,l])=>`<button data-v="${v}" class="${v==='ask'?'on':''}">${l}</button>`).join('')+'</div>'}</div></div><div class="modal-f"><span class="sp"></span><button class="btn ghost" data-act="close-modal">Cancel</button><button class="btn primary" data-act="tr-save-site">Add</button></div>`);
  const s=$('#tr-site');s&&s.focus();
}

/* ---------- Privacy ---------- */
const kindName={text:'Text',ax_tree:'Screen contents',screenshot:'Screenshot'};
const kb=n=>n>=1048576?(n/1048576).toFixed(1)+' MB':n>=1024?(n/1024).toFixed(1)+' KB':n+' B';
const kindChips=ks=>(ks||[]).map(k=>`<span class="chip">${esc(kindName[k]||k)}</span>`).join('')||'<span class="tr-none">Nothing</span>';
function runRows(runs){
  if(!runs.length)return `<div class="empty">${ic('eye')}<b>No runs yet</b>Each task will list what it sent to a model.</div>`;
  return runs.map(r=>`<div class="tr-run"><div class="tr-run-h" data-act="tr-toggle" data-id="${r.run_id}"><div class="tt">${esc(r.task)}</div><div class="ss">${esc(ago(r.started_at))}</div><div class="tr-kinds">${r.requests?kindChips(r.kinds):'<span class="tr-none">Sent nothing (ran on this Mac)</span>'}</div><div class="tr-n">${r.requests?`${r.requests} request${r.requests===1?'':'s'}${r.bytes?' · '+kb(r.bytes):''}`:''}${r.blocked?`<span class="badge bad">${r.blocked} blocked</span>`:''}</div></div>
    <div class="tr-det" id="tr-det-${r.run_id}" hidden>${(r.details||[]).map(d=>`<div class="tr-req"><span>${esc(new Date(d.ts*1000).toLocaleTimeString([],{hour:'numeric',minute:'2-digit',second:'2-digit'}))}</span><span>${esc(d.provider)} · ${esc((d.model||'').replace(/^.*\//,''))}</span><span class="${d.local?'tr-local':''}">${esc(d.host||'—')}${d.local?' (this Mac)':''}</span><span>${(d.kinds||'').split(',').filter(Boolean).map(k=>esc(kindName[k]||k)).join(', ')}</span><span class="n">${kb(d.bytes)}</span>${d.blocked?'<span class="badge bad">Blocked</span>':''}</div>`).join('')||'<div class="tr-none" style="padding:10px 18px">No requests.</div>'}</div></div>`).join('');
}
async function pPrivacy(){
  const [r,st]=await Promise.all([inv('privacy_report'),X.refreshState()]);if(r===ERR)return '';
  const s=S.settings;
  const ep=r.endpoint||{};
  const where=ep.offline?'Nothing leaves this Mac: you are using the offline demo.':ep.local?`Requests go to ${esc(ep.provider)} on this Mac.`:`Requests go to ${esc(ep.provider)} (${esc(ep.host)}).`;
  return `<div class="page"><h1>Privacy</h1><p class="sub">Exactly what Marsmelo sends to a model, per task. Only the kind and size are kept here, never the content.</p>
  <div class="card pad tr-lock">${ic('eye')}<div><b>Watch reads on this Mac only</b><small>Watching an app for “tell me when it’s done” never calls a model and never sends a screenshot. It reads the window text through Accessibility, keeps it in memory, and shows only the one line that matched.</small></div></div>
  <h2>Where it goes</h2><div class="card rows">
    ${row('Local only','Only allow models running on this Mac (Ollama, LM Studio). Anything else is blocked with a clear message, and delegating to cloud agents is off.',sw('local_only',!!s.local_only))}
    ${row('Current model',where,'')}
  </div>
  ${s.local_only&&!ep.local&&!ep.offline?`<div class="card pad tr-warn">${ic('shield')}<div><b>Blocked right now</b><small>Local only is on, but your model is not on this Mac. Tasks will stop before sending anything. Connect Ollama or LM Studio in Settings, or turn Local only off.</small></div></div>`:''}
  <div class="tr-head" style="margin-top:30px"><h2 style="flex:1;margin:0">Recent runs</h2><button class="btn sm" data-act="tr-clear-log">Clear log</button></div>
  <div class="card tr-runs">${runRows(r.runs||[])}</div></div>`;
}

/* ---------- Usage budget ---------- */
function paintBudget(b){
  const slot=$('#budget-slot');if(!slot)return;
  const cap=b.cap_usd||0,pct=Math.min(100,b.percent||0);
  const state=!cap?'No daily limit set.':b.paused?'Paused at the limit.':b.continued?'Over the limit: continuing for today.':`${Math.round(b.percent)}% used today.`;
  slot.innerHTML=`<h2>Daily budget</h2><div class="card pad tr-budget">
    <div class="tr-b-top"><div><b>${cap?money(b.spent_usd)+' of '+money(cap):money(b.spent_usd)+' today'}</b><small>${state}</small></div>
    <label class="tr-cap">Limit $<input class="input" id="tr-cap" type="number" min="0" step="0.5" value="${cap||''}" placeholder="Off"></label></div>
    ${cap?`<div class="tr-meter ${b.paused?'over':''}"><div class="bar-track"><i style="width:${pct}%"></i></div><span style="left:50%"></span><span style="left:80%"></span><em style="left:50%">50%</em><em style="left:80%">80%</em><em style="left:100%">100%</em></div>`:''}
    <div class="tr-b-foot"><small>You get a notice at 50%, 80% and 100%. At 100% tasks pause until you continue.</small>${b.paused?'<button class="btn sm primary" data-act="tr-continue">Continue anyway</button>':''}</div></div>`;
}
async function loadBudget(){const b=await inv('budget_status');if(b!==ERR)paintBudget(b);}
X.AFTER.usage=()=>{loadBudget();};

/* ---------- Delete all data ---------- */
const confirmsDelete=value=>value.trim().toLowerCase()==='delete';
function openResetAll(){
  const m=modal(`<div class="modal-h">Delete all your Marsmelo data?</div>
  <div class="modal-b tr-reset-body">
    <ul><li>Chats, memories, routines, schedules and watches</li><li>Settings, instructions, skills, usage history and logs</li><li>Saved API keys, tokens, phone pairing, app browser data and caches</li></ul>
    <p>The app, marsmelo command and macOS permissions in System Settings stay.</p>
    <p><b>This cannot be undone.</b></p>
    <label for="tr-reset-confirm">Type delete to confirm</label>
    <input class="input" id="tr-reset-confirm" autocomplete="off" spellcheck="false" autocapitalize="off">
  </div><div class="modal-f"><span class="sp"></span><button class="btn ghost" data-act="close-modal">Cancel</button><button class="btn tr-delete" data-act="tr-reset-all-go" disabled>Delete everything</button></div>`);
  const field=$('#tr-reset-confirm',m),button=$('[data-act="tr-reset-all-go"]',m);
  field.addEventListener('input',()=>{button.disabled=!confirmsDelete(field.value);});
  field.addEventListener('keydown',e=>{
    if(e.key==='Enter'){e.preventDefault();if(!button.disabled&&confirmsDelete(field.value))button.click();}
  });
  field.focus();
}
async function resetAll(button){
  const field=$('#tr-reset-confirm');
  if(!field||button.disabled||!confirmsDelete(field.value))return;
  button.disabled=true;field.disabled=true;
  const r=await inv('reset_everything',{confirm:field.value});
  if(r===ERR){field.disabled=false;button.disabled=!confirmsDelete(field.value);return;}
  closeModal();toast('Deleted. Restarting…');
}

/* ---------- register ---------- */
function register(id,title,icon,fn,after,beforeId){
  X.pages[id]=fn;X.TITLES[id]=title;if(after)X.AFTER[id]=after;
  const at=X.PAGES.findIndex(p=>p[0]===beforeId);
  X.PAGES.splice(at<0?X.PAGES.length:at,0,[id,title,icon]);
}
register('apps','Apps','hand',pApps,()=>{},'bots');
register('privacy','Privacy','shield',pPrivacy,()=>{},'bots');
X.renderNav();

/* ---------- events ---------- */
document.addEventListener('input',e=>{
  if(e.target.id==='tr-q'){T.q=e.target.value;repaintRules();}
  if(e.target.matches&&e.target.matches('[data-s="custom_instructions"]')){const c=$('#ins-count');if(c)c.textContent=e.target.value.length+' / 2000';}
});
document.addEventListener('change',async e=>{
  if(e.target.id==='tr-cap'){const v=Math.max(0,parseFloat(e.target.value)||0);S.settings.daily_cap_usd=v;
    const r=await inv('save_settings',{settings:S.settings});if(r!==ERR){toast(v?'Daily limit set':'Daily limit off');loadBudget();}}
});
document.addEventListener('click',async e=>{
  const el=e.target.closest('[data-act]');if(!el||!el.dataset.act.startsWith('tr-'))return;
  const a=el.dataset.act,d=el.dataset;
  if(a==='tr-level'){const r=T.rules.find(x=>x.key===d.key);if(r)await setRule(r.key,r.kind,d.v,r.label);}
  else if(a==='tr-del'){const r=await inv('rules_delete',{key:d.key});if(r!==ERR)reloadRules();}
  else if(a==='tr-add-app')openAddApp();
  else if(a==='tr-add-site')openAddSite();
  else if(a==='tr-pick-app'){closeModal();if(await setRule(d.bundle,'app','ask',d.name))toast(d.name+' set to Ask first');}
  else if(a==='tr-save-site'){const v=($('#tr-site')||{}).value||'';if(!v.trim()){toast('Type a website','err');return;}
    const lvl=($('#tr-site-lvl .on')||{dataset:{v:'ask'}}).dataset.v;closeModal();await setRule(v.trim(),'site',lvl,v.trim());}
  else if(a==='tr-reset-rules'){
    const m=modal(`<div class="modal-h">Reset to defaults?</div><div class="modal-b"><p style="color:var(--text-2)">This removes the rules you added or changed and brings back the starting list: banking sites, password managers, System Settings and Terminal set to Ask first.</p></div><div class="modal-f"><span class="sp"></span><button class="btn ghost" data-act="close-modal">Cancel</button><button class="btn primary" data-act="tr-reset-rules-go">Reset</button></div>`);}
  else if(a==='tr-reset-rules-go'){closeModal();const r=await inv('rules_reset');if(r!==ERR){toast('Rules reset');reloadRules();}}
  else if(a==='tr-toggle'){const det=$('#tr-det-'+d.id);if(det)det.hidden=!det.hidden;}
  else if(a==='tr-clear-log'){const r=await inv('privacy_clear');if(r!==ERR){toast('Log cleared');X.renderMain();}}
  else if(a==='tr-continue'){const b=await inv('budget_continue');if(b!==ERR){toast('Continuing for today');paintBudget(b);}}
  else if(a==='tr-reset-all')openResetAll();
  else if(a==='tr-reset-all-go')await resetAll(el);
  else if(a==='tr-reset-memory'){
    modal(`<div class="modal-h">Reset memory?</div><div class="modal-b"><p style="color:var(--text-2)">Marsmelo will forget everything it learned: facts and notes about you, and the routines it picked up. Your chats, instructions and settings stay. This cannot be undone.</p></div><div class="modal-f"><span class="sp"></span><button class="btn ghost" data-act="close-modal">Cancel</button><button class="btn primary" data-act="tr-reset-memory-go">Reset memory</button></div>`);}
  else if(a==='tr-reset-memory-go'){closeModal();const n=await inv('reset_memory');if(n!==ERR)toast(n?`Forgot ${n} item${n===1?'':'s'}`:'Memory was already empty');}
});
document.addEventListener('click',e=>{const b=e.target.closest('#tr-site-lvl button');if(b){$$('#tr-site-lvl button').forEach(x=>x.classList.toggle('on',x===b));}});
const $$=(s,r=document)=>[...r.querySelectorAll(s)];
listen('mm',ev=>{
  const p=ev.payload||{};
  if(p.type==='budget'){toast(p.message,p.paused?'err':undefined);if(S.page==='usage')loadBudget();}
  if(p.type==='blocked')toast(p.reason,'err');
});
})();
