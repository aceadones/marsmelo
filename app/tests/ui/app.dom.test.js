// Clicks through the main window with the pretend backend (dev-mock.js) and no browser.
// Needs jsdom, which the app itself does not:  npm i --no-save jsdom && node --test app/tests/ui/*.test.js
// Without it these tests are skipped.
const test = require('node:test');
const assert = require('node:assert');
const path = require('node:path');

let jsdom = null;
try { jsdom = require('jsdom'); } catch { /* skipped */ }
const opts = { skip: jsdom ? false : 'jsdom is not installed', timeout: 20000 };
const windows = [];
test.afterEach(() => { for (const w of windows.splice(0)) w.close(); });
const sleep = ms => new Promise(r => setTimeout(r, ms));

/** Open a page. `calls` lists every command; `fake[name]` replaces one. */
async function open(page = 'index.html', fake = {}) {
  const errors = [], calls = [], heard = {};
  const vc = new jsdom.VirtualConsole();
  vc.on('jsdomError', e => { if (!/Not implemented|Could not load/.test(e.message)) errors.push(e.message + ' ' + (e.cause && e.cause.stack || '')); });
  const dom = await jsdom.JSDOM.fromFile(path.join(__dirname, '..', '..', 'ui', page), {
    runScripts: 'dangerously', resources: 'usable', pretendToBeVisual: true, virtualConsole: vc,
    beforeParse(w) {
      w.matchMedia = () => ({ matches: false, addEventListener() {}, addListener() {} });
      w.ResizeObserver = class { observe() {} disconnect() {} };
      w.Element.prototype.scrollIntoView = () => {};
      let real;
      Object.defineProperty(w, '__TAURI__', {
        get: () => real, configurable: true,
        set: v => {
          const inv = v.core.invoke;
          v.core.invoke = async (c, a) => { calls.push([c, JSON.parse(JSON.stringify(a || {}))]); const r = await (fake[c] ? fake[c](a || {}, () => inv(c, a)) : inv(c, a)); return r === undefined ? r : JSON.parse(JSON.stringify(r)); };
          const listen = v.event.listen;
          v.event.listen = (ev, f) => { (heard[ev] = heard[ev] || []).push(f); return listen(ev, f); };
          real = v;
        },
      });
    },
  });
  const w = dom.window, d = w.document;
  windows.push(w);
  // Up to 10 s for a slow machine: the main window has drawn its menu, then it settles.
  for (let i = 0; i < 200 && (d.readyState !== 'complete' || (page === 'index.html' && d.querySelectorAll('#nav button').length < 5)); i++) await sleep(50);
  await sleep(400);
  const $ = s => d.querySelector(s);
  return {
    w, d, $, calls, errors, fake,
    named: n => calls.filter(c => c[0] === n).map(c => c[1]),
    emit: (ev, payload) => (heard[ev] || []).forEach(f => f({ event: ev, payload })),
    click: async s => { const e = typeof s === 'string' ? $(s) : s; assert.ok(e, 'no ' + s); e.click(); await sleep(60); },
    type: (s, v) => { const e = $(s); assert.ok(e, 'no ' + s); e.focus(); e.value = v; e.dispatchEvent(new w.Event('input', { bubbles: true })); },
    leave: s => $(s).dispatchEvent(new w.Event('change', { bubbles: true })),
  };
}
const mm = (u, p) => u.emit('mm', p);
const started = { type: 'run_started', run_id: 50, chat_id: 3, task: 'x', brain: 'm', desktop: 'mac' };

test('every page of the main window opens without an error', opts, async () => {
  const u = await open();
  const pages = [...u.d.querySelectorAll('#nav button')].map(b => b.dataset.p);
  assert.ok(pages.length > 8);
  for (const p of pages) {
    await u.click(`#nav button[data-p="${p}"]`);
    await sleep(250);
    assert.ok(u.$('#view').textContent.trim().length > 20, p + ' is empty');
  }
  assert.deepStrictEqual(u.errors, []);
});

test('an answer typed in the main box answers the question', opts, async () => {
  const u = await open('index.html', { control: () => true });
  mm(u, started);
  await sleep(200);
  mm(u, { type: 'ask_user', question: 'Which Sam?' });
  await sleep(100);
  u.type('#cin', 'Sam Lee');
  await u.click('#send');
  assert.deepStrictEqual(u.named('control'), [{ c: { type: 'answer', text: 'Sam Lee' } }]);
  assert.ok(!u.$('.ask'), 'the question is gone');
  // With no question open it is a hint for the task, and a plain "stop" stops.
  u.type('#cin', 'use the work address');
  await u.click('#send');
  u.type('#cin', 'stop');
  await u.click('#send');
  assert.deepStrictEqual(u.named('control').slice(1).map(c => c.c.type), ['steer', 'stop']);
});

