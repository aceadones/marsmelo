(()=>{
const {listen}=window.__TAURI__.event;
const stage=document.getElementById('stage'),cur=document.getElementById('cur'),pw=document.getElementById('pw'),pill=document.getElementById('pill');
pill.innerHTML=MMPill.markup();
const tx=pill.querySelector('.tx');
/* The Island replaces the cursor pill unless the old pills are switched on. */
const legacy=s=>document.documentElement.classList.toggle('nopill',!(s&&s.legacy_pills));
window.__TAURI__.core.invoke('app_state').then(s=>legacy(s.settings)).catch(()=>{});legacy(null);listen('settings',e=>legacy(e.payload));
let tx_=-100,ty=-100,x=-100,y=-100,raf=0,hideT=0,first=true,curOn=false;

/* ---- cursor: one transform write per frame ---- */
let pillW=120,flipX=false,flipY=false,docked=false,wasDocked=false;
function place(){
  cur.style.transform=`translate3d(${x}px,${y}px,0)`;
  if(docked!==wasDocked){wasDocked=docked;pw.classList.toggle('dock',docked);if(docked){pw.classList.remove('fx','fy');flipX=flipY=false;}}
  if(docked){pw.style.transform=`translate3d(${innerWidth/2}px,${innerHeight-96}px,0)`;return;}
  pw.style.transform=`translate3d(${x}px,${y}px,0)`;
  const fx=x+18+pillW>innerWidth-6,fy=y+22+34>innerHeight-6;
  if(fx!==flipX){flipX=fx;pw.classList.toggle('fx',fx);}
  if(fy!==flipY){flipY=fy;pw.classList.toggle('fy',fy);}
}
function loop(){
  const dx=tx_-x,dy=ty-y;
  if(Math.abs(dx)<.15&&Math.abs(dy)<.15){x=tx_;y=ty;raf=0;}
  else{const k=Math.min(1,dx*dx+dy*dy>90000?.22:.3);x+=dx*k;y+=dy*k;raf=requestAnimationFrame(loop);}
  place();
}
function go(nx,ny){tx_=nx;ty=ny;if(first){x=nx;y=ny;first=false;}if(!raf)raf=requestAnimationFrame(loop);}
function ripple(){const r=document.createElement('div');r.className='ripple';r.style.left=tx_+'px';r.style.top=ty+'px';stage.appendChild(r);setTimeout(()=>r.remove(),700);}
function typing(on){cur.classList.toggle('typing',!!on);}
function show(){clearTimeout(hideT);stage.classList.remove('off');}

/* ---- pill: states are queued and applied at most once per frame ---- */
let want=null,pr=0,pillT=0,thinkT=0,lastWork='',state='idle',active=false;
function setPill(s,text,o){want={s,text,o:o||{}};if(!pr)pr=requestAnimationFrame(applyPill);}
function applyPill(){
  pr=0;const w=want;if(!w)return;want=null;
  clearTimeout(pillT);
  if(w.s==='idle'){state='idle';pw.classList.remove('on');return;}
  state=w.s;
  if(pill.dataset.s!==w.s)pill.dataset.s=w.s;
  if(w.text!=null&&tx.textContent!==w.text){tx.textContent=w.text;pillW=pill.offsetWidth||pillW;}
  if(!pw.classList.contains('on'))pw.classList.add('on');
  if(w.s==='error')MMPill.shake(pill);
  if(w.o.hideAfter)pillT=setTimeout(()=>setPill('idle'),w.o.hideAfter);
}
/* "Thinking" only appears when no step shows up within 300 ms, so quick runs never flash it. */
function armThink(){clearTimeout(thinkT);thinkT=setTimeout(()=>{if(active&&state!=='paused'&&state!=='waiting')setPill('thinking','Thinking…');},300);}
function working(t){clearTimeout(thinkT);lastWork=t;setPill('working',t);}

listen('pill-listen',e=>{
  if(e.payload){show();docked=!curOn;place();setPill('listening','Listening…');}
  else if(state==='listening')setPill('idle');
});
listen('mm',e=>{
  const p=e.payload||{};
  switch(p.type){
    case 'run_started':active=true;show();first=true;docked=true;place();lastWork='';armThink();break;
    case 'thinking':if(state!=='waiting')armThink();break;
    case 'step':
      if(p.status==='running'){working(p.pill||MMPill.short(p.label));typing(/^(typing|type)\b/i.test(p.pill||p.label||''));}
      else{typing(false);if(state==='working')armThink();}
      break;
    case 'paused':clearTimeout(thinkT);setPill('paused','Paused');break;
    case 'resumed':if(lastWork)setPill('working',lastWork);else armThink();break;
    case 'confirm':clearTimeout(thinkT);setPill('idle');break; /* the countdown pill lives in its own clickable window */
    case 'confirm_resolved':if(p.approved&&lastWork)setPill('working',lastWork);else armThink();break;
    case 'cursor':
      show();
      if(p.phase==='hide'){curOn=false;cur.classList.remove('on');break;}
      curOn=true;docked=false;cur.classList.add('on');go(p.x,p.y);
      if(p.phase==='click'){cur.classList.add('press');setTimeout(()=>cur.classList.remove('press'),160);ripple();}
      break;
    case 'highlight':{
      show();const r=p.rect||{};const d=document.createElement('div');d.className='hl';
      d.style.cssText=`left:${r.x}px;top:${r.y}px;width:${r.w}px;height:${r.h}px`;
      if(p.label){const s=document.createElement('span');s.textContent=p.label;d.appendChild(s);}
      stage.appendChild(d);setTimeout(()=>d.remove(),1300);break;}
    case 'finished':{
      active=false;clearTimeout(thinkT);typing(false);
      const bad=p.status==='failed'||p.status==='gave_up';
      if(p.status==='stopped')setPill('idle');
      else if(bad)setPill('error',MMPill.short(p.summary||'Could not finish'),{hideAfter:2400});
      else setPill('done','Done',{hideAfter:1200});
      hideT=setTimeout(()=>{stage.classList.add('off');cur.classList.remove('on');},bad?2800:1700);
      break;}
  }
});
listen('mm-error',e=>{active=false;clearTimeout(thinkT);show();setPill('error',MMPill.short(String(e.payload)),{hideAfter:2400});});
})();
