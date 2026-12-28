// Checks the reference files in data/: format, length, names, aliases and plain punctuation.
// Run: node crates/mm-know/check.mjs
import { readdirSync, readFileSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';

const dir = join(dirname(fileURLToPath(import.meta.url)), 'data');
const MAX = 2200;
const SECTIONS = ['Where things are', 'Keys', 'How to', 'Watch out'];
const problems = [];
const seen = { name: new Map(), alias: new Map(), bundle: new Map() };
let count = 0;

function claim(kind, value, file) {
  const key = value.toLowerCase();
  const other = seen[kind].get(key);
  if (other) problems.push(`${file}: ${kind} "${value}" is already used by ${other}`);
  else seen[kind].set(key, file);
}

for (const file of readdirSync(dir).filter((f) => f.endsWith('.md') && f !== 'INDEX.md').sort()) {
  count += 1;
  const say = (what) => problems.push(`${file}: ${what}`);
  const text = readFileSync(join(dir, file), 'utf8');
  if (!/^[a-z0-9-]+\.md$/.test(file)) say('file name must be lower case words with hyphens');
  if (text.length > MAX) say(`${text.length} characters, the limit is ${MAX}`);
  const odd = text.match(/[^\x20-\x7e\n]/);
  if (odd) say(`character U+${odd[0].codePointAt(0).toString(16).toUpperCase().padStart(4, '0')} is not plain ASCII`);
  const m = text.match(/^---\nname: (.+)\nbundle:(.*)\naliases: (.+)\nkind: (app|macos|web)\nchecked: \d{4}-\d{2}-\d{2}\n---\n([\s\S]+)$/);
  if (!m) { say('the header is not name, bundle, aliases, kind, checked'); continue; }
  const [, name, bundle, aliases, kind, body] = m;
  claim('name', name, file);
  for (const a of aliases.split(',').map((s) => s.trim()).filter(Boolean)) claim('alias', a, file);
  const bundles = bundle.split(',').map((s) => s.trim()).filter(Boolean);
  for (const b of bundles) claim('bundle', b, file);
  if (kind === 'web' && bundles.length) say('a web file has no bundle id');
  if (kind === 'web' && !/\.[a-z]{2}/.test(aliases)) say('a web file needs its domain in the aliases');
  if (kind === 'app' && !bundles.length) say('an app file needs a bundle id');
  const used = new Set();
  for (const line of body.split('\n')) {
    if (!line) continue;
    if (line.startsWith('## ')) {
      const section = line.slice(3);
      if (!SECTIONS.includes(section) || used.has(section)) say(`section "${section}" is unknown or repeated`);
      used.add(section);
    } else if (!used.size) say(`text before the first section: ${line}`);
    else if (!line.startsWith('- ') && !line.startsWith('Open a pane:')) say(`not a list line: ${line}`);
  }
  if (!body.includes('## Watch out')) say('no "Watch out" section');
}

const index = readFileSync(join(dir, 'INDEX.md'), 'utf8');
for (const file of seen.name.values()) if (!index.includes(file)) problems.push(`INDEX.md: ${file} is not listed`);

if (problems.length) {
  console.error(problems.join('\n'));
  process.exit(1);
}
console.log(`${count} files are fine.`);
