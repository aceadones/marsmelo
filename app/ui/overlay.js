/* Overlay drawing layer. Shapes arrive as "mm" events (draw, draw_clear,
   draw_style) with coordinates in global screen points; this window draws the
   ones whose anchor lies on its own display (?ox=&oy= is its origin, ?drawonly=1
   marks a secondary-display window that has no cursor or pill).

   The window is click-through. Each shape has a small x button; the app reports
   the x rectangles to Rust (draw_hits), and Rust turns mouse events on only
   while the pointer is over one of them. Everything else passes through. */
(()=>{
const T=window.__TAURI__;if(!T)return;
const qs=new URLSearchParams(location.search);
const OX=+qs.get('ox')||0,OY=+qs.get('oy')||0,ONLY=qs.get('drawonly')==='1';
const LABEL=qs.get('label')||'overlay';
const DEFAULT_TTL=45000;
const root=document.getElementById('draw');if(!root)return;
const svg=document.getElementById('dsvg'),html=document.getElementById('dhtml');
const NS='http://www.w3.org/2000/svg';
if(ONLY){const s=document.getElementById('stage');if(s)s.style.display='none';}
const reduce=matchMedia('(prefers-reduced-motion:reduce)').matches;
const STILL=/[?&]still/.test(location.search);

const shapes=new Map();   // id -> {s, nodes:[], timer}
let scale=1,override=null;

/* tiny seeded random so a shape wobbles the same way every time it is drawn */
function rng(seed){let h=2166136261;for(let i=0;i<seed.length;i++){h=Math.imul(h^seed.charCodeAt(i),16777619);}let a=h>>>0;
  return()=>{a=(a+0x6D2B79F5)|0;let t=Math.imul(a^(a>>>15),1|a);t=(t+Math.imul(t^(t>>>7),61|t))^t;return((t^(t>>>14))>>>0)/4294967296;};}
const el=(tag,attrs,parent)=>{const n=document.createElementNS(NS,tag);for(const k in attrs)n.setAttribute(k,attrs[k]);if(parent)parent.appendChild(n);return n;};
const f=n=>Math.round(n*10)/10;

/* A circle that looks drawn by hand: a slightly wobbly spiral that overshoots its start. */
function wobblyEllipse(cx,cy,rx,ry,r){
  const N=16,start=-Math.PI/2+(r()-.5)*.9,sweep=Math.PI*2*1.07,pts=[];
  for(let i=0;i<=N;i++){const t=i/N,a=start+sweep*t,k=1+(r()-.5)*.07+t*.035;pts.push([cx+Math.cos(a)*rx*k,cy+Math.sin(a)*ry*k]);}
  return catmull(pts);
}
function catmull(p){
  let d=`M${f(p[0][0])} ${f(p[0][1])}`;
  for(let i=0;i<p.length-1;i++){
    const a=p[Math.max(0,i-1)],b=p[i],c=p[i+1],e=p[Math.min(p.length-1,i+2)];
    d+=` C${f(b[0]+(c[0]-a[0])/6)} ${f(b[1]+(c[1]-a[1])/6)} ${f(c[0]-(e[0]-b[0])/6)} ${f(c[1]-(e[1]-b[1])/6)} ${f(c[0])} ${f(c[1])}`;
  }
  return d;
}

const local=(x,y)=>[x-OX,y-OY];
function anchorOf(s){return s.kind==='bubble'?[s.x,s.y]:[s.x+s.w/2,s.y+s.h/2];}
function owns(s){
  const [ax,ay]=anchorOf(s);
  if(s.kind==='bubble'&&ax<0&&ay<0)return !ONLY;                       /* no anchor: main display only */
  return ax>=OX&&ax<OX+innerWidth&&ay>=OY&&ay<OY+innerHeight;
}
const colorOf=s=>override||s.color||'#1f63e0';

function xButton(cls,left,top,onClick){
  const b=document.createElement('button');b.className='dx '+(cls||'');b.type='button';b.textContent='×';b.setAttribute('aria-label','Dismiss');
  if(left!=null){b.style.left=Math.round(left)+'px';b.style.top=Math.round(top)+'px';}
  b.addEventListener('pointerdown',e=>{e.preventDefault();e.stopPropagation();onClick();});
  return b;
}

/* ---- builders: each returns the DOM nodes it added ---- */
function buildCircle(s,anim){
  const [x,y]=local(s.x,s.y),r=rng(s.id),g=el('g',{class:'dgroup'+(anim?'':' still'),style:`--c:${colorOf(s)}`},svg);
  const d=wobblyEllipse(x+s.w/2,y+s.h/2,s.w/2,s.h/2,r);
  el('path',{d,class:'dsh halo dash',pathLength:1},g);
  el('path',{d,class:'dsh ink dash',pathLength:1,stroke:colorOf(s)},g);
  const b=xButton('free',x+s.w-6,y-16,()=>remove(s.id));html.appendChild(b);
  return [g,b];
}
/* Goes away by itself in a few seconds: a close button would only be in the way. */
const brief=s=>s.ttl_ms&&s.ttl_ms<=12000;
function buildHighlight(s,anim){
  const [x,y]=local(s.x,s.y),c=colorOf(s),g=el('g',{class:'dgroup'+(anim?'':' still')},svg);
  /* Whole on screen, also around something at the very edge, like the clock in the menu bar. */
  const x0=Math.max(2,x-4),y0=Math.max(2,y-4),x1=Math.min(innerWidth-2,x+s.w+4),y1=Math.min(innerHeight-2,y+s.h+4);
  const box={x:f(x0),y:f(y0),width:f(Math.max(8,x1-x0)),height:f(Math.max(8,y1-y0)),rx:9};
  el('rect',{...box,class:'dsh halo hlt',style:'fill:none'},g);
  el('rect',{...box,class:'dsh ink hlt',stroke:c,style:`fill:${c};stroke-width:calc(2.5px*var(--ds))`},g);
  if(brief(s))return [g];
  const b=xButton('free',x+s.w+2,y-14,()=>remove(s.id));html.appendChild(b);
  return [g,b];
}
function buildArrow(s,anim){
  const [fx,fy]=local(s.from[0],s.from[1]),[tx,ty]=local(s.to[0],s.to[1]),r=rng(s.id),c=colorOf(s);
  const dx=tx-fx,dy=ty-fy,len=Math.hypot(dx,dy)||1,side=r()<.5?-1:1,bend=len*.2*side;
  const cx=(fx+tx)/2-dy/len*bend,cy=(fy+ty)/2+dx/len*bend;
  const g=el('g',{class:'dgroup'+(anim?'':' still'),style:`--c:${c}`},svg);
  const shaft=`M${f(fx)} ${f(fy)} Q${f(cx)} ${f(cy)} ${f(tx)} ${f(ty)}`;
  const ang=Math.atan2(ty-cy,tx-cx),hl=15*Math.max(.9,Math.min(scale,1.6)),wing=a=>`${f(tx-Math.cos(ang+a)*hl)} ${f(ty-Math.sin(ang+a)*hl)}`;
  const head=`M${wing(.5)} L${f(tx)} ${f(ty)} L${wing(-.5)}`;
  el('path',{d:shaft,class:'dsh halo dash',pathLength:1},g);el('path',{d:head,class:'dsh halo dash arrowhead',pathLength:1},g);
  el('path',{d:shaft,class:'dsh ink dash',pathLength:1,stroke:c},g);el('path',{d:head,class:'dsh ink dash arrowhead',pathLength:1,stroke:c},g);
  const b=xButton('free',fx-10,fy-10,()=>remove(s.id));html.appendChild(b);
  return [g,b];
}
/* bubble (beside the cursor) and label (under a control) are glass cards with a small tail */
function buildBox(s,anim){
  const box=document.createElement('div');box.className='dbox'+(s.kind==='label'?' label':'')+(s.kind==='label'&&brief(s)?' pill':'')+(anim?'':' still');box.style.setProperty('--c',colorOf(s));
  const tx=document.createElement('div');tx.className='dtx';tx.textContent=s.text||'';box.appendChild(tx);
  const tail=document.createElement('i');tail.className='dtail';box.appendChild(tail);
  if(!(s.kind==='label'&&brief(s)))box.appendChild(xButton('',null,null,()=>remove(s.id)));
  html.appendChild(box);
  const w=box.offsetWidth,h=box.offsetHeight,iw=innerWidth,ih=innerHeight,m=8;
  let left,top,dir='up',tailX=18;
  if(s.kind==='bubble'){
    const [ax,ay]=local(s.x,s.y);
    if(s.x<0&&s.y<0){left=(iw-w)/2;top=58;tail.style.display='none';}
    else{
      left=ax+16;top=ay+24;dir='up';tailX=16;
      if(left+w>iw-m){left=ax-16-w;tailX=w-30;}
      if(top+h>ih-m){top=ay-24-h;dir='down';}
    }
  }else{
    const [rx,ry]=local(s.x,s.y);const ax=rx+s.w/2;
    left=ax-w/2;top=ry+s.h+(brief(s)?14:22);
    if(top+h>ih-m){top=ry-22-h;dir='down';}
    tailX=w/2-5.5;
  }
  const cl=Math.max(m,Math.min(left,iw-w-m));tailX=Math.max(14,Math.min(tailX+(left-cl),w-26));
  box.style.left=Math.round(cl)+'px';box.style.top=Math.round(Math.max(m,top))+'px';
  box.style.setProperty('--oy',dir==='up'?'0%':'100%');box.style.setProperty('--ox',tailX+'px');
  tail.classList.add(dir);tail.style.setProperty('--tx',Math.round(tailX)+'px');
  return [box];
}

function build(entry,anim){
  const s=entry.s;
  entry.nodes.forEach(n=>n.remove());entry.nodes=[];
  if(!owns(s))return;
  if(reduce||STILL)anim=false;
  entry.nodes=s.kind==='circle'?buildCircle(s,anim):s.kind==='highlight'?buildHighlight(s,anim):s.kind==='arrow'&&s.from&&s.to?buildArrow(s,anim):(s.kind==='bubble'||s.kind==='label')?buildBox(s,anim):[];
}

function add(s){
  if(shapes.has(s.id))remove(s.id,true);
  const entry={s,nodes:[],timer:0};shapes.set(s.id,entry);
  build(entry,true);
  const ttl=s.ttl_ms||DEFAULT_TTL;entry.timer=setTimeout(()=>remove(s.id),ttl);
  report();
}
function remove(id,now){
  const e=shapes.get(id);if(!e)return;
  shapes.delete(id);clearTimeout(e.timer);
  if(now||reduce||!e.nodes.length){e.nodes.forEach(n=>n.remove());report();return;}
  e.nodes.forEach(n=>n.classList.add('out'));
  setTimeout(()=>{e.nodes.forEach(n=>n.remove());report();},280);
  report();
}
function clearAll(){[...shapes.keys()].forEach(id=>remove(id));}
function restyle(){shapes.forEach(e=>build(e,false));report();}

/* ---- x rectangles -> Rust (global points), so only those take the mouse ---- */
let rp=0;
function report(){if(rp)return;rp=requestAnimationFrame(()=>{rp=0;
  const rects=[...root.querySelectorAll('.dx:not(.out)')].map(b=>{const r=b.getBoundingClientRect();return [OX+r.left-6,OY+r.top-6,r.width+12,r.height+12];});
  try{const p=T.core.invoke('draw_hits',{label:LABEL,rects,shapes:shapes.size});if(p&&p.catch)p.catch(()=>{});}catch(e){}
});}

T.event.listen('mm',e=>{
  const p=e.payload||{};
  switch(p.type){
    case 'draw':if(p.shape)add(p.shape);break;
    case 'draw_clear':if(p.id)remove(p.id);else clearAll();break;
    case 'draw_style':
      if(p.scale)scale=Math.max(.7,Math.min(2.2,scale*p.scale));
      if(p.color)override=p.color;
      root.style.setProperty('--ds',String(scale));restyle();break;
    case 'run_started':
      /* a new task starts with a clean screen; instant commands ("bigger") must not wipe what they act on */
      if(!/^Instant/.test(p.brain||''))clearAll();break;
  }
});
addEventListener('resize',restyle);
if(qs.get('demo')){const s=document.createElement('script');s.src='overlay-dev.js';document.head.appendChild(s);}
window.__draw={add,remove,clearAll,shapes};
})();
