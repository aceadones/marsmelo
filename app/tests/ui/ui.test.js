// Run with:  node --test app/tests/ui
// Checks the settings/bar pages without a browser: the escape helper, that no page needs an
// inline script or a local copy of esc(), and that every window's capability file lists
// exactly the commands that window's scripts call.
const test = require('node:test');
const assert = require('node:assert');
const fs = require('node:fs');
const path = require('node:path');

const UI = path.join(__dirname, '..', '..', 'ui');
const CAPS = path.join(__dirname, '..', '..', 'src-tauri', 'capabilities');
const SRC = path.join(__dirname, '..', '..', 'src-tauri', 'src');
const read = (dir, f) => fs.readFileSync(path.join(dir, f), 'utf8');
const { esc, num } = require(path.join(UI, 'esc.js'));

// window label -> page
const PAGES = { main: 'index.html', bar: 'bar.html', island: 'island.html', callpill: 'callpill.html', barpill: 'barpill.html', pillctl: 'pillctl.html', overlay: 'overlay.html' };
const scriptsOf = html => [...html.matchAll(/<script\b([^>]*)>([\s\S]*?)<\/script>/g)].map(m => ({ attrs: m[1], body: m[2] }));

test('esc turns markup into text', () => {
  assert.strictEqual(esc('<img src=x onerror=alert(1)>'), '&lt;img src=x onerror=alert(1)&gt;');
  assert.strictEqual(esc('"><script>x</script>'), '&quot;&gt;&lt;script&gt;x&lt;/script&gt;');
  assert.strictEqual(esc(`a'b"c&d\`e`), 'a&#39;b&quot;c&amp;d&#96;e');
  assert.strictEqual(esc('&amp;'), '&amp;amp;'); // escaped once, never "decoded"
  assert.strictEqual(esc(null), '');
  assert.strictEqual(esc(undefined), '');
  assert.strictEqual(esc(0), '0');
  assert.strictEqual(esc({ toString: () => '<b>' }), '&lt;b&gt;');
});

