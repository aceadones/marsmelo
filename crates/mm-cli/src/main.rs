//! `marsmelo` command-line tool: run tasks headless, inspect the screen,
//! manage memory and schedules, and serve Marsmelo over MCP.

use anyhow::{Result, bail};
use mm_core::events::Event;
use mm_core::mm_store::MemoryKind;
use mm_core::{Runtime, default_data_dir};
use std::io::IsTerminal;
use std::sync::Arc;

const HELP: &str = "marsmelo — operate your Mac by typing what you want

USAGE:
  marsmelo run \"<task>\" [--practice] [--demo] [--model <id>]   Do a task (streams steps)
  marsmelo screen [--pid <pid>] [--json]                       Show the front window as Marsmelo sees it
  marsmelo doctor                                              Permissions, keys, agents, connectors
  marsmelo usage                                               AI usage on this Mac (Claude, Codex, Cursor, OpenRouter)
  marsmelo memory [list | add <user|note> <text> | rm <id>]     What Marsmelo knows about you
  marsmelo skills [list | rm <id>]                             Routines Marsmelo learned
  marsmelo schedule [list | add <name> <spec> <task> | rm <id> | tick]
  marsmelo runs                                                Recent runs and spend
  marsmelo mcp                                                 Serve Marsmelo's tools over MCP (stdio)
  marsmelo models [filter]                                     OpenRouter models with tool calling

ENV:
  OPENROUTER_API_KEY   use this key instead of the one saved in the Keychain
  MARSMELO_DATA        data folder (default ~/Library/Application Support/Marsmelo)
";

fn data_dir() -> std::path::PathBuf {
    std::env::var("MARSMELO_DATA").map(Into::into).unwrap_or_else(|_| default_data_dir())
}

fn flag(args: &[String], name: &str) -> bool {
    args.iter().any(|a| a == name)
}

fn opt(args: &[String], name: &str) -> Option<String> {
    args.iter().position(|a| a == name).and_then(|i| args.get(i + 1).cloned())
}

fn id_arg(args: &[String]) -> Result<i64> {
    args.get(2)
        .and_then(|i| i.trim_start_matches('#').parse().ok())
        .ok_or_else(|| anyhow::anyhow!("give the number of the item, e.g. 3"))
}

fn print_event(e: &Event) {
    match e {
        Event::RunStarted { brain, desktop, .. } => println!("▶ starting · brain {brain} · {desktop}"),
        Event::Screen { app, window, elements, ms } => {
            println!("  👀 {app} — {} ({elements} elements, {ms} ms)", window.as_deref().unwrap_or("no window"))
        }
        Event::Thinking { round } => println!("  … planning (round {round})"),
        Event::BrainReply { ms, first_token_ms, steps } => {
            println!("  🧠 {steps} step(s) in {ms} ms (first token {} ms)", first_token_ms.unwrap_or(0))
        }
        Event::Step { index, label, status, detail, .. } => {
            let icon = match status {
                mm_core::events::StepStatus::Running => "→",
                mm_core::events::StepStatus::Ok => "✓",
                mm_core::events::StepStatus::Failed => "✗",
                mm_core::events::StepStatus::Skipped => "↷",
                mm_core::events::StepStatus::Cancelled => "⊘",
            };
            if *status != mm_core::events::StepStatus::Running {
                println!("  {icon} {index}. {label}{}", detail.as_ref().map(|d| format!(" — {d}")).unwrap_or_default());
            }
        }
        Event::Confirm { reason, seconds, needs_click, .. } => {
            if *needs_click {
                if std::io::stdin().is_terminal() {
                    println!("  ⏳ {reason} — waiting for your OK (type y to approve, n to cancel, Ctrl+C to stop)");
                } else {
                    println!("  ⏳ {reason} — waiting for your OK (Ctrl+C to stop)");
                }
            } else {
                println!("  ⏳ {reason} — going ahead in {seconds}s (Ctrl+C to stop)");
            }
        }
        Event::Say { text } => println!("  💬 {text}"),
        Event::Text { text } => print!("{text}"),
        Event::AskUser { question } => println!("  ❓ {question}"),
        Event::Paused { reason } => println!("  ⏸ {reason}"),
        Event::Remembered { content, .. } => println!("  📝 remembered: {content}"),
        Event::Learned { skill } => println!("  🎓 learned routine: {skill}"),
        Event::Delegate { agent, text } => println!("  🤝 {agent}: {text}"),
        Event::Finished { status, summary, steps, cost_usd, ms, .. } => {
            println!("■ {} · {steps} steps · {:.1}s · ${cost_usd:.5}\n  {summary}", status.as_str(), *ms as f64 / 1000.0)
        }
        _ => {}
    }
}

