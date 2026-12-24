// The phone page (crates/mm-relay/web) with a pretend Mac: no relay, no browser, no encryption.
// Needs jsdom, like app.dom.test.js; without it these tests are skipped.
const test = require('node:test');
const assert = require('node:assert');
const path = require('node:path');

let jsdom = null;
try { jsdom = require('jsdom'); } catch { /* skipped */ }
const opts = { skip: jsdom ? false : 'jsdom is not installed', timeout: 20000 };
const windows = [];
test.afterEach(() => { for (const w of windows.splice(0)) w.close(); });
const sleep = ms => new Promise(r => setTimeout(r, ms));

/** A paired phone. `mac(msg)` sends a frame from the Mac, `relay(note)` one from the relay. */
async function phone() {
  const sent = [], socks = [];
  let psid = '', mseq = 0;
  const dom = await jsdom.JSDOM.fromFile(path.join(__dirname, '..', '..', '..', 'crates', 'mm-relay', 'web', 'index.html'), {
    url: 'https://phone.example/#r=' + 'a'.repeat(32) + '&k=' + 'A'.repeat(43), runScripts: 'outside-only', pretendToBeVisual: true,
  });
  const w = dom.window;
  windows.push(w);
  w.MMCrypto = {
    unb64url: () => new Uint8Array(32), deriveKey: async () => 'k', joinProof: async () => 'proof', randomBytes: n => new Uint8Array(n),
    hex: () => 'ab'.repeat(12), seal: async (k, aad, t) => '~' + t, open: async (k, aad, t) => t.slice(1),
  };
  w.WebSocket = class {
    constructor() { this.readyState = 1; socks.push(this); setTimeout(() => this.onopen(), 0); }
    send(t) { if (t[0] === '~') { const m = JSON.parse(t.slice(1)); psid = m.psid; sent.push(m); } }
  };
  const fs = require('node:fs');
  w.eval(fs.readFileSync(path.join(__dirname, '..', '..', '..', 'crates', 'mm-relay', 'web', 'phone.js'), 'utf8'));
  await sleep(50);
  const last = () => socks[socks.length - 1];
  return {
    w, sent, $: s => w.document.querySelector(s), text: () => w.document.body.textContent,
    mac: async m => { last().onmessage({ data: '~' + JSON.stringify({ ts: Date.now(), msid: 'mac1', mseq: ++mseq, ...(m.type === 'state' ? { to: psid } : {}), ...m }) }); await sleep(20); },
    relay: async v => { last().onmessage({ data: JSON.stringify(v) }); await sleep(20); },
    drop: async denied => { if (denied) await last().onmessage({ data: JSON.stringify({ relay: 'denied', reason: denied }) }); await sleep(10); last().onclose(); },
  };
}
const idle = { type: 'state', running: false, chats: [], practice: false, always_ask: true };
const begun = { type: 'run_started', run_id: 7, chat_id: 3, task: 'Write to Sam' };

test('a question answered on the Mac leaves the phone', opts, async () => {
  const p = await phone();
  await p.relay({ relay: 'peers', mac: true });
  await p.mac(idle);
  await p.mac(begun);
  await p.mac({ type: 'step', index: 1, label: 'Ask', status: 'running' });
  await p.mac({ type: 'ask_user', question: 'Which Sam?' });
  assert.ok(p.$('#ask-in'));
  await p.mac({ type: 'step', index: 1, label: 'Ask', status: 'ok' });
  assert.equal(p.$('#ask-in'), null);
  assert.equal(p.$('#composer').hidden, false);
});

test('a task that ended while the phone slept shows its result', opts, async () => {
  const p = await phone();
  await p.relay({ relay: 'peers', mac: true });
  await p.mac(idle);
  await p.mac(begun);
  await p.mac(idle); // the phone woke up and asked again
  assert.deepEqual(p.sent.filter(m => m.type === 'messages').map(m => m.chat_id), [3]);
  await p.mac({ type: 'messages', chat_id: 3, messages: [{ role: 'user', content: 'Write to Sam' }, { role: 'assistant', content: 'Sent it.' }] });
  assert.match(p.text(), /Sent it\./);
});

test('an old connection error goes away once the relay lets the phone in', opts, async () => {
  const p = await phone();
  await p.drop('full');
  assert.match(p.text(), /already has 4 phones/);
  p.$('#conn').click(); // try again
  await sleep(50);
  await p.relay({ relay: 'peers', mac: true });
  await p.mac(idle);
  assert.doesNotMatch(p.text(), /already has 4 phones/);
});