test('esc output is safe inside an attribute and an element', () => {
  for (const evil of ['" onmouseover="alert(1)', "' onfocus='x", '</title><script>', '<svg/onload=alert(1)>', 'javascript:alert(1)">']) {
    const html = `<div title="${esc(evil)}">${esc(evil)}</div>`;
    assert.ok(!/<(script|svg|img)/i.test(html), html);
    assert.strictEqual((html.match(/"/g) || []).length, 2, 'only the two real quotes remain: ' + html);
  }
});

test('num never lets text into a style or attribute', () => {
  assert.strictEqual(num(12.5), '12.5');
  assert.strictEqual(num('7'), '7');
  assert.strictEqual(num('1;background:url(x)'), '0');
  assert.strictEqual(num(NaN), '0');
  assert.strictEqual(num(Infinity), '0');
  assert.strictEqual(num(null), '0');
});

test('no page has an inline script (the content security policy forbids them)', () => {
  for (const [w, page] of Object.entries(PAGES)) {
    for (const s of scriptsOf(read(UI, page))) {
      assert.ok(/\bsrc="[^"]+"/.test(s.attrs) && s.body.trim() === '', `${page} (${w}) has an inline script`);
    }
  }
});

test('no page uses inline event handlers, javascript: links or remote files', () => {
  for (const page of Object.values(PAGES)) {
    const html = read(UI, page);
    assert.ok(!/\son[a-z]+\s*=\s*["']/i.test(html), page + ' has an inline handler');
    assert.ok(!/javascript:/i.test(html), page + ' has a javascript: link');
    assert.ok(!/(src|href)\s*=\s*["']\s*(https?:)?\/\//i.test(html), page + ' loads a remote file');
  }
});

test('no script evaluates strings or fetches over the network', () => {
  for (const f of fs.readdirSync(UI).filter(f => f.endsWith('.js') && f !== 'dev-mock.js')) {
    const js = read(UI, f);
    assert.ok(!/\beval\s*\(|new Function\s*\(|\bsetTimeout\s*\(\s*['"`]|document\.write/.test(js), f + ' evaluates a string');
    assert.ok(!/\bfetch\s*\(|XMLHttpRequest|new WebSocket|importScripts/.test(js), f + ' reaches out over the network');
  }
});

test('only esc.js defines esc; the others use the shared helper', () => {
  for (const f of fs.readdirSync(UI).filter(f => f.endsWith('.js') && f !== 'esc.js' && f !== 'dev-mock.js')) {
    const js = read(UI, f);
    assert.ok(!/\b(const|let|var|function)\s+esc\b\s*[=(]/.test(js.replace(/const esc=MMEsc\.esc;/g, '')), f + ' has its own esc');
  }
});

test('esc.js is loaded before any script that uses it', () => {
  for (const [w, page] of Object.entries(PAGES)) {
    const srcs = scriptsOf(read(UI, page)).map(s => (s.attrs.match(/src="([^"]+)"/) || [])[1]);
    const first = srcs.findIndex(s => s && s !== 'esc.js' && /\bMMEsc\b/.test(read(UI, s)));
    if (first === -1) continue;
    const at = srcs.indexOf('esc.js');
    assert.ok(at !== -1 && at < first, `${page} (${w}): load esc.js before ${srcs[first]}`);
  }
});

test('model and file text is escaped where it is written into the page', () => {
  // Spot checks on the templates that show the most outside text.
  const app = read(UI, 'app.js');
  assert.match(app, /esc\(m\.content\)|msgHTML/);
  const island = read(UI, 'island.js');
  assert.ok(!/innerHTML\s*=\s*[^;]*\b(label|title|text|msg)\b/.test(island.replace(/esc\([^)]*\)/g, '')), 'island.js writes text with innerHTML');
});

// ---- capabilities: each window gets exactly the commands it calls ----
const kebab = c => 'allow-' + c.replace(/_/g, '-');
const callsOf = js => new Set([...js.matchAll(/\b(?:invoke|inv|_inv|raw|call)\(\s*['"]([a-z_]+)['"]/g)].map(m => m[1]));
const handlerCommands = () => {
  const main = read(SRC, 'main.rs');
  const body = main.slice(main.indexOf('generate_handler![') + 'generate_handler!['.length);
  return body.slice(0, body.indexOf(']')).split('\n').map(l => l.split('//')[0]).join(' ').split(',').map(c => c.trim().split('::').pop()).filter(Boolean);
};
const capOf = w => JSON.parse(read(CAPS, w + '.json'));

test('every window has a capability, and no leftover default capability exists', () => {
  assert.deepStrictEqual(fs.readdirSync(CAPS).filter(f => f.endsWith('.json')).sort(), Object.keys(PAGES).map(w => w + '.json').sort());
  assert.deepStrictEqual(capOf('overlay').windows.sort(), ['overlay', 'overlay-*']);
  for (const w of Object.keys(PAGES)) if (w !== 'overlay') assert.deepStrictEqual(capOf(w).windows, [w]);
});

test('each window may call exactly the commands its scripts call', () => {
  const known = new Set(handlerCommands());
  for (const [w, page] of Object.entries(PAGES)) {
    const used = new Set();
    for (const s of scriptsOf(read(UI, page))) {
      const src = (s.attrs.match(/src="([^"]+)"/) || [])[1];
      if (!src || src === 'dev-mock.js') continue;
      for (const c of callsOf(read(UI, src))) used.add(c);
    }
    const granted = new Set(capOf(w).permissions.filter(p => p.startsWith('allow-')));
    for (const c of used) {
      assert.ok(known.has(c), `${w}: the page calls "${c}" but no such command is registered`);
      assert.ok(granted.has(kebab(c)), `${w}: calls "${c}" but its capability does not allow it`);
    }
    for (const g of granted) {
      assert.ok([...used].some(c => kebab(c) === g), `${w}: capability grants ${g} but the page never calls it`);
    }
  }
});

test('the small windows cannot reach settings, keys, connectors, rules or updates', () => {
  const risky = ['save-settings', 'set-api-key', 'save-connector', 'delete-connector', 'rules-set', 'update-apply', 'import-skill-file', 'stt-test', 'connect-save', 'set-telegram-token', 'reveal-data-dir', 'reset-everything'];
  for (const w of ['bar', 'island', 'callpill', 'barpill', 'pillctl', 'overlay']) {
    const granted = capOf(w).permissions;
    for (const r of risky) assert.ok(!granted.includes('allow-' + r), `${w} may call ${r}`);
    assert.ok(!granted.some(p => p.startsWith('core:default') || p.includes('shell') || p.includes('fs:') || p.includes('opener')), `${w} has a broad permission`);
  }
});

test('capabilities grant only what a page needs from Tauri itself', () => {
  for (const w of Object.keys(PAGES)) {
    const p = capOf(w).permissions.filter(p => !p.startsWith('allow-'));
    for (const x of p) assert.ok(['core:event:allow-listen', 'core:event:allow-unlisten', 'core:window:allow-start-dragging'].includes(x), `${w}: ${x}`);
  }
});

test('the CSP forbids remote scripts, eval and outside connections', () => {
  const conf = JSON.parse(read(path.join(__dirname, '..', '..', 'src-tauri'), 'tauri.conf.json'));
  const csp = conf.app.security.csp;
  assert.ok(typeof csp === 'string', 'a CSP is set');
  const dir = Object.fromEntries(csp.split(';').map(s => s.trim()).filter(Boolean).map(s => [s.split(/\s+/)[0], s.split(/\s+/).slice(1)]));
  assert.deepStrictEqual(dir['script-src'], ["'self'"]);
  assert.ok(!csp.includes('unsafe-eval') && !/script-src[^;]*unsafe-inline/.test(csp));
  assert.ok(!/https?:\/\/(?!ipc\.localhost)|\*/.test(csp), 'no remote origins or wildcards');
  for (const d of ['object-src', 'base-uri', 'form-action', 'frame-src', 'frame-ancestors']) assert.deepStrictEqual(dir[d], ["'none'"], d);
  assert.deepStrictEqual(dir['connect-src'], ['ipc:', 'http://ipc.localhost']);
});

test('delete all data requires typed confirmation for both click and Enter', async () => {
  const vm = require('node:vm');
  const listeners = {};
  const invoked = [];
  const fieldListeners = {};
  const field = {
    value: '', disabled: false,
    addEventListener: (type, fn) => { fieldListeners[type] = fn; },
    focus() {},
  };
  const button = { dataset: { act: 'tr-reset-all-go' }, closest(selector) { return selector === '[data-act]' ? this : null; } };
  const open = { dataset: { act: 'tr-reset-all' }, closest(selector) { return selector === '[data-act]' ? this : null; } };
  const find = selector => selector === '#tr-reset-confirm' ? field : button;
  const document = {
    addEventListener(type, fn) { (listeners[type] ||= []).push(fn); },
    querySelector: find,
  };
  const click = async target => {
    for (const listener of listeners.click) await listener({ target });
  };
  button.click = () => click(button);
  const X = {
    S: {}, pages: {}, TITLES: {}, AFTER: {}, PAGES: [],
    renderNav() {}, toast() {}, closeModal() {},
    modal(html) {
      button.disabled = /data-act="tr-reset-all-go" disabled/.test(html);
      return { querySelector: find };
    },
    inv: async (command, args) => { invoked.push([command, args.confirm]); },
  };
  vm.runInNewContext(read(UI, 'trust.js'), {
    window: { MMX: X, __TAURI__: { event: { listen() {} } } }, document,
  });
  await click(open);
  assert.equal(button.disabled, true);
  for (const wrong of ['', 'del', 'delete now']) {
    field.value = wrong;
    fieldListeners.input();
    assert.equal(button.disabled, true);
    fieldListeners.keydown({ key: 'Enter', preventDefault() {} });
    await click(button);
  }
  assert.deepEqual(invoked, []);
  // Even a forced click with the DOM button enabled must check the field.
  button.disabled = false;
  await click(button);
  assert.deepEqual(invoked, []);
  field.value = ' DELETE ';
  fieldListeners.input();
  assert.equal(button.disabled, false);
  fieldListeners.keydown({ key: 'Enter', preventDefault() {} });
  await Promise.resolve();
  assert.deepEqual(invoked, [['reset_everything', ' DELETE ']]);
  assert.equal(button.disabled, true);
});

// Exercise onboarding's real render, poll and delegated click handlers without a browser.
function permissionPreview(permissions, micResult = 'authorized', initialMic = 'notDetermined') {
  const vm = require('node:vm');
  const invoked = [];
  let mic = initialMic;
  let clickListener;
  let poll;
  const rows = ['accessibility', 'screen', 'mic'].map(key => {
    const elements = Object.fromEntries(['.ob-status', '[data-ob="grant"]', '.ob-perm-help', '.perm-finder'].map(s => [s, {}]));
    return { dataset: { perm: key }, querySelector: s => elements[s], elements };
  });
  const modal = { innerHTML: '', setAttribute() {}, querySelector: () => ({ focus() {} }) };
  const window = {
    MMApp: {
      S: { st: { permissions }, settings: {} }, esc,
      inv: async (command, args) => {
        invoked.push([command, args]);
        if (command === 'app_state') return { permissions };
      },
      updateFoot() {},
    },
    addEventListener() {},
  };
  vm.runInNewContext(read(UI, 'onboarding.js'), {
    window,
    document: {
      querySelector: () => modal,
      querySelectorAll: () => rows,
      addEventListener: (type, fn) => { if (type === 'click') clickListener = fn; },
    },
    MMPerm: {
      state: { mic },
      async refresh(request) {
        invoked.push(['voice_permissions', request]);
        if (request) mic = micResult;
        this.state.mic = mic;
        return this.state;
      },
    },
    clearInterval() {},
    setInterval: fn => { poll = fn; },
  });
  const click = (action, key) => clickListener({
    target: { closest: s => s === (action === 'reveal' ? '[data-perm-reveal]' : '[data-ob]') ? { dataset: { ob: action, k: key } } : null },
  });
  window.MMOnboarding.goto(1);
  return { rows, modal, invoked, click, poll, finderHelp: window.MMOnboarding.finderHelp };
}

test('Finder fallback is visible only for missing desktop permissions and invokes reveal_app', async () => {
  const permissions = { accessibility: false, screen_recording: false };
  const preview = permissionPreview(permissions);
  await new Promise(setImmediate);
  const [accessibility, screen, mic] = preview.rows;
  assert.equal((preview.modal.innerHTML.match(/data-perm-reveal/g) || []).length, 2);
  assert.equal(accessibility.elements['.perm-finder'].hidden, false);
  assert.equal(screen.elements['.perm-finder'].hidden, false);
  assert.match(preview.finderHelp(false), /class="perm-finder"\s*>/);
  assert.match(preview.finderHelp(true), /class="perm-finder" hidden>/);
  assert.match(read(UI, 'app.js'), /sub\+MMOnboarding\.finderHelp\(ok\)/, 'Settings uses the same fallback and visibility logic');
  await preview.click('reveal');
  assert.equal(preview.invoked.at(-1)[0], 'reveal_app');
  permissions.accessibility = true;
  await preview.poll();
  assert.equal(accessibility.elements['.perm-finder'].hidden, true);
  assert.equal(screen.elements['.perm-finder'].hidden, false);
  permissions.screen_recording = true;
  await preview.poll();
  assert.equal(screen.elements['.perm-finder'].hidden, true);
  assert.equal(mic.title, 'notDetermined');
});

test('microphone Grant awaits the helper, then grants or opens settings with diagnostic help', async () => {
  for (const result of ['authorized', 'denied', 'notDetermined']) {
    const preview = permissionPreview({ accessibility: true, screen_recording: true }, result);
    await new Promise(setImmediate);
    preview.invoked.length = 0;
    await preview.click('grant', 'mic');
    const mic = preview.rows[2];
    assert.equal(preview.invoked[0][0], 'voice_permissions');
    assert.equal(preview.invoked[0][1], true);
    assert.equal(mic.title, result);
    assert.equal(mic.elements['.ob-status'].textContent, result === 'authorized' ? 'Granted' : 'Not granted');
    assert.equal(mic.elements['.ob-perm-help'].hidden, result === 'authorized');
    if (result === 'authorized') {
      assert.ok(!preview.invoked.some(([cmd]) => cmd === 'open_privacy'));
    } else {
      assert.equal(preview.invoked[1][0], 'open_privacy');
      assert.equal(preview.invoked[1][1].pane, 'mic');
      assert.match(mic.elements['.ob-perm-help'].textContent, /If Marsmelo is not in the list, quit Marsmelo and open it again, or tell us: this is a bug\./);
    }
  }
});


test('Windows dictation does not request Mac microphone permissions or open Settings', async () => {
  const vm = require('node:vm');
  const invoked = [];
  const messages = [];
  const window = {
    MMPlat: { win: true },
    addEventListener() {},
    __TAURI__: { core: { invoke: async (cmd) => { invoked.push(cmd); return {}; } }, event: { listen() {} } },
  };
  vm.runInNewContext(read(UI, 'call.js'), {
    window, MMEsc: { esc }, MMPerm: new Proxy({}, { get: (_, key) => window.MMPerm[key] }),
    document: { querySelectorAll: () => [], addEventListener() {}, documentElement: { classList: { toggle() {} } } },
  });
  window.MMCall.init({ onMessage: message => messages.push(message) });
  await window.MMPerm.refresh(true);
  assert.equal(await window.MMPerm.gate(), false);
  assert.equal(await window.MMCall.start(), false);
  assert.equal(messages.length, 2);
  assert.ok(messages.every(message => /not available on Windows/.test(message)));
  assert.ok(!invoked.some(cmd => ['voice_permissions', 'open_privacy', 'voice_start', 'call_start'].includes(cmd)));
});

// ---- saving settings ----
const { confirmable, saver, NEEDS_CONFIRM } = require(path.join(UI, 'save.js'));
const tick = (ms = 0) => new Promise(r => setTimeout(r, ms));
/* A pretend backend: `answer` decides each save, after `ms`. */
function rig(answer, ms = 5) {
  const r = { saved: { always_ask: true, theme: 'dark', mode: 'background' }, sends: [], toasts: [], redraws: 0 };
  r.page = { ...r.saved };
  r.sv = saver({
    get: () => r.page, set: (s, redraw) => { r.page = s; if (redraw) r.redraws++; },
    send: async s => { const c = JSON.parse(JSON.stringify(s)); r.sends.push(c); await tick(ms); const ok = answer(c, r.sends.length); if (ok) r.saved = c; return ok; },
    reload: async () => ({ ...r.saved }), toast: m => r.toasts.push(m), after: () => {}, delay: 1,
  });
  r.change = (k, v, m) => { r.page[k] = v; r.sv.queue(m); };
  return r;
}

test('a settings change you cancel is not shown as made, and is not sent again', async () => {
  const r = rig(s => s.always_ask);
  r.change('always_ask', false);
  await r.sv.flush();
  assert.strictEqual(r.page.always_ask, true, 'the switch goes back');
  assert.deepStrictEqual([r.redraws, r.toasts], [1, []]);
  r.change('theme', 'light');
  await r.sv.flush();
  assert.deepStrictEqual(r.saved, { always_ask: true, theme: 'light', mode: 'background' });
});

test('a change made while another save is waiting is kept, whatever happens to the first', async () => {
  for (const allow of [true, false]) {
    const r = rig((s, n) => n > 1 || allow, 30);
    r.change('always_ask', false);
    const first = r.sv.flush();
    await tick(5);
    r.change('theme', 'light');
    await first; await r.sv.flush();
    assert.strictEqual(r.sv.busy(), false);
    assert.deepStrictEqual(r.saved, { always_ask: !allow, theme: 'light', mode: 'background' });
    assert.deepStrictEqual(r.page, r.saved);
  }
});

test('settings changed elsewhere during a save are taken over once it is done', async () => {
  const r = rig(() => true, 20);
  r.change('theme', 'light');
  const p = r.sv.flush();
  await tick(2);
  r.sv.incoming({ always_ask: true, theme: 'light', mode: 'visual' });
  assert.strictEqual(r.page.mode, 'background');
  await p;
  assert.strictEqual(r.page.mode, 'visual');
});

test('only a save that needs confirming goes to the command that asks', async () => {
  const calls = [];
  const inv = confirmable(async (c, a) => { calls.push(c); if (c === 'save_settings' && a.ask) throw NEEDS_CONFIRM; if (a.bad) throw 'bad address'; return 'ok'; });
  assert.strictEqual(await inv('save_settings', { ask: 1 }), 'ok');
  assert.deepStrictEqual(calls, ['save_settings', 'save_settings_confirmed']);
  await assert.rejects(inv('save_settings', { bad: 1 }), e => e === 'bad address');
  await inv('runs', {});
  assert.deepStrictEqual(calls.slice(2), ['save_settings', 'runs']);
  assert.ok(read(SRC, 'main.rs').includes(`const NEEDS_CONFIRM: &str = "${NEEDS_CONFIRM}";`), 'both sides use the same word');
});

test('no command shows the "are you sure" box on the main thread (that freezes the whole app)', () => {
  let seen = 0;
  for (const f of fs.readdirSync(SRC).filter(f => f.endsWith('.rs'))) {
    const src = read(SRC, f);
    for (const m of src.matchAll(/#\[tauri::command(\(async\))?\]\s*(?:pub )?(async )?fn (\w+)[\s\S]*?\n}\n/g)) {
      const body = m[0];
      if (!body.includes('native_confirm(')) continue;
      seen++;
      if (m[2]) assert.ok(/spawn_blocking\((move )?\|\| mm_sys::native_confirm/.test(body), `${f}: ${m[3]} waits for the box on an async worker`);
      else assert.ok(m[1], `${f}: ${m[3]} waits for the box on the main thread`);
    }
  }
  assert.ok(seen >= 10, 'found only ' + seen);
});

test('an old answer about the settings never replaces a newer change', async () => {
  const r = rig(() => true, 5);
  const before = r.sv.asking();
  r.change('theme', 'light');
  assert.strictEqual(before(), false, 'a change is waiting');
  await r.sv.flush();
  assert.strictEqual(before(), false, 'it was asked before the save');
  const after = r.sv.asking();
  assert.strictEqual(after(), true);
  r.sv.incoming({ ...r.page, mode: 'visual' });
  assert.strictEqual(after(), false, 'changed in another window meanwhile');
  assert.match(read(UI, 'app.js'), /const fresh=SV\.asking\(\),s=await inv\('app_state'\)/);
});

test('no command waits for another program on the main thread', () => {
  for (const f of fs.readdirSync(SRC).filter(f => f.endsWith('.rs'))) {
    for (const m of read(SRC, f).matchAll(/#\[tauri::command\]\s*(?:pub )?fn (\w+)[\s\S]*?\n}\n/g)) {
      assert.ok(!/\.output\(\)|Command::new[^;]*\.status\(\)|\.wait\(\)|speech::voices\(|block_on\(/.test(m[0]), `${f}: ${m[1]} blocks the whole app while it waits`);
    }
  }
});

test('the header of a Live call names the voice service and never says "Starting…" for the whole call', () => {
  const src = read(UI, 'app.js');
  const newR = new Function(src.match(/function newR\(p\)\{[\s\S]*?\n\}/)[0] + ';return newR;')();
  const call = newR({ task: 'Live voice call', brain: 'Gemini Live' });
  assert.ok(call.live && call.status === '' && call.brain === 'Gemini Live');
  assert.strictEqual(newR({ task: 'Open Notes', brain: 'x' }).status, 'Starting…');
  assert.match(src, /R\.live\?R\.brain:modelLabel\(\)/);
  assert.match(read(path.join(SRC, '..', '..', '..', 'crates', 'mm-core', 'src'), 'live.rs'), /task: "Live voice call"/);
});

test('a Live call that fails says why once, and the next one may say it again', () => {
  const vm = require('node:vm');
  const messages = [], on = {};
  const window = {
    addEventListener() {},
    __TAURI__: { core: { invoke: async () => ({}) }, event: { listen(name, f) { on[name] = f; } } },
  };
  vm.runInNewContext(read(UI, 'call.js'), {
    window, MMEsc: { esc }, MMPerm: new Proxy({}, { get: (_, key) => window.MMPerm[key] }), setTimeout, clearTimeout,
    document: { querySelectorAll: () => [], addEventListener() {}, documentElement: { classList: { toggle() {} } } },
  });
  window.MMCall.init({ onMessage: m => messages.push(m) });
  const live = p => on.live({ payload: p });
  const failing = () => {
    live({ type: 'ui', active: true });
    live({ type: 'error', message: 'Bad key.', fatal: true });
    live({ type: 'ended', reason: 'Bad key.' });
    live({ type: 'ended', reason: 'Bad key.' });
    live({ type: 'ui', active: false });
  };
  failing();
  assert.deepStrictEqual(messages, ['Bad key.']);
  failing();
  assert.deepStrictEqual(messages, ['Bad key.', 'Bad key.']);
  live({ type: 'ui', active: true });
  live({ type: 'ended', reason: 'ended' });
  assert.strictEqual(messages.length, 2, 'hanging up is not an error');
});
