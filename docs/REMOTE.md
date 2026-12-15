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
- The Mac ignores messages it cannot decrypt, messages older than 5 minutes, and any message id it has already seen.
- Anyone who holds the pairing link can control your Mac. Treat it like a password. **Settings, Phone, New pairing** makes a new secret and cuts off every phone.
- The relay limits: 4 phones per room, 256 KB per message, 60 messages a second per connection, idle connections dropped after 90 seconds.

## Pair a phone

1. Marsmelo, Settings, **Phone**, turn it on.
2. Scan the QR code with the phone camera (or tap **Copy link** and send it to yourself).
3. The page opens paired. On Android Chrome use the menu, **Add to Home screen** (this needs an https address, see below).

By default Marsmelo runs the relay itself on port 8787 and the QR code points at your Mac's Wi-Fi address, so it works when the phone and Mac are on the same network. Plain `http` on a home network works, but a browser only allows installing the page as an app over `https`.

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

Without Docker: `cargo run --release -p mm-relay`. Environment: `PORT` (default 8787), `BIND` (default 127.0.0.1; the Docker image uses 0.0.0.0).

### (c) Google sign-in auto-pairing (optional, off by default)

With this on, the relay accepts a Google sign-in and hands back a room and key derived from your Google account, so devices signed into the same account can find each other without a QR scan. Because the relay derives that key, **the relay operator can read the traffic in this mode**, so use it only on a relay you run yourself. QR pairing keeps the key off the relay entirely.

Status in this build: the relay endpoint (`/auth/google`) and the phone's "Sign in with Google" button are done and tested. The Mac app does not yet sign in with Google, so a Mac cannot join a Google-derived room yet.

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
