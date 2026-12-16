// node crates/mm-relay/web/test-crypto.mjs
// Checks the phone's encryption (WebCrypto path and the pure-JS fallback)
// against the fixed vector in crates/mm-remote/src/crypto.rs.
import { readFileSync } from 'node:fs';
import { createHash } from 'node:crypto';
import assert from 'node:assert/strict';
const src = readFileSync(new URL('./mmcrypto.js', import.meta.url), 'utf8');
new Function(src).call(globalThis);
const C = globalThis.MMCrypto;

const secret = Uint8Array.from({ length: 32 }, (_, i) => i);
const nonce = Uint8Array.from({ length: 12 }, (_, i) => 0xa0 + i);
const KEY = '39fd61b42812f302b172da09d4aa656568fa904e7a4f82a38413b7a92ac7c4da';
const FRAME = 'oKGio6SlpqeoqaqruGTdJnydLPIKpzXQvo0v5POs1lPYRBLshO/hGdEHepA=';
const PLAIN = '{"type":"hello"}';

assert.ok(C.hasSubtle, 'node has WebCrypto');
for (const pure of [false, true]) {
  const k = await C.deriveKey(secret, pure);
  assert.equal(C.hex(k.raw), KEY, `key (${pure ? 'pure' : 'subtle'})`);
  assert.equal(await C.seal(k, 'p2m', PLAIN, nonce), FRAME, `seal (${pure ? 'pure' : 'subtle'})`);
  assert.equal(await C.open(k, 'p2m', FRAME), PLAIN, `open (${pure ? 'pure' : 'subtle'})`);
  await assert.rejects(C.open(k, 'm2p', FRAME), 'wrong direction fails');
  const bad = C.unb64(FRAME); bad[bad.length - 1] ^= 1;
  await assert.rejects(C.open(k, 'p2m', C.b64(bad)), 'tampering fails');
}

// The fallback agrees with WebCrypto on odd sizes, including multi-block messages.
const ks = await C.deriveKey(secret), kp = await C.deriveKey(secret, true);
for (const n of [0, 1, 15, 16, 17, 100, 5000]) {
  const text = 'é'.repeat(n);
  const f1 = await C.seal(ks, 'm2p', text, nonce), f2 = await C.seal(kp, 'm2p', text, nonce);
  assert.equal(f1, f2, `size ${n}`);
  assert.equal(await C.open(kp, 'm2p', f1), text);
}
// SHA-256 / HMAC spot checks against node.
for (const s of ['', 'abc', 'x'.repeat(1000)]) {
  assert.equal(C.hex(C._pure.sha256(new TextEncoder().encode(s))), createHash('sha256').update(s).digest('hex'));
}
// Relay join proofs (same vectors as crates/mm-remote/src/crypto.rs; Python cross-checked).
const ROOM = 'abcdefghijklmnopqrstuvwxyz012345';
const JOIN_MAC = 'vdXUxV_aC3o6YvgbTwH1p10WrNRVgGaxlMHi_8Xj39Y', JOIN_PHONE = 'B5CM4kcPRvrmDArWqtb_ztwsMS-83aP53A8-77BCOdE';
for (const pure of [false, true]) {
  assert.equal(await C.joinProof(secret, ROOM, 'mac', pure), JOIN_MAC, `join mac (${pure ? 'pure' : 'subtle'})`);
  assert.equal(await C.joinProof(secret, ROOM, 'phone', pure), JOIN_PHONE, `join phone (${pure ? 'pure' : 'subtle'})`);
}
assert.notEqual(await C.joinProof(secret, ROOM + 'x', 'mac'), JOIN_MAC);
assert.notEqual(await C.joinProof(new Uint8Array(32), ROOM, 'mac'), JOIN_MAC);
console.log('crypto ok');
