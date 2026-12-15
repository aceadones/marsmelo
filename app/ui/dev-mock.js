/* Dev-only fake of the Tauri backend so the UI can be previewed in a normal browser. */
(()=>{
const now=()=>Math.floor(Date.now()/1000);
const L={};
const emit=(ev,payload)=>(L[ev]||[]).slice().forEach(f=>{try{f({event:ev,payload})}catch(e){console.error(e)}});
const listen=async(ev,f)=>{(L[ev]=L[ev]||[]).push(f);return()=>{L[ev]=L[ev].filter(x=>x!==f)}};
const mm=p=>emit('mm',p);
const sleep=ms=>new Promise(r=>setTimeout(r,ms));

const db={
  settings:{provider:'openrouter',base_url:'https://api.example.com/v1',brain_model:'google/gemini-2.5-flash',checker_model:'',grounder_model:'',locator_model:'',fast_mode:true,mouse_speed:'normal',move_pointer:true,confirm_seconds:4,always_ask:false,remote_can_use_connectors:false,takeover:true,practice:false,learn:true,max_rounds:30,custom_instructions:'Keep replies short. Prefer Safari.',delegate_writes:false,hotkey:'Alt+Space',voice_locale:'',voice_auto_send:true,push_to_talk_hotkey:'Alt+Shift+Space',theme:'system',remote_enabled:false,relay_url:'http://127.0.0.1:8787',relay_embedded:true,onboarded:!/onboard/.test(location.search)?true:false},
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
  connectors:[{id:1,name:'Filesystem',kind:'mcp-stdio',command:'npx',args:['-y','@modelcontextprotocol/server-filesystem','/Users/demo/Documents'],env:{},enabled:true,created_at:now()-86400},
              {id:2,name:'Notes bridge',kind:'mcp-stdio',command:'notes-mcp',args:[],env:{TOKEN:'x'},enabled:true,created_at:now()-86400}],
  status:[{id:1,name:'Filesystem',enabled:true,running:true,tools:['read_file','write_file','list_directory','search_files'],error:null},
          {id:2,name:'Notes bridge',enabled:true,running:false,tools:[],error:'spawn notes-mcp ENOENT'}],
  runs:[
    {id:11,chat_id:3,task:'Write a new email to sam@example.com',provider:'openrouter',model:'google/gemini-2.5-flash',status:'done',summary:'Drafted',steps:7,cost_usd:0.0042,tokens_in:21000,tokens_out:900,started_at:now()-3700,finished_at:now()-3680},
    {id:10,chat_id:2,task:'Open Safari and go to apple.com',provider:'openrouter',model:'google/gemini-2.5-flash',status:'done',summary:'Done',steps:3,cost_usd:0.0011,tokens_in:8000,tokens_out:300,started_at:now()-86400,finished_at:now()-86390},
    {id:9,chat_id:1,task:'Tidy my Downloads folder',provider:'openrouter',model:'anthropic/claude-sonnet',status:'gave_up',summary:'',steps:14,cost_usd:0.092,tokens_in:90000,tokens_out:2100,started_at:now()-86400*4,finished_at:now()-86400*4+90}],
  nextId:100
};
const MODELS=[
  {id:'google/gemini-2.5-flash',name:'Gemini 2.5 Flash',context:1048576,prompt_per_m:0.3,completion_per_m:2.5,image_input:true,tools:true,free:false},
  {id:'google/gemini-2.5-flash-lite',name:'Gemini 2.5 Flash Lite',context:1048576,prompt_per_m:0.1,completion_per_m:0.4,image_input:true,tools:true,free:false},
  {id:'anthropic/claude-sonnet-4.5',name:'Sonnet 4.5',context:200000,prompt_per_m:3,completion_per_m:15,image_input:true,tools:true,free:false},
  {id:'qwen/qwen2.5-vl-72b:free',name:'Qwen2.5 VL 72B',context:32768,prompt_per_m:0,completion_per_m:0,image_input:true,tools:false,free:true},
  {id:'meta-llama/llama-3.3-70b:free',name:'Llama 3.3 70B',context:131072,prompt_per_m:0,completion_per_m:0,image_input:false,tools:true,free:true},
  {id:'openai/gpt-4o-mini',name:'GPT-4o mini',context:128000,prompt_per_m:0.15,completion_per_m:0.6,image_input:true,tools:true,free:false}];
const PRESETS=[
  {id:'filesystem',name:'Filesystem',description:'Read and write files in a folder you choose.',command:'npx',args:['-y','@modelcontextprotocol/server-filesystem','{path}'],env_keys:[],category:'Files'},
  {id:'github',name:'GitHub',description:'Browse repos, issues and pull requests.',command:'npx',args:['-y','@modelcontextprotocol/server-github'],env_keys:['GITHUB_PERSONAL_ACCESS_TOKEN'],category:'Developer'},
  {id:'fetch',name:'Web fetch',description:'Fetch and read web pages as text.',command:'uvx',args:['mcp-server-fetch'],env_keys:[],category:'Web'},
  {id:'brave',name:'Brave Search',description:'Search the web with the Brave API.',command:'npx',args:['-y','@modelcontextprotocol/server-brave-search'],env_keys:['BRAVE_API_KEY'],category:'Web'},
  {id:'sqlite',name:'SQLite',description:'Query a local SQLite database file.',command:'uvx',args:['mcp-server-sqlite','--db-path','{path}'],env_keys:[],category:'Developer'}];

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
const H={
  app_state:()=>({settings:db.settings,has_key:db.has_key,permissions:db.perms,running:db.running,agents:[{kind:'codex',path:'/opt/homebrew/bin/codex',version:'0.46.0',signed_in:true},{kind:'claude-code',path:'/usr/local/bin/claude',version:'2.1.0',signed_in:false}],version:'0.1.0',data_dir:'/Users/demo/Library/Application Support/Marsmelo'}),
  remote_status:()=>({enabled:!!db.settings.remote_enabled,connected:true,phones:db.phones||0,note:null,error:null,insecure_http:true,pairing_link:'http://192.168.1.20:8787/#r=demo&k=demo',qr_svg:'<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 21 21" shape-rendering="crispEdges"><rect width="21" height="21" fill="#fff"/>'+Array.from({length:21*21},(_,i)=>{const x=i%21,y=Math.floor(i/21);const f=(x<7&&y<7)||(x>13&&y<7)||(x<7&&y>13);return (f?((x%6===0||y%6===0||x%6===6||y%6===6||(x%7>1&&x%7<5&&y%7>1&&y%7<5))):((x*7+y*13+x*y)%3===0))?'<rect x="'+x+'" y="'+y+'" width="1" height="1" fill="#121212"/>':'';}).join('')+'</svg>'}),
  remote_reset_pairing:()=>{db.phones=0;return null;},
  save_settings:({settings})=>{db.settings=settings;emit('settings',settings);return null;},
  set_api_key:({key})=>{db.has_key=!!key;return db.has_key;},
  test_key:async()=>{await sleep(500);return {data:{label:'sk-or-v1-abc…',limit:10,usage:3.21,limit_remaining:6.79}};},
  list_models:({filter})=>{const f=(filter||'').toLowerCase();return MODELS.filter(m=>!f||(m.id+m.name).toLowerCase().includes(f));},
  request_permissions:()=>{db.perms={accessibility:true,screen_recording:true};return db.perms;},
  open_privacy:()=>null,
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
  connectors:()=>({stored:db.connectors,status:db.connectors.map(c=>db.status.find(s=>s.id===c.id)||{id:c.id,name:c.name,enabled:c.enabled,running:c.enabled,tools:c.enabled?['ping']:[],error:null}),presets:PRESETS}),
  save_connector:({connector})=>{
    if(!connector.id){connector.id=db.nextId++;connector.created_at=now();db.connectors.push(connector);}
    else{const i=db.connectors.findIndex(c=>c.id===connector.id);db.connectors[i]=connector;}
    const s=db.status.find(s=>s.id===connector.id);if(s){s.enabled=connector.enabled;s.running=connector.enabled&&!s.error;}
    return null;},
  delete_connector:({id})=>{db.connectors=db.connectors.filter(c=>c.id!==id);return null;},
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
  show_main:()=>null,
  voice_start:({target})=>{const t=target||'main';const sid=(window.__vsid=(window.__vsid||0)+1);const ev=o=>emit('voice',{...o,session:sid});let n=0;const words='open Safari and go to apple dot com'.split(' ');
    ev({type:'status',text:'Waiting'});
    window.__vt=setTimeout(()=>{ev({type:'ready'});window.__vi=setInterval(()=>{n++;ev({type:'level',rms:Math.abs(Math.sin(n/3))*.8*Math.random()+.1});if(n%6===0&&n/6<=words.length)ev({type:'partial',text:words.slice(0,n/6).join(' ')});},66);},300);return sid;},
  voice_stop:()=>{const ev=o=>emit('voice',{...o,session:window.__vsid});clearInterval(window.__vi);setTimeout(()=>{ev({type:'final',text:'open Safari and go to apple dot com'});ev({type:'end'});},300);return true;},
  voice_cancel:()=>{const ev=o=>emit('voice',{...o,session:window.__vsid});clearTimeout(window.__vt);clearInterval(window.__vi);ev({type:'end'});return true;},hide_bar:()=>{console.log('[mock] hide_bar');return null;},bar_resize:({height})=>{console.log('[mock] bar_resize',height);return null;}
};
const invoke=async(cmd,args)=>{
  await sleep(20);
  const f=H[cmd];if(!f)throw 'Unknown command: '+cmd;
  return f(args||{});
};
window.__TAURI__={core:{invoke},event:{listen}};
window.__mock={emit,mm,db,H};
// Overlay page: loop a cursor demo so it can be previewed.
if(/overlay\.html/.test(location.pathname)){
  setTimeout(async()=>{
    mm({type:'run_started',task:'demo'});
    const pts=[[300,300],[700,260],[720,520],[400,600]];
    for(const [x,y] of pts){mm({type:'step',index:0,label:'Click at '+x+', '+y,status:'running'});mm({type:'cursor',x,y,phase:'move'});await sleep(900);mm({type:'cursor',x,y,phase:'click'});mm({type:'highlight',rect:{x:x-80,y:y-20,w:200,h:44},label:'Button'});await sleep(900);}
  },600);
}
if(/bar\.html/.test(location.pathname)&&location.search.includes('open'))setTimeout(()=>emit('bar-open',null),300);
})();