test('the next task is shown when it starts right after the last one', opts, async () => {
  const u = await open('index.html', { messages: async (a, real) => { await sleep(120); return real(); } });
  await u.click('.chat-item[data-id="3"]');
  await sleep(200);
  mm(u, started);
  await sleep(300);
  mm(u, { type: 'finished', run_id: 50, status: 'done', summary: 'ok', steps: 1, cost_usd: 0, ms: 1 });
  await sleep(20);
  mm(u, { ...started, run_id: 51, task: 'the next one' });
  await sleep(500);
  mm(u, { type: 'confirm', id: 7, reason: 'This will send', seconds: 5, needs_click: true });
  await sleep(50);
  assert.ok(u.$('.confirm'), 'its question must be on screen');
  assert.strictEqual(u.$('#st-text').textContent, 'Working');
});

test('an address is saved once, when it is finished', opts, async () => {
  const u = await open();
  await u.click('#nav button[data-p="settings"]');
  await sleep(300);
  await u.click('[data-seg="provider"] [data-v="openai-compatible"]');
  await sleep(600);
  u.calls.length = 0;
  for (const t of ['h', 'https://my', 'https://my.host/v1']) { u.type('[data-s="base_url"]', t); await sleep(500); }
  assert.strictEqual(u.named('save_settings').length, 0, 'nothing is saved while typing');
  u.leave('[data-s="base_url"]');
  await sleep(600);
  assert.deepStrictEqual(u.named('save_settings').map(s => s.settings.base_url), ['https://my.host/v1']);
});

test('a change you cancel is shown as not made, and is not asked again', opts, async () => {
  const u = await open('index.html', { save_settings: () => { throw 'Settings change cancelled'; } });
  await u.click('#nav button[data-p="privacy"]');
  await sleep(300);
  const before = u.$('[data-s="local_only"]').checked;
  await u.click('[data-s="local_only"]');
  await sleep(900);
  assert.strictEqual(u.$('[data-s="local_only"]').checked, before);
  assert.strictEqual(!!u.w.MMApp.S.settings.local_only, before);
  assert.strictEqual(u.named('save_settings').length, 1);
});

test('the command bar sends a task, a follow-up and a stop', opts, async () => {
  const u = await open('bar.html', { run_task: () => 3, control: () => true });
  u.type('#inp', 'open notes');
  await u.click('#act');
  assert.strictEqual(u.named('run_task')[0].task, 'open notes');
  mm(u, started);
  u.type('#inp', 'actually use Pages');
  await u.click('#act');
  assert.strictEqual(u.named('follow_up')[0].text, 'actually use Pages');
  await u.click('#act');
  assert.deepStrictEqual(u.named('control'), [{ c: { type: 'stop' } }]);
  assert.deepStrictEqual(u.errors, []);
});

test('the small windows open without an error', opts, async () => {
  for (const page of ['island.html', 'overlay.html', 'barpill.html', 'callpill.html', 'pillctl.html']) {
    const u = await open(page);
    mm(u, started);
    mm(u, { type: 'confirm', id: 7, reason: 'This will send', seconds: 5, action: 'Sending' });
    mm(u, { type: 'finished', run_id: 50, status: 'done', summary: 'ok', steps: 1, cost_usd: 0, ms: 1 });
    await sleep(100);
    assert.deepStrictEqual(u.errors, [], page);
  }
});

test('a question answered somewhere else leaves the window and the bar', opts, async () => {
  for (const page of ['index.html', 'bar.html']) {
    const u = await open(page);
    mm(u, started);
    mm(u, { type: 'step', index: 1, label: 'Ask', status: 'running', tool: 'ask_user' });
    mm(u, { type: 'ask_user', question: 'Which Sam?' });
    await sleep(80);
    assert.ok(u.$('#ask-in'), page);
    mm(u, { type: 'step', index: 1, label: 'Ask', status: 'ok', tool: 'ask_user' });
    await sleep(80);
    assert.equal(u.$('#ask-in'), null, page);
  }
});
