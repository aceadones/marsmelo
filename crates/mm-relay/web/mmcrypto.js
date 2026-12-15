/* Marsmelo phone <-> Mac encryption. Same scheme as crates/mm-remote/src/crypto.rs:
   key   = HKDF-SHA256(secret, no salt, info "marsmelo-remote-v1")
   frame = base64(nonce(12) || AES-256-GCM(key, nonce, plaintext, aad))
   aad   = "p2m" (phone to Mac) or "m2p" (Mac to phone)
   join  = base64url(HMAC-SHA256(HKDF(secret, info "marsmelo-join-v1"), room || 0x00 || role))  (the relay's join proof)
   Uses WebCrypto when the page is a secure context (https or localhost). Plain
   http on a home network has no WebCrypto, so a small pure-JS version steps in. */
(function (g) {
  'use strict';
  const enc = new TextEncoder(), dec = new TextDecoder();
  const INFO = enc.encode('marsmelo-remote-v1');
  const JOIN_INFO = enc.encode('marsmelo-join-v1');

  const b64 = u => { let s = ''; for (let i = 0; i < u.length; i++) s += String.fromCharCode(u[i]); return btoa(s); };
  const unb64 = s => { const b = atob(s); const u = new Uint8Array(b.length); for (let i = 0; i < b.length; i++) u[i] = b.charCodeAt(i); return u; };
  const unb64url = s => unb64(s.replace(/-/g, '+').replace(/_/g, '/') + '='.repeat((4 - s.length % 4) % 4));
  const hex = u => [...u].map(x => x.toString(16).padStart(2, '0')).join('');
  const cat = (...a) => { const o = new Uint8Array(a.reduce((n, x) => n + x.length, 0)); let p = 0; for (const x of a) { o.set(x, p); p += x.length; } return o; };

  /* ---------- SHA-256, HMAC, HKDF ---------- */
  const primes = []; for (let n = 2; primes.length < 64; n++) if (primes.every(p => n % p)) primes.push(n);
  const frac = x => Math.floor((x - Math.floor(x)) * 4294967296);
  const K = new Uint32Array(primes.map(p => frac(Math.cbrt(p))));
  const H0 = primes.slice(0, 8).map(p => frac(Math.sqrt(p)));
  function sha256(m) {
    const l = m.length, n = ((l + 9 + 63) >> 6) << 6, b = new Uint8Array(n);
    b.set(m); b[l] = 0x80;
    const dv = new DataView(b.buffer);
    dv.setUint32(n - 4, (l * 8) >>> 0); dv.setUint32(n - 8, Math.floor(l / 0x20000000));
    let h = H0.slice(); const w = new Uint32Array(64);
    for (let o = 0; o < n; o += 64) {
      for (let i = 0; i < 16; i++) w[i] = dv.getUint32(o + i * 4);
      for (let i = 16; i < 64; i++) {
        const a = w[i - 15], c = w[i - 2];
        w[i] = (w[i - 16] + ((a >>> 7 | a << 25) ^ (a >>> 18 | a << 14) ^ (a >>> 3)) + w[i - 7] + ((c >>> 17 | c << 15) ^ (c >>> 19 | c << 13) ^ (c >>> 10))) | 0;
      }
      let [a, b2, c, d, e, f, g2, hh] = h;
      for (let i = 0; i < 64; i++) {
        const t1 = (hh + ((e >>> 6 | e << 26) ^ (e >>> 11 | e << 21) ^ (e >>> 25 | e << 7)) + ((e & f) ^ (~e & g2)) + K[i] + w[i]) | 0;
        const t2 = (((a >>> 2 | a << 30) ^ (a >>> 13 | a << 19) ^ (a >>> 22 | a << 10)) + ((a & b2) ^ (a & c) ^ (b2 & c))) | 0;
        hh = g2; g2 = f; f = e; e = (d + t1) | 0; d = c; c = b2; b2 = a; a = (t1 + t2) | 0;
      }
      h = [h[0] + a | 0, h[1] + b2 | 0, h[2] + c | 0, h[3] + d | 0, h[4] + e | 0, h[5] + f | 0, h[6] + g2 | 0, h[7] + hh | 0];
    }
    const out = new Uint8Array(32), ov = new DataView(out.buffer);
    h.forEach((x, i) => ov.setUint32(i * 4, x >>> 0));
    return out;
  }
  function hmac(key, m) {
    if (key.length > 64) key = sha256(key);
    const k = new Uint8Array(64); k.set(key);
    return sha256(cat(k.map(x => x ^ 0x5c), sha256(cat(k.map(x => x ^ 0x36), m))));
  }
  const hkdf32 = (secret, info) => hmac(hmac(new Uint8Array(32), secret), cat(info || INFO, Uint8Array.of(1)));

  /* ---------- AES-256 and GCM ---------- */
  const SBOX = new Uint8Array(256);
  (function () {
    let p = 1, q = 1;
    do {
      p = (p ^ (p << 1) ^ (p & 0x80 ? 0x11b : 0)) & 0xff;
      q = (q ^ (q << 1)) & 0xff; q = (q ^ (q << 2)) & 0xff; q = (q ^ (q << 4)) & 0xff;
      if (q & 0x80) q ^= 0x09;
      const r = k => ((q << k) | (q >> (8 - k))) & 0xff;
      SBOX[p] = (q ^ r(1) ^ r(2) ^ r(3) ^ r(4) ^ 0x63) & 0xff;
    } while (p !== 1);
    SBOX[0] = 0x63;
  })();
  const xt = x => ((x << 1) ^ (x & 0x80 ? 0x1b : 0)) & 0xff;
  function expandKey(key) {
    const w = new Uint8Array(240); w.set(key);
    let rc = 1;
    for (let i = 8; i < 60; i++) {
      let t = w.slice((i - 1) * 4, i * 4);
      if (i % 8 === 0) { t = Uint8Array.of(SBOX[t[1]] ^ rc, SBOX[t[2]], SBOX[t[3]], SBOX[t[0]]); rc = xt(rc); }
      else if (i % 8 === 4) t = t.map(x => SBOX[x]);
      for (let j = 0; j < 4; j++) w[i * 4 + j] = w[(i - 8) * 4 + j] ^ t[j];
    }
    return w;
  }
  function encBlock(w, inp) {
    const s = new Uint8Array(inp);
    const addKey = r => { for (let i = 0; i < 16; i++) s[i] ^= w[r * 16 + i]; };
    addKey(0);
    for (let r = 1; r <= 14; r++) {
      for (let i = 0; i < 16; i++) s[i] = SBOX[s[i]];
      const t = s.slice(); // ShiftRows: state is column-major
      for (let c = 0; c < 4; c++) for (let row = 0; row < 4; row++) s[c * 4 + row] = t[((c + row) % 4) * 4 + row];
      if (r < 14) for (let c = 0; c < 4; c++) {
        const a0 = s[c * 4], a1 = s[c * 4 + 1], a2 = s[c * 4 + 2], a3 = s[c * 4 + 3], all = a0 ^ a1 ^ a2 ^ a3;
        s[c * 4] = a0 ^ all ^ xt(a0 ^ a1); s[c * 4 + 1] = a1 ^ all ^ xt(a1 ^ a2);
        s[c * 4 + 2] = a2 ^ all ^ xt(a2 ^ a3); s[c * 4 + 3] = a3 ^ all ^ xt(a3 ^ a0);
      }
      addKey(r);
    }
    return s;
  }
  function gmul(x, y) { // GF(2^128), x and y as 4 big-endian words
    const z = [0, 0, 0, 0], v = y.slice();
    for (let i = 0; i < 128; i++) {
      if ((x[i >> 5] >>> (31 - (i & 31))) & 1) for (let j = 0; j < 4; j++) z[j] ^= v[j];
      const lsb = v[3] & 1;
      v[3] = (v[3] >>> 1 | v[2] << 31) >>> 0; v[2] = (v[2] >>> 1 | v[1] << 31) >>> 0;
      v[1] = (v[1] >>> 1 | v[0] << 31) >>> 0; v[0] = v[0] >>> 1;
      if (lsb) v[0] = (v[0] ^ 0xe1000000) >>> 0;
    }
    return z.map(n => n >>> 0);
  }
  const words = b => { const d = new DataView(b.buffer, b.byteOffset, 16); return [0, 4, 8, 12].map(o => d.getUint32(o)); };
  function ghash(h, aad, ct) {
    let y = [0, 0, 0, 0];
    const feed = data => {
      for (let o = 0; o < data.length; o += 16) {
        const blk = new Uint8Array(16); blk.set(data.subarray(o, o + 16));
        const x = words(blk); y = gmul(y.map((v, i) => (v ^ x[i]) >>> 0), h);
      }
    };
    feed(aad); feed(ct);
    const lens = new Uint8Array(16), dv = new DataView(lens.buffer);
    dv.setUint32(4, (aad.length * 8) >>> 0); dv.setUint32(12, (ct.length * 8) >>> 0);
    const x = words(lens); y = gmul(y.map((v, i) => (v ^ x[i]) >>> 0), h);
    const out = new Uint8Array(16), ov = new DataView(out.buffer); y.forEach((v, i) => ov.setUint32(i * 4, v));
    return out;
  }
  function gcmCrypt(key, nonce, aad, data, decrypting) {
    const w = expandKey(key), h = words(encBlock(w, new Uint8Array(16)));
    const ctr = new Uint8Array(16); ctr.set(nonce); ctr[15] = 1;
    const ek0 = encBlock(w, ctr);
    let ct = data, tagFrom = null;
    if (decrypting) { ct = data.subarray(0, data.length - 16); tagFrom = data.subarray(data.length - 16); }
    const out = new Uint8Array(ct.length);
    for (let o = 0, n = 2; o < ct.length; o += 16, n++) {
      const c = ctr.slice(); new DataView(c.buffer).setUint32(12, n);
      const ks = encBlock(w, c);
      for (let i = 0; i < 16 && o + i < ct.length; i++) out[o + i] = ct[o + i] ^ ks[i];
    }
    const tag = ghash(h, aad, decrypting ? ct : out).map((x, i) => x ^ ek0[i]);
    if (!decrypting) return cat(out, tag);
    let diff = 0; for (let i = 0; i < 16; i++) diff |= tag[i] ^ tagFrom[i];
    if (diff) throw new Error('could not decrypt');
    return out;
  }

  /* ---------- public API ---------- */
  const subtle = g.crypto && g.crypto.subtle;
  async function deriveKey(secret, forcePure) {
    if (subtle && !forcePure) {
      const base = await subtle.importKey('raw', secret, 'HKDF', false, ['deriveBits']);
      const raw = new Uint8Array(await subtle.deriveBits({ name: 'HKDF', hash: 'SHA-256', salt: new Uint8Array(0), info: INFO }, base, 256));
      return { raw, cryptoKey: await subtle.importKey('raw', raw, 'AES-GCM', false, ['encrypt', 'decrypt']) };
    }
    return { raw: hkdf32(secret), cryptoKey: null };
  }
  const b64url = u => b64(u).replace(/\+/g, '-').replace(/\//g, '_').replace(/=+$/, '');
  // The relay's join proof for this room and role ('mac' or 'phone').
  async function joinProof(secret, room, role, forcePure) {
    const msg = cat(enc.encode(room), Uint8Array.of(0), enc.encode(role));
    if (subtle && !forcePure) {
      const base = await subtle.importKey('raw', secret, 'HKDF', false, ['deriveBits']);
      const jk = new Uint8Array(await subtle.deriveBits({ name: 'HKDF', hash: 'SHA-256', salt: new Uint8Array(0), info: JOIN_INFO }, base, 256));
      const hk = await subtle.importKey('raw', jk, { name: 'HMAC', hash: 'SHA-256' }, false, ['sign']);
      return b64url(new Uint8Array(await subtle.sign('HMAC', hk, msg)));
    }
    return b64url(hmac(hkdf32(secret, JOIN_INFO), msg));
  }
  const randomBytes = n => g.crypto.getRandomValues(new Uint8Array(n));
  async function sealBytes(key, aad, plain, nonce) {
    nonce = nonce || randomBytes(12);
    const a = enc.encode(aad);
    const ct = key.cryptoKey
      ? new Uint8Array(await subtle.encrypt({ name: 'AES-GCM', iv: nonce, additionalData: a }, key.cryptoKey, plain))
      : gcmCrypt(key.raw, nonce, a, plain, false);
    return b64(cat(nonce, ct));
  }
  const seal = (key, aad, text, nonce) => sealBytes(key, aad, enc.encode(text), nonce);
  async function open(key, aad, frame) {
    const raw = unb64(frame), a = enc.encode(aad);
    if (raw.length < 28) throw new Error('frame too short');
    const nonce = raw.subarray(0, 12), ct = raw.subarray(12);
    const plain = key.cryptoKey
      ? new Uint8Array(await subtle.decrypt({ name: 'AES-GCM', iv: nonce, additionalData: a }, key.cryptoKey, ct))
      : gcmCrypt(key.raw, nonce, a, ct, true);
    return dec.decode(plain);
  }
  g.MMCrypto = { deriveKey, joinProof, seal, open, randomBytes, b64, unb64, unb64url, hex, hasSubtle: !!subtle, _pure: { sha256, hmac, hkdf32 } };
})(typeof self !== 'undefined' ? self : globalThis);
