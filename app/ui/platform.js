/* Which computer this is, and Mac wording on a PC.
   The screens are written with Mac words ("your Mac", ⌘N, "menu bar"). On Windows this file
   rewrites them as they appear, hides the Mac-only permission rows, and marks <html class="win">
   so the CSS can adjust. On a Mac it does nothing. Add ?platform=win to a dev URL to preview. */
(function(){
  const ua=(navigator.userAgentData&&navigator.userAgentData.platform)||navigator.platform||navigator.userAgent||'';
  const forced=/[?&]platform=(win|mac)/.exec(location.search);
  const win=forced?forced[1]==='win':/win/i.test(ua)&&!/darwin/i.test(ua);
  window.MMPlat={win,mac:!win};
  if(!win)return;
  document.documentElement.classList.add('win');

  /* Longest first. Order matters: possessives and phrases before the bare word. */
  const MAP=[
    [/⌥Space/g,'Ctrl+Alt+Space'],
    [/⌘⇧([A-Z0-9])/g,'Ctrl+Shift+$1'],
    [/⌘([A-Z0-9,.\[\]])/g,'Ctrl+$1'],
    [/⌘/g,'Ctrl'],[/⌥/g,'Alt'],[/⌃/g,'Ctrl'],[/⇧/g,'Shift'],
    [/Screen & System Audio Recording/g,'Settings'],
    [/System Settings/g,'Settings'],
    [/Keychain Access/g,'Credential Manager'],
    [/Keychain/g,'Credential Manager'],
    [/menu bar/g,'system tray'],[/Menu bar/g,'System tray'],
    [/\bFinder\b/g,'File Explorer'],
    [/\bSafari\b/g,'Edge'],
    [/\bSpotlight\b/g,'Search'],
    [/macOS/g,'Windows'],
    [/\b([Tt])he Mac\b/g,'$1he PC'],
    [/\b([Yy])our Mac\b/g,'$1our PC'],
    [/\b([Tt])his Mac\b/g,'$1his PC'],
    [/\bMac\b/g,'PC'],
  ];
  const text=s=>{let o=s;for(const [a,b] of MAP)o=o.replace(a,b);return o;};
  window.MMPlat.text=text;

  const ATTRS=['title','placeholder','aria-label'];
  const HIDE=new Set(['Accessibility','Screen Recording','Microphone','Speech Recognition','Automation','Switched on but still says Needed?','Language']);
  let busy=false;

  function fix(root){
    const w=document.createTreeWalker(root,NodeFilter.SHOW_TEXT,{acceptNode:n=>{const p=n.parentNode&&n.parentNode.nodeName;return p==='SCRIPT'||p==='STYLE'||p==='TEXTAREA'?NodeFilter.FILTER_REJECT:NodeFilter.FILTER_ACCEPT;}});
    const nodes=[];while(w.nextNode())nodes.push(w.currentNode);
    for(const n of nodes){const t=text(n.nodeValue);if(t!==n.nodeValue)n.nodeValue=t;}
    if(root.querySelectorAll){
      for(const el of root.querySelectorAll('[title],[placeholder],[aria-label]'))for(const a of ATTRS){const v=el.getAttribute(a);if(v){const t=text(v);if(t!==v)el.setAttribute(a,t);}}
      for(const row of root.querySelectorAll('.row')){
        const b=row.querySelector('.lbl>b');
        if(b&&HIDE.has(b.textContent.trim()))row.hidden=true,row.style.display='none';
      }
      const perms=root.querySelector&&root.querySelector('#perms');
      if(perms&&[...perms.querySelectorAll('.row')].every(r=>r.hidden)){
        perms.style.display='none';const h=perms.previousElementSibling;if(h&&h.tagName==='H2')h.style.display='none';
      }
    }
    if(document.title){const t=text(document.title);if(t!==document.title)document.title=t;}
  }

  function run(){
    if(busy)return;busy=true;
    try{fix(document.body);}finally{busy=false;}
  }
  function start(){
    run();
    new MutationObserver(()=>{if(!busy)requestAnimationFrame(run);}).observe(document.body,{childList:true,subtree:true,characterData:true});
  }
  if(document.body)start();else document.addEventListener('DOMContentLoaded',start);
})();