#[tokio::main]
async fn main() -> Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let cmd = args.first().map(String::as_str).unwrap_or("help");
    if matches!(cmd, "help" | "-h" | "--help") {
        print!("{HELP}");
        return Ok(());
    }
    let rt = Runtime::open(&data_dir())?;
    match cmd {
        "run" => {
            let task = args.get(1).filter(|t| !t.starts_with("--")).cloned().unwrap_or_default();
            if task.is_empty() {
                bail!("usage: marsmelo run \"<task>\"");
            }
            let mut s = rt.settings();
            if flag(&args, "--practice") {
                s.practice = true;
            }
            if flag(&args, "--demo") {
                s.provider = "demo".into();
            }
            if let Some(m) = opt(&args, "--model") {
                s.brain_model = m;
            }
            // Per-run overrides live in memory only.
            let confirm_id = Arc::new(std::sync::Mutex::new(None::<u32>));
            let pending = confirm_id.clone();
            let emit: mm_core::agent::Emit = Arc::new(move |e| {
                match &e {
                    Event::Confirm { id, .. } => *pending.lock().unwrap() = Some(*id),
                    Event::ConfirmResolved { .. } => *pending.lock().unwrap() = None,
                    _ => {}
                }
                print_event(&e)
            });
            if std::io::stdin().is_terminal() {
                // y / n on a terminal answers a prompt that waits for an OK.
                let rt3 = rt.clone();
                let pending = confirm_id.clone();
                std::thread::spawn(move || {
                    let mut line = String::new();
                    while std::io::stdin().read_line(&mut line).is_ok_and(|n| n > 0) {
                        let id = *pending.lock().unwrap();
                        if let Some(id) = id {
                            match line.trim().to_lowercase().as_str() {
                                "y" | "yes" => {
                                    rt3.control(mm_core::events::Control::Approve { id });
                                }
                                "n" | "no" => {
                                    rt3.control(mm_core::events::Control::Cancel { id });
                                }
                                _ => {}
                            }
                        }
                        line.clear();
                    }
                });
            }
            let rt2 = rt.clone();
            tokio::spawn(async move {
                let _ = tokio::signal::ctrl_c().await;
                rt2.control(mm_core::events::Control::Stop);
            });
            let out = rt.run_task_with(&task, None, emit, Some(s)).await?;
            if !matches!(out.status, mm_core::events::RunStatus::Done | mm_core::events::RunStatus::Answered) {
                std::process::exit(2);
            }
        }
        "screen" => {
            let pid = opt(&args, "--pid").and_then(|p| p.parse().ok());
            let snap = mm_ax::snapshot(pid, &Default::default())?;
            if flag(&args, "--json") {
                println!("{}", serde_json::to_string_pretty(&snap)?);
            } else {
                eprintln!("{} elements · visited {} · {} ms", snap.nodes.len(), snap.visited, snap.took_ms);
                print!("{}", snap.to_prompt());
            }
        }
        "doctor" => {
            let p = mm_core::desktop::permissions();
            let s = rt.settings();
            println!("Accessibility:     {}", if p.accessibility { "allowed" } else { "NOT allowed (System Settings → Privacy & Security → Accessibility)" });
            println!("Screen Recording:  {}", if p.screen_recording { "allowed" } else { "not allowed (only needed for screenshots)" });
            println!("Model key:         {}", if rt.has_api_key() { "found" } else { "none (offline demo brain)" });
            println!("Brain:             {} via {}", s.brain_model, s.provider);
            println!("Practice mode:     {}", s.practice);
            for a in rt.agents().await {
                println!("Agent:             {} at {} ({})", a.kind.label(), a.path, a.version.unwrap_or_default());
            }
            rt.sync_connectors().await;
            for c in rt.connector_status().await {
                println!("Connector:         {} — {}", c.name, if c.running { format!("{} tools", c.tools.len()) } else { c.error.unwrap_or("stopped".into()) });
            }
            println!("Data:              {}", rt.data_dir.display());
        }
        "usage" => println!("{}", serde_json::to_string_pretty(&rt.usage().await)?),
        "memory" => match args.get(1).map(String::as_str).unwrap_or("list") {
            "add" => {
                let kind: MemoryKind = args.get(2).map(String::as_str).unwrap_or("").parse()?;
                let text = args.get(3..).map(|a| a.join(" ")).unwrap_or_default();
                if text.trim().is_empty() {
                    bail!("usage: marsmelo memory add <user|note> <text>");
                }
                let m = rt.store.add_memory(kind, &text, "cli")?;
                println!("saved #{}", m.id);
            }
            "rm" => rt.store.delete_memory(id_arg(&args)?)?,
            _ => {
                for m in rt.store.list_memories(None)? {
                    println!("#{:<4} {:<5} {}", m.id, m.kind.as_str(), m.content);
                }
            }
        },
        "skills" => match args.get(1).map(String::as_str).unwrap_or("list") {
            "rm" => rt.store.delete_skill(id_arg(&args)?)?,
            _ => {
                for s in rt.store.list_skills()? {
                    println!("#{:<4} used {}× · {}\n      {}", s.id, s.uses, s.trigger, s.steps_json);
                }
            }
        },
        "schedule" => match args.get(1).map(String::as_str).unwrap_or("list") {
            "add" => {
                let (Some(name), Some(spec)) = (args.get(2), args.get(3)) else { bail!("usage: schedule add <name> <spec> <task>") };
                let task = args[4..].join(" ");
                let s = rt.store.add_schedule(name, &task, spec)?;
                println!("added #{} · {}", s.id, s.human);
            }
            "rm" => rt.store.delete_schedule(id_arg(&args)?)?,
            "tick" => {
                let emit: mm_core::agent::Emit = Arc::new(|e| print_event(&e));
                println!("ran {} schedule(s)", rt.tick_schedules(emit).await?);
            }
            _ => {
                for s in rt.store.list_schedules()? {
                    println!("#{:<4} {} · {} · {}", s.id, s.name, s.human, if s.enabled { "on" } else { "off" });
                }
            }
        },
        "runs" => {
            for r in rt.store.list_runs(20)? {
                println!("#{:<4} {:<8} {:>3} steps ${:.5}  {}", r.id, r.status, r.steps, r.cost_usd, r.task);
            }
            let w = rt.store.spend_summary(7)?;
            println!("last 7 days: {} runs, ${:.4}", w.runs, w.cost_usd);
        }
        "mcp" => {
            rt.sync_connectors().await;
            let tools = Arc::new(mm_core::mcp_server::MarsmeloTools { rt: rt.clone() });
            mm_mcp::serve_stdio("marsmelo", env!("CARGO_PKG_VERSION"), tools).await?;
        }
        "models" => {
            let Some(k) = rt.api_key() else { bail!("no OpenRouter key: set OPENROUTER_API_KEY or add one in the app") };
            let filter = args.get(1).map(|f| f.to_lowercase()).unwrap_or_default();
            let mut ms = mm_models::OpenAiCompat::openrouter(k).list_models().await?;
            ms.retain(|m| m.id.to_lowercase().contains(&filter));
            ms.sort_by(|a, b| a.prompt_per_m.total_cmp(&b.prompt_per_m));
            for m in ms.iter().take(60) {
                println!("{:<50} ${:>6.3}/M in  ${:>6.3}/M out  {}", m.id, m.prompt_per_m, m.completion_per_m, if m.image_input { "image" } else { "" });
            }
        }
        other => bail!("unknown command '{other}'. Try: marsmelo help"),
    }
    Ok(())
}
