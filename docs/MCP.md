# MarsMelo as an MCP server

`marsmelo mcp` serves MarsMelo's eyes and hands to Claude Code, Codex, Cursor, OpenCode or any MCP client, over stdio. For agents, the same guide is in [`skills/marsmelo/SKILL.md`](../skills/marsmelo/SKILL.md).

## Connect

```sh
marsmelo doctor --json                          # permissions, keys, models, agents, connectors, app
marsmelo mcp --print-config                     # snippets for all four, with the absolute path
marsmelo mcp --print-config --client codex      # claude | cursor | codex | opencode
```

| Client | File | Entry |
|---|---|---|
| Claude Code | `.mcp.json` | `mcpServers.marsmelo` = `{command, args: ["mcp"]}` |
| Cursor | `.cursor/mcp.json` | same as Claude Code |
| Codex | `~/.codex/config.toml` | `[mcp_servers.marsmelo]` |
| OpenCode | `opencode.json` | `mcp.servers.marsmelo` = `{type: "local", command: [path, "mcp"]}` (older: `mcp.marsmelo`) |

Try it safely: `marsmelo mcp --practice` uses a pretend Mail window. `--demo` adds the offline demo brain.

Keep the MarsMelo app running. It asks before risky steps and draws highlights; the MCP server reaches it through a private socket in the data folder (`app.sock`, mode 600).

## Tools

| Tool | Does |
|---|---|
| `marsmelo_observe` | Numbered element list, screenshot without MarsMelo's overlay, and a `fence` |
| `marsmelo_read_screen` | The element list only (fast) |
| `marsmelo_press` `_set_text` `_click` `_type_text` `_key` `_scroll` `_open_app` `_open_url` | One action each |
| `marsmelo_annotate` | Temporary circle, box, arrow, label, bubble; empty list clears |
| `marsmelo_run_task` | A whole task in plain words (needs a model key) |
| `marsmelo_status` | Ready or stopped, latest fence, running task, waiting confirmation, app running |
| `marsmelo_stop` / `marsmelo_resume` | Halt everything at once; allow actions again |

Old unprefixed names (`read_screen`, `press`, ...) were renamed to `marsmelo_*`.

## The fence

`marsmelo_observe` returns `fence`: `<session>.<generation>.<observation>`. Pass it to an action and the action is refused (`status: "stale"`, nothing done) if:

- a newer observation exists, or the fence is older than two minutes;
- a stop or resume happened since (the generation moved);
- the element is no longer the same control (id, role and label), or, for coordinates, the front window changed or something else is under that point.

Element-id actions are checked against the last observation even without a fence. Coordinate clicks require it. The check runs again after a person confirms, so a long wait cannot turn into a click on a changed screen.

## Risky actions

Every action goes through the same gate as MarsMelo's own steps: app and website rules, password fields, permission dialogs, and the risky-word check (send, delete, pay, post, quit, ...). A risky step opens a system box, "Approve Marsmelo action?", and waits for a click on **Continue** (an agent's request never goes ahead on a countdown). If the agent gives up or you press Stop, the box closes and nothing is done. Answers:

- `declined`: the person said no. Do not retry.
- `needs_confirmation`: nobody could be asked (app not running or busy). Nothing was done.
- `blocked`: MarsMelo's rules forbid it.

`marsmelo_run_task` runs as origin `mcp`: it waits for a click on every risky step, cannot hand work to other coding agents, and reaches connectors only if "phone can use connectors" is on.

## Stop

`marsmelo_stop` is answered immediately, even while another call is waiting for a person: it withdraws pending confirmations, stops a running task, clears highlights, and refuses everything until `marsmelo_resume`. Measured: about 0.3 ms to acknowledge over the pipe, in tests with a confirmation pending and against the real binary.

## Screenshots

Screenshots never contain MarsMelo's overlay (cursor, pill, Island, bar). They are drawn by the window server from every on-screen window except MarsMelo's floating ones. If that fails, the plain capture is used and `image.overlay_excluded` is `false`. Needs the Screen Recording permission; without it you still get the element list.
