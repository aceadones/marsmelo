/* The collapsed bar: a small pill at the bottom right. It shows what Marsmelo is doing; hovering
   or clicking it opens the bar right above it. */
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
/* Click: the bar grows up out of the pill. Hover is watched by the app itself (a web view gets
   no hover events while Marsmelo is in the background), which opens it after a short rest. */
$('#bp').addEventListener('click',()=>invoke('bar_expand',{hover:false}).catch(()=>{}));
/* On a Mac the capsule sits on real, always-active glass: it only needs a light tint. */
invoke('bar_glass').then(on=>document.documentElement.classList.toggle('nv',!!on)).catch(()=>{});
})();
