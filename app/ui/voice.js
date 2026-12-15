/* Push-to-talk voice input, shared by the main window and the command bar.
   Talks to the Rust commands voice_start / voice_stop / voice_cancel and listens for "voice" events. */
(()=>{
const {invoke}=window.__TAURI__.core,{listen}=window.__TAURI__.event;
const MIC='<svg class="i" viewBox="0 0 16 16"><rect x="5.9" y="1.8" width="4.2" height="7.6" rx="2.1"/><path d="M3.6 7.6a4.4 4.4 0 0 0 8.8 0M8 12v2.2"/></svg>';
const N=9;
const BARS=`<span class="vbars" aria-hidden="true">${'<i></i>'.repeat(N)}</span>`;

/* opts: target ('main'|'bar'), getText(), setText(t), onFinal(text), onError(msg), onState(state), canStart() */
function create(opts){
  let state='idle',base='',seq=0,guard=0;
  const hist=new Array(N).fill(0);
  const setState=s=>{if(state===s)return;state=s;document.documentElement.classList.toggle('listening',s!=='idle');opts.onState&&opts.onState(s);paintMics();};
  function paintMics(){
    document.querySelectorAll('.mic').forEach(b=>{
      b.classList.toggle('on',state!=='idle');
      b.classList.toggle('wait',state==='starting'||state==='finishing');
      b.title=state==='idle'?'Speak (click to start, click again to finish)':state==='finishing'?'Transcribing…':'Finish (Esc cancels)';
    });
    if(state==='idle'){hist.fill(0);paintBars(0);document.documentElement.style.setProperty('--lv','0');}
  }
  function paintBars(){
    document.querySelectorAll('.vbars').forEach(v=>[...v.children].forEach((el,i)=>{
      const h=hist[i];el.style.height=(3+h*17)+'px';el.style.opacity=(.35+h*.65).toFixed(2);
    }));
  }
  function level(r){
    const lv=Math.max(0,Math.min(1,Number(r)||0));
    hist.shift();hist.push(lv*(0.75+Math.random()*.25));
    document.documentElement.style.setProperty('--lv',lv.toFixed(3));
    paintBars();
  }
  const join=(a,b)=>a&&b?(/\s$/.test(a)?a:a+' ')+b:(a||b);
  function arm(){clearTimeout(guard);guard=setTimeout(()=>{if(state==='finishing'){setState('idle');opts.setText&&opts.setText(base);opts.onError&&opts.onError('Voice input did not answer. Try again.');}},12000);}
  async function start(){
    if(state!=='idle')return;
    if(opts.canStart&&!opts.canStart())return;
    base=opts.getText?opts.getText():'';
    setState('starting');seq++;
    try{await invoke('voice_start',{target:opts.target});}
    catch(e){setState('idle');opts.onError&&opts.onError(typeof e==='string'?e:(e&&e.message)||String(e));}
  }
  function stop(){
    if(state==='idle')return;
    if(state==='finishing')return;
    setState('finishing');arm();
    invoke('voice_stop').catch(()=>{});
  }
  function cancel(){
    if(state==='idle')return;
    clearTimeout(guard);
    invoke('voice_cancel').catch(()=>{});
    setState('idle');
    opts.setText&&opts.setText(base);
  }
  const toggle=()=>{if(state==='idle')start();else if(state==='starting')cancel();else stop();};

  listen('voice',e=>{
    const p=e.payload||{};
    switch(p.type){
      case 'ready':
        // Push-to-talk starts from Rust, so the page learns about the session here.
        if(state==='idle'){base='';}
        setState('listening');break;
      case 'status':if(state==='idle'){base='';setState('starting');}break;
      case 'level':if(state==='idle')break;level(p.rms);break;
      case 'partial':
        if(state==='idle')break;
        if(state==='starting')setState('listening');
        opts.setText&&opts.setText(join(base,p.text||''));break;
      case 'final':{
        clearTimeout(guard);
        const text=(p.text||'').trim();
        const was=state;setState('idle');
        if(was==='idle')break;
        if(!text){opts.setText&&opts.setText(base);opts.onError&&opts.onError('I did not catch anything. Try again.');break;}
        const full=join(base,text);
        opts.setText&&opts.setText(full);
        opts.onFinal&&opts.onFinal(full,text);
        break;}
      case 'error':
        clearTimeout(guard);setState('idle');opts.setText&&opts.setText(base);
        opts.onError&&opts.onError(p.message||'Voice input failed.');break;
      case 'end':
        if(state!=='idle'){clearTimeout(guard);setState('idle');opts.setText&&opts.setText(base);}
        break;
    }
  });
  // Esc cancels the recording before anything else sees it.
  document.addEventListener('keydown',e=>{
    if(e.key==='Escape'&&state!=='idle'){e.preventDefault();e.stopImmediatePropagation();cancel();}
  },true);
  return {start,stop,cancel,toggle,get state(){return state;},get active(){return state!=='idle';},paintMics};
}
window.MMVoice={create,MIC,BARS};
})();
