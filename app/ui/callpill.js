/* The minimised call pill. Shows what Marsmelo is doing (the cursor-pill labels from "mm" step events),
   a live level meter, Mute and End. Clicking the body expands back to the full bar. */
(()=>{
const {invoke}=window.__TAURI__.core,{listen}=window.__TAURI__.event;
const $=s=>document.querySelector(s);
const cp=$('#cp'),tx=$('#tx'),q=$('#q'),mute=$('#mute'),meter=$('#meter'),grip=$('#grip');
const N=7,hist=new Array(N).fill(0);
meter.innerHTML='<i></i>'.repeat(N);
const S={status:'Listening',label:'',muted:false,queued:0};
function theme(t){if(t==='light'||t==='dark')document.documentElement.dataset.theme=t;else delete document.documentElement.dataset.theme;}
invoke('app_state').then(s=>theme(s.settings.theme)).catch(()=>{});
listen('settings',e=>theme(e.payload&&e.payload.theme));
function paint(){
  /* The step label wins while Marsmelo works; otherwise the call status. */
  const working=S.status==='Working'&&S.label;
  tx.textContent=S.muted?'Muted':working?S.label:S.status;
  mute.textContent=S.muted?'Unmute':'Mute';mute.classList.toggle('on',S.muted);
  mute.title=S.muted?'Muted: Marsmelo cannot hear you. Click to unmute.':'Mute the microphone (the call stays on)';
  cp.dataset.m=S.muted?'1':'0';
  q.hidden=!S.queued;q.textContent='+'+S.queued;q.title=S.queued+' waiting';
}
function bars(){[...meter.children].forEach((el,i)=>{el.style.height=(3+hist[i]*14)+'px';});}
listen('call',e=>{
  const p=e.payload||{};
  switch(p.type){
    case 'ui':S.muted=!!p.muted;break;
    case 'status':S.status=p.status;S.queued=p.queued||0;if(p.status!=='Working')S.label='';break;
    case 'level':hist.shift();hist.push(S.muted?0:Math.min(1,(Number(p.rms)||0)*(0.8+Math.random()*.3)));bars();return;
    case 'ended':S.label='';break;
  }
  paint();
});
listen('mm',e=>{
  const p=e.payload||{};
  if(p.type==='step'&&p.status==='running')S.label=p.pill||p.label||'';
  if(p.type==='finished')S.label='';
  paint();
});
mute.onclick=e=>{e.stopPropagation();invoke('call_mute').catch(()=>{});};
$('#end').onclick=e=>{e.stopPropagation();invoke('call_stop').catch(()=>{});};
/* Body click expands; a drag on the grip must not. */
cp.addEventListener('click',e=>{if(e.target.closest('button')||e.target.closest('#grip'))return;invoke('call_expand',{openBar:true}).catch(()=>{});});
/* The OS runs the drag, so the page may never see mouseup: save on the first mouse event after it. */
let down=0;
grip.addEventListener('mousedown',()=>{down=Date.now();});
['mouseup','mousemove','mouseenter'].forEach(t=>document.addEventListener(t,()=>{if(down&&Date.now()-down>250){down=0;invoke('call_pill_saved').catch(()=>{});}else if(t==='mouseup')down=0;}));
grip.addEventListener('dblclick',()=>invoke('call_pill_reset').catch(()=>{}));
invoke('call_state').then(s=>{S.muted=!!(s&&s.muted);paint();}).catch(()=>{});
paint();bars();
})();
