/* The collapsed bar: a small pill at the bottom right. It shows what Marsmelo is doing, and a
   click opens the full bar again. */
(()=>{
const {invoke}=window.__TAURI__.core,{listen}=window.__TAURI__.event;
const $=s=>document.querySelector(s);
const tx=$('#tx'),spin=$('#spin');
function theme(t){if(t==='light'||t==='dark')document.documentElement.dataset.theme=t;else delete document.documentElement.dataset.theme;}
invoke('app_state').then(s=>theme(s.settings.theme)).catch(()=>{});
listen('settings',e=>theme(e.payload&&e.payload.theme));
let idle;
function set(text,busy){clearTimeout(idle);tx.textContent=text;spin.hidden=!busy;}
listen('mm',e=>{
  const p=e.payload||{};
  if(p.type==='run_started')set('Working…',true);
  if(p.type==='step'&&p.status==='running')set(p.pill||p.label||'Working…',true);
  if(p.type==='finished'){set(p.status==='done'||p.status==='answered'?'Done':p.status==='stopped'?'Stopped':'Needs you',false);idle=setTimeout(()=>set('Marsmelo',false),4000);}
});
$('#bp').addEventListener('click',()=>invoke('bar_expand').catch(()=>{}));
})();
