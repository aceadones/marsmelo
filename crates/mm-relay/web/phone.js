/* Marsmelo phone app. Talks to the Mac through the relay; every message is
   end-to-end encrypted (see mmcrypto.js). The pairing secret comes from the
   link's #fragment, is kept in localStorage and never leaves this phone. */
(() => {
'use strict';
const C = window.MMCrypto;
const $ = s => document.querySelector(s);
const esc = s => String(s ?? '').replace(/[&<>"']/g, c => ({ '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;', "'": '&#39;' }[c]));
const LS = 'mm.pair';

const P = {
  check: '<path d="m3.5 8.5 3 3 6-7"/>', x: '<path d="m4 4 8 8M12 4l-8 8"/>', dash: '<path d="M4.5 8h7"/>',
  slash: '<circle cx="8" cy="8" r="5"/><path d="m4.5 11.5 7-7"/>', up: '<path d="M8 13V3M3.5 7.5 8 3l4.5 4.5"/>',
  stop: '<rect x="4" y="4" width="8" height="8" rx="1.8"/>', back: '<path d="M10 3 5 8l5 5"/>',
};
const ic = n => `<svg class="i" viewBox="0 0 16 16">${P[n] || ''}</svg>`;

/* ---------- state ---------- */
const S = { conn: 'connecting', macOnline: false, macAnswered: false, chats: [], practice: false, alwaysAsk: false,
  view: 'home', chatId: null, chatTitle: '', msgs: [], run: null, google: false, install: null, pairError: '' };
let pair = null, key = null, ws = null, tries = 0, rxQ = Promise.resolve(), pendingKey = '', joinProof = '';
// Replay protection (see docs/REMOTE.md): this page's session id and counter going out;
// the Mac's session id and counter coming in.
const psid = 'p' + C.hex(C.randomBytes(12));
let txSeq = 0, txQ = Promise.resolve(), lastSend = 0;
const rx = { msid: '', seq: 0 };
const SLACK = 5 * 60 * 1000;

/* ---------- helpers ---------- */
function toast(t, err) {
  const d = document.createElement('div'); d.className = 'toast' + (err ? ' err' : ''); d.textContent = t;
  $('#toasts').appendChild(d); setTimeout(() => d.remove(), 3200);
}
const buzz = p => { try { navigator.vibrate && navigator.vibrate(p); } catch (e) { /* not supported */ } };
const dur = s => { s = Math.max(0, Math.round(s)); const m = Math.floor(s / 60), r = s % 60; return m ? `${m}m ${String(r).padStart(2, '0')}s` : `${r}s`; };
const ago = ts => { if (!ts) return ''; const d = Date.now() / 1000 - ts; if (d < 60) return 'now'; if (d < 3600) return Math.floor(d / 60) + 'm'; if (d < 86400) return Math.floor(d / 3600) + 'h'; return Math.floor(d / 86400) + 'd'; };
const greet = () => { const h = new Date().getHours(); return h < 5 ? 'Good evening' : h < 12 ? 'Good morning' : h < 18 ? 'Good afternoon' : 'Good evening'; };

/* ---------- pairing ---------- */
// The Android apps (Tauri, and the native MarsMelo app's MMAndroid bridge) are not served by the relay,
// so they keep the relay address (u) from the pairing link.
const NATIVE = window.MMAndroid || null;
const IN_APP = !!window.__TAURI_INTERNALS__ || !!NATIVE;
function parseFrag(h, base) {
  const p = new URLSearchParams(String(h).replace(/^#/, '')), r = p.get('r'), k = p.get('k');
  if (!r || !k || !/^[A-Za-z0-9_-]{32,128}$/.test(r)) return null;
  try { if (C.unb64url(k).length !== 32) return null; } catch (e) { return null; }
  const out = { r, k };
  const u = p.get('u') || base;
  if (u) { const o = relayBase(u); if (o) out.u = o; }
  return out;
}
// Normalise a relay address to scheme://host[:port][/prefix]; only http(s) is accepted.
function relayBase(u) {
  try { const x = new URL(/^[a-z][a-z0-9+.-]*:/i.test(u) ? u : 'https://' + u); if (!/^https?:$/.test(x.protocol)) return ''; return x.origin + x.pathname.replace(/\/+$/, ''); } catch (e) { return ''; }
}
// Accepts <relay>/#r=..&k=.., marsmelo://pair#r=..&k=..&u=<relay>, or a bare "r=..&k=..".
function parseLink(text) {
  text = String(text || '').trim();
  const i = text.indexOf('#');
  if (i < 0) return /(^|&)r=/.test(text) ? parseFrag(text) : null;
  const head = text.slice(0, i);
  return parseFrag(text.slice(i + 1), /^https?:/i.test(head) ? head : '');
}
function parseFragment() { return location.hash ? parseFrag(location.hash) : null; }
function loadPair() {
  const fromLink = parseFragment();
  if (location.hash) history.replaceState(null, '', location.pathname + location.search); // the secret never stays in the address bar
  if (fromLink) localStorage.setItem(LS, JSON.stringify(fromLink));
  try { const p = JSON.parse(localStorage.getItem(LS) || 'null'); return p && p.r && p.k ? p : null; } catch (e) { return null; }
}
function forget() { localStorage.removeItem(LS); location.reload(); }

const insecure = () => {
  const u = (pair && pair.u) || location.href;
  return /^http:/i.test(u) && !/^http:\/\/(localhost|127\.0\.0\.1|\[::1\])(:|\/|$)/i.test(u);
};

/* ---------- connection ---------- */
async function connect() {
  clearTimeout(connect.t);
  const base = pair.u ? pair.u.replace(/^http/, 'ws') : (location.protocol === 'https:' ? 'wss://' : 'ws://') + location.host;
  const url = base + '/ws'; // room and proof go in the first frame, never in the URL
  S.conn = 'connecting'; paintTop();
  let sock;
  try { sock = new WebSocket(url); } catch (e) { return retry(); }
  ws = sock;
  let opened = false;
  sock.onopen = () => { opened = true; tries = 0; sock.send(JSON.stringify({ relay: 'join', room: pair.r, role: 'phone', proof: joinProof })); };
  sock.onmessage = e => { rxQ = rxQ.then(() => receive(e.data, sock)).catch(() => {}); };
  sock.onclose = () => {
    if (ws !== sock) return;
    S.macOnline = false; S.macAnswered = false; if (!sock.denied) S.conn = 'connecting';
    if (sock.denied === 'proof') S.pairError = 'This pairing is not valid any more. Use “Forget this Mac” in the menu, then scan the new code.';
    else if (sock.denied === 'full') S.pairError = 'This pairing already has 4 phones. Use “New pairing” on your Mac.';
    else if (!opened && tries >= 3) S.pairError = 'Could not reach the relay. If this pairing already has 4 phones, use “New pairing” on your Mac.';
    paintTop(); render(); retry();
  };
  sock.onerror = () => {};
}
function retry() { tries++; clearTimeout(connect.t); connect.t = setTimeout(connect, Math.min(1000 * 2 ** Math.min(tries, 4), 15000)); }
// Back from the lock screen: reconnect right away instead of waiting out a backoff.
document.addEventListener('visibilitychange', () => {
  if (document.visibilityState !== 'visible' || !pair) return;
  if (!ws || ws.readyState > 1) { tries = 0; connect(); } else if (ws.readyState === 1 && S.macOnline) send({ type: 'hello' });
});

// One message at a time, so sequence numbers reach the wire in order.
function send(obj) {
  const p = txQ.then(async () => {
    if (!ws || ws.readyState !== 1) { toast('Not connected to your Mac', true); return false; }
    const m = Object.assign({}, obj, { id: C.hex(C.randomBytes(9)), ts: Date.now(), psid, seq: ++txSeq });
    if (obj.type !== 'hello' && rx.msid) m.msid = rx.msid; // only valid for the Mac session we know
    lastSend = Date.now();
    ws.send(await C.seal(key, 'p2m', JSON.stringify(m)));
    return true;
  });
  txQ = p.catch(() => {});
  return p;
}
// A control only ever applies to the task it was issued for.
function ctl(c) {
  const R = S.run;
  if (!R || !R.runId) { toast('Marsmelo is still starting that task. Try again in a moment.', true); return Promise.resolve(false); }
  return send({ type: 'control', run_id: R.runId, c });
}

async function receive(t, sock) {
  if (typeof t !== 'string') return;
  if (t[0] === '{') {
    let v; try { v = JSON.parse(t); } catch (e) { return; }
    if (v.relay === 'peers') onPeers(v); else if (v.relay === 'denied') onDenied(v, sock);
    return;
  }
  let m; try { m = JSON.parse(await C.open(key, 'm2p', t)); } catch (e) { return; }
  if (!m || typeof m !== 'object' || typeof m.ts !== 'number' || Math.abs(Date.now() - m.ts) > SLACK) return; // old or stale
  if (m.to !== undefined && m.to !== psid) return; // meant for another phone
  if (!Number.isSafeInteger(m.mseq) || typeof m.msid !== 'string') return;
  if (m.type === 'state') {
    // A new Mac session is only adopted from a state we just asked for.
    if (m.to !== psid) return;
    if (m.msid === rx.msid ? m.mseq <= rx.seq : Date.now() - lastSend > 10000) return;
  } else if (m.msid !== rx.msid || m.mseq <= rx.seq) return; // wrong session, or replayed / reordered
  rx.msid = m.msid; rx.seq = m.mseq;
  if (!S.macAnswered) { S.macAnswered = true; paintTop(); render(); }
  onMsg(m);
}
function onDenied(v, sock) {
  sock.denied = String(v.reason || 'denied');
  if (sock.denied === 'no_mac') { S.conn = 'online'; S.macOnline = false; S.macAnswered = false; paintTop(); render(); }
}
function onPeers(v) {
  S.conn = 'online';
  const was = S.macOnline; S.macOnline = !!v.mac; if (!S.macOnline || !was) S.macAnswered = false; // presence only says a Mac socket exists: wait for an authenticated reply
  S.pairError = ''; // the relay let us in, so an earlier refusal is over
  paintTop();
  if (S.macOnline && !was) send({ type: 'hello' }); else if (!S.macOnline && was) render();
}

/* ---------- messages from the Mac ---------- */
const newRun = p => ({ runId: p.run_id, chatId: p.chat_id, task: p.task || '', t0: Date.now(), steps: [], idx: {}, status: 'Starting…', lines: [], cost: 0, confirm: null, ask: null, paused: null, fin: null });
function onMsg(m) {
  switch (m.type) {
    case 'state':
      S.chats = m.chats || []; S.practice = !!m.practice; S.alwaysAsk = !!m.always_ask;
      if (m.running) {
        if (!S.run || S.run.fin) S.run = newRun({ run_id: m.active && m.active.run_id, chat_id: m.active && m.active.chat_id, task: '' });
        S.view = 'run';
      } else if (S.run && !S.run.fin) {
        // It ended while this phone was asleep: show how, instead of an empty home page.
        const R = S.run; S.run = null;
        if (S.view === 'run' && R.chatId != null) { S.chatId = R.chatId; S.chatTitle = R.task || 'Chat'; S.msgs = []; S.view = 'chat'; send({ type: 'messages', chat_id: S.chatId }); }
        else if (S.view === 'run') S.view = 'home';
      }
      break;
    case 'chats': S.chats = m.chats || []; break;
    case 'resync': send({ type: 'hello' }); return; // the Mac missed some events: ask for a fresh picture
    case 'messages': if (m.chat_id === S.chatId) S.msgs = m.messages || []; break;
    case 'started': S.chatId = m.chat_id; if (S.run) S.run.chatId = m.chat_id; break;
    case 'error':
      if (m.code === 'stale_session') return; // the Mac restarted; its fresh state follows
      toast(m.message || 'Something went wrong', true);
      if (S.run && S.run.starting) { S.run = null; S.view = S.chatId ? 'chat' : 'home'; }
      break;
    case 'run_started': { // also sent again after a reconnect: the clock goes on
      const t0 = S.run && S.run.runId === m.run_id ? S.run.t0 : Date.now();
      S.run = Object.assign(newRun(m), { t0 }); }
      S.chatId = m.chat_id; S.view = 'run'; break;
    default: onRunEvent(m);
  }
  render();
}
function onRunEvent(p) {
  const R = S.run; if (!R) return;
  R.starting = false;
  switch (p.type) {
    case 'status': R.status = p.text; break;
    case 'step': {
      let s = R.steps[R.idx[p.index]];
      if (!s) { s = {}; R.idx[p.index] = R.steps.length; R.steps.push(s); }
      Object.assign(s, { label: p.label, status: p.status, detail: p.detail });
      if (p.status === 'running') R.status = ''; else R.ask = null; // answered, maybe on the Mac
      break; }
    case 'say': R.lines.push({ k: 'say', text: p.text }); break;
    case 'confirm': R.confirm = { id: p.id, reason: p.reason, seconds: p.seconds, needsClick: !!p.needs_click, t: Date.now() }; buzz([70, 50, 70]); break;
    case 'confirm_resolved': R.confirm = null; R.lines.push({ k: 'note', text: p.approved ? 'Approved, continuing' : 'Cancelled' }); break;
    case 'ask_user': R.ask = { question: p.question }; buzz([70, 50, 70]); break;
    case 'paused': R.paused = p.reason || ''; break;
    case 'resumed': R.paused = null; break;
    case 'usage': R.cost = p.cost_usd || 0; break;
    case 'finished': R.fin = p; R.confirm = null; R.ask = null; R.paused = null; send({ type: 'chats' }); break;
  }
}

/* ---------- rendering ---------- */
function paintTop() {
  const b = $('#conn'), d = b.querySelector('.dot'), t = b.querySelector('span');
  const [cls, txt] = !pair ? ['', 'Not paired'] : S.conn !== 'online' ? ['pulse', 'Connecting'] : S.macOnline ? (S.macAnswered ? ['ok', 'Mac online'] : ['pulse', 'Checking your Mac']) : ['warn', 'Mac offline'];
  d.className = 'dot ' + cls; t.textContent = txt;
  $('#practice').hidden = !S.practice;
}
const STEP_IC = { ok: 'check', failed: 'x', skipped: 'dash', cancelled: 'slash' };
const hasRun = () => S.run && !S.run.fin;

function viewHome() {
  const chats = S.chats.length
    ? `<div class="label">Recent</div><div class="list">${S.chats.map(c => `<button class="item" data-open="${c.id}" data-title="${esc(c.title)}"><span class="t">${esc(c.title)}</span><small>${ago(c.updated_at)}</small></button>`).join('')}</div>`
    : '';
  const offline = S.conn === 'online' && !S.macOnline
    ? `<div class="card" style="padding:14px 18px;margin-bottom:18px;color:var(--text-2)">Your Mac is not connected. Open Marsmelo on it and check Settings, then Phone.</div>` : '';
  const warn = insecure() ? `<div class="card" style="padding:14px 18px;margin-bottom:18px;color:var(--bad)">This connection is not HTTPS. Anyone on this network could tamper with the page. Ask for an https address (Cloudflare Tunnel or Tailscale) in Settings, Phone, on your Mac.</div>` : '';
  const err = S.pairError ? `<div class="card" style="padding:14px 18px;margin-bottom:18px;color:var(--bad)">${esc(S.pairError)}</div>` : '';
  const chips = ['Open Safari and go to apple.com', 'Write a new email to sam@example.com saying hi', 'Remember that I prefer short replies']
    .map(c => `<button class="chip" data-chip="${esc(c)}">${esc(c)}</button>`).join('');
  return `<div class="home"><div class="greet">${greet()}<small>What should I do?</small></div>
    <p class="lede">I work on your Mac while you are away from it.</p>${warn}${offline}${err}
    <div class="chips">${chips}</div>${chats}</div>`;
}
function msgHTML(m) {
  if (m.role === 'user') return `<div class="msg user">${esc(m.content)}</div>`;
  const meta = m.meta && m.meta.status ? `<div class="meta"><i class="sd ${esc(m.meta.status)}"></i>${esc(m.meta.status.replace('_', ' '))}${m.meta.steps ? ' · ' + m.meta.steps + ' steps' : ''}</div>` : '';
  return `<div><div class="msg asst">${esc(m.content)}</div>${meta}</div>`;
}
function viewChat() {
  return `<div class="bar"><button class="icon-btn" data-act="home" aria-label="Back">${ic('back')}</button><b>${esc(S.chatTitle || 'Chat')}</b></div>
    <div class="thread">${S.msgs.length ? S.msgs.map(msgHTML).join('') : '<div class="empty">Nothing here yet</div>'}</div>`;
}
function viewRun() {
  const R = S.run; if (!R) return viewHome();
  const steps = R.steps.map(s => `<div class="stp ${esc(s.status)}"><div class="ic">${s.status === 'running' ? '<div class="spin"></div>' : ic(STEP_IC[s.status] || 'dash')}</div><div class="lb"><span>${esc(s.label)}</span>${s.detail ? `<div class="dt">${esc(s.detail)}</div>` : ''}</div></div>`).join('');
  const lines = R.lines.map(l => `<div class="ln ${l.k}">${esc(l.text)}</div>`).join('');
  const running = !R.fin;
  const status = running && R.status && !R.steps.some(s => s.status === 'running') ? `<div class="rc-status"><div class="spin"></div><span>${esc(R.status)}</span></div>` : '';
  const head = `<div class="rc-head"><div class="tk"><b>${esc(R.task || 'Task in progress')}</b><span class="tm">${R.fin ? dur(R.fin.ms / 1000) : dur((Date.now() - R.t0) / 1000)}</span></div>${running ? `<button class="stop" data-act="stop">${ic('stop')}Stop</button>` : ''}</div>`;
  const paused = R.paused != null ? `<div class="paused"><div class="spin"></div><span>Paused${R.paused ? ': ' + esc(R.paused) : ''}. Marsmelo continues when you stop touching the Mac.</span></div>` : '';
  let fin = '';
  if (R.fin) {
    const f = R.fin, label = { done: 'Done', answered: 'Answered', stopped: 'Stopped', failed: 'Failed', gave_up: 'Could not finish' }[f.status] || f.status;
    fin = `<div class="rc-fin"><div class="sm"><i class="dot ${f.status === 'done' || f.status === 'answered' ? 'ok' : f.status === 'stopped' ? '' : 'bad'}"></i>${esc(label)} · ${f.steps} steps · $${(f.cost_usd || 0).toFixed(3)}</div><div class="tx">${esc(f.summary || '')}</div></div>`;
  }
  return `<div class="run">${head}${paused}<div class="rc-steps">${steps}</div>${status}<div class="rc-lines">${lines}</div>${fin}</div>
    ${R.fin ? '<div class="after"><button class="btn" data-act="home">Done</button></div>' : ''}`;
}
function viewUnpaired() {
  if (IN_APP) return `<div class="hero"><img src="icon-192.png" alt="" width="72" height="72"><h1>Marsmelo Remote</h1><p>Pair with your Mac.</p></div>
    <div class="card"><ol class="how">
      <li><span>On your Mac open <b>Marsmelo</b>, then <b>Settings</b> and <b>Phone</b>.</span></li>
      <li><span>Tap <b>Scan QR</b> and point the camera at the code, or paste the pairing link below.</span></li>
    </ol></div>
    <form class="card" id="pair-form" style="padding:14px 18px;margin-top:14px;display:grid;gap:10px">
      <input id="pair-in" placeholder="Paste pairing link" autocomplete="off" autocapitalize="off" spellcheck="false" aria-label="Pairing link" style="width:100%;box-sizing:border-box;padding:12px;border-radius:12px;border:1px solid var(--line,#8884);background:transparent;color:inherit;font:inherit">
      <div style="display:flex;gap:10px"><button class="btn primary" type="submit">Pair</button><button class="btn" type="button" data-act="scan">Scan QR</button></div>
    </form>
    <p class="fine">Everything you type is encrypted on this phone and only your Mac can read it.</p>`;
  return `<div class="hero"><img src="icon-192.png" alt="" width="72" height="72"><h1>Marsmelo</h1><p>Control your Mac from here.</p></div>
    <div class="card"><ol class="how">
      <li><span>On your Mac open <b>Marsmelo</b>, then <b>Settings</b> and <b>Phone</b>.</span></li>
      <li><span>Turn it on and scan the <b>QR code</b> with this phone’s camera.</span></li>
      <li><span>This page opens paired. Use <b>Add to Home screen</b> to keep it as an app.</span></li>
    </ol></div>
    <div id="g-btn"></div>
    <p class="fine">Everything you type is encrypted on this phone and only your Mac can read it.</p>`;
}

let lastView = '';
function render() {
  paintTop();
  const v = $('#view');
  const near = v.scrollHeight - v.scrollTop - v.clientHeight < 160;
  const view = !pair ? 'unpaired' : S.view === 'run' && S.run ? 'run' : S.view === 'chat' ? 'chat' : 'home';
  v.innerHTML = { unpaired: viewUnpaired, run: viewRun, chat: viewChat, home: viewHome }[view]();
  if (view === 'unpaired') mountGoogle();
  if (view !== lastView || near) v.scrollTop = view === 'home' || view === 'unpaired' ? 0 : v.scrollHeight;
  lastView = view;
  paintDock();
}

const c_needs = c => !!(c && c.needsClick);
function paintDock() {
  const R = S.run, pend = $('#pending');
  const k = R && R.confirm ? 'c' + R.confirm.id : R && R.ask ? 'a' + R.ask.question : '';
  if (k !== pendingKey) {
    pendingKey = k;
    if (R && R.confirm) {
      const c = R.confirm, auto = !S.alwaysAsk && !c_needs(R.confirm);
      pend.innerHTML = `<div class="pend"><div class="lead" id="c-lead">${auto ? 'Going ahead in ' + c.seconds + ' sec' : 'Needs your approval'}</div><div class="why">${esc(c.reason)}</div>
        ${auto ? `<div class="c-bar"><i style="animation-duration:${c.seconds}s"></i></div>` : ''}
        <div class="acts"><button class="btn primary" data-act="approve" data-id="${c.id}">${auto ? 'Do it now' : 'Approve'}</button><button class="btn" data-act="cancel" data-id="${c.id}">Cancel</button></div></div>`;
    } else if (R && R.ask) {
      pend.innerHTML = `<form class="pend" id="ask-form"><div class="lead">Marsmelo asks</div><div class="why">${esc(R.ask.question)}</div>
        <div class="row2"><input id="ask-in" placeholder="Your answer" autocomplete="off" enterkeyhint="send"><button class="btn primary" type="submit">Send</button></div></form>`;
      setTimeout(() => { const i = $('#ask-in'); i && i.focus(); }, 80);
    } else pend.innerHTML = '';
  }
  const showComposer = !!pair && !k && !(S.view === 'unpaired');
  $('#composer').hidden = !showComposer;
  const ta = $('#cin'), send = $('#send'), running = hasRun();
  ta.placeholder = running ? 'Add an instruction…' : 'What should I do on your Mac?';
  const empty = !ta.value.trim();
  send.className = 'send' + (running && empty ? ' stop' : '');
  send.setAttribute('aria-label', running && empty ? 'Stop' : 'Send');
  send.innerHTML = running && empty ? ic('stop') : ic('up');
  send.disabled = !running && (empty || !S.macOnline);
}

setInterval(() => {
  const R = S.run;
  if (R && !R.fin) { const t = document.querySelector('.tm'); if (t) t.textContent = dur((Date.now() - R.t0) / 1000); }
  if (R && R.confirm && !S.alwaysAsk && !R.confirm.needsClick) {
    const left = Math.max(0, Math.ceil(R.confirm.seconds - (Date.now() - R.confirm.t) / 1000));
    const l = $('#c-lead'); if (l) l.textContent = left ? 'Going ahead in ' + left + ' sec' : 'Going ahead…';
  }
}, 250);

/* ---------- actions ---------- */
async function submitComposer() {
  const ta = $('#cin'), text = ta.value.trim();
  if (hasRun()) {
    if (!text) { ctl({ type: 'stop' }); return; }
    if (await ctl({ type: 'steer', text })) { S.run.lines.push({ k: 'you', text }); ta.value = ''; grow(); render(); }
    return;
  }
  if (!text) return;
  const chat_id = S.view === 'run' && S.run ? S.run.chatId : S.view === 'chat' ? S.chatId : undefined;
  const msg = { type: 'run', task: text }; if (chat_id != null) msg.chat_id = chat_id;
  if (await send(msg)) {
    S.run = newRun({ run_id: 0, chat_id: chat_id ?? null, task: text }); S.run.starting = true; S.view = 'run';
    ta.value = ''; grow(); render();
  }
}
function grow() { const t = $('#cin'); t.style.height = 'auto'; t.style.height = Math.min(t.scrollHeight, 160) + 'px'; }

document.addEventListener('click', e => {
  const el = e.target.closest('[data-act],[data-open],[data-chip]'); if (!el) return;
  if (el.classList.contains('scrim') && e.target !== el) return; // taps inside the sheet do not close it
  if (el.dataset.chip) { const t = $('#cin'); t.value = el.dataset.chip; grow(); paintDock(); t.focus(); return; }
  if (el.dataset.open) {
    S.chatId = +el.dataset.open; S.chatTitle = el.dataset.title || 'Chat'; S.msgs = []; S.view = 'chat'; render();
    send({ type: 'messages', chat_id: S.chatId }); return;
  }
  const id = +el.dataset.id;
  switch (el.dataset.act) {
    case 'home': if (S.run && S.run.fin) S.run = null; S.view = 'home'; render(); send({ type: 'chats' }); break;
    case 'stop': ctl({ type: 'stop' }); break;
    case 'approve': ctl({ type: 'approve', id }); break;
    case 'cancel': ctl({ type: 'cancel', id }); break;
    case 'forget': forget(); break;
    case 'scan': scanQR(); break;
    case 'install': if (S.install) { S.install.prompt(); S.install = null; closeSheet(); } break;
    case 'close': closeSheet(); break;
  }
});
function applyLink(text) {
  const p = parseLink(text);
  if (!p) { toast('That is not a Marsmelo pairing link', true); return; }
  if (!p.u) { toast('This link has no relay address. Copy the full link from your Mac.', true); return; }
  localStorage.setItem(LS, JSON.stringify(p)); location.reload();
}
// The native app scans with the system QR scanner and hands the text back through these.
window.__mmScanned = t => { if (t) applyLink(t); };
window.__mmLink = t => applyLink(t);
window.__mmPrefill = t => { const c = $('#cin'); if (!c) return; c.value = String(t || ''); grow(); paintDock(); c.focus(); };
async function scanQR() {
  if (NATIVE) { NATIVE.scan(); return; }
  const bs = window.__TAURI__ && window.__TAURI__.barcodeScanner;
  if (!bs) { toast('Scanner not available, paste the link instead', true); return; }
  try {
    let perm = await bs.checkPermissions(); if (perm !== 'granted') perm = await bs.requestPermissions();
    if (perm !== 'granted') { toast('Camera permission denied, paste the link instead', true); return; }
    const r = await bs.scan({ windowed: false, formats: [bs.Format.QRCode] });
    applyLink(r.content);
  } catch (e) { if (!/cancel/i.test(String(e))) toast('Scan failed: ' + (e && e.message || e), true); }
}
document.addEventListener('submit', async e => {
  if (e.target.id === 'pair-form') { e.preventDefault(); applyLink($('#pair-in').value); return; }
  if (e.target.id === 'composer') { e.preventDefault(); submitComposer(); }
  if (e.target.id === 'ask-form') {
    e.preventDefault(); const i = $('#ask-in'), text = i.value.trim(); if (!text) return;
    if (await ctl({ type: 'answer', text })) { S.run.ask = null; S.run.lines.push({ k: 'you', text }); render(); }
  }
});
$('#cin').addEventListener('input', () => { grow(); paintDock(); });
$('#menu').addEventListener('click', () => {
  $('#sheet').innerHTML = `<div class="scrim" data-act="close"><div class="sheet"><div class="grab"></div><h3>Marsmelo</h3>
    <p>${pair ? 'Paired with your Mac. Your messages are encrypted end to end.' : 'Not paired yet.'}</p>
    ${S.install ? '<button class="btn primary" data-act="install">Add to Home screen</button>' : ''}
    ${pair ? '<button class="btn danger" data-act="forget">Forget this Mac</button>' : ''}<button class="btn ghost" data-act="close">Close</button></div></div>`;
});
$('#conn').addEventListener('click', () => { if (pair && S.conn !== 'online') { tries = 0; connect(); } });
const closeSheet = () => { $('#sheet').innerHTML = ''; };
window.addEventListener('beforeinstallprompt', e => { e.preventDefault(); S.install = e; });

/* ---------- Google sign-in (only if this relay has it switched on) ---------- */
async function probeGoogle() {
  try { const r = await fetch('auth/google'); if (r.ok) S.google = (await r.json()).client_id || false; } catch (e) { /* not available */ }
  if (S.google && !pair) render();
}
function mountGoogle() {
  const box = $('#g-btn'); if (!box || !S.google) return;
  box.innerHTML = '<button class="btn" id="g-go">Sign in with Google</button>';
  $('#g-go').onclick = () => {
    const go = () => {
      window.google.accounts.id.initialize({ client_id: S.google, callback: async r => {
        try {
          const res = await fetch('auth/google', { method: 'POST', headers: { 'content-type': 'application/json' }, body: JSON.stringify({ id_token: r.credential }) });
          if (!res.ok) throw new Error(await res.text());
          const d = await res.json();
          localStorage.setItem(LS, JSON.stringify({ r: d.room, k: d.key })); location.reload();
        } catch (e) { toast('Google sign-in failed', true); }
      } });
      window.google.accounts.id.prompt();
    };
    if (window.google && window.google.accounts) return go();
    const s = document.createElement('script'); s.src = 'https://accounts.google.com/gsi/client'; s.async = true; s.onload = go;
    s.onerror = () => toast('Could not load Google sign-in', true); document.head.appendChild(s); // the only external script, loaded on click
  };
}

/* ---------- start ---------- */
(async function init() {
  if (!IN_APP && 'serviceWorker' in navigator) navigator.serviceWorker.register('sw.js').catch(() => {});
  pair = loadPair();
  if (pair) { const secret = C.unb64url(pair.k); key = await C.deriveKey(secret); joinProof = await C.joinProof(secret, pair.r, 'phone'); connect(); } else if (!IN_APP) probeGoogle();
  render();
})();
})();
