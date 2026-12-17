/* "Connect a model": paste any API key, Marsmelo works out the provider, the models and the best one.
   Used by Settings → Model and by the onboarding step. Loaded before app.js; app.js calls MMConnect.mount(). */
(()=>{
'use strict';
const esc=MMEsc.esc; /* shared helper: esc.js */
const errText=e=>typeof e==='string'?e:(e&&e.message)||JSON.stringify(e);
const nf=n=>{n=Number(n)||0;return n>=1e6?(n/1e6).toFixed(1).replace(/\.0$/,'')+'M':n>=1e3?Math.round(n/1e3)+'k':String(n);};
/* Same rounding as the Rust side (fmt_usd): enough digits to be useful, no trailing zeros. */
const usd=x=>{let s=x>=10?x.toFixed(0):x>=0.1?x.toFixed(2):x>=0.01?x.toFixed(3):x.toFixed(4);if(s.includes('.'))s=s.replace(/0+$/,'').replace(/\.$/,'');return s||'0';};
const CHIPS=[
  {id:'openrouter',name:'OpenRouter',star:true,sub:'One key, every model',ph:'sk-or-v1-…',hint:'https://openrouter.ai/api/v1',help:'Get a key at openrouter.ai/keys'},
  {id:'deepseek',name:'DeepSeek',sub:'Direct, very cheap',ph:'sk-…',hint:'https://api.deepseek.com',help:'Get a key at platform.deepseek.com'},
  {id:'openai',name:'OpenAI',sub:'GPT mini models',ph:'sk-…',hint:'https://api.openai.com/v1',help:'Get a key at platform.openai.com/api-keys'},
  {id:'gemini',name:'Gemini',sub:'Flash models',ph:'AIza…',hint:'https://generativelanguage.googleapis.com/v1beta/openai',help:'Get a key at aistudio.google.com/apikey'},
  {id:'local',name:'Ollama / local',sub:'No key, runs on this Mac',ph:'No key needed',hint:null,help:'Start Ollama or LM Studio first, then press Connect.',nokey:true},
  {id:'custom',name:'Custom',sub:'Any OpenAI-compatible URL',ph:'API key (if it needs one)',hint:null,help:'Paste the server address, for example https://my.host/v1',custom:true},
];
const st={chip:'openrouter',key:'',url:'',busy:false,error:'',report:null,sel:'',q:'',speed:null,speedAsk:false,speedBusy:false,saved:null};
let ctx=null,root=null;

function reset(){Object.assign(st,{chip:'openrouter',key:'',url:'',busy:false,error:'',report:null,sel:'',q:'',speed:null,speedAsk:false,speedBusy:false,saved:null});}
function chipDef(){return CHIPS.find(c=>c.id===st.chip)||CHIPS[0];}

function mount(el,c){ctx=c;root=el;render();}

function cur(){
  const s=ctx.settings();
  if(s.provider==='demo')return 'Offline demo: no model connected yet.';
  const who=s.provider==='openrouter'?'OpenRouter':(s.provider_name||'Custom endpoint');
  return `Using ${esc(who)} · <span class="mono">${esc(s.brain_model||'no model')}</span>`;
}

function render(){
  if(!root||!root.isConnected)return;
  const ch=chipDef();
  const chips=CHIPS.map(c=>`<button class="cm-chip ${c.id===st.chip?'on':''}" data-cm="chip" data-id="${c.id}"><span class="t">${esc(c.name)}${c.star?' <i class="cm-star">★ Recommended</i>':''}</span><small>${esc(c.sub)}</small></button>`).join('');
  const keyrow=ch.nokey?'':`<input class="input mono" id="cm-key" type="password" placeholder="${esc(ch.ph)}" value="${esc(st.key)}" autocomplete="off" spellcheck="false">`;
  const urlrow=ch.custom?`<input class="input mono" id="cm-url" placeholder="https://my.host/v1" value="${esc(st.url)}" autocomplete="off" spellcheck="false">`:'';
  root.innerHTML=`<div class="cm-head"><b>Connect a model</b><small>Paste any API key. Marsmelo works out which provider it is, which models it can use, which one suits Marsmelo best, and what that costs.</small></div>
  <div class="cm-cur">${cur()}</div>
  <div class="cm-chips">${chips}</div>
  <div class="cm-inputs">${urlrow}${keyrow}<button class="btn primary" data-cm="connect" ${st.busy?'disabled':''}>${st.busy?'Checking…':'Connect'}</button></div>
  <div class="cm-help">${esc(ch.help)}. Your key stays on this Mac, in the Keychain.</div>
  <div id="cm-out">${outHtml()}</div>`;
  bindList();
}

function outHtml(){
  if(st.error)return `<div class="cm-err">${esc(st.error)}</div>`;
  const r=st.report;if(!r)return '';
  const pr=r.provider,host=String(pr.base_url).replace(/^https?:\/\//,'');
  const sel=r.models.find(m=>m.id===st.sel)||null;
  const top=r.picks[0]?r.models.find(m=>m.id===r.picks[0].id):null;
  let h=`<div class="cm-res"><div class="cm-det"><span class="cm-ok">✓</span> Detected <b>${esc(pr.label)}</b> <span class="mono dim">${esc(host)}</span><span class="sp"></span><span class="dim">${r.models.length} model${r.models.length===1?'':'s'}</span></div>`;
  (r.attempts||[]).filter(a=>a.error).forEach(a=>{h+=`<div class="cm-note">Tried ${esc(a.label)} first: ${esc(a.error)}</div>`;});
  if(r.notice)h+=`<div class="cm-note warn">${esc(r.notice)}</div>`;
  if(top){
    h+=`<div class="cm-rec"><div class="cm-rec-h"><span class="badge inv">Recommended</span><b>${esc(top.name||top.id)}</b><span class="sp"></span><span class="dim mono">${esc(top.id)}</span></div>
      <div class="cm-why">${esc(top.why||'')}</div>
      <div class="cm-cost">${esc(top.estimate.label)}</div>${top.warning?`<div class="cm-note warn">${esc(top.warning)}</div>`:''}`;
    h+=speedHtml(r);
    h+=`</div>`;
  }else h+=`<div class="cm-note warn">No model here looks usable for Marsmelo. Pick one from the list below.</div>`;
  h+=`<div class="cm-list-h"><input class="input" id="cm-q" placeholder="Search ${r.models.length} models…" value="${esc(st.q)}" autocomplete="off"></div><div class="cm-list" id="cm-list">${listHtml(r)}</div>`;
  h+=`<div class="cm-foot"><span class="dim">${sel?`Will use <b class="mono" style="color:var(--text)">${esc(sel.id)}</b>`:'Pick a model to use'}</span><span class="sp"></span><button class="btn primary" data-cm="save" ${sel?'':'disabled'}>${st.saved?'Saved ✓':'Save and use'}</button></div>`;
  return h+'</div>';
}

function speedHtml(r){
  const cands=speedIds(r);
  if(!cands.length)return '';
  let h='';
  if(st.speed){
    h+=`<table class="table cm-speed"><tr><th>Model</th><th class="n">First token</th><th class="n">Total</th><th class="n">Cost</th><th></th></tr>${st.speed.rows.map(x=>{
      const bad=!x.ok||!x.tool_call;
      return `<tr class="${bad?'bad':''}"><td class="tx mono">${esc(x.model)}</td>${bad?`<td colspan="3" class="err">${esc(x.error||'failed')}</td>`:`<td class="n">${x.first_token_ms??'–'} ms</td><td class="n">${x.total_ms} ms</td><td class="n">$${usd(x.cost_usd)}</td>`}<td class="bd">${x.recommended?'<span class="badge inv">Recommended</span>':''}${x.fastest?'<span class="badge">Fastest</span>':''}</td></tr>`;}).join('')}</table>`;
  }
  if(st.speedBusy)h+=`<div class="cm-speedbar dim">Timing ${cands.length} model${cands.length>1?'s':''} at once…</div>`;
  else if(st.speedAsk)h+=`<div class="cm-ask">This sends one tiny request to ${cands.map(i=>`<b class="mono">${esc(i)}</b>`).join(', ')} at once and times the answers. It costs about $0.001 in total.<div class="cm-ask-b"><button class="btn sm primary" data-cm="speed-run">Run the test</button><button class="btn sm ghost" data-cm="speed-no">Cancel</button></div></div>`;
  else h+=`<div class="cm-speedbar"><button class="btn sm" data-cm="speed-ask">${st.speed?'Test again':'Test speed'} · about $0.001</button><span class="dim">Optional. Times the top ${cands.length} model${cands.length>1?'s':''} on a tiny tool-calling request.</span></div>`;
  return h;
}

function speedIds(r){return (r.picks||[]).filter(p=>!p.slow).slice(0,3).map(p=>p.id);}

function rowHtml(m){
  const est=m.estimate,price=m.free?'Free':(m.price_in!=null&&m.price_out!=null)?`$${usd(m.price_in)} / $${usd(m.price_out)}${m.price_approx?' ~':''}`:'price ?';
  const cost=est.free?'free':est.known?`≈ $${usd(est.per_task)}/task`:'';
  return `<div class="model-row ${m.id===st.sel?'sel':''}" data-cm="pick" data-id="${esc(m.id)}"><div class="nm"><b>${esc(m.name||m.id)}</b><small>${esc(m.id)}${m.context?' · '+nf(m.context)+' ctx':''}</small>${m.warning&&m.rank!==1?`<small class="warn">${esc(m.warning)}</small>`:''}</div>${m.rank===1?'<span class="badge inv">Recommended</span>':m.rank?`<span class="badge">#${m.rank}</span>`:''}${m.tools===true?'<span class="badge">Tools</span>':m.tools===false?'<span class="badge warn">No tools</span>':''}<span class="cm-px" title="USD per million tokens in / out${m.price_approx?' (approximate, built-in table)':''}">${esc(price)}</span><span class="cm-ct">${esc(cost)}</span></div>`;
}
function listHtml(r){
  const q=st.q.trim().toLowerCase();
  const ms=r.models.filter(m=>!q||(m.id+' '+(m.name||'')).toLowerCase().includes(q));
  return ms.length?ms.slice(0,80).map(rowHtml).join('')+(ms.length>80?`<div class="empty-mini">${ms.length-80} more: type to narrow the list.</div>`:''):'<div class="empty"><b>No matches</b></div>';
}

function bindList(){
  const q=root.querySelector('#cm-q');
  if(q)q.addEventListener('input',e=>{st.q=e.target.value;const l=root.querySelector('#cm-list');if(l&&st.report)l.innerHTML=listHtml(st.report);});
  const k=root.querySelector('#cm-key');
  if(k)k.addEventListener('input',e=>{st.key=e.target.value;});
  if(k)k.addEventListener('keydown',e=>{if(e.key==='Enter')connect();});
  const u=root.querySelector('#cm-url');
  if(u){u.addEventListener('input',e=>{st.url=e.target.value;});u.addEventListener('keydown',e=>{if(e.key==='Enter')connect();});}
}

async function connect(){
  if(st.busy)return;
  const ch=chipDef();
  if(!ch.nokey&&!ch.custom&&!st.key.trim()&&!ctx.hasKey()){st.error='Paste a key first.';st.report=null;render();return;}
  if(ch.custom&&!st.url.trim()){st.error='Paste the server address first.';st.report=null;render();return;}
  Object.assign(st,{busy:true,error:'',report:null,speed:null,speedAsk:false,saved:null});render();
  try{
    const base=ch.custom?st.url.trim():ch.hint;
    st.report=await ctx.raw('connect_detect',{key:ch.nokey?'':st.key.trim(),baseUrl:base});
    st.sel=st.report.selected||'';
  }catch(e){st.error=errText(e);}
  st.busy=false;render();
}

async function runSpeed(){
  const r=st.report;if(!r||st.speedBusy)return;
  st.speedAsk=false;st.speedBusy=true;render();
  try{
    st.speed=await ctx.raw('connect_speed',{key:chipDef().nokey?'':st.key.trim(),baseUrl:r.provider.base_url,models:speedIds(r)});
    if(st.speed.recommended){st.sel=st.speed.recommended;}
  }catch(e){ctx.toast(errText(e),'err');}
  st.speedBusy=false;render();
}

async function save(){
  const r=st.report;if(!r||!st.sel)return;
  try{
    const out=await ctx.raw('connect_save',{key:chipDef().nokey?null:(st.key.trim()||null),openrouter:r.openrouter,providerName:r.provider.label,baseUrl:r.provider.base_url,model:st.sel});
    st.key='';st.saved=true;
    ctx.toast('Connected to '+r.provider.label);
    ctx.saved(out);
    render();
  }catch(e){ctx.toast(errText(e),'err');}
}

document.addEventListener('click',e=>{
  const el=e.target.closest('[data-cm]');if(!el||!root||!root.contains(el))return;
  const a=el.dataset.cm;
  if(a==='chip'){st.chip=el.dataset.id;st.error='';st.report=null;st.speed=null;st.saved=null;render();const k=root.querySelector('#cm-key')||root.querySelector('#cm-url');if(k)k.focus();}
  else if(a==='connect')connect();
  else if(a==='pick'){st.sel=el.dataset.id;st.saved=null;const o=root.querySelector('#cm-out');if(o){const y=root.closest('.view')?root.closest('.view').scrollTop:0;o.innerHTML=outHtml();bindList();const v=root.closest('.view');if(v)v.scrollTop=y;}}
  else if(a==='speed-ask'){st.speedAsk=true;render();}
  else if(a==='speed-no'){st.speedAsk=false;render();}
  else if(a==='speed-run')runSpeed();
  else if(a==='save')save();
});

window.MMConnect={mount,reset};
})();
