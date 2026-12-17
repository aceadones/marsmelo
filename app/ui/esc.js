/* One place that turns text into safe HTML.
   Model replies, window titles, file names, connector and release text can hold anything,
   so every piece of it that goes into a template for innerHTML passes through esc() first.
   (textContent never needs it.) Used by the settings window and the command bar; the node
   tests in app/tests/ui check it and look for templates that skip it. */
(function(root){
'use strict';
const MAP={'&':'&amp;','<':'&lt;','>':'&gt;','"':'&quot;',"'":'&#39;','`':'&#96;'};
/* Text for an element or a quoted attribute. null and undefined become empty. */
const esc=s=>String(s==null?'':s).replace(/[&<>"'`]/g,c=>MAP[c]);
/* A number for an attribute or a style value: anything that is not a finite number becomes 0. */
const num=v=>{const n=Number(v);return Number.isFinite(n)?String(n):'0';};
const api={esc,num};
if(typeof module==='object'&&module.exports)module.exports=api;
else root.MMEsc=api;
})(typeof window!=='undefined'?window:globalThis);
