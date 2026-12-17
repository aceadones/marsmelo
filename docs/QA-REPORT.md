# QA and cost report (2026-12-17, beta @ latest)

## What was tested
- **Automated:** 553 tests pass, clippy clean, every UI script passes `node --check`.
- **UI:** every sidebar page (Home, Timeline, Watch, Routines, Memory, Connectors, Apps, Privacy, Bots, Usage, Settings) rendered in headless Brave with the dev mock and read by eye: no clipped text, no empty pages, no overlap at 1100x760.
- **Agent, real models, practice desktop** (OpenRouter, test key): the standard "email Sam" task on Terra, Sol and Gemma, plus five varied tasks on Terra.
- **NOT tested:** anything that needs a real Mac session (clicks in real apps, Island, drawings, mic, notifications, Watch on real windows, permission panes). A Codex computer-use run was started but Computer Use refused access to MarsMelo until you approve it in the Codex app; a Claude computer-use run needs one-time setup on the Mac itself.

## Bugs found and fixed
1. **Practice mode lost the email.** Smarter models (Terra, Sol) use the new Mail bridge, which in practice mode only described the action, so the practice desktop never recorded the sent mail. The benchmark scored them 0/3 and the practice demo would show nothing. Fixed: practice now records bridge compose and send. Terra and Sol now score 3/3. Test added.
2. **Benchmark gave no reason for a failure.** Set `MARSMELO_BENCH_DEBUG=1` to print the status and what was sent.

## Observations (not bugs)
- "tell me when Safari says Done" went to the model, not the instant path, because Safari was not running in the test; the instant path needs the named app running.
- `marsmelo doctor` run from Terminal reports Accessibility "NOT allowed": that is the Terminal binary, not the app. The app asks for its own permission.

## Models: speed and cost (practice email task, 3 runs each)
| Model | Success | Total | Per round | Tokens in/out | Cost per task |
|---|---|---|---|---|---|
| openai/gpt-6.1-terra | 3/3 | 8.3 s | 1.8 s | 11.2k / 112 | $0.0024 |
| openai/gpt-6.2-sol | 3/3 | 9.9 s | 2.2 s | 11.2k / 115 | $0.0053 |
| google/gemma-4-26b-a4b-it | 2/3 | 8.3 s | 1.1 s | 26k / 205 | $0.0015 |
Five other Terra tasks cost $0.004 each (about 5 rounds). Terra is about the same speed as Sol at less than half the price: **Terra is the default to recommend.**

## Cost per hour (estimate)
Measured: the practice window is tiny (4 elements), so a real app window will send more text. Assumptions: a real task is 5-8 rounds with 3-10x the screen text, and prompt caching keeps working (the measured Terra price was about $0.17 per million input tokens, a ~80% cache discount; Sol about $0.54).
| Use | Model tasks per hour | Terra | Sol |
|---|---|---|---|
| Light (mostly instant commands, no AI) | 10 | $0.05 | $0.12 |
| Normal assistant use | 30 | $0.60 | $1.30 |
| Heavy, nearly nonstop agent | 120 | $2.40 to $6 | $5 to $13 |
Instant commands, Watch, the voice call listening and the screen-diff reads cost $0. If caching is not applied (worst case) multiply by about 4. Treat these as estimates until you run a real hour; `marsmelo usage` shows the real number.
