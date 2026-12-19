/* The pill colour the person picked ("make the pill red"): tints the Island, the bar's pill and the
   call pill. Dark colours switch the text to white so it stays readable. Empty = the default glass. */
(()=>{
const T=window.__TAURI__;if(!T)return;
const {invoke}=T.core,{listen}=T.event;
const VARS=['--glass','--ink','--ink2','--ink3','--text','--glass-border'];
function apply(hex){
  const r=document.documentElement.style;
  VARS.forEach(v=>r.removeProperty(v));
  if(!/^#[0-9a-f]{6}$/i.test(hex||''))return;
  const n=parseInt(hex.slice(1),16),R=n>>16&255,G=n>>8&255,B=n&255;
  const dark=(0.2126*R+0.7152*G+0.0722*B)/255<0.55;
  r.setProperty('--glass',`color-mix(in srgb, ${hex} 70%, rgba(255,255,255,.5))`);
  r.setProperty('--glass-border',`color-mix(in srgb, ${hex} 60%, white)`);
  if(dark){r.setProperty('--ink','#fff');r.setProperty('--ink2','rgba(255,255,255,.78)');r.setProperty('--ink3','rgba(255,255,255,.58)');r.setProperty('--text','#fff');}
  else{r.setProperty('--ink','#0b1530');r.setProperty('--text','#0b1530');}
}
invoke('app_state').then(s=>apply(s&&s.settings&&s.settings.pill_color)).catch(()=>{});
listen('settings',e=>apply(e.payload&&e.payload.pill_color));
})();
