/* Push-to-talk voice input, shared by the main window and the command bar.
   Talks to the Rust commands voice_start / voice_stop / voice_cancel and listens for "voice" events. */
(()=>{
const {invoke}=window.__TAURI__.core,{listen}=window.__TAURI__.event;
const MIC='<svg class="i" viewBox="0 0 16 16"><rect x="5.9" y="1.8" width="4.2" height="7.6" rx="2.1"/><path d="M3.6 7.6a4.4 4.4 0 0 0 8.8 0M8 12v2.2"/></svg>';
const N=9;
const BARS=`<span class="vbars" aria-hidden="true">${'<i></i>'.repeat(N)}</span>`;

/* opts: target ('main'|'bar'), getText(), setText(t), onFinal(text), onError(msg), onState(state), canStart(),
   getContext() -> opaque token of where dictation started (e.g. the chat),
   sameContext(token) -> still the same place?, stash(token, text) -> keep text as the draft of that place. */
function create(opts){
  let state='idle',base='',guard=0;
  let sid=null,hi=0;           // current session id; highest session id ever seen (stale events are older)
  let starting=false,buffer=[],cancelAsked=false,gen=0; // gen: bumped per start and on cancel, so a superseded voice_start result is dropped
  let ctx=null,lastSet=null;   // where we started; the last text we wrote into the composer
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
  const here=()=>!opts.sameContext||opts.sameContext(ctx);
  // The composer still shows only what we wrote (or what was there at the start).
  const untouched=()=>here()&&opts.getText&&opts.getText()===(lastSet===null?base:lastSet);
  const write=t=>{lastSet=t;opts.setText&&opts.setText(t);};
  // Put the composer back as it was, but never over something the person typed.
  function restore(){if(lastSet!==null&&untouched())write(base);lastSet=null;}
  function endSession(){sid=null;starting=false;cancelAsked=false;buffer=[];clearTimeout(guard);}
  function arm(ms){clearTimeout(guard);guard=setTimeout(()=>{if(state==='finishing'){const id=sid;endSession();setState('idle');restore();opts.onError&&opts.onError('Voice input did not answer. Try again.');if(id!=null)invoke('voice_cancel',{session:id}).catch(()=>{});}},ms||12000);}
  async function start(){
    if(state!=='idle')return;
    if(opts.canStart&&!opts.canStart())return;
    base=opts.getText?opts.getText():'';ctx=opts.getContext?opts.getContext():null;lastSet=null;
    setState('starting');starting=true;buffer=[];cancelAsked=false;sid=null;
    const my=++gen;
    try{
      const id=await invoke('voice_start',{target:opts.target});
      hi=Math.max(hi,id);
      // Cancelled (and maybe restarted) while waiting: this session is dead, never adopt it.
      if(my!==gen){invoke('voice_cancel',{session:id}).catch(()=>{});if(state==='idle')endSession();return;}
      sid=id;starting=false;
      const queued=buffer;buffer=[];
      if(cancelAsked){invoke('voice_cancel',{session:id}).catch(()=>{});endSession();return;}
      queued.filter(p=>p.session===id).forEach(handle);
    }catch(e){if(my!==gen){if(state==='idle')endSession();return;}endSession();setState('idle');opts.onError&&opts.onError(typeof e==='string'?e:(e&&e.message)||String(e));}
  }
  function stop(){
    if(state==='idle'||state==='finishing')return;
    setState('finishing');arm();
    if(sid!=null)invoke('voice_stop',{session:sid}).catch(()=>{});
  }
  function cancel(){
    if(state==='idle')return;
    clearTimeout(guard);
    if(sid!=null)invoke('voice_cancel',{session:sid}).catch(()=>{});
    else if(starting){cancelAsked=true;gen++;}
    sid=null;
    setState('idle');
    restore();
  }
  const toggle=()=>{if(state==='idle')start();else if(state==='starting')cancel();else stop();};

  function handle(p){
    switch(p.type){
      case 'ready':
        // Only a session still starting may become "listening" (a late ready never undoes finishing).
        if(state==='idle'){base=opts.getText?opts.getText():'';ctx=opts.getContext?opts.getContext():null;lastSet=null;setState('starting');}
        if(state==='starting')setState('listening');
        break;
      case 'status':if(state==='idle'){base=opts.getText?opts.getText():'';ctx=opts.getContext?opts.getContext():null;lastSet=null;setState('starting');}break;
      case 'level':if(state==='idle')break;level(p.rms);break;
      /* A speech server is turning the recording into text: wait longer than usual. */
      case 'busy':if(state==='finishing')arm(Number(p.ms)||60000);break;
      case 'partial':
        if(state==='idle')break;
        if(state==='starting')setState('listening');
        if(untouched())write(join(base,p.text||''));
        break;
      case 'final':{
        clearTimeout(guard);
        const text=(p.text||'').trim();
        const was=state;const mine=untouched();const same=here();
        setState('idle');endSession();
        if(was==='idle')break;
        // Everything you said already ran while you were still talking: nothing left to send.
        if(!text&&p.early_consumed){restore();break;}
        if(!text){restore();opts.onError&&opts.onError('I did not catch anything. Try again.');break;}
        const full=join(base,text);
        if(mine){write(full);lastSet=null;opts.onFinal&&opts.onFinal(full,text);break;}
        // The composer or chat changed while we listened: keep the words, never auto-send.
        if(!same){
          lastSet=null;
          opts.stash&&opts.stash(ctx,full);
          opts.onError&&opts.onError('Dictation saved as a draft in the chat you started it in.');
        }else{
          const cur=opts.getText?opts.getText():'';
          write(join(cur,text));lastSet=null;
          opts.onError&&opts.onError('Added your dictation to the text you typed. Not sent.');
        }
        break;}
      case 'error':
        window.MMPerm&&MMPerm.fromError(p);
        endSession();setState('idle');restore();
        opts.onError&&opts.onError(p.message||'Voice input failed.');break;
      case 'end':
        if(state!=='idle'){endSession();setState('idle');restore();}else endSession();
        break;
    }
  }
  listen('voice',e=>{
    const p=e.payload||{};
    const s=p.session;
    if(s===0&&p.type==='error'){opts.onError&&opts.onError(p.message||'Voice input failed.');return;} // could not even start
    if(typeof s!=='number')return;
    if(sid===null){
      if(starting){buffer.push(p);return;}          // our own start(): wait for its id
      // Push-to-talk starts in Rust: adopt a session newer than anything we have seen.
      if(s>hi&&(p.type==='ready'||p.type==='status')){hi=s;sid=s;handle(p);}
      return;
    }
    if(s!==sid)return;                                 // another session's event
    handle(p);
  });
  // Esc cancels the recording before anything else sees it.
  document.addEventListener('keydown',e=>{
    if(e.key==='Escape'&&state!=='idle'){e.preventDefault();e.stopImmediatePropagation();cancel();}
  },true);
  return {start,stop,cancel,toggle,get state(){return state;},get active(){return state!=='idle';},paintMics};
}
window.MMVoice={create,MIC,BARS};
})();
