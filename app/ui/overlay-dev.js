/* Dev only (overlay.html?demo=1 in a normal browser): a fake screen behind the
   transparent overlay and a scripted set of drawings, for screenshots. */
(()=>{
const st=document.createElement('style');
st.textContent=`
html{background:#cfe0f7!important}
#fake{position:fixed;inset:0;z-index:-1;background:radial-gradient(1200px 700px at 20% 10%,#dbe9ff,#a9c8f5 55%,#8fb4ea);font:13px -apple-system,system-ui,sans-serif;color:#1c2b45}
#fake .menubar{position:absolute;left:0;right:0;top:0;height:28px;background:rgba(255,255,255,.55);backdrop-filter:blur(20px);display:flex;gap:18px;align-items:center;padding:0 16px;font-weight:600}
#fake .win{position:absolute;left:150px;top:90px;width:760px;height:520px;border-radius:12px;background:#fbfcfe;box-shadow:0 30px 80px -20px rgba(11,35,80,.45),0 0 0 1px rgba(11,35,80,.12)}
#fake .tb{height:44px;border-bottom:1px solid #e3e8f0;display:flex;align-items:center;gap:8px;padding:0 14px}
#fake .dot{width:12px;height:12px;border-radius:50%;background:#ff5f57}#fake .dot:nth-child(2){background:#febc2e}#fake .dot:nth-child(3){background:#28c840}
#fake .btn{position:absolute;padding:6px 14px;border-radius:7px;background:#eef2f9;border:1px solid #d5dce8;font-weight:500}
#fake .btn.p{background:#2f6df0;color:#fff;border-color:#2f6df0}
#fake .row{position:absolute;left:14px;width:300px;height:44px;border-radius:8px;background:#f1f4fa;padding:7px 12px;box-sizing:border-box;line-height:15px}
#fake .pane{position:absolute;left:340px;top:56px;right:16px;bottom:16px;border-radius:8px;border:1px solid #e3e8f0}
#fake .dock{position:absolute;left:50%;bottom:14px;transform:translateX(-50%);height:62px;padding:0 14px;border-radius:20px;background:rgba(255,255,255,.4);display:flex;gap:12px;align-items:center}
#fake .dock i{width:44px;height:44px;border-radius:11px;background:linear-gradient(#fff,#bcd0f0);display:block}
`;
document.head.appendChild(st);
const f=document.createElement('div');f.id='fake';
f.innerHTML=`<div class="menubar"><span></span><span>Mail</span><span style="font-weight:400">File</span><span style="font-weight:400">Edit</span><span style="font-weight:400">View</span></div>
<div class="win"><div class="tb"><i class="dot"></i><i class="dot"></i><i class="dot"></i></div>
<div class="btn p" style="left:640px;top:8px">New Message</div>
<div class="row" style="top:62px"><b>Sam Rivera</b><br>Friday at 10?</div><div class="row" style="top:112px"><b>Riya</b><br>Weekly update</div><div class="row" style="top:162px"><b>Billing</b><br>Invoice December</div>
<div class="pane"><div class="btn" style="left:20px;top:20px">To:  sam@example.com</div><div class="btn" style="left:20px;top:64px">Subject: Friday at 10</div>
<div class="btn p" style="left:320px;top:390px;width:60px;text-align:center">Send</div></div></div>
<div class="dock"><i></i><i></i><i></i><i></i><i></i><i></i></div>`;
document.body.prepend(f);

const mm=p=>window.__mock.mm(p);
const R=(x,y,w,h)=>({x:x+0,y:y+0,w,h});
const shape=(kind,rect,extra)=>({type:'draw',shape:Object.assign({id:'demo-'+Math.random().toString(36).slice(2,7),kind,x:rect.x,y:rect.y,w:rect.w,h:rect.h,text:null,color:'#1f63e0',ttl_ms:600000,from:null,to:null},extra||{})});
window.__demo=()=>{
  const newMsg=R(150+640,90+8+14-14,112,30),sendBtn=R(150+340+320,90+56+390,90,30),to=R(150+340+20,90+56+20,200,30);
  const circ=(r)=>({x:r.x-(r.w*.22),y:r.y-(r.h*.45)-4,w:r.w*1.44,h:r.h*1.9+8});
  mm(shape('circle',circ(newMsg)));
  mm(shape('label',newMsg,{text:'Start a new email here'}));
  mm(shape('highlight',to));
  mm(shape('circle',circ(sendBtn),{color:'#e5484d'}));
  const tail=[sendBtn.x-60,sendBtn.y-100];
  mm(shape('arrow',sendBtn,{from:tail,to:[sendBtn.x-8,sendBtn.y-4]}));
  mm(shape('bubble',{x:520,y:330,w:0,h:0},{text:'Click Send when you are happy with it. I will never send for you in Show mode.'}));
  mm(shape('bubble',{x:-1,y:-1,w:0,h:0},{text:'Showing, not doing: nothing is clicked.'}));
};
const qs2=new URLSearchParams(location.search);
setTimeout(()=>{window.__demo();const v=qs2.get('demo');
  if(v==='red')mm({type:'draw_style',color:'#e5484d'});
  if(v==='big')mm({type:'draw_style',scale:1.25});
},300);
})();
