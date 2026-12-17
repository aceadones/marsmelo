(()=>{
const {invoke}=window.__TAURI__.core,{listen}=window.__TAURI__.event;
const pill=document.getElementById('pill');
pill.innerHTML=MMPill.markup()+'<span class="btns"><button class="b" id="no">Cancel</button><button class="b go" id="now">Now</button></span>';
const tx=pill.querySelector('.tx'),no=document.getElementById('no'),now=document.getElementById('now');
let id=0,t=0,left=0,action='Going ahead';
function paint(){tx.textContent=left>0?`${action} in ${left}`:action;}
listen('mm',e=>{
  const p=e.payload||{};
  if(p.type==='confirm'){
    id=p.id;action=p.action||'Going ahead';clearInterval(t);
    pill.classList.toggle('hold',!!p.needs_click);
    pill.style.setProperty('--secs',p.seconds+'s');
    /* restart the ring animation */
    pill.dataset.s='';void pill.offsetWidth;pill.dataset.s='waiting';
    if(p.needs_click){tx.textContent=action+'?';now.textContent='OK';}
    else{now.textContent='Now';left=p.seconds;paint();t=setInterval(()=>{left=Math.max(0,left-1);paint();if(left<=0)clearInterval(t);},1000);}
  }
  if(p.type==='confirm_resolved'||p.type==='finished'){clearInterval(t);id=0;}
});
no.onclick=()=>{if(id)invoke('control',{c:{type:'cancel',id}});};
now.onclick=()=>{if(id)invoke('control',{c:{type:'approve',id}});};
addEventListener('keydown',e=>{if(e.key==='Escape'){invoke('speak_stop').catch(()=>{});if(id)invoke('control',{c:{type:'cancel',id}});}});
})();
