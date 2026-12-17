# Control Marsmelo from Telegram

Optional and off by default. Marsmelo on your Mac polls Telegram for messages (no inbound port, no server). Only chats you pair are obeyed; everyone else is ignored without a reply.

## Set up

1. In Telegram, open **@BotFather**, send `/newbot`, pick a name and a username. BotFather replies with a token that looks like `123456789:ABC...`.
2. In Marsmelo, open **Settings, Telegram**. Paste the token and press **Save**. It is stored in the macOS Keychain (service `Marsmelo`, account `telegram-bot-token`), never in the settings file.
3. Switch **Control from Telegram** on.
4. In Telegram, open your new bot and send `/start`. Marsmelo shows an 8-digit code in Settings. The code is never sent to Telegram.
5. Send `/pair 12345678` (with your code) to the bot. It answers "Paired". The code expires after 10 minutes. Five wrong tries lock that chat out of pairing for 15 minutes (doubling each time it happens again, up to a day), so sending /start again does not give new guesses. If 20 wrong codes arrive within an hour from any chats, pairing is paused for everyone for an hour and Settings says so.

Pair from a private chat with the bot; groups cannot be paired. To cut a chat off, press **Remove** next to it in Settings.

## Use

- Send a plain message such as "Open Notes and write a note called Groceries". Marsmelo starts a task in a chat titled "Telegram: ..." and replies with short step summaries (batched, at most every 5 seconds) and a final summary.
- While a Telegram task runs, a plain message answers a question Marsmelo asked, or steers the task.
- `/stop` stops the task started from Telegram.
- **Risky steps never go ahead on their own.** Sending, deleting, buying or posting sends you a message with **Do it** and **Cancel** buttons and waits, however long it takes (even if "ask before risky actions" is off). You can also approve on the Mac.

## Safety notes

- Messages older than 10 minutes are dropped, and the update offset is saved before a task starts, so restarting Marsmelo never replays old requests.
- Anyone who gets your bot token can read what the bot says and impersonate it, but cannot give it tasks unless they are paired. If a token leaks, revoke it with `/revoke` in BotFather and paste the new one.
- Only one task runs at a time. If Marsmelo is busy, the bot says so.
- The bot's replies pass through Telegram's servers, so they are not end-to-end encrypted. For sensitive work use the encrypted phone link instead (see `docs/REMOTE.md`).

## Development

`crates/mm-telegram` talks to the Bot API through a configurable base URL, and its tests run against a local mock server (pairing, strangers, a task with summary, the confirm buttons, `/stop`). No real network is used.

## Remote runs

Tasks that start from Telegram run with origin `telegram`: no coding-agent delegation, no connector tools (unless Settings > "Let remote tasks use connectors" is on), and every risky step waits for a tap. The origin is stored on the run row.
