/* Shared bits of the cursor pill (overlay.html and pillctl.html). */
window.MMPill=(()=>{
const ICONS='<i class="rip"></i><i class="rip b"></i><i class="mic"></i><i class="dot"></i><i class="spin"></i>'
 +'<span class="bars"><b></b><b></b></span>'
 +'<svg class="ring" viewBox="0 0 18 18"><circle class="bg" cx="9" cy="9" r="7"/><circle class="fg" cx="9" cy="9" r="7"/></svg>'
 +'<svg class="ck" viewBox="0 0 18 18"><path class="chk" d="M4.5 9.5l3 3 6-7"/></svg>'
 +'<svg class="er" viewBox="0 0 18 18"><path class="err" d="M5.5 5.5l7 7M12.5 5.5l-7 7"/></svg>';
function markup(){return '<span class="ic">'+ICONS+'</span><span class="tx"></span>';}
/* Fallback when an event has no `pill` text: cut a long step label to 28 characters. */
function short(t,n=28){t=String(t||'').replace(/\s+/g,' ').trim();return t.length<=n?t:t.slice(0,n-1).trimEnd()+'…';}
const shake=el=>el.animate&&el.animate([{translate:'0 0'},{translate:'-4px 0'},{translate:'4px 0'},{translate:'-3px 0'},{translate:'2px 0'},{translate:'0 0'}],{duration:380,easing:'ease-out'});
return {markup,short,shake};
})();
