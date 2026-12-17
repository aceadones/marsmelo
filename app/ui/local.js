/* "Local models": Ollama and LM Studio on this Mac. Shows what is running, what is installed, which models
   accept pictures and tools, and a one-click "Use this". Screen text and screenshots stay on the Mac and no key
   is needed. Loaded before app.js; app.js calls MMLocal.mount() in Settings. */
(()=>{
'use strict';
const esc=s=>String(s??'').replace(/[&<>"']/g,c=>({'&':'&amp;','<':'&lt;','>':'&gt;','"':'&quot;',"'":'&#39;'}[c]));
const errText=e=>typeof e==='string'?e:(e&&e.message)||JSON.stringify(e);
const gb=b=>b?(b/1e9).toFixed(b>=1e10?0:1)+' GB':'';
const nf=n=>{n=Number(n)||0;return n>=1e6?(n/1e6).toFixed(1).replace(/\.0$/,'')+'M':n>=1e3?Math.round(n/1e3)+'k':String(n);};
const st={busy:true,scan:null,error:'',url:'',using:''};
let ctx=null,root=null;

function mount(el,c){ctx=c;root=el;render();scan();}

async function scan(){
  st.busy=true;st.error='';render();
  try{st.scan=await ctx.raw('local_scan',{url:st.url.trim()||null});}
  catch(e){st.error=errText(e);}
  st.busy=false;render();
}

function isCurrent(api,model){
  const c=st.scan&&st.scan.current;
  return !!(c&&c.local&&String(c.base_url).replace(/\/$/,'')===String(api).replace(/\/$/,'')&&c.model===model);
}

function tags(m){
  const guess=m.basis==='guess'?' title="The server did not say; guessed from the name"':'';
  const t=(on,label)=>`<span class="badge ${on?'ok':''}"${guess}>${on?'✓ ':'No '}${label}${m.basis==='guess'?'?':''}</span>`;
  return t(m.vision,'pictures')+t(m.tools,'tools');
}

function serverRow(p,srv){
  if(srv)return `<div class="lm-srv ok"><span class="dot ok"></span><b>${esc(srv.label)}</b><span class="mono dim">${esc(srv.root_url.replace(/^https?:\/\//,''))}</span><span class="sp"></span><span class="dim">${srv.models.filter(m=>!m.embedding).length} model${srv.models.filter(m=>!m.embedding).length===1?'':'s'}${srv.version?' · v'+esc(srv.version):''}</span></div>`;
  return `<div class="lm-srv"><span class="dot"></span><b>${esc(p.label)}</b><span class="mono dim">${esc(p.root_url.replace(/^https?:\/\//,''))}</span><span class="sp"></span><span class="dim lm-why">${esc(p.error||'Not running')}</span></div>`;
}

function modelRow(srv,m,best){
  const cur=isCurrent(srv.api_url,m.id),isBest=best&&best.api_url===srv.api_url&&best.model===m.id;
  const warn=m.loaded_context&&m.loaded_context<8192?`<small class="warn">Loaded with only ${nf(m.loaded_context)} tokens of context. Marsmelo needs 8k or more: raise it in ${esc(srv.label)}.</small>`:'';
  const meta=[m.params_b?m.params_b+'B':'',gb(m.size_bytes),m.quant||'',m.max_context?nf(m.max_context)+' ctx':''].filter(Boolean).join(' · ');
  return `<div class="model-row ${cur?'sel':''}"><div class="nm"><b>${esc(m.name||m.id)}</b><small>${esc(m.id)}${meta?' · '+esc(meta):''}</small>${warn}</div>${isBest?'<span class="badge inv">Recommended</span>':''}${m.loaded?'<span class="badge">Loaded</span>':''}${tags(m)}${cur?'<span class="badge ok">In use</span>':`<button class="btn sm ${isBest?'primary':''}" data-lm="use" data-label="${esc(srv.label)}" data-api="${esc(srv.api_url)}" data-model="${esc(m.id)}">${m.tools?'Use this':'Use anyway'}</button>`}</div>`;
}

function render(){
  if(!root||!root.isConnected)return;
  const sc=st.scan,s=ctx.settings();
  let h=`<div class="cm-head"><b>Run on this Mac</b><small>Ollama and LM Studio models answer here: your screen text and screenshots never leave this Mac, and no key is needed.</small></div>`;
  if(st.error)h+=`<div class="cm-err">${esc(st.error)}</div>`;
  if(sc){
    h+=`<div class="lm-srvs">${sc.probes.map(p=>serverRow(p,sc.servers.find(x=>x.root_url===p.root_url))).join('')}</div>`;
    const rec=sc.recommendation,best=rec.best;
    if(best){
      const cur=isCurrent(best.api_url,best.model);
      h+=`<div class="cm-rec"><div class="cm-rec-h"><span class="badge inv">Recommended</span><b>${esc(best.model)}</b><span class="sp"></span><span class="dim">${esc(best.server_label)}</span></div>
        <div class="cm-why">${esc(best.why)}.</div>
        <div class="lm-tags">${tags({vision:best.vision,tools:best.tools,basis:best.guessed?'guess':'server'})}</div>
        ${best.warnings.map(w=>`<div class="cm-note warn">${esc(w)}</div>`).join('')}
        <div class="cm-ask-b">${cur?'<span class="badge ok">In use</span>':`<button class="btn primary" data-lm="use" data-label="${esc(best.server_label)}" data-api="${esc(best.api_url)}" data-model="${esc(best.model)}">Use this</button>`}</div></div>`;
    }
    const a=rec.advice;
    if(a)h+=`<div class="cm-note lm-advice"><b>${esc(a.headline)}</b><br>${esc(a.detail)}${a.pulls.map(p=>`<div class="lm-pull"><code class="mono">${esc(p.command)}</code><span class="dim">${esc(p.size)}</span><button class="btn sm" data-lm="copy" data-text="${esc(p.command)}">Copy</button></div>`).join('')}</div>`;
    sc.servers.forEach(srv=>{
      const ms=srv.models.filter(m=>!m.embedding);
      if(ms.length)h+=`<div class="lm-h">${esc(srv.label)}</div><div class="cm-list">${ms.map(m=>modelRow(srv,m,best)).join('')}</div>`;
    });
    if(sc.ram_gb)h+=`<div class="cm-help">This Mac has ${sc.ram_gb} GB of memory. Models bigger than about two thirds of it run very slowly, so they are not recommended.</div>`;
  }else if(st.busy)h+=`<div class="cm-note">Looking for Ollama and LM Studio…</div>`;
  h+=`<div class="cm-inputs"><input class="input mono" id="lm-url" placeholder="Another server on this Mac, like http://127.0.0.1:8080" value="${esc(st.url)}" autocomplete="off" spellcheck="false"><button class="btn" data-lm="scan" ${st.busy?'disabled':''}>${st.busy?'Looking…':'Scan again'}</button></div>`;
  h+=`<div class="lm-only"><label class="switch"><input type="checkbox" id="lm-only" ${s.local_only?'checked':''}><i></i></label><div><b>Local only</b><small>${s.local_only?'On. Marsmelo refuses any model or speech server that is not on this Mac.':'Off. Turn it on to make sure nothing is ever sent to a cloud model, even if you change models later.'}</small></div></div>`;
  root.innerHTML=h;
  const u=root.querySelector('#lm-url');
  if(u){u.addEventListener('input',e=>{st.url=e.target.value;});u.addEventListener('keydown',e=>{if(e.key==='Enter')scan();});}
  const o=root.querySelector('#lm-only');
  if(o)o.addEventListener('change',async()=>{
    try{await ctx.raw('save_settings',{settings:{...ctx.settings(),local_only:o.checked}});ctx.settings().local_only=o.checked;ctx.toast(o.checked?'Local only is on':'Local only is off');}
    catch(e){ctx.toast(errText(e),'err');o.checked=!o.checked;}
    render();
  });
}

async function use(el){
  const label=el.dataset.label,api=el.dataset.api,model=el.dataset.model;
  try{
    const out=await ctx.raw('local_use',{label,apiUrl:api,model});
    ctx.toast('Using '+model+' on this Mac');
    if(st.scan)st.scan.current={...st.scan.current,local:true,base_url:out.settings.base_url,model:out.settings.brain_model,provider:out.settings.provider};
    ctx.saved(out);
  }catch(e){ctx.toast(errText(e),'err');}
}

document.addEventListener('click',e=>{
  const el=e.target.closest('[data-lm]');if(!el||!root||!root.contains(el))return;
  const a=el.dataset.lm;
  if(a==='scan')scan();
  else if(a==='use')use(el);
  else if(a==='copy'){navigator.clipboard&&navigator.clipboard.writeText(el.dataset.text).then(()=>ctx.toast('Copied'),()=>{});}
});

window.MMLocal={mount};
})();
