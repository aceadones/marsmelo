# Control Marsmelo from your phone

Your phone opens a small web page, sends a task, and watches Marsmelo work on your Mac. You can approve or cancel risky actions, answer questions, and stop a run from the phone.

```
phone (web app)  <-- encrypted -->  relay  <-- encrypted -->  Marsmelo on your Mac
```

The **relay** is a dumb forwarder (`crates/mm-relay`, binary `marsmelo-relay`). It serves the phone page and passes frames between the Mac and phones in the same room. It keeps nothing on disk.

## What is private

- On first use the Mac makes a pairing secret: a random 32-character room id and 32 random bytes. It lives in the macOS Keychain (service `Marsmelo`, account `remote-pairing`).
- The pairing link is `<relay address>/#r=<room>&k=<secret>`. Everything after `#` stays in the browser and is never sent to a server. The phone keeps it in local storage and removes it from the address bar.
- Every message is AES-256-GCM encrypted with a key derived from the secret (HKDF-SHA256, info `marsmelo-remote-v1`). The relay only sees ciphertext, sizes and timing.
- The Mac ignores messages it cannot decrypt, messages older than 5 minutes (either side of its clock), any message id it has already seen within that window, and any message whose sequence number does not go up. See "Protocol" below.
- Anyone who holds the pairing link can control your Mac. Treat it like a password. **Settings, Phone, New pairing** makes a new secret and cuts off every phone.
- The relay limits: 1 Mac and 4 phones per room, 256 KB per message, 60 messages a second per connection, idle connections dropped after 90 seconds, 10 seconds to take a frame, 5 seconds to say who you are after connecting. Across the whole relay: 256 rooms, 512 sockets and 16 sockets per client address (`MAX_ROOMS`, `MAX_SOCKETS`, `MAX_PER_IP`; behind a proxy on the same machine the relay uses `CF-Connecting-IP` / `X-Forwarded-For`).
- The phone page is served with a Content-Security-Policy that forbids framing (`frame-ancestors 'none'`) and lets the page open sockets only back to the host it came from (plus Google's sign-in endpoints, only when Google sign-in is switched on).

## Protocol

Everything inside the encrypted frames is JSON. Key and frame format are unchanged (AES-256-GCM, `p2m` / `m2p`); what changed is how sockets join and what messages carry.

**Joining the relay.** The WebSocket URL is just `<relay>/ws` (no room in the URL, so it never reaches access logs). The first frame must be:

```json
{"relay":"join","room":"<room>","role":"mac"|"phone","proof":"<proof>","register":{"phone":"<phone proof>"}}
```

`proof = base64url(HMAC-SHA256(HKDF-SHA256(secret, info "marsmelo-join-v1"), room || 0x00 || role))`. `register` is sent by the Mac only. The first Mac to join a new room registers both proofs; the relay keeps only their SHA-256 for as long as the room lives and never sees a key. After that a socket is admitted only with the matching proof, a room allows one Mac, and a phone cannot join a room that no Mac registered. The relay answers `{"relay":"denied","reason":"proof"|"no_mac"|"full"|"busy"|"register"}` and closes. Presence notes (`{"relay":"peers",...}`) come only from the relay: a client frame starting with `{` closes that client.

**Phone to Mac.** Every message has `id` (unique), `ts` (ms), `psid` (random id of this page session) and `seq` (1, 2, 3, ... per `psid`, in send order). The Mac refuses `|now - ts| > 5 min`, repeats of an `id` (remembered until the id is too old to pass the clock check, nothing is evicted early), and a `seq` that does not exceed the last one seen for that `psid`. Everything except `hello` must carry `msid`, the Mac session id; a stale one gets `stale_session` plus a fresh `state`, so a command captured before a Mac restart does nothing. A `control` (`stop`, `approve`, `cancel`, `answer`, `steer`) must carry `run_id`, and is refused with `stale_run` unless that is the run in progress, so a late approval can never land on the next task.

**Mac to phone.** Every message has `ts`, `msid` (random per Mac link) and `mseq` (increasing across everything the Mac sends). Replies to one phone (`state`, `chats`, `messages`, errors, the catch-up replay on `hello`) carry `to: <psid>`; other phones ignore them. A phone adopts a new `msid` only from a `state` addressed to it right after it spoke, drops frames with an old `ts`, a different `msid` or a non-increasing `mseq`, and sends `hello` again when the Mac says `resync` (it missed events). Replay state is never written to disk.

**Size.** The Mac never sends a plaintext message over 150,000 bytes (a bigger one becomes a `too_big` error), and chat history replies are cut by bytes, newest kept.

**Settings.** Turning the phone link on, off or changing the relay is applied by one task that always takes the newest settings; reading the status never starts or stops anything. Switching it off disconnects the link at once; a task a phone already started keeps running on the Mac until it finishes or you press Stop.

## Pair a phone

1. Marsmelo, Settings, **Phone**, turn it on.
2. Scan the QR code with the phone camera (or tap **Copy link** and send it to yourself).
3. The page opens paired. On Android Chrome use the menu, **Add to Home screen** (this needs an https address, see below).

By default Marsmelo runs the relay itself on port 8787, **on this Mac only (127.0.0.1)**. Nothing else on your network can reach it, so no QR code is shown until you choose how the phone gets in:

- **https tunnel (recommended):** paste a Cloudflare Tunnel or `tailscale serve` https address as the Relay (see below).
- **Same Wi-Fi, plain http (opt-in):** Settings, Phone, switch on **Let phones on my Wi-Fi connect**. The relay then listens on your Mac's Wi-Fi address only (never on every interface), the QR code points at it, and Settings shows a plain-http warning. Anyone on that network can then reach the relay and can change the phone page while it loads, which holds your pairing secret, so use it only on a network you trust. A browser also only allows installing the page as an app over `https`. If your Wi-Fi address changes, the relay moves to the new one within 15 seconds. Phone links made before this change stop working until you switch this on or use a tunnel.

**Prefer https.** With plain http, anyone on the network path can change the phone page while it loads, and that page holds your pairing secret. Marsmelo therefore shows a warning in Settings, Phone whenever the address phones open is `http` and not this Mac itself, and the phone page shows the same warning. Use a Cloudflare Tunnel or `tailscale serve` (below) to get https. If the embedded relay cannot take its port (something else is using it), the phone link stays off and Settings says so; Marsmelo never connects to a service it did not start. It retries every 15 seconds.

## Reach it away from home

Pick one. In every case: put the address phones will open in **Settings, Phone, Relay**, then scan the new QR code.

### (a) Run the relay in the Mac app + a tunnel

Keep **Run the relay in Marsmelo** on. Then expose port 8787:

**Cloudflare Tunnel** (free, gives you https):

```sh
brew install cloudflared
cloudflared tunnel --url http://127.0.0.1:8787
```

It prints an address like `https://something.trycloudflare.com`. Paste it as the Relay address. That quick address changes each time you restart the tunnel. For a fixed one, make a named tunnel on a domain you own (`cloudflared tunnel login`, `cloudflared tunnel create marsmelo`, then route a hostname to `http://127.0.0.1:8787`).

**Tailscale** (private, no public address): install Tailscale on the Mac and the phone, then either use the Mac's `http://100.x.y.z:8787` address, or run `tailscale serve --bg 8787` for an https address (`https://<mac>.<tailnet>.ts.net`) and paste that.

Marsmelo always talks to its own relay over localhost, so the tunnel only carries the phone's traffic.

### (b) Host the relay yourself

Any small VPS, or Fly.io. The relay is one static binary or a small Docker image:

```sh
docker build -t marsmelo-relay .
docker run -d --restart unless-stopped -p 8787:8787 marsmelo-relay
```

Put it behind https (Caddy, nginx, or your host's TLS). With Fly.io: `fly launch --no-deploy`, set `internal_port = 8787` in `fly.toml`, then `fly deploy`.

Then in Marsmelo: Settings, Phone, switch **Run the relay in Marsmelo** off, and set Relay to your https address.

Without Docker: `cargo run --release -p mm-relay`. Environment: `PORT` (default 8787), `BIND` (default 127.0.0.1; the Docker image uses 0.0.0.0), `TRUST_PROXY` (`none` by default). Per-address limits count the address a socket connects from; behind a proxy that means every client looks like the proxy until you say which header to trust: `TRUST_PROXY=cloudflare` (reads `CF-Connecting-IP`, for Cloudflare or cloudflared) or `TRUST_PROXY=forwarded-for` (reads the LAST `X-Forwarded-For` entry, the one your reverse proxy appended; use it for Caddy, nginx or Fly, never when clients can reach the relay directly). Headers are only believed from loopback or private-network peers. `GOOGLE_PER_IP_PER_MIN` (10) and `GOOGLE_PER_MIN` (120) limit Google sign-in attempts; Google's signing keys are fetched at most once a minute.

### (c) Google sign-in auto-pairing (optional, off by default)

With this on, the relay accepts a Google sign-in and hands back a room and key derived from your Google account, so devices signed into the same account can find each other without a QR scan. Because the relay derives that key, **the relay operator can read the traffic in this mode**, so use it only on a relay you run yourself. QR pairing keeps the key off the relay entirely.

Note: the relay now requires a join proof, which only a Mac that registered the room can set up, so this mode cannot work until the Mac signs in too. Status in this build: the relay endpoint (`/auth/google`) and the phone's "Sign in with Google" button are done and tested. The Mac app does not yet sign in with Google, so a Mac cannot join a Google-derived room yet.

What you need to do once, in the Google Cloud console:

1. Open https://console.cloud.google.com and create a project (or pick one).
2. **APIs & Services, OAuth consent screen**: choose External, fill in the app name and your email, save. Leave it in Testing and add your own Google account under **Test users** (or publish it).
3. **APIs & Services, Credentials, Create credentials, OAuth client ID**.
4. Application type: **Web application**. Name it `Marsmelo relay`.
5. **Authorized JavaScript origins**: add your relay address exactly as phones open it, for example `https://relay.example.com` (and `http://localhost:8787` if you want to try it on your Mac). Google requires https except for localhost. No redirect URI is needed.
6. Create, then copy the **Client ID** (it ends in `.apps.googleusercontent.com`). You do not need the client secret.
7. Start the relay with the id and a secret of your own (keep the secret stable, it decides everyone's room):

```sh
export GOOGLE_CLIENT_ID=1234567890-abc.apps.googleusercontent.com
export RELAY_SECRET=$(openssl rand -hex 32)
marsmelo-relay
```

With the Docker image add `-e GOOGLE_CLIENT_ID=... -e RELAY_SECRET=...`. When `GOOGLE_CLIENT_ID` is not set, `/auth/google` answers 404 and the phone page shows no Google button.

The relay fetches Google's public keys (`https://www.googleapis.com/oauth2/v3/certs`) at runtime and checks the token's signature (RS256), audience, issuer and expiry. The only external script the phone page ever loads is Google's sign-in script, and only after you tap the button.

## For developers

- Try the phone page without the Mac app: `cargo run -p mm-remote --example dev_mac` prints a pairing link for a demo Mac (practice desktop, offline brain). Try "click New Message, then click Send".
- `cargo test -p mm-relay -p mm-remote -p mm-core` and `node crates/mm-relay/web/test-crypto.mjs` (the phone's encryption against the Rust test vector).
- Pages that are not a secure context (plain `http` on your LAN) have no WebCrypto, so the phone page falls back to a small built-in AES-GCM. It is checked against the same vector.

## Remote runs

Tasks started from the phone run with origin `phone`: no coding-agent delegation, no connector tools (unless Settings > "Let remote tasks use connectors" is on), and every risky step waits for approval instead of counting down. The origin is stored on the run row.
