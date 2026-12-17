// Run by tests/ui_markdown.rs: the release-notes renderer must never let HTML through.
const vm = require('vm'), fs = require('fs'), assert = require('assert');
const src = fs.readFileSync(process.argv[2], 'utf8');
const window = { __TAURI__: { core: { invoke: () => Promise.reject('no backend') }, event: { listen: () => {} } } };
const document = { readyState: 'complete', querySelector: () => null, addEventListener() {}, createElement: () => ({}) };
// The app loads the shared escape helper (esc.js) before update.js; do the same here.
const escSrc = fs.readFileSync(require('path').join(__dirname, '../../../app/ui/esc.js'), 'utf8');
const ctx = vm.createContext({ window, document, setTimeout, console });
vm.runInContext(escSrc, ctx);
ctx.MMEsc = window.MMEsc; // in a browser window.MMEsc is a global; here the context is not the window
vm.runInContext(src, ctx);
const md = window.MMUpdate.renderMarkdown;

const evil = md('<img src=x onerror=alert(1)>\n<script>alert(2)</script>\n[click](javascript:alert(3))\n**<b onclick=x>hi</b>**');
// Only the renderer's own fixed tags may remain once those are stripped.
const allowed = /<\/?(p|b|ul|ol|li|code|pre|h[1-6])>|<span class="md-link">|<\/span>/g;
assert(!evil.replace(allowed, '').includes('<'), 'raw HTML leaked: ' + evil);
assert(!/href=|src=<|javascript:alert\(3\)\)/.test(evil.replace(/&lt;[^]*?&gt;/g, '')), 'link leaked: ' + evil);
assert(evil.includes('&lt;img'), 'HTML must be shown as text');

const ok = md('## What\'s new\n- faster `search`\n- **bold** fix\n\n1. one\n2. two\n\ntext https://example.com/x here\n```\n<b>code</b>\n```');
assert(ok.includes('<h3>'), ok);
assert(ok.includes('<ul><li>') && ok.includes('<code>search</code>') && ok.includes('<b>bold</b>'), ok);
assert(ok.includes('<ol><li>one</li><li>two</li></ol>'), ok);
assert(ok.includes('<pre>&lt;b&gt;code&lt;/b&gt;</pre>'), ok);
assert(!ok.includes('href'), 'links are never clickable');
assert(md('').includes('No release notes'));
console.log('ok');
