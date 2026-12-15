# Speed

## Stable ids and screen diffs

Element ids used to be renumbered 1..n on every snapshot, so the model had to be sent the
whole list every round. Now:

- `IdMap` (crates/mm-core/src/desktop.rs) keeps ids stable within one window of one app: an
  element matches the previous snapshot's element with the same role and label that is closest
  on screen (250 pt for labelled elements, 16 pt for unlabelled ones). New elements get fresh ids
  above every id used so far. A different app or window title restarts numbering at 1.
- After the first round the model gets `Screen changes (same window, ids unchanged):` with
  `+ [14] Button "Send"`, `- [3] ...` and `~ [6] TextField "Subject:" = "Lunch"` lines instead of the
  full list, unless the app or window changed or the diff is longer than 60% of the full list.
  The last full list stays in the history; older full lists are replaced by "(older screen omitted)".
  Execution always uses the full current view.
- Setting `screen_diff` (default on) turns diffs off; `marsmelo bench --no-diff` does this for one run.

Tests (practice mode): ids stable after typing even when an element appears in the middle of
the list; a diff is under half the size of the full list (2 lines vs 9 elements); a window or app
change gives the full list and restarts ids.

## `marsmelo bench`

```
marsmelo bench [--models a,b,c] [--runs N] [--task "..."] [--no-diff] [--max-cost 0.10]
```

Runs the practice email task (default: write a new email to sam@example.com with subject Lunch
and body See you at 1, then send it) per model with a 1 s countdown, instant mouse, no learning,
a fresh data folder per run, and settings overrides only (nothing is saved). Success means the
practice log shows exactly one sent email with the right fields. Stops if spend passes `--max-cost`.

## Measurements (16 Dec 2026, OpenRouter, 3 runs per model, all runs succeeded)

Before = `--no-diff` (full list every round, the old behaviour). After = diffs on.

| Model | | rounds | total s | avg turn ms | first token ms | tokens in/out | cost $ |
|---|---|---|---|---|---|---|---|
| deepseek/deepseek-v4.1-flash-1214 | before | 4.0 | 3.8 | 635 | 596 | 8267 / 280 | 0.00188 |
| deepseek/deepseek-v4.1-flash-1214 | after | 4.0 | 3.7 | 621 | 595 | 8368 / 279 | 0.00283 |
| google/gemma-4-26b-a4b-it | before | 3.0 | 3.1 | 609 | 527 | 4876 / 121 | 0.00029 |
| google/gemma-4-26b-a4b-it | after | 3.0 | 3.5 | 745 | 673 | 4882 / 119 | 0.00032 |

An earlier 2-run pair gave the same picture (DeepSeek 4.5 s before, 4.1 s after; Gemma 4.0 s before,
3.2 s after): differences of a few hundred ms are network noise, and DeepSeek's cost moves with
OpenRouter's prompt caching.

**Honest result: no measurable change on this task.** The email task is 3-4 rounds and almost every
round changes the window (Inbox, then New Message, then Inbox), so the full list is sent anyway;
the only difference is the extra system-prompt paragraph (about +100 input tokens). Diffs pay off in
long sessions inside one window (forms, chat, spreadsheets) where a 100-400 element list would
otherwise be resent every round. Total spend for all measurements: about $0.03.
