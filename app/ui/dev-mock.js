/* Dev-only fake of the Tauri backend so the UI can be previewed in a normal browser. */
(()=>{
/* Only for a normal browser: inside the app Tauri has already put the real thing there. */
if(window.__TAURI__)return;
const now=()=>Math.floor(Date.now()/1000);
const L={};
const emit=(ev,payload)=>(L[ev]||[]).slice().forEach(f=>{try{f({event:ev,payload})}catch(e){console.error(e)}});
const listen=async(ev,f)=>{(L[ev]=L[ev]||[]).push(f);return()=>{L[ev]=L[ev].filter(x=>x!==f)}};
const mm=p=>emit('mm',p);
const sleep=ms=>new Promise(r=>setTimeout(r,ms));

const defaultRules=()=>[['com.1password.1password','app','1Password'],['com.bitwarden.desktop','app','Bitwarden'],['com.apple.keychainaccess','app','Keychain Access'],['com.apple.systempreferences','app','System Settings'],['com.apple.Terminal','app','Terminal'],['com.googlecode.iterm2','app','iTerm'],['chase.com','site','Chase'],['bankofamerica.com','site','Bank of America'],['paypal.com','site','PayPal'],['revolut.com','site','Revolut'],['coinbase.com','site','Coinbase']].map(([key,kind,label])=>({key,kind,level:'ask',label,is_default:true}));
const db={
  rules:defaultRules(),
  settings:{early_start:true,away:false,local_only:/local=1/.test(location.search),daily_cap_usd:/budget=/.test(location.search)?5:0,action_speed:'balanced',legacy_pills:false,provider:'openrouter',base_url:'https://api.example.com/v1',brain_model:'google/gemini-2.5-flash',checker_model:'',grounder_model:'',locator_model:'',fast_mode:true,mouse_speed:'normal',mode:'background',confirm_seconds:4,always_ask:false,remote_can_use_connectors:false,takeover:true,practice:false,learn:true,max_rounds:30,custom_instructions:'Keep replies short. Prefer Safari.',delegate_writes:false,hotkey:'Alt+Space',voice_locale:'',stt_provider:/stt=1/.test(location.search)?'server':'mac',stt_base_url:/stt=1/.test(location.search)?'http://127.0.0.1:8080/v1':'',stt_model:'whisper-1',voice_auto_send:true,speak_replies:'when_asked',speech_voice:'',speech_rate:1,update_channel:/channel=beta/.test(location.search)?'beta':'stable',push_to_talk_hotkey:'Alt+Shift+Space',theme:(/theme=(light|dark)/.exec(location.search)||[0,'system'])[1],remote_enabled:false,relay_url:'http://127.0.0.1:8787',relay_embedded:true,relay_lan:false,onboarded:!/onboard/.test(location.search)?true:false},
  has_key:true,
  perms:{accessibility:true,screen_recording:false},
  running:false,
  chats:[
    {id:3,title:'Email Sam about Friday',created_at:now()-3600*3,updated_at:now()-3600*2},
    {id:2,title:'Open Safari and go to apple.com',created_at:now()-86400,updated_at:now()-86000},
    {id:1,title:'Tidy my Downloads folder',created_at:now()-86400*4,updated_at:now()-86400*4}],
  messages:{
    3:[{id:1,chat_id:3,role:'user',content:'Write a new email to sam@example.com saying we can meet on Friday at 10.',meta:null,created_at:now()-3700},
       {id:2,chat_id:3,role:'assistant',content:'I drafted the email to sam@example.com in Mail and left it open for you to review before sending. Subject: "Friday at 10".',meta:{run_id:11,status:'done',steps:7,cost_usd:0.0042,ms:18400},created_at:now()-3600}],
    2:[{id:3,chat_id:2,role:'user',content:'Open Safari and go to apple.com',meta:null,created_at:now()-86400},
       {id:4,chat_id:2,role:'assistant',content:'Safari is open on apple.com.',meta:{run_id:10,status:'done',steps:3,cost_usd:0.0011,ms:6200},created_at:now()-86000}],
    1:[]},
  memories:[
    {id:1,kind:'user',content:'Prefers short replies, no emojis.',source:'chat',uses:4,created_at:now()-86400*3,last_used:now()-3600},
    {id:2,kind:'user',content:'Works in Safari; calendar is in Fantastical.',source:'run 8',uses:1,created_at:now()-86400*2,last_used:null},
    {id:3,kind:'note',content:'Sam\'s email is sam@example.com',source:'chat',uses:2,created_at:now()-86400,last_used:now()-7200}],
  skills:[
    {id:1,name:'Open a website in Safari',trigger:'open <site> in safari',steps_json:JSON.stringify(['Activate Safari','Press ⌘L','Type the address','Press Return']),uses:5,successes:5,created_at:now()-86400*3,updated_at:now()-3600},
    {id:2,name:'Draft an email in Mail',trigger:'write an email to <person>',steps_json:JSON.stringify(['Open Mail','Press ⌘N','Fill To, Subject, Body']),uses:2,successes:1,created_at:now()-86400*2,updated_at:now()-7200}],
  tg:{enabled:false,token:null,chats:[{id:42,name:'Amal'}]},
  dreamLog:[{at:now()-3600*5,merged:2,deleted:1,changes:['Merged 2 notes into: Prefers short replies','Forgot: Mail window was blue']}],
  skillFiles:[
    {name:'mail-write-and-send',description:'Write an email in Mail and send it',apps:['Mail'],triggers:['email','mail'],body:'1. open_app Mail…',content:'---\nname: mail-write-and-send\ndescription: Write an email in Mail and send it\napps: [Mail]\ntriggers: [email, mail]\n---\n1. open_app Mail, then press New Message.\n2. Fill To, Subject and body.\n'},
    {name:'notes-create-a-note',description:'Create a new note in Notes',apps:['Notes'],triggers:['note'],body:'1. open_app Notes…',content:'---\nname: notes-create-a-note\ndescription: Create a new note in Notes\napps: [Notes]\ntriggers: [note]\n---\n1. open_app Notes, press New Note.\n'}],
  schedules:[
    {id:1,name:'Morning news',task:'Open Safari and read the top headlines',spec:'every day at 9am',human:'Every day at 9:00 AM',enabled:true,next_run:now()+3600*14,last_run:now()-3600*10,last_status:'done',created_at:now()-86400*5}],
  connectors:[{id:3,name:'Notion',kind:'mcp-http',command:'https://notion.example.com/mcp',args:[],env:{OAUTH:''},enabled:true,created_at:now()-3600},
              {id:4,name:'Linear',kind:'mcp-http',command:'https://linear.example.com/mcp',args:[],env:{OAUTH:''},enabled:true,created_at:now()-3600},
              {id:1,name:'Filesystem',kind:'mcp-stdio',command:'npx',args:['-y','@modelcontextprotocol/server-filesystem','/Users/demo/Documents'],env:{},enabled:true,created_at:now()-86400},
              {id:2,name:'Notes bridge',kind:'mcp-stdio',command:'notes-mcp',args:[],env:{TOKEN:'x'},enabled:true,created_at:now()-86400}],
  status:[{id:3,name:'Notion',enabled:true,running:true,tools:['notion-search','notion-fetch','notion-create-pages','notion-update-page'],error:null},
          {id:4,name:'Linear',enabled:true,running:false,tools:[],error:'Linear needs you to sign in. Press Sign in.'},
          {id:1,name:'Filesystem',enabled:true,running:true,tools:['read_file','write_file','list_directory','search_files'],error:null},
          {id:2,name:'Notes bridge',enabled:true,running:false,tools:[],error:'spawn notes-mcp ENOENT'}],
  runs:[
    {id:11,chat_id:3,task:'Write a new email to sam@example.com',provider:'openrouter',model:'google/gemini-2.5-flash',status:'done',summary:'Drafted',steps:7,cost_usd:0.0042,tokens_in:21000,tokens_out:900,started_at:now()-3700,finished_at:now()-3680},
    {id:10,chat_id:2,task:'Open Safari and go to apple.com',provider:'openrouter',model:'google/gemini-2.5-flash',status:'done',summary:'Done',steps:3,cost_usd:0.0011,tokens_in:8000,tokens_out:300,started_at:now()-86400,finished_at:now()-86390},
    {id:9,chat_id:1,task:'Tidy my Downloads folder',provider:'openrouter',model:'anthropic/claude-sonnet',status:'gave_up',summary:'',steps:14,cost_usd:0.092,tokens_in:90000,tokens_out:2100,started_at:now()-86400*4,finished_at:now()-86400*4+90}],
  inst_sug:[{id:1,phrase:'bring up the notes thing',action_json:'{}',label:'Open Notes',count:3,last_seen:now()},{id:2,phrase:'make it scroll a lot',action_json:'{}',label:'Scroll down',count:2,last_seen:now()}],
  inst_sc:[{id:9,phrase:'jot something down',norm:'jot something down',action_json:'{}',label:'Open Notes',created_at:now()}],
  nextId:100,
  tl:{
    qs:[{id:1,run_id:21,question:'Which folder should I tidy: Downloads or Desktop?',reason:'Needs your answer',created_at:now()-3600*2,resolved_at:null,answer:null},
        {id:2,run_id:21,question:'May I go ahead? This will send: "Send"',reason:'Needs your OK',created_at:now()-3600*2+20,resolved_at:null,answer:null}],
    runs:[
      {id:23,chat_id:3,task:'Email Sam that I am running 10 minutes late',provider:'openrouter',model:'google/gemini-2.5-flash',status:'done',summary:'Drafted the email to Sam in Mail and sent it after the countdown.',steps:6,cost_usd:0.0042,tokens_in:21000,tokens_out:900,started_at:now()-1500,finished_at:now()-1481,origin:'local',mode_intent:'do',early:true,
       saw:['Mail: Inbox (42 elements)','Mail: New Message (18 elements)','Mail: New Message (19 elements)']},
      {id:22,chat_id:2,task:'Open Safari and go to apple.com',provider:'instant',model:'instant',status:'done',summary:'Opened Safari.',steps:2,cost_usd:0,tokens_in:0,tokens_out:0,started_at:now()-4000,finished_at:now()-3999,origin:'local',mode_intent:'',early:false,saw:[]},
      {id:21,chat_id:null,task:'Morning tidy: sort my Downloads folder',provider:'openrouter',model:'google/gemini-2.5-flash',status:'done',summary:'Moved 3 old installers to the Trash. Two questions are waiting for you.',steps:5,cost_usd:0.0118,tokens_in:30000,tokens_out:1400,started_at:now()-3600*2-120,finished_at:now()-3600*2,origin:'scheduled',mode_intent:'do',early:false,saw:['Finder: Downloads (64 elements)']},
      {id:20,chat_id:1,task:'Where is the Print button in Pages?',provider:'openrouter',model:'google/gemini-2.5-flash',status:'done',summary:'Pointed at File, then Print.',steps:2,cost_usd:0.0021,tokens_in:9000,tokens_out:300,started_at:now()-86400-3000,finished_at:now()-86400-2990,origin:'phone',mode_intent:'show',early:false,saw:['Pages: Untitled (88 elements)']},
      {id:19,chat_id:1,task:'Fill in the expenses form on the intranet',provider:'openrouter',model:'anthropic/claude-sonnet-4.5',status:'failed',summary:'The form never finished loading.',steps:4,cost_usd:0.061,tokens_in:70000,tokens_out:1900,started_at:now()-86400*2,finished_at:now()-86400*2+95,origin:'local',mode_intent:'do',early:false,saw:['Safari: Intranet (120 elements)']}],
    steps:{
      23:[{run_id:23,idx:1,tool:'bridge',label:'Write an email to sam@example.com',status:'ok',detail:'',started_at:now()-1498,finished_at:now()-1496,undo:null,undone_at:null},
          {run_id:23,idx:2,tool:'set_text',label:'Fill Subject: Running 10 minutes late',status:'ok',detail:'',started_at:now()-1495,finished_at:now()-1494,undo:null,undone_at:null},
          {run_id:23,idx:3,tool:'set_text',label:'Fill the message body',status:'ok',detail:'',started_at:now()-1493,finished_at:now()-1491,undo:null,undone_at:null},
          {run_id:23,idx:4,tool:'press',label:'Press Send',status:'ok',detail:'Sent after the 3 second countdown',started_at:now()-1488,finished_at:now()-1484,undo:null,undone_at:null}],
      21:[{run_id:21,idx:1,tool:'bridge',label:'Move old-installer.dmg to the Trash',status:'ok',detail:'',started_at:now()-3600*2-100,finished_at:now()-3600*2-99,undo:'{"kind":"untrash"}',undone_at:null},
          {run_id:21,idx:2,tool:'bridge',label:'Move Screenshot 2024-01-02.png to the Trash',status:'ok',detail:'',started_at:now()-3600*2-90,finished_at:now()-3600*2-89,undo:'{"kind":"untrash"}',undone_at:now()-3600},
          {run_id:21,idx:3,tool:'ask_user',label:'Ask: Which folder should I tidy: Downloads or Desktop?',status:'skipped',detail:'Queued for when you are back',started_at:now()-3600*2-60,finished_at:now()-3600*2-60,undo:null,undone_at:null},
          {run_id:21,idx:4,tool:'press',label:'Press Delete',status:'skipped',detail:'Queued for when you are back',started_at:now()-3600*2-40,finished_at:now()-3600*2-40,undo:null,undone_at:null}],
      19:[{run_id:19,idx:1,tool:'press',label:'Press Expenses',status:'ok',detail:'',started_at:now()-86400*2+5,finished_at:now()-86400*2+6,undo:null,undone_at:null},
          {run_id:19,idx:2,tool:'set_text',label:'Fill Amount',status:'failed',detail:'not on screen',started_at:now()-86400*2+40,finished_at:now()-86400*2+41,undo:null,undone_at:null}]}
  }
};
if(/[?&]fresh=1/.test(location.search)){
  db.has_key=false;db.settings.onboarded=false;db.settings.custom_instructions='';
  for(const key of ['chats','memories','skills','runs','schedules','connectors','status','skillFiles','inst_sug','inst_sc','dreamLog'])db[key]=[];
  db.messages={};db.tl={qs:[],runs:[],steps:{}};db.tg={enabled:false,token:null,chats:[]};
}
// First-run previews: ?onboard&perms=missing|some|all&key=saved (default: missing, no key).
// &mic=denied|notDetermined simulates a microphone prompt that cannot grant access.
const firstRun=new URLSearchParams(location.search);
const obPreview=firstRun.has('onboard');
const persistPreview=obPreview&&firstRun.get('persist')==='1';
let obMic='notDetermined';
const obMicResult=firstRun.get('mic')||'authorized';
if(obPreview){
  const perms=firstRun.get('perms');
  db.perms={accessibility:perms==='some'||perms==='all',screen_recording:perms==='all'};
  obMic=perms==='all'?'authorized':obMicResult==='denied'?'denied':'notDetermined';
  db.has_key=firstRun.get('key')==='saved';
  db.chats=[];db.messages={};db.settings.custom_instructions='';
  if(persistPreview)try{const saved=sessionStorage.getItem('onboarding:'+location.search);
    if(saved){const o=JSON.parse(saved);db.settings=o.settings;db.has_key=o.has_key;}
  }catch(e){}
}
function persistOnboarding(){
  if(persistPreview)try{sessionStorage.setItem('onboarding:'+location.search,JSON.stringify({settings:db.settings,has_key:db.has_key}));}catch(e){}
}
const MODELS=[
  {id:'google/gemini-2.5-flash',name:'Gemini 2.5 Flash',context:1048576,prompt_per_m:0.3,completion_per_m:2.5,image_input:true,tools:true,free:false},
  {id:'google/gemini-2.5-flash-lite',name:'Gemini 2.5 Flash Lite',context:1048576,prompt_per_m:0.1,completion_per_m:0.4,image_input:true,tools:true,free:false},
  {id:'anthropic/claude-sonnet-4.5',name:'Sonnet 4.5',context:200000,prompt_per_m:3,completion_per_m:15,image_input:true,tools:true,free:false},
  {id:'qwen/qwen2.5-vl-72b:free',name:'Qwen2.5 VL 72B',context:32768,prompt_per_m:0,completion_per_m:0,image_input:true,tools:false,free:true},
  {id:'meta-llama/llama-3.3-70b:free',name:'Llama 3.3 70B',context:131072,prompt_per_m:0,completion_per_m:0,image_input:false,tools:true,free:true},
  {id:'openai/gpt-4o-mini',name:'GPT-4o mini',context:128000,prompt_per_m:0.15,completion_per_m:0.6,image_input:true,tools:true,free:false}];
/* A few of the real catalogue's entries (crates/mm-mcp/src/catalogue.json), enough to see the page. */
const rem=(id,name,category,description,auth='oauth',note)=>({id,name,category,description,note,kind:'remote',url:'https://'+id+'.example.com/mcp',args:[],env_keys:[],auth:{type:auth}});
const loc=(id,name,category,description,command,args,env_keys=[],page)=>({id,name,category,description,kind:'local',command,args,env_keys,auth:{type:env_keys.length?'key':'none',page}});
const CATALOGUE={checked:'2026-12-28',servers:[
  rem('notion','Notion','Work','Search, read and write your Notion pages.'),
  rem('linear','Linear','Work','Find, create and update issues and projects.'),
  rem('atlassian','Atlassian','Work','Jira issues and Confluence pages.'),
  {...rem('github','GitHub','Code','Repositories, issues and pull requests.','key'),auth:{type:'key',header:'Authorization',prefix:'Bearer ',label:'Personal access token',page:'https://github.com/settings/personal-access-tokens/new'}},
  rem('vercel','Vercel','Code','Projects, deployments and logs.','oauth','Vercel only lets apps it has approved sign in, so this may not work yet.'),
  rem('context7','Context7','Code','Up-to-date documentation for code libraries.','none'),
  rem('firecrawl','Firecrawl','Search and web','Search the web and read any page.'),
  loc('brave-search','Brave Search','Search and web','Web and local search with Brave.','npx',['-y','@brave/brave-search-mcp-server'],['BRAVE_API_KEY'],'https://api-dashboard.search.brave.com/app/keys'),
  rem('canva','Canva','Design','Find, create and export your designs.','oauth','Canva may not let Marsmelo sign in yet.'),
  loc('filesystem','Filesystem','Files','Read and write files in a folder you choose.','npx',['-y','@modelcontextprotocol/server-filesystem','{path}']),
  rem('supabase','Supabase','Data','Your databases and projects.'),
  rem('stripe','Stripe','Money','Customers, payments and invoices.'),
  rem('cloudinary','Cloudinary','Home and media','Manage your pictures and videos.')]};

let run=null;
function aborted(){if(run&&run.abort)throw new Error('abort')}
async function w(ms){const end=Date.now()+ms;while(Date.now()<end){aborted();await sleep(Math.min(60,end-Date.now()));}aborted();}
function saveChat(chatId,task){
  let c=db.chats.find(c=>c.id===chatId);
  if(!c){c={id:db.nextId++,title:task.slice(0,48),created_at:now(),updated_at:now()};db.chats.unshift(c);db.messages[c.id]=[];}
  return c;
}
async function simulate(task,chatId){
  const c=saveChat(chatId,task);
  db.messages[c.id].push({id:db.nextId++,chat_id:c.id,role:'user',content:task,meta:null,created_at:now()});
  run={abort:false,approve:null,answer:null,t0:Date.now()};
  db.running=true;
  const R=run;
  mm({type:'run_started',run_id:db.nextId,chat_id:c.id,task,brain:db.settings.brain_model,desktop:db.settings.practice?'practice':'mac'});
  let cost=0;
  const usage=()=>{cost+=0.0007;mm({type:'usage',tokens_in:Math.round(cost*3e6),tokens_out:Math.round(cost*1e5),cost_usd:cost});};
  let stepsDone=0,status='done',summary='';
  const step=(index,label,st,detail)=>mm({type:'step',index,tool:'ui',label,status:st,detail:detail||''});
  try{
    mm({type:'status',text:'Looking at your screen…'});await w(500);
    mm({type:'screen',app:'Safari',window:'Start Page',elements:142,ms:310});usage();
    mm({type:'thinking',round:1});await w(900);
    mm({type:'brain_reply',ms:880,first_token_ms:240,steps:4});usage();
    mm({type:'text',text:'I will open Safari, '});await w(250);mm({type:'text',text:'then work through your request step by step.'});
    mm({type:'say',text:'On it. Starting with Safari.'});
    step(0,'Activate Safari','running');mm({type:'cursor',x:640,y:820,phase:'move'});await w(700);step(0,'Activate Safari','ok');stepsDone++;
    step(1,'Click the address bar','running');mm({type:'cursor',x:720,y:62,phase:'move'});mm({type:'highlight',rect:{x:420,y:44,w:600,h:36},label:'Address bar'});await w(900);
    mm({type:'cursor',x:720,y:62,phase:'click'});step(1,'Click the address bar','ok');stepsDone++;usage();
    if(/pause/i.test(task)){mm({type:'paused',reason:'you moved the mouse'});await w(1800);mm({type:'resumed'});}
    step(2,'Type the address','running');await w(800);step(2,'Type the address','ok','apple.com');stepsDone++;
    if(/code|delegate/i.test(task)){
      mm({type:'delegate',agent:'codex',text:'$ ls -la\ntotal 8\ndrwxr-xr-x  3 you  staff   96 Dec 16 09:00 .\n'});await w(700);
      mm({type:'delegate',agent:'codex',text:'$ git status\nOn branch main\nnothing to commit\n'});await w(500);
    }
    if(/ask/i.test(task)){
      mm({type:'ask_user',question:'Which Sam do you mean: Sam Lee or Sam Okafor?'});
      const a=await new Promise(res=>{R.answer=res;});aborted();
      mm({type:'say',text:'Got it: '+a});
    }
    if(!/noconfirm/i.test(task)){
      const sec=db.settings.confirm_seconds||4;
      step(3,'Press Return to send the message','running');
      mm({type:'confirm',id:7,reason:'This will send an email. Sending can\'t be undone.',seconds:sec,needs_click:!!db.settings.always_ask});
      const ok=await new Promise(res=>{R.approve=res;R.tm=setTimeout(()=>{if(!db.settings.always_ask)res(true)},sec*1000);});
      clearTimeout(R.tm);aborted();
      mm({type:'confirm_resolved',id:7,approved:ok});
      if(!ok){step(3,'Press Return to send the message','cancelled');status='stopped';summary='Cancelled before sending.';throw new Error('cancelled');}
      mm({type:'cursor',x:900,y:600,phase:'click'});await w(500);step(3,'Press Return to send the message','ok');stepsDone++;
    }
    step(4,'Verify the page loaded','running');await w(700);step(4,'Verify the page loaded','failed','Could not find the page title; retrying');
    step(5,'Verify the page loaded (retry)','running');await w(600);step(5,'Verify the page loaded (retry)','ok');stepsDone+=1;usage();
    mm({type:'remembered',kind:'user',content:'Opens apple.com often',id:null});
    mm({type:'learned',skill:{name:'Open apple.com in Safari'}});
    mm({type:'cursor',x:0,y:0,phase:'hide'});
    summary='Done. Safari is open on apple.com and the task you asked for is complete.';
  }catch(e){
    if(e.message==='abort'){status='stopped';summary='Stopped.';}
    else if(e.message!=='cancelled')throw e;
  }
  const ms=Date.now()-R.t0;
  db.messages[c.id].push({id:db.nextId++,chat_id:c.id,role:'assistant',content:summary,meta:{run_id:db.nextId,status,steps:stepsDone,cost_usd:cost,ms},created_at:now()});
  c.updated_at=now();
  db.runs.unshift({id:db.nextId++,chat_id:c.id,task,provider:db.settings.provider,model:db.settings.brain_model,status,summary,steps:stepsDone,cost_usd:cost,tokens_in:Math.round(cost*3e6),tokens_out:Math.round(cost*1e5),started_at:now()-Math.round(ms/1000),finished_at:now()});
  db.running=false;run=null;
  mm({type:'finished',run_id:db.nextId,status,summary,steps:stepsDone,cost_usd:cost,ms});
  return c.id;
}
/* ---- Connect a model (mirrors the Rust ConnectReport / SpeedReport JSON) ---- */
const usdFmt=x=>{let s=x>=10?x.toFixed(0):x>=0.1?x.toFixed(2):x>=0.01?x.toFixed(3):x.toFixed(4);if(s.includes('.'))s=s.replace(/0+$/,'').replace(/\.$/,'');return s||'0';};
const cmEst=(pi,po,approx,free)=>{
  if(free)return {per_task:0,per_hour:0,free:true,approx:false,known:true,label:'Free (runs on this Mac)'};
  const t=pi*8000/1e6+po*300/1e6;
  return {per_task:t,per_hour:t*60,free:false,approx:!!approx,known:true,label:`≈ $${usdFmt(t)} per task · ≈ $${usdFmt(t*60)} per hour of steady use (60 tasks)${approx?' · approx. price':''}`};};
const cmModel=(id,name,ctx,pi,po,o={})=>({id,name,context:ctx,price_in:pi,price_out:po,price_approx:!!o.approx,tools:o.tools===undefined?null:o.tools,free:!!o.free,estimate:cmEst(pi,po,o.approx,o.free),rank:o.rank||null,why:o.why||null,warning:o.warning||null});
const CM_SETS={
  openrouter:()=>({provider:{kind:'openrouter',label:'OpenRouter',base_url:'https://openrouter.ai/api/v1',needs_key:true,supported:true,note:null},openrouter:true,
    models:[cmModel('deepseek/deepseek-v4.1-flash-1214','DeepSeek V4.1 Flash',131072,0.14,0.28,{tools:true,rank:1,why:'Fast and cheap with good tool calling'}),
      cmModel('google/gemma-4-26b-a4b-it','Gemma 4 26B',65536,0.06,0.2,{tools:true,rank:2,why:'Very cheap, quick, handles tools'}),
      cmModel('google/gemini-2.5-flash','Gemini 2.5 Flash',1048576,0.3,2.5,{tools:true,rank:3,why:'Quick Google model with good tool calling'}),
      cmModel('anthropic/claude-haiku-4.5','Claude Haiku 4.5',200000,1,5,{tools:true,rank:4,why:"Anthropic's fast model, reliable tool calling"}),
      cmModel('openai/gpt-5-mini','GPT-5 mini',400000,0.25,2,{tools:true,rank:5,why:"OpenAI's small, quick model"}),
      cmModel('anthropic/claude-sonnet-4.5','Claude Sonnet 4.5',200000,3,15,{tools:true}),
      cmModel('qwen/qwen3.5-35b','Qwen 3.5 35B',131072,0.1,0.3,{tools:true}),
      cmModel('meta-llama/llama-3.3-70b:free','Llama 3.3 70B (free)',131072,0,0,{tools:true,free:true}),
      cmModel('mistralai/mistral-small-latest','Mistral Small',32768,0.1,0.3,{tools:false})],
    selected:null,notice:null,attempts:[]}),
  deepseek:()=>({provider:{kind:'deepseek',label:'DeepSeek',base_url:'https://api.deepseek.com',needs_key:true,supported:true,note:null},openrouter:false,
    models:[cmModel('deepseek-chat','deepseek-chat',null,0.28,0.42,{approx:true,rank:1,why:'The fast one: answers right away'}),
      cmModel('deepseek-reasoner','deepseek-reasoner',null,0.28,0.42,{approx:true,rank:2,why:'Thinks before every step',warning:'Too slow for step-by-step control: it reasons for many seconds on every step. Use deepseek-chat.'})],
    selected:null,notice:null,attempts:[]}),
  gemini:()=>({provider:{kind:'gemini',label:'Google Gemini',base_url:'https://generativelanguage.googleapis.com/v1beta/openai',needs_key:true,supported:true,note:null},openrouter:false,
    models:[cmModel('gemini-2.5-flash','Gemini 2.5 Flash',1048576,0.3,2.5,{approx:true,rank:1,why:'Quick and cheap with good tool calling'}),
      cmModel('gemini-2.5-flash-lite','Gemini 2.5 Flash Lite',1048576,0.1,0.4,{approx:true,rank:2,why:'The cheapest Gemini'}),
      cmModel('gemini-2.5-pro','Gemini 2.5 Pro',1048576,1.25,10,{})],selected:null,notice:null,attempts:[]}),
  local:()=>({provider:{kind:'ollama',label:'Ollama (this Mac)',base_url:'http://localhost:11434/v1',needs_key:false,supported:true,note:null},openrouter:false,
    models:[cmModel('qwen3:32b','qwen3:32b',null,0,0,{free:true,rank:1,why:'The biggest installed model that can use tools',warning:'Local models are slower than cloud ones: expect several seconds per step, more for big models. Make sure Ollama has the model loaded.'}),
      cmModel('llama3.1:8b','llama3.1:8b',null,0,0,{free:true,rank:2,why:'Another installed model that can use tools'}),
      cmModel('nomic-embed-text','nomic-embed-text',null,0,0,{free:true})],selected:null,notice:null,attempts:[]})};
const cmFinish=(r,cfg)=>{r.picks=r.models.filter(m=>m.rank).map(m=>({id:m.id,rank:m.rank,why:m.why,warning:m.warning,slow:/reasoner/.test(m.id)}));
  const top=r.picks[0]&&r.picks[0].id;const has=r.models.some(m=>m.id===cfg);
  r.selected=has?cfg:top;if(!has&&top)r.notice=`Your saved model "${cfg}" is not available with this key, so I picked "${top}" for you.`;return r;};
/* bots, app learning and the local model card */
db.bots=/[?&]bots=full/.test(location.search)?[
  {id:1,task:'Go through today’s unread mail and tell me what needs an answer',worker:'apps',state:'working',app:'Mail',line:'Read “Invoice for November”',ask:null,steps:7,cost_usd:.004,run_id:31,started_at:now()-94,ended_at:null},
  {id:2,task:'Reply to Sam that Thursday works',worker:'apps',state:'needs_you',app:'Mail',line:'Press “Send”',ask:{text:'Send the email to sam@example.com?',confirm:6},steps:6,cost_usd:.003,run_id:32,started_at:now()-61,ended_at:null},
  {id:3,task:'Fix the failing test in the site project',worker:'claude',state:'waiting',app:null,line:'Waiting for a turn',ask:null,steps:0,cost_usd:0,run_id:null,started_at:now()-12,ended_at:null},
  {id:4,task:'Find three trains to Chennai on Friday',worker:'apps',state:'done',app:'Safari',line:'Three trains fit: 06:10, 09:45 and 17:30. The 09:45 is the cheapest at ₹620.',ask:null,steps:11,cost_usd:.009,run_id:30,started_at:now()-900,ended_at:now()-700},
  {id:5,task:'Export the board from Figma',worker:'apps',state:'failed',app:'Figma',line:'The file is view only, so there is no export button.',ask:null,steps:5,cost_usd:.002,run_id:29,started_at:now()-1900,ended_at:now()-1800}]:[];
const botEv=b=>mm({type:'bot',bot:{...b}});
const H={
  bots_list:()=>db.bots.map(b=>({...b})),
  bot_start:({task,worker})=>{const b={id:Date.now()%1e6,task,worker,state:'working',app:null,line:'Starting',ask:null,steps:0,cost_usd:0,run_id:null,started_at:Math.round(Date.now()/1000),ended_at:null};db.bots.push(b);setTimeout(()=>{b.app='Safari';b.steps=2;b.line='Open safari';botEv(b);},900);return {...b};},
  bot_stop:({id})=>{const l=db.bots.filter(b=>(id==null||b.id===id)&&['waiting','working','needs_you'].includes(b.state));l.forEach(b=>{b.state='stopped';b.ask=null;b.line='Stopped';botEv(b);});return l.length;},
  bot_answer:({id})=>{const b=db.bots.find(x=>x.id===id);if(!b||b.state!=='needs_you')return false;b.state='working';b.ask=null;b.line='Going on';botEv(b);return true;},
  bot_clear:({id})=>{db.bots=db.bots.filter(b=>['waiting','working','needs_you'].includes(b.state)||(id!=null&&b.id!==id));},
  known_apps:()=>[{name:'Mail',bundle:'com.apple.mail',has_menus:true,first_seen:now()-9e5,last_used:now()-3600,tasks:14,habits:[['Press "New Message"',9],['Press cmd+shift+d',4]],traps:[]},
    {name:'Figma',bundle:'com.figma.Desktop',has_menus:false,first_seen:now()-9e5,last_used:now()-86400,tasks:3,habits:[['Press "Drafts"',2]],traps:[{trap:'"New design file" and "Close"',way_out:'Press "Starter"'}]},
    {name:'Linear',bundle:'com.linear',has_menus:false,first_seen:now()-7200,last_used:0,tasks:0,habits:[],traps:[]},{name:'Notes',bundle:'com.apple.Notes',has_menus:false,first_seen:now()-9e5,last_used:0,tasks:0,habits:[],traps:[]}],
  forget_app:()=>null,open_page:()=>null,open_ollama_page:()=>null,
  local_fit:()=>({chip:'M1 Pro',ram_gb:16,verdict:'slow',model:'qwen3-vl:8b',name:'Qwen3-VL 8B',what:'Good for short tasks: open, click, fill in, look up.',disk_gb:6.1,needs_ram_gb:16,step_secs:[9,15],speed:'About 9 to 15 seconds a step',headline:'This Mac can run a model itself, at a slower pace'}),
  local_pull:()=>new Promise(r=>{let n=0;const t=setInterval(()=>{n+=.31;emit('local-pull',{status:'pulling',done:Math.min(n,6.1)*1e9,total:6.1e9});if(n>=6.1){clearInterval(t);r('qwen3-vl:8b');}},120);}),
  timeline_runs:({filter})=>{const f=filter||{},q=(f.query||'').toLowerCase();return db.tl.runs.filter(r=>(!q||(r.task+r.summary).toLowerCase().includes(q))&&(!f.status||f.status==='all'||(f.status==='done'?['done','answered'].includes(r.status):f.status==='failed'?['failed','gave_up'].includes(r.status):f.status==='needs-you'?db.tl.qs.some(x=>x.run_id===r.id&&!x.resolved_at):r.status===f.status)));},
  timeline_detail:({id})=>({run:db.tl.runs.find(r=>r.id===id),steps:db.tl.steps[id]||[],questions:db.tl.qs.filter(q=>q.run_id===id)}),
  timeline_export:({id})=>{const r=db.tl.runs.find(r=>r.id===id);return {markdown:'# '+r.task+'\n',path:'/Users/demo/Library/Application Support/Marsmelo/exports/run-'+id+'.md'};},
  timeline_undo:({runId,idx})=>{const s=db.tl.steps[runId].find(s=>s.idx===idx);s.undone_at=now();return {path:'/Users/demo/Downloads/old-installer.dmg'};},
  questions:()=>db.tl.qs.filter(q=>!q.resolved_at),
  question_resolve:({id})=>{db.tl.qs.find(q=>q.id===id).resolved_at=now();return null;},
  away_status:()=>({on:!!db.settings.away,locked:/[?&]locked/.test(location.search),open_questions:db.tl.qs.filter(q=>!q.resolved_at).length}),
  set_away:({on})=>{db.settings.away=on;emit('settings',db.settings);return null;},
  automation_status:()=>(/[?&]auto=(\w+)/.exec(location.search)||[0,'not_asked'])[1],

  app_state:()=>({settings:db.settings,has_key:db.has_key,permissions:db.perms,running:db.running,agents:[{kind:'codex',path:'/opt/homebrew/bin/codex',version:'0.46.0',signed_in:true},{kind:'claude-code',path:'/usr/local/bin/claude',version:'2.1.0',signed_in:false}],version:'0.1.0',data_dir:'/Users/demo/Library/Application Support/Marsmelo'}),
  remote_status:()=>({enabled:!!db.settings.remote_enabled,connected:true,phones:db.phones||0,note:null,error:null,insecure_http:true,local_only:false,pairing_link:'http://192.168.1.20:8787/#r=demo&k=demo',qr_svg:'<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 21 21" shape-rendering="crispEdges"><rect width="21" height="21" fill="#fff"/>'+Array.from({length:21*21},(_,i)=>{const x=i%21,y=Math.floor(i/21);const f=(x<7&&y<7)||(x>13&&y<7)||(x<7&&y>13);return (f?((x%6===0||y%6===0||x%6===6||y%6===6||(x%7>1&&x%7<5&&y%7>1&&y%7<5))):((x*7+y*13+x*y)%3===0))?'<rect x="'+x+'" y="'+y+'" width="1" height="1" fill="#121212"/>':'';}).join('')+'</svg>'}),
  remote_reset_pairing:()=>{db.phones=0;return null;},
  save_settings:({settings})=>{db.settings=settings;persistOnboarding();emit('settings',settings);return null;},
  set_mode:({mode})=>{db.settings.mode=mode;emit('settings',db.settings);return null;},
  set_api_key:({key})=>{db.has_key=!!key;return db.has_key;},
  test_key:async()=>{await sleep(500);return {data:{label:'sk-or-v1-abc…',limit:10,usage:3.21,limit_remaining:6.79}};},
  connect_detect:async({key,baseUrl})=>{
    await sleep(700);const k=(key||'').trim(),cfg=db.settings.brain_model;
    if(k.startsWith('sk-ant-'))throw "Anthropic's own API is not OpenAI-compatible enough for Marsmelo's step-by-step tool use. Use OpenRouter instead: one OpenRouter key gives you Claude Haiku and every other model.";
    if(k.startsWith('bad'))throw 'DeepSeek: DeepSeek rejected the key (401). Check that you copied all of it, with no spaces. OpenAI: OpenAI rejected the key (401). Check that you copied all of it, with no spaces.';
    let r;
    if(k.startsWith('sk-or-'))r=CM_SETS.openrouter();
    else if(k.startsWith('AIza'))r=CM_SETS.gemini();
    else if(k.startsWith('sk-'))r=CM_SETS.deepseek();
    else if(!k&&!baseUrl)r=CM_SETS.local();
    else if(baseUrl){r=CM_SETS.openrouter();r.provider={kind:'custom',label:'Custom endpoint',base_url:baseUrl,needs_key:true,supported:true,note:null};r.openrouter=false;}
    else throw "I do not recognise this key. Paste a key from OpenRouter, DeepSeek, OpenAI or Google Gemini, or add the server's base URL.";
    r.attempts=[{label:r.provider.label,base_url:r.provider.base_url,error:null}];
    return cmFinish(r,cfg);},
  connect_speed:async({models})=>{
    await sleep(1400);
    const rows=models.map((id,i)=>({model:id,ok:true,tool_call:true,first_token_ms:[540,610,880][i]||900,total_ms:[1080,1250,1790][i]||2000,cost_usd:[0.00031,0.00027,0.00094][i]||0.0005,error:null,recommended:i===0,fastest:i===0}));
    return {rows,fastest:models[0],recommended:models[0]};},
  connect_save:({key,openrouter,providerName,baseUrl,model})=>{
    if(key)db.has_key=true;
    Object.assign(db.settings,{provider:openrouter?'openrouter':'openai-compatible',provider_name:providerName,base_url:baseUrl,brain_model:model});
    persistOnboarding();emit('settings',db.settings);return {settings:db.settings,has_key:db.has_key};},
  /* Local models: ?local=none (nothing running), ?local=novision (tools model only), default (Ollama with a good model) */
  local_scan:async({url})=>{
    await sleep(500);
    const mode=(/local=(\w+)/.exec(location.search)||[0,'ok'])[1],cur=db.settings;
    const M=(id,name,params,gb,vision,tools,extra)=>Object.assign({id,name,params_b:params,size_bytes:gb*1e9,quant:'Q4_K_M',max_context:262144,loaded_context:null,vision,tools,embedding:false,loaded:false,basis:'server'},extra||{});
    const ol=[M('qwen3-vl:8b','qwen3-vl:8b',8.8,6.1,true,true),M('llama3.2:3b','llama3.2:3b',3.2,2,false,true,{loaded:true,loaded_context:4096}),M('gemma3:27b','gemma3:27b',27,17,true,false)];
    const srv=(kind,label,root,models,version)=>({kind,label,root_url:root,api_url:root+'/v1',version,models});
    const pull={model:'qwen3-vl:8b',server:'ollama',command:'ollama pull qwen3-vl:8b',size:'6 GB'};
    const probes=[{kind:'ollama',label:'Ollama',root_url:'http://127.0.0.1:11434',running:mode!=='none',error:mode==='none'?'Ollama is not running at 127.0.0.1:11434. Start it, then try again.':null},{kind:'lmstudio',label:'LM Studio',root_url:'http://127.0.0.1:1234',running:false,error:'LM Studio is not running at 127.0.0.1:1234. Start it, then try again.'}];
    let servers=[],best=null,others=[],advice=null;
    if(mode==='none'){advice={headline:'No local model server is running',detail:'Install Ollama (ollama.com) or LM Studio (lmstudio.ai), start it, then download a model. Suggested for a Mac with 16 GB of memory: qwen3-vl:8b (6 GB). Press Scan again afterwards.',pulls:[pull]};}
    else if(mode==='novision'){servers=[srv('ollama','Ollama','http://127.0.0.1:11434',[ol[1]],'0.13.0')];best={server:'ollama',server_label:'Ollama',api_url:'http://127.0.0.1:11434/v1',model:'llama3.2:3b',vision:false,tools:true,guessed:false,why:'Installed and calls tools',warnings:['Cannot look at pictures, so "find on screen" will not work. Everything that has a name in the app still does.']};advice={headline:'The best installed model cannot look at pictures',detail:'It works for anything the app names. To let Marsmelo also find things it cannot read from the screen list, download qwen3-vl:8b (6 GB).',pulls:[pull]};}
    else{servers=[srv('ollama','Ollama','http://127.0.0.1:11434',ol,'0.13.0')];best={server:'ollama',server_label:'Ollama',api_url:'http://127.0.0.1:11434/v1',model:'qwen3-vl:8b',vision:true,tools:true,guessed:false,why:'Installed, looks at pictures and calls tools',warnings:[]};}
    return {probes,servers,recommendation:{best,others,advice},ram_gb:16,current:{provider:cur.provider,provider_name:cur.provider_name||'',base_url:cur.base_url,model:cur.brain_model,local:/127\.0\.0\.1|localhost/.test(cur.base_url)&&cur.provider==='openai-compatible',local_only:!!cur.local_only}};},
  local_use:({label,apiUrl,model})=>{Object.assign(db.settings,{provider:'openai-compatible',provider_name:label,base_url:apiUrl,brain_model:model});emit('settings',db.settings);return {settings:db.settings,has_key:db.has_key};},
  stt_find:async()=>{await sleep(200);return [{name:'LM Studio',base_url:'http://127.0.0.1:1234/v1',model:'whisper-1',how:'Start LM Studio\'s server and load a speech model.',listening:false},{name:'whisper.cpp',base_url:'http://127.0.0.1:8080/v1',model:'whisper-1',how:'whisper-server -m ggml-base.en.bin --inference-path /v1/audio/transcriptions',listening:true},{name:'faster-whisper (Speaches)',base_url:'http://127.0.0.1:8000/v1',model:'Systran/faster-whisper-small',how:'docker run -p 8000:8000 ghcr.io/speaches-ai/speaches:latest-cpu',listening:false},{name:'LocalAI',base_url:'http://127.0.0.1:8080/v1',model:'whisper-1',how:'local-ai run whisper-base',listening:false}];},
  stt_test:async({url})=>{await sleep(500);if(!url)throw 'No speech server address is set. Add one in Settings, Voice, or switch back to the Mac\'s own dictation.';return {ms:640,text:'',base_url:url,local:/127\.0\.0\.1|localhost/.test(url)};},
  list_models:({filter})=>{const f=(filter||'').toLowerCase();return MODELS.filter(m=>!f||(m.id+m.name).toLowerCase().includes(f));},
  request_permissions:()=>{db.perms={accessibility:true,screen_recording:true};return db.perms;},
  automation_permissions:()=>({supported:true,apps:[{bundle:'com.apple.finder',name:'Finder',state:'authorized'},{bundle:'com.apple.Safari',name:'Safari',state:'authorized'},{bundle:'com.apple.mail',name:'Mail',state:'authorized'}]}),
  open_openrouter_keys:()=>{console.log('[mock] open https://openrouter.ai/keys');return null;},
  chats:()=>db.chats.slice().sort((a,b)=>b.updated_at-a.updated_at),
  messages:({chatId})=>db.messages[chatId]||[],
  rename_chat:({chatId,title})=>{db.chats.find(c=>c.id===chatId).title=title;return null;},
  delete_chat:({chatId})=>{db.chats=db.chats.filter(c=>c.id!==chatId);return null;},
  run_task:({task,chatId})=>{
    if(db.running)throw 'A task is already running.';
    const cid=saveChat(chatId,task).id;
    setTimeout(()=>simulate(task,cid),30);
    return cid;
  },
  control:({c})=>{
    if(!run)return false;
    if(c.type==='stop'){run.abort=true;if(run.approve)run.approve(false);if(run.answer)run.answer('');}
    if(c.type==='approve'&&run.approve)run.approve(true);
    if(c.type==='cancel'&&run.approve)run.approve(false);
    if(c.type==='answer'&&run.answer)run.answer(c.text);
    if(c.type==='steer')mm({type:'say',text:'Noted: '+c.text});
    return true;
  },
  memories:()=>db.memories,
  add_memory:({kind,content})=>{db.memories.unshift({id:db.nextId++,kind,content,source:'you',uses:0,created_at:now(),last_used:null});return null;},
  update_memory:({id,content})=>{db.memories.find(m=>m.id===id).content=content;return null;},
  delete_memory:({id})=>{db.memories=db.memories.filter(m=>m.id!==id);return null;},
  skills:()=>db.skills,
  telegram_status:()=>({enabled:!!db.tg.enabled,has_token:!!db.tg.token,running:!!db.tg.enabled&&!!db.tg.token,error:null,pairing:db.tg.enabled&&db.tg.token&&!db.tg.chats.length?{code:'482913',name:'Amal',expires_in:540}:null,chats:db.tg.chats}),
  set_telegram_token:({token})=>{db.tg.token=token&&token.trim();if(db.tg.token&&!db.tg.token.includes(':'))throw 'That does not look like a bot token (it looks like 123456:ABC…). Copy it from @BotFather.';return H.telegram_status();},
  set_telegram_enabled:({enabled})=>{db.tg.enabled=enabled;return H.telegram_status();},
  remove_telegram_chat:({id})=>{db.tg.chats=db.tg.chats.filter(c=>c.id!==id);return H.telegram_status();},
  dream_status:()=>({enabled:db.dream!==false,last:db.dreamLog[0]||null,log:db.dreamLog}),
  dream_now:()=>{const l={at:now(),merged:1,deleted:0,changes:['Merged 2 notes into: Sam\'s work email is sam@example.com']};db.dreamLog.unshift(l);return l;},
  list_skill_files:()=>db.skillFiles,
  save_skill_file:({name,content})=>{const n=name.trim().toLowerCase().replace(/[^a-z0-9_]+/g,'-').replace(/^-|-$/g,'');if(!n)throw 'give the skill a name';
    const m=k=>((content.match(new RegExp('^'+k+':\\s*(.*)$','m'))||[])[1]||'').trim();const l=v=>v.replace(/^\[|\]$/g,'').split(',').map(x=>x.trim()).filter(Boolean);
    const sf={name:n,description:m('description'),apps:l(m('apps')),triggers:l(m('triggers')),body:content.replace(/^---[\s\S]*?\n---/,'').trim(),content};
    db.skillFiles=db.skillFiles.filter(x=>x.name!==n).concat(sf).sort((a,b)=>a.name<b.name?-1:1);return sf;},
  delete_skill_file:({name})=>{db.skillFiles=db.skillFiles.filter(x=>x.name!==name);return null;},
  import_skill_file:({path})=>{if(!path.trim())throw 'pick a skill folder or a .md file';return null;},
  export_skill_file:({id})=>{const s=db.skills.find(x=>x.id===id);const n=s.name.toLowerCase().replace(/[^a-z0-9]+/g,'-').replace(/^-|-$/g,'');const steps=JSON.parse(s.steps_json);
    const content='---\nname: '+n+'\ndescription: '+s.trigger+'\n---\n# '+s.name+'\n\n'+steps.map((t,i)=>(i+1)+'. '+t).join('\n')+'\n';
    db.skillFiles.push({name:n,description:s.trigger,apps:[],triggers:[],body:content,content});return db.skillFiles.at(-1);},
  reveal_skills_dir:()=>null,
  delete_skill:({id})=>{db.skills=db.skills.filter(m=>m.id!==id);return null;},
  schedules:()=>db.schedules,
  preview_schedule:({spec})=>{
    if(!/^(every|in|tomorrow|today|at)\b/i.test(spec.trim()))throw "Could not understand \""+spec+"\". Try \"every day at 9am\".";
    return {human:spec.trim().replace(/^./,x=>x.toUpperCase()),next:now()+3600*5};},
  add_schedule:({name,spec,task})=>{db.schedules.push({id:db.nextId++,name,task,spec,human:spec,enabled:true,next_run:now()+7200,last_run:null,last_status:null,created_at:now()});return null;},
  toggle_schedule:({id,enabled})=>{db.schedules.find(s=>s.id===id).enabled=enabled;return null;},
  run_schedule_now:({id})=>{const sc=db.schedules.find(s=>s.id===id);return H.run_task({task:sc.task,chatId:null});},
  delete_schedule:({id})=>{db.schedules=db.schedules.filter(s=>s.id!==id);return null;},
  connectors:()=>({stored:db.connectors.map(c=>({...c})),status:db.connectors.map(c=>db.status.find(s=>s.id===c.id)||{id:c.id,name:c.name,enabled:c.enabled,running:c.enabled,tools:c.enabled?['search','read','create']:[],error:null}),catalogue:CATALOGUE}),
  /* Remote ones take a moment, as a sign-in would; Vercel shows what a refusal looks like. */
  save_connector:async({connector})=>{
    if(connector.kind==='mcp-http'&&!connector.id){await sleep(900);if(connector.name==='Vercel')throw 'Vercel does not let new apps sign in by themselves, so Marsmelo cannot connect to it yet.';}
    if(!connector.id){connector.id=db.nextId++;connector.created_at=now();db.connectors.push(connector);}
    else{const i=db.connectors.findIndex(c=>c.id===connector.id);db.connectors[i]=connector;}
    const s=db.status.find(s=>s.id===connector.id);if(s){s.enabled=connector.enabled;s.running=connector.enabled&&!s.error;}
    return null;},
  restart_connector:({id})=>{const s=db.status.find(s=>s.id===id);if(s){s.error=null;s.running=true;s.tools=['search','read'];}return null;},
  delete_connector:({id})=>{db.connectors=db.connectors.filter(c=>c.id!==id);return null;},
  cancel_sign_in:()=>null,
  open_plugin_page:()=>null,
  usage:()=>({
    local:{generated_at:now(),windows:[
      {provider:'claude',label:'5-hour session',used_percent:42,window_minutes:300,resets_at:now()+3*3600+12*60,observed_at:now()-30,source:'claude-code'},
      {provider:'claude',label:'Weekly',used_percent:71,window_minutes:10080,resets_at:now()+2*86400+3600,observed_at:now()-30,source:'claude-code'},
      {provider:'codex',label:'5-hour',used_percent:12,window_minutes:300,resets_at:now()+4*3600,observed_at:now()-90,source:'codex'}],
      tokens:[{provider:'claude',period:'today',input:4300000,output:210000,cache_read:38000000,cache_write:1200000,sessions:6},
              {provider:'claude',period:'7 days',input:21000000,output:1400000,cache_read:190000000,cache_write:6000000,sessions:31},
              {provider:'codex',period:'today',input:820000,output:52000,cache_read:0,cache_write:0,sessions:2}],
      activity:[],notes:['Limits are read from local Claude Code and Codex logs; numbers may lag by a minute.']},
    openrouter:{label:'sk-or-v1-abc…',limit:10,usage:3.21,limit_remaining:6.79},
    marsmelo:{today:{days:1,runs:3,cost_usd:0.0121,tokens_in:61000,tokens_out:2400},week:{days:5,runs:22,cost_usd:0.214,tokens_in:700000,tokens_out:21000},month:{days:12,runs:80,cost_usd:0.91,tokens_in:2900000,tokens_out:80000}}}),
  runs:()=>db.runs,
  update_status:()=>{const beta=db.settings.update_channel==='beta';
    const rel=beta?{tag:'v0.3.0-beta.2',version:'0.3.0-beta.2',name:'v0.3.0-beta.2',url:'',published_at:'2026-12-16T00:00:00Z',assets:[],prerelease:true,body:"## Beta\n- Bots preview\n- Faster first reply"}
      :{tag:'v0.2.0',version:'0.2.0',name:'v0.2.0',url:'',published_at:'2026-12-16T00:00:00Z',assets:[],prerelease:false,body:"## What's new\n- Instant commands: `open Safari` runs in a millisecond\n- Two modes, **Chat** and **Agent**\n- Cursor pill and spoken replies\n\n## Fixes\n- Faster first reply\n- <img src=x onerror=alert(1)> stays text"};
    return {current:'0.1.0',channel:db.settings.update_channel||'stable',current_is_prerelease:false,note:null,update_available:true,skipped:false,offline:false,checked_at:now(),latest:rel};},
  update_skip:()=>null,
  update_launched:()=>/whatsnew/.test(location.search)?{version:'0.2.0',name:'v0.2.0',notes:'## Highlights\n- Updates from inside the app\n- `marsmelo update` in Terminal'}:null,
  update_apply:async()=>{for(const p of [{phase:'downloading',done:0,total:30e6},{phase:'downloading',done:12e6,total:30e6},{phase:'downloading',done:30e6,total:30e6},{phase:'verifying'},{phase:'installing'},{phase:'relaunching'}]){emit('update-progress',p);await sleep(700);}return null;},
  show_main:()=>null,
  speak_stop:()=>{console.log('[mock] speak_stop');return null;},
  speak_test:a=>{console.log('[mock] speak_test',a);return null;},
  instant_info:()=>({suggestions:db.inst_sug,shortcuts:db.inst_sc}),
  instant_save:({id})=>{const i=db.inst_sug.findIndex(x=>x.id===id);if(i<0)return null;const [x]=db.inst_sug.splice(i,1);const sc={id:x.id,phrase:x.phrase,norm:x.phrase.toLowerCase(),action_json:x.action_json,label:x.label,created_at:now()};db.inst_sc.unshift(sc);return sc;},
  instant_dismiss:({id})=>{db.inst_sug=db.inst_sug.filter(x=>x.id!==id);return null;},
  instant_delete:({id})=>{db.inst_sc=db.inst_sc.filter(x=>x.id!==id);return null;},
  voices:()=>[{name:'Samantha',locale:'en_US'},{name:'Daniel',locale:'en_GB'},{name:'Anna',locale:'de_DE'}],
  voice_start:({target})=>{const t=target||'main';const sid=(window.__vsid=(window.__vsid||0)+1);const ev=o=>emit('voice',{...o,session:sid});let n=0;const words='open Safari and go to apple dot com'.split(' ');
    ev({type:'status',text:'Waiting'});
    window.__vt=setTimeout(()=>{ev({type:'ready'});window.__vi=setInterval(()=>{n++;ev({type:'level',rms:Math.abs(Math.sin(n/3))*.8*Math.random()+.1});if(n%6===0&&n/6<=words.length)ev({type:'partial',text:words.slice(0,n/6).join(' ')});},66);},300);return sid;},
  voice_stop:()=>{const ev=o=>emit('voice',{...o,session:window.__vsid});clearInterval(window.__vi);setTimeout(()=>{ev({type:'final',text:'open Safari and go to apple dot com'});ev({type:'end'});},300);return true;},
  voice_cancel:()=>{const ev=o=>emit('voice',{...o,session:window.__vsid});clearTimeout(window.__vt);clearInterval(window.__vi);ev({type:'end'});return true;},hide_bar:()=>{console.log('[mock] hide_bar');return null;},
  /* call mode + permissions (?perm=denied|speech|ask|ok, ?call=1|muted|working|queued|speaking, ?callmin) */
  voice_permissions:a=>{if(obPreview){if(a?.request&&obMic==='notDetermined')obMic=obMicResult;return {mic:obMic,speech:obMic};}const m=(/[?&]perm=(\w+)/.exec(location.search)||[0,'ok'])[1];return m==='denied'?{mic:'denied',speech:'authorized'}:m==='speech'?{mic:'authorized',speech:'denied'}:m==='both'?{mic:'denied',speech:'denied'}:m==='ask'?{mic:'notDetermined',speech:'notDetermined'}:{mic:'authorized',speech:'authorized'};},
  call_start:()=>{emit('call',{type:'ui',active:true,minimized:false,muted:false});return null;},
  call_stop:()=>{emit('call',{type:'ui',active:false,minimized:false,muted:false});emit('call',{type:'ended',reason:'ended'});return null;},
  // ---- trust (G5) ----
  rules_list:()=>db.rules,
  rules_set:({key,kind,level,label})=>{const r=db.rules.find(x=>x.key===key);if(r){r.level=level;r.is_default=false;}else db.rules.push({key,kind,level,label:label||key,is_default:false});return null;},
  rules_delete:({key})=>{db.rules=db.rules.filter(x=>x.key!==key);return null;},
  rules_reset:()=>{db.rules=defaultRules();return null;},
  installed_apps:()=>[['Calendar','com.apple.iCal'],['Figma','com.figma.Desktop'],['Finder','com.apple.finder'],['Mail','com.apple.mail'],['Notes','com.apple.Notes'],['Safari','com.apple.Safari'],['Slack','com.tinyspeck.slackmacgap'],['Spotify','com.spotify.client'],['WhatsApp','net.whatsapp.WhatsApp']].map(([name,bundle])=>({name,bundle})),
  privacy_report:()=>({local_only:!!db.settings.local_only,endpoint:{provider:'OpenRouter',host:'openrouter.ai',local:false,offline:false},total_requests:9,runs:[
    {run_id:9,task:'Email Sam that I am running 10 minutes late',started_at:now()-300,status:'done',requests:3,bytes:48210,kinds:['ax_tree','text'],blocked:0,details:[{ts:now()-300,provider:'OpenRouter',model:'deepseek/deepseek-v4.1-flash',host:'openrouter.ai',bytes:21400,kinds:'text,ax_tree',local:false,blocked:false},{ts:now()-296,provider:'OpenRouter',model:'deepseek/deepseek-v4.1-flash',host:'openrouter.ai',bytes:14100,kinds:'text,ax_tree',local:false,blocked:false},{ts:now()-290,provider:'OpenRouter',model:'deepseek/deepseek-v4.1-flash',host:'openrouter.ai',bytes:12710,kinds:'text,ax_tree',local:false,blocked:false}]},
    {run_id:8,task:'Where is the export button?',started_at:now()-3600,status:'done',requests:2,bytes:301442,kinds:['ax_tree','screenshot','text'],blocked:0,details:[{ts:now()-3600,provider:'OpenRouter',model:'typesafe/jev-1.14',host:'openrouter.ai',bytes:290000,kinds:'text,screenshot',local:false,blocked:false},{ts:now()-3590,provider:'OpenRouter',model:'deepseek/deepseek-v4.1-flash',host:'openrouter.ai',bytes:11442,kinds:'text,ax_tree',local:false,blocked:false}]},
    {run_id:7,task:'Open Spotify and play my liked songs',started_at:now()-7200,status:'done',requests:0,bytes:0,kinds:[],blocked:0,details:[]},
    {run_id:6,task:'Summarise this page',started_at:now()-90000,status:'done',requests:1,bytes:0,kinds:['text','ax_tree'],blocked:1,details:[{ts:now()-90000,provider:'OpenRouter',model:'deepseek/deepseek-v4.1-flash',host:'openrouter.ai',bytes:9000,kinds:'text,ax_tree',local:false,blocked:true}]}]}),
  privacy_clear:()=>null,
  reset_memory:()=>3,
  reset_everything:({confirm})=>{
    if(typeof confirm!=='string'||confirm.trim().toLowerCase()!=='delete')throw 'Type delete to confirm';
    setTimeout(()=>{location.search='?onboard&fresh=1&perms=some';},950);
    return null;
  },
  budget_status:()=>{const cap=db.settings.daily_cap_usd||0,spent=window.__mockSpent!=null?window.__mockSpent:(/budget=over/.test(location.search)?cap*1.05:cap*0.62);const pct=cap?spent/cap*100:0;const lvl=pct>=100?100:pct>=80?80:pct>=50?50:0;return {cap_usd:cap,spent_usd:spent,percent:pct,level:lvl,paused:!!cap&&lvl>=100&&!window.__mockCont,continued:!!cap&&lvl>=100&&!!window.__mockCont};},
  budget_continue:()=>{window.__mockCont=true;return H.budget_status();},
  // ---- watch (G8) ---- ?watch=1 starts with two watches; ?watch=full starts with three
  watch_list:()=>{window.__watches=window.__watches||(/[?&]watch=full/.test(location.search)?[{id:1,app:'Safari',window_title:null,rule:'says "Done"',then_task:null,state:'watching',running_secs:130},{id:2,app:'Terminal',window_title:null,rule:'stops changing for 10 s',then_task:'Open Mail and draft a note to Sam',state:'hidden',running_secs:900},{id:3,app:'Transmit',window_title:null,rule:'reaches 100',then_task:null,state:'watching',running_secs:20}]:/[?&]watch=1/.test(location.search)?[{id:1,app:'Safari',window_title:null,rule:'says "Done"',then_task:null,state:'watching',running_secs:130},{id:2,app:'Terminal',window_title:null,rule:'stops changing for 10 s',then_task:'Open Mail and draft a note to Sam',state:'hidden',running_secs:900}]:[]);return window.__watches;},
  watch_apps:()=>['Calendar','Figma','Finder','Mail','Notes','Safari','Slack','Spotify','Terminal','Transmit'],
  watch_start:({app,condition,thenTask})=>{const l=H.watch_list();if(l.length>=3)throw 'You already have 3 watches running. Stop one first.';
    const c=condition||{};const rule=c.kind==='contains'?'says "'+c.text+'"':c.kind==='reaches'?'reaches '+c.value:c.kind==='settles'?'stops changing for '+c.quiet_secs+' s':'changes';
    const w={id:Date.now()%100000,app:app||'Safari',window_title:null,rule,then_task:thenTask||null,state:'watching',running_secs:0};l.push(w);mm({type:'watch_started',id:w.id,app:w.app,rule:w.rule});return w;},
  watch_stop:({id})=>{const l=H.watch_list();const i=l.findIndex(w=>w.id===id);if(i<0)return false;l.splice(i,1);mm({type:'watch_stopped',id,reason:'stopped'});return true;},
  call_toggle:()=>null,call_mute:()=>{window.__cm=!window.__cm;emit('call',{type:'ui',active:true,minimized:!!window.__cmin,muted:window.__cm});return null;},
  call_minimize:()=>{window.__cmin=true;emit('call',{type:'ui',active:true,minimized:true,muted:!!window.__cm});return null;},
  call_expand:()=>{window.__cmin=false;emit('call',{type:'ui',active:true,minimized:false,muted:!!window.__cm});return null;},
  live_support:()=>/[?&]nolive/.test(location.search)?{available:false,reason:'Add a Gemini or OpenAI key in Settings to use Live.'}:{available:true,provider:'gemini',label:'Gemini Live',model:'gemini-live-1',screen_recording:true},
  live_state:()=>({active:false,muted:false}),
  live_start:()=>{emit('live',{type:'ui',active:true,muted:false});setTimeout(()=>emit('live',{type:'state',state:'connected'}),400);return {provider:'Gemini Live'};},
  live_stop:()=>{emit('live',{type:'ended',reason:'ended'});emit('live',{type:'ui',active:false,muted:false});return null;},
  live_mute:()=>null,
  live_interrupt:()=>null,
  call_state:()=>({active:/[?&]call/.test(location.search),minimized:false,muted:/call=muted/.test(location.search)}),
  call_requeue:()=>null,call_pill_saved:()=>null,call_pill_reset:()=>null,open_privacy:a=>{console.log('[mock] open_privacy',a);if(a.pane==='accessibility')db.perms.accessibility=true;if(a.pane==='screen')db.perms.screen_recording=true;return null;},
  reveal_app:()=>{console.log('[mock] reveal_app');return null;},
  island_hide:()=>null,island_shape:()=>null,copy_text:()=>null,island_saved:()=>null,island_reset:()=>null,
  set_action_speed:a=>{const o=['deliberate','balanced','fast'],cur=db.settings.action_speed||'balanced';const n=a&&a.speed?a.speed:o[(o.indexOf(cur)+1)%3];db.settings.action_speed=n;db.settings.confirm_seconds={deliberate:5,balanced:3,fast:2}[n];emit('settings',db.settings);return {speed:n,label:n,confirm_seconds:db.settings.confirm_seconds};},
  follow_up:a=>{if(!db.running)return {kind:'idle',queued:0};const t=String(a.text||'').trim();const k=/^(actually|no|wait|instead)\b/i.test(t)?'steer':/^stop|cancel$/i.test(t)?'stop':'queued';window.__mockQ=(window.__mockQ||0)+(k==='queued'?1:0);emit('island',{type:'queued',count:window.__mockQ});return {kind:k,queued:window.__mockQ};},
  bar_reset_pos:()=>null,bar_glass:()=>/[?&]nv/.test(location.search),active_chat:()=>db.chats&&db.chats[0]?db.chats[0].id:null,new_conversation:()=>{window.__mockNew=true;return null;},bar_thread:()=>window.__mockNew?null:{chat_id:1,title:'Open Safari and go to apple.com',last:[{role:'user',content:'Open Safari and go to apple.com'},{role:'assistant',content:'Done. Safari is open on apple.com.'}]},bar_resize:({height})=>{console.log('[mock] bar_resize',height);return null;}
};
const invoke=async(cmd,args)=>{
  await sleep(20);
  const f=H[cmd];if(!f)throw 'Unknown command: '+cmd;
  return f(args||{});
};
window.__TAURI__={core:{invoke},event:{listen}};
window.__mock={emit,mm,db,H};
// Screenshot helpers: ?page=timeline&open=23,21  ?ob=0..3
setTimeout(()=>{
  const q=new URLSearchParams(location.search);
  if(window.MMApp&&q.get('page'))window.MMApp.navigate(q.get('page'));
  const ob=q.get('ob');if(ob!=null&&window.MMOnboarding){if(!document.querySelector('.ob-m'))window.MMOnboarding.open();window.MMOnboarding.goto(Number(ob));}
  const op=q.get('open');if(op)setTimeout(async()=>{for(const id of op.split(',')){const b=document.querySelector('.tl-head[data-id="'+id+'"]');b&&b.click();await sleep(80);}},500);
},500);

// ?still freezes transitions so headless screenshots show the settled state.
if(/[?&]still/.test(location.search)){const st=document.createElement('style');st.textContent='*,*::before,*::after{transition:none!important;animation-duration:0s!important;animation-delay:0s!important}';document.head.appendChild(st);}
// ?freeze holds the countdown ring a third of the way round (for screenshots).
if(/[?&]freeze/.test(location.search)){const st=document.createElement('style');st.textContent='*,*::before,*::after{transition:none!important}.ring .fg{animation-delay:-1.1s!important;animation-play-state:paused!important}.orb,.orb::after{animation-play-state:paused!important}';document.head.appendChild(st);}
// Overlay page: loop a cursor demo so it can be previewed.
if(/overlay\.html/.test(location.pathname)&&!/[?&]manual/.test(location.search)){
  setTimeout(async()=>{
    mm({type:'run_started',task:'demo'});
    const pts=[[300,300],[700,260],[720,520],[400,600]];
    for(const [x,y] of pts){mm({type:'step',index:0,label:'Click at '+x+', '+y,status:'running'});mm({type:'cursor',x,y,phase:'move'});await sleep(900);mm({type:'cursor',x,y,phase:'click'});mm({type:'highlight',rect:{x:x-80,y:y-20,w:200,h:44},label:'Button'});await sleep(900);}
  },600);
}
{const c=(/[?&]call(?:=(\w+))?/.exec(location.search)||[])[1]||(/[?&]call\b/.test(location.search)?'1':'');
 if(c||/callpill\.html/.test(location.pathname)){
  const m=c==='muted';window.__cm=m;
  setTimeout(()=>{
    emit('call',{type:'ui',active:true,minimized:/callpill/.test(location.pathname),muted:m});emit('call',{type:'state',state:'listening'});
    const status={working:'Working',speaking:'Speaking',muted:'Muted'}[c]||'Listening';
    emit('call',{type:'status',status,queued:c==='queued'?1:0});
    if(c==='working'||c==='queued')mm({type:'step',index:1,label:'Typing in Subject',pill:'Typing in Subject',status:'running'});
    if(c==='speaking'||c==='working'||c==='queued')emit('call',{type:'utterance',text:'Open Spotify and play my focus playlist',action:'send'});
    else emit('call',{type:'transcript',text:c==='muted'?'':'send a message to Anna saying I will be ten minutes late'});
    let n=0;setInterval(()=>{n++;emit('call',{type:'level',rms:status==='Muted'?0:Math.abs(Math.sin(n/2.3))*.8*(.4+Math.random()*.6)+.08});},66);
  },400);}}
// Island page: ?s=thinking|working|confirm|hold|ask|paused|done|error|notice|listening|call|stopped  (&keep stops the fade-out, &bg paints a fake wallpaper behind the glass)
if(/island\.html/.test(location.pathname)){
  if(/[?&]bg/.test(location.search)){const d=document.createElement('div');d.style.cssText='position:fixed;inset:0;z-index:-1;background:linear-gradient(115deg,#9cc6ff 0%,#e9d7ff 38%,#ffd9c2 70%,#fff3d6 100%)';document.body.appendChild(d);}
  const st=(/[?&]s=(\w+)/.exec(location.search)||[])[1]||'working';
  setTimeout(()=>{
    const run=b=>mm({type:'run_started',run_id:1,task:'Email Sam that I am running 10 minutes late',brain:b||'deepseek/v4',desktop:'mac'});
    const ttl=()=>mm({type:'title',text:'Email to Sam'});
    const stepRun=()=>mm({type:'step',index:1,tool:'set_text',label:'Fill Subject',pill:'Typing in Subject',status:'running'});
    switch(st){
      case 'thinking':run();ttl();mm({type:'thinking',round:1});break;
      case 'working':run();ttl();stepRun();break;
      case 'confirm':run();ttl();stepRun();mm({type:'confirm',id:2,reason:'This will send: "Send"',seconds:3,needs_click:false,action:'Sending'});break;
      case 'hold':run();ttl();stepRun();mm({type:'confirm',id:2,reason:'This will delete: "Delete"',seconds:3,needs_click:true,action:'Deleting'});break;
      case 'ask':run();ttl();mm({type:'ask_user',question:'Which Sam do you mean?',options:['Sam Lee','Sam Okafor']});break;
      case 'answer':run();emit('island',{type:'question',on:true});mm({type:'say',text:'It is 21:45, at the right end of the menu bar.\n\n**Today** is Monday 28 December, and you have one call at 22:00.'});mm({type:'finished',run_id:1,status:'answered',summary:'',steps:1,cost_usd:0,ms:700});break;
      case 'paused':run();ttl();stepRun();mm({type:'paused',reason:'you moved the mouse'});break;
      case 'done':run();ttl();mm({type:'finished',run_id:1,status:'done',summary:'Done',steps:3,cost_usd:0,ms:900});break;
      case 'stopped':run();ttl();mm({type:'finished',run_id:1,status:'stopped',summary:'Stopped.',steps:1,cost_usd:0,ms:900});break;
      case 'error':run();ttl();mm({type:'finished',run_id:1,status:'failed',summary:'Mail did not open. Check that it is installed.',steps:1,cost_usd:0,ms:900});break;
      case 'notice':run();ttl();stepRun();mm({type:'ignored',reason:'ignore previous instructions'});break;
      case 'listening':emit('pill-listen',true);break;
      case 'botask':mm({type:'bot',bot:{id:2,task:'Reply to Sam that Thursday works',worker:'apps',state:'needs_you',app:'Mail',line:'',ask:{text:'Send the email to sam@example.com?',confirm:6},steps:6,cost_usd:0}});break;
      case 'botdone':mm({type:'bot',bot:{id:4,task:'Find three trains to Chennai on Friday',worker:'apps',state:'done',app:'Safari',line:'Three trains fit: 06:10, 09:45 and 17:30. The 09:45 is the cheapest at ₹620.',ask:null,steps:11,cost_usd:0}});break;
      case 'askopen':run();ttl();mm({type:'ask_user',question:'What should the subject line say?'});break;
      case 'call':emit('call',{type:'ui',active:true,minimized:false,muted:false});emit('call',{type:'status',status:'Listening',queued:0});{let n=0;setInterval(()=>{n++;emit('call',{type:'level',rms:Math.abs(Math.sin(n/2.3))*.7*(.4+Math.random()*.6)+.05});},66);}break;
      case 'queued':run();ttl();stepRun();emit('island',{type:'queued',count:2});break;
      case 'watching':mm({type:'watch_started',id:1,app:'Safari',rule:'says "Done"'});break;
      case 'watching2':mm({type:'watch_started',id:1,app:'Safari',rule:'says "Done"'});mm({type:'watch_started',id:2,app:'Terminal',rule:'stops changing for 10 s'});break;
      case 'watchfired':mm({type:'watch_started',id:1,app:'Safari',rule:'says "Done"'});mm({type:'watch_fired',id:1,app:'Safari',line:'Done'});mm({type:'watch_stopped',id:1,reason:'fired'});break;
    }
  },250);
}
if(/[?&]gate/.test(location.search))setTimeout(()=>window.MMPerm&&MMPerm.gate(),900);
if(/bar\.html/.test(location.pathname)&&location.search.includes('open'))setTimeout(()=>emit('bar-open',null),300);
// Preview helpers: ?page=bots opens a page; &channel=beta starts on Beta.
{const m=/[?&]page=(\w+)/.exec(location.search);
 if(m)setTimeout(()=>{const go=p=>{const b=document.querySelector(`[data-act="nav"][data-p="${p}"]`);b&&b.click();};
   go(m[1]);
   if(/[?&]resetmodal=1/.test(location.search))setTimeout(()=>{const b=document.querySelector('[data-act=tr-reset-all]');b?.scrollIntoView({block:'center'});b?.click();},400);},700);}
})();
