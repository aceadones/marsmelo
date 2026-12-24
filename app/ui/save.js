/* Saving the settings object: one save at a time, nothing lost, and what the page shows is what was saved.
   Plain logic with everything passed in, so it is tested without a browser (app/tests/ui). */
(root=>{
'use strict';
/* A change that weakens a protection or sends data somewhere new is refused by save_settings with this word.
   It then goes through save_settings_confirmed, which shows the system's own "are you sure" box without
   stopping the rest of the app while it waits. */
const NEEDS_CONFIRM='confirm-needed';
const confirmable=invoke=>async(c,a)=>{
  try{return await invoke(c,a);}
  catch(e){if(c==='save_settings'&&e===NEEDS_CONFIRM)return invoke('save_settings_confirmed',a);throw e;}
};
/* send(settings) resolves to true when saved; reload() fetches what is really saved. */
function saver({get,set,send,reload,toast,after,delay=450}){
  let timer,pending=false,running=null,msg='Saved',seen=null,stamp=0;
  const busy=()=>pending||!!running;
  async function once(){
    const m=msg,sent=JSON.parse(JSON.stringify(get()));msg='Saved';pending=false;
    const ok=await send(get());stamp++;
    if(ok){toast(m);return;}
    /* Refused or cancelled: the page must not go on showing that change. What was changed since stays. */
    seen=null;const saved=await reload();if(!saved)return;
    const now=get(),same=k=>JSON.stringify(now[k])===JSON.stringify(sent[k]);
    for(const k of Object.keys(now))if(!same(k))saved[k]=now[k];
    stamp++;set(saved,true);
  }
  async function flush(){
    clearTimeout(timer);
    if(running){await running;return flush();}
    if(!pending)return;
    running=(async()=>{while(pending){clearTimeout(timer);await once();}})();
    try{await running;}finally{running=null;}
    if(seen&&!pending)set(seen,false);
    seen=null;after();
  }
  return {
    busy,flush,
    /* For a page that asks for the settings itself: an answer that was on its way while something was
       changed or saved is old, and must not be put back. usage: const ok=sv.asking(); ...await...; if(ok())use(it) */
    asking(){const at=stamp;return()=>at===stamp&&!busy();},
    queue(m){stamp++;pending=true;if(m)msg=m;clearTimeout(timer);timer=setTimeout(flush,delay);},
    /* Settings changed elsewhere (menu bar, another window): used now, or once our own save is done. */
    incoming(s){stamp++;if(busy())seen=s;else set(s,false);}
  };
}
const api={confirmable,saver,NEEDS_CONFIRM};
if(typeof module!=='undefined'&&module.exports)module.exports=api;else root.MMSave=api;
})(typeof window!=='undefined'?window:globalThis);
