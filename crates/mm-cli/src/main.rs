//! `marsmelo` command-line tool: run tasks headless, inspect the screen,
//! manage memory and schedules, and serve Marsmelo over MCP.

use anyhow::{Result, bail};
use mm_core::events::{Control, Event};
use mm_core::mm_store::MemoryKind;
use mm_core::{Runtime, default_data_dir};
use std::io::IsTerminal;
use std::sync::Arc;

mod mcp_cmd;
mod signing;
mod update_cmd;

const HELP: &str = "marsmelo — operate your Mac by typing what you want

USAGE:
  marsmelo run \"<task>\" [--mode background|visual|practice] [--practice] [--demo] [--model <id>]   Do a task (streams steps)
  marsmelo instant --list | \"<text>\"                         Local commands (no AI): the table, or how a request parses
  marsmelo screen [--pid <pid>] [--json]                       Show the front window as Marsmelo sees it
  marsmelo doctor [--json] [--check-key]                                     Permissions, keys, models, agents, connectors (--json: for coding agents)
  marsmelo usage [--check-key]                                 AI usage on this Mac (Claude, Codex, Cursor, OpenRouter)
  marsmelo memory [list | add <user|note> <text> | rm <id>]     What Marsmelo knows about you
  marsmelo skills [list | rm <id>]                             Routines Marsmelo learned
  marsmelo schedule [list | add <name> <spec> <task> | rm <id> | tick]
  marsmelo runs                                                Recent runs and spend
  marsmelo say \"<text>\" [--voice <name>] [--rate 1.0]          Speak a line with the Mac's own voice (test)
  marsmelo mcp [--practice] [--demo]                           Serve Marsmelo's tools over MCP (stdio)
  marsmelo mcp --print-config [--client claude|cursor|codex|opencode]   Settings to paste into a coding agent
  marsmelo bench [--models a,b] [--runs N] [--task \"...\"]      Time models on the practice email task
  marsmelo connect [--key-stdin | --key K] [--base-url U] [--allow-key-host H] [--speed] [--save]
                                                               Paste any API key: find the provider, the models and the best one
                                                               (a saved key is only sent to the host it was saved for)
  marsmelo connect --local [--base-url U] [--model M] [--save] [--local-only]
                                                               Find Ollama / LM Studio on this Mac and use one of their models (no key)
  marsmelo models [filter]                                     Models your saved key can use (recommended one marked)
  marsmelo models --local [filter]                             Models installed in Ollama / LM Studio: pictures, tools, recommended one
  marsmelo stt [--url U] [--model M] [--save] [--mac]          Speech to text from a server (whisper.cpp, faster-whisper, LM Studio): test it, or use it
  marsmelo update [--check] [--yes] [--rollback]               Update Marsmelo from GitHub Releases
  marsmelo update --channel stable|beta                        Switch release channel (saved), then update
  marsmelo verify-release <SHA256SUMS> <SHA256SUMS.sig>        Check a release signature with this build's key
  marsmelo uninstall [--yes] [--purge]                         Remove the app and this command (--purge: also your data)
  marsmelo --version                                           Show the version

ENV:
  OPENROUTER_API_KEY   use this key instead of the one saved in the Keychain (Credential Manager on Windows)
  DEEPSEEK_API_KEY, OPENAI_API_KEY, GEMINI_API_KEY, MARSMELO_API_KEY   also read by `marsmelo connect`
  MARSMELO_DATA        data folder (default ~/Library/Application Support/Marsmelo)
";

/// What a running task wants from the person at the terminal.
#[derive(Clone, Copy)]
enum Waiting {
    /// Yes or no to this step.
    Ok(u32),
    /// The answer to a question.
    Answer,
}

impl Waiting {
    fn reply(self, line: &str) -> Option<Control> {
        let line = line.trim();
        match (self, line.to_lowercase().as_str()) {
            (Waiting::Ok(id), "y" | "yes") => Some(Control::Approve { id }),
            (Waiting::Ok(id), "n" | "no") => Some(Control::Cancel { id }),
            (Waiting::Ok(_), _) | (Waiting::Answer, "") => None,
            (Waiting::Answer, _) => Some(Control::Answer { text: line.into() }),
        }
    }
}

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
        Event::AskUser { question } if std::io::stdin().is_terminal() => println!("  ❓ {question} (type your answer, then Return)"),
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
async fn main() -> std::process::ExitCode {
    mm_sys::redact::install_panic_hook();
    match real_main().await {
        Ok(()) => std::process::ExitCode::SUCCESS,
        Err(e) => {
            // Never print a key an error happened to carry.
            eprintln!("Error: {}", mm_sys::redact::redact(&format!("{e:#}")));
            std::process::ExitCode::FAILURE
        }
    }
}

async fn real_main() -> Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let cmd = args.first().map(String::as_str).unwrap_or("help");
    if matches!(cmd, "help" | "-h" | "--help") {
        print!("{HELP}");
        return Ok(());
    }
    if cmd == "say" {
        let text = args.get(1).filter(|t| !t.starts_with("--")).cloned().unwrap_or_default();
        if text.trim().is_empty() {
            bail!("usage: marsmelo say \"<text>\" [--voice <name>] [--rate 1.0]");
        }
        let st = mm_core::Settings::default();
        let voice = opt(&args, "--voice").unwrap_or(st.speech_voice);
        let rate = opt(&args, "--rate").and_then(|r| r.parse().ok()).unwrap_or(st.speech_rate);
        let sp = mm_core::speech::Speaker::default();
        sp.speak(&text, &voice, rate);
        sp.wait();
        return Ok(());
    }
    if matches!(cmd, "--version" | "-V" | "version") {
        println!("marsmelo {} ({})", env!("CARGO_PKG_VERSION"), update_cmd::stored_channel(&data_dir()).as_str());
        return Ok(());
    }
    if cmd == "verify-release" {
        return update_cmd::verify_release(&args);
    }
    if cmd == "uninstall" {
        return update_cmd::uninstall(&args, &data_dir());
    }
    if cmd == "mcp" && flag(&args, "--print-config") {
        return mcp_cmd::print_config(&std::env::current_exe()?.canonicalize()?, opt(&args, "--client").as_deref());
    }
    let diagnostic = matches!(cmd, "doctor" | "usage");
    let rt = if diagnostic { Runtime::open_for_diagnostics(&data_dir())? } else { Runtime::open(&data_dir())? };
    match cmd {
        "update" => update_cmd::update(&args, &rt, &data_dir()).await?,
        "run" => {
            let task = args.get(1).filter(|t| !t.starts_with("--")).cloned().unwrap_or_default();
            if task.is_empty() {
                bail!("usage: marsmelo run \"<task>\"");
            }
            let mut s = rt.settings();
            if flag(&args, "--practice") {
                s.practice = true;
            }
            if let Some(m) = opt(&args, "--mode") {
                s.apply_mode_name(&m)?;
            }
            if flag(&args, "--demo") {
                s.provider = "demo".into();
            }
            if let Some(m) = opt(&args, "--model") {
                s.brain_model = m;
            }
            // Per-run overrides live in memory only.
            let waiting = Arc::new(std::sync::Mutex::new(None::<Waiting>));
            let pending = waiting.clone();
            let emit: mm_core::agent::Emit = Arc::new(move |e| {
                match &e {
                    Event::Confirm { id, .. } => *pending.lock().unwrap() = Some(Waiting::Ok(*id)),
                    Event::AskUser { .. } => *pending.lock().unwrap() = Some(Waiting::Answer),
                    Event::ConfirmResolved { .. } | Event::Thinking { .. } | Event::Finished { .. } => *pending.lock().unwrap() = None,
                    _ => {}
                }
                print_event(&e)
            });
            if std::io::stdin().is_terminal() {
                // What is typed here answers a question, and y / n a prompt that waits for an OK.
                let rt3 = rt.clone();
                let pending = waiting.clone();
                std::thread::spawn(move || {
                    let mut line = String::new();
                    while std::io::stdin().read_line(&mut line).is_ok_and(|n| n > 0) {
                        let mut w = pending.lock().unwrap();
                        if let Some(c) = w.and_then(|w| w.reply(&line)) {
                            *w = None;
                            drop(w);
                            rt3.control(c);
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
            rt.finish_learning().await;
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
            let exe = std::env::current_exe()?.canonicalize()?;
            let r = mm_core::doctor::report_with_saved_key(&rt, &exe, flag(&args, "--check-key")).await;
            let signing = signing::Signing::read();
            if flag(&args, "--json") {
                let mut report = serde_json::to_value(&r)?;
                report["signing"] = signing.json();
                println!("{}", serde_json::to_string_pretty(&report)?);
                if !r.ok {
                    std::process::exit(1);
                }
                return Ok(());
            }
            let s = rt.settings();
            let p = &r.permissions;
            println!("Accessibility:     {}", if p.accessibility { "allowed" } else { "NOT allowed (System Settings → Privacy & Security → Accessibility)" });
            println!("Screen Recording:  {}", if p.screen_recording { "allowed" } else { "not allowed (only needed for screenshots)" });
            signing.print();
            println!("Model key:         {}", if r.keys["model_key"]["present"] == true { "found" } else if flag(&args, "--check-key") { "none (offline demo brain)" } else { "no environment key (saved credentials not checked)" });
            println!("Brain:             {} via {}", s.brain_model, s.provider);
            println!("Mode:              {}", if s.practice { "practice (dry run)" } else { s.mode.as_str() });
            println!("Practice mode:     {}", s.practice);
            println!("Marsmelo app:      {}", if r.app["running"] == true { "running" } else { "not running (MCP risky steps are refused without it)" });
            for a in &r.agents {
                println!("Agent:             {} at {} ({})", a["name"].as_str().unwrap_or(""), a["path"].as_str().unwrap_or(""), a["version"].as_str().unwrap_or(""));
            }
            for c in &r.connectors {
                println!("Connector:         {} — {}", c["name"].as_str().unwrap_or(""), if c["running"] == true { format!("{} tools", c["tools"]) } else { c["error"].as_str().unwrap_or("stopped").to_string() });
            }
            println!("Data:              {}", rt.data_dir.display());
        }
        "usage" => println!("{}", serde_json::to_string_pretty(&rt.usage_with_saved_key(flag(&args, "--check-key")).await)?),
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
        "instant" => {
            if flag(&args, "--list") {
                print!("{}", mm_instant::table::listing());
                println!("\nAlso understood: open/quit/hide <app>, go to <site or address>, search <google|youtube|...> for <text>,");
                println!("type <text>, press <keys>, go to tab <n>, set volume to <n>%, scroll down/up <n|a little|a lot>,");
                println!("again / more / a little more (repeat the last one). Chain with \"and\": \"open Safari and go to youtube.com\".");
                return Ok(());
            }
            let text = args[1..].iter().filter(|a| !a.starts_with("--")).cloned().collect::<Vec<_>>().join(" ");
            if text.trim().is_empty() {
                bail!("usage: marsmelo instant --list | \"<text>\"");
            }
            rt.app_index().await; // load the app list first so the timing below is the parse only
            let t = std::time::Instant::now();
            let plan = rt.plan_instant(&text).await;
            let took = t.elapsed();
            match plan {
                None => println!("✘ not instant: this would go to the model ({took:?})"),
                Some(p) => {
                    println!("✔ instant [{}] in {took:?}", p.id);
                    println!("  label:  {}", p.label);
                    println!("  reply:  {}", p.reply);
                    for a in &p.actions {
                        println!("  does:   {}", a.describe());
                    }
                    if let Some(r) = p.risk.clone().or_else(|| p.actions.iter().find_map(|a| { let (t, v) = a.tool(); mm_core::tools::risk(t, &v, None) })) {
                        println!("  asks first: {r}");
                    }
                }
            }
        }
        "runs" => {
            for r in rt.store.list_runs(20)? {
                println!("#{:<4} {:<8} {:>3} steps ${:.5}  {}", r.id, r.status, r.steps, r.cost_usd, r.task);
            }
            let w = rt.store.spend_summary(7)?;
            println!("last 7 days: {} runs, ${:.4}", w.runs, w.cost_usd);
        }
        "mcp" => {
            // In the background: a coding agent gives up on a server that does not answer soon.
            let rt2 = rt.clone();
            tokio::spawn(async move { rt2.sync_connectors().await });
            let mut tools = mm_core::mcp_server::MarsmeloTools::new(rt.clone());
            if flag(&args, "--practice") || flag(&args, "--demo") {
                // For trying it out: a pretend Mail window, nothing real is touched. Not saved.
                let mut s = rt.settings();
                s.practice = true;
                if flag(&args, "--demo") {
                    s.provider = "demo".into();
                }
                tools = tools.with_settings(s);
            }
            mm_mcp::serve_stdio("marsmelo", env!("CARGO_PKG_VERSION"), Arc::new(tools)).await?;
        }
        "bench" => bench(&args).await?,
        "connect" if flag(&args, "--local") => local_cmd(&args, &rt, true).await?,
        "models" if flag(&args, "--local") => local_cmd(&args, &rt, false).await?,
        "stt" => stt_cmd(&args, &rt).await?,
        "connect" => connect_cmd(&args, &rt).await?,
        "models" => models_cmd(&args, &rt).await?,
        other => bail!("unknown command '{other}'. Try: marsmelo help"),
    }
    Ok(())
}

const BENCH_TASK: &str = "write a new email to sam@example.com with subject Lunch and body See you at 1, then send it";
const BENCH_MODELS: &str = "deepseek/deepseek-v4.1-flash-1214,google/gemma-4-26b-a4b-it";

#[derive(Default)]
struct BenchRun {
    ok: bool,
    rounds: u32,
    total_ms: u64,
    turn_ms: Vec<u64>,
    first_token_ms: Vec<u64>,
    tokens_in: u64,
    tokens_out: u64,
    cost: f64,
}

/// One run of the task in practice mode on a fresh runtime (nothing is saved to the user's data).
async fn bench_once(model: &str, task: &str, diff: bool, budget: f64) -> Result<BenchRun> {
    static N: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    let dir = std::env::temp_dir().join(format!("marsmelo-bench-{}-{}", std::process::id(), N.fetch_add(1, std::sync::atomic::Ordering::SeqCst)));
    let rt = Runtime::open(&dir)?;
    if !rt.has_api_key() {
        bail!("no OpenRouter key: set OPENROUTER_API_KEY");
    }
    let mut s = rt.settings();
    s.practice = true;
    s.brain_model = model.into();
    s.confirm_seconds = 1;
    s.mouse_speed = "instant".into();
    s.learn = false;
    s.screen_diff = diff;
    let log = Arc::new(std::sync::Mutex::new(BenchRun::default()));
    let l = log.clone();
    let stopper = rt.clone();
    let emit: mm_core::agent::Emit = Arc::new(move |e| {
        let mut r = l.lock().unwrap();
        match e {
            // The cap holds inside a run too: stop it as soon as its own spend passes what is left.
            Event::Usage { cost_usd, .. } if cost_usd > budget => {
                stopper.control(mm_core::events::Control::Stop);
            }
            Event::Thinking { round } => r.rounds = round,
            Event::BrainReply { ms, first_token_ms, .. } => {
                r.turn_ms.push(ms);
                if let Some(f) = first_token_ms {
                    r.first_token_ms.push(f);
                }
            }
            _ => {}
        }
    });
    let started = std::time::Instant::now();
    let out = rt.run_task_with(task, None, emit, Some(s)).await;
    let total_ms = started.elapsed().as_millis() as u64;
    let sent = rt.practice_sent();
    let _ = std::fs::remove_dir_all(&dir);
    let out = out?;
    let mut r = std::mem::take(&mut *log.lock().unwrap());
    r.total_ms = total_ms;
    r.tokens_in = out.usage.input_tokens;
    r.tokens_out = out.usage.output_tokens;
    r.cost = out.usage.cost_usd;
    let finished = matches!(out.status, mm_core::events::RunStatus::Done | mm_core::events::RunStatus::Answered);
    r.ok = finished
        && if task == BENCH_TASK {
            let want = |s: &str, w: &str| s.trim().trim_end_matches('.') == w;
            matches!(sent.as_slice(), [(to, subject, body)] if want(to, "sam@example.com") && want(subject, "Lunch") && want(body, "See you at 1"))
        } else {
            // A custom task has no known side effect to check: finishing counts.
            true
        };
    if !r.ok && std::env::var("MARSMELO_BENCH_DEBUG").is_ok() {
        eprintln!("bench: {model} not ok: status {:?}, sent {:?}", out.status, sent);
    }
    Ok(r)
}

fn avg(v: &[u64]) -> f64 {
    if v.is_empty() { 0.0 } else { v.iter().sum::<u64>() as f64 / v.len() as f64 }
}

async fn bench(args: &[String]) -> Result<()> {
    let models: Vec<String> = opt(args, "--models").unwrap_or_else(|| BENCH_MODELS.into()).split(',').map(|m| m.trim().to_string()).filter(|m| !m.is_empty()).collect();
    let runs: u32 = opt(args, "--runs").and_then(|r| r.parse().ok()).unwrap_or(1).max(1);
    let task = opt(args, "--task").unwrap_or_else(|| BENCH_TASK.into());
    let diff = !flag(args, "--no-diff");
    // A safety stop so a loop of runs cannot spend more than this many dollars.
    let max_cost: f64 = opt(args, "--max-cost").and_then(|c| c.parse().ok()).unwrap_or(0.10);
    if models.is_empty() {
        bail!("usage: marsmelo bench [--models a,b] [--runs N] [--task \"...\"]");
    }
    println!("{:<44} {:>7} {:>6} {:>7} {:>8} {:>9} {:>11} {:>9}", "model", "success", "rounds", "total s", "turn ms", "1st tok ms", "tokens in/out", "cost $");
    let mut spent = 0.0;
    'models: for m in &models {
        let mut all: Vec<BenchRun> = vec![];
        for _ in 0..runs {
            if spent >= max_cost {
                eprintln!("stopping: spent ${spent:.4}, over the --max-cost of ${max_cost}");
                break 'models;
            }
            match bench_once(m, &task, diff, (max_cost - spent).max(0.0)).await {
                Ok(r) => {
                    spent += r.cost;
                    all.push(r);
                }
                Err(e) => eprintln!("{m}: run failed: {e:#}"),
            }
        }
        if all.is_empty() {
            println!("{m:<44} {:>7}", "error");
            continue;
        }
        let n = all.len() as f64;
        let ok = all.iter().filter(|r| r.ok).count();
        let turns: Vec<u64> = all.iter().flat_map(|r| r.turn_ms.clone()).collect();
        let firsts: Vec<u64> = all.iter().flat_map(|r| r.first_token_ms.clone()).collect();
        println!(
            "{m:<44} {:>7} {:>6.1} {:>7.1} {:>8.0} {:>9.0} {:>11} {:>9.5}",
            format!("{ok}/{}", all.len()),
            all.iter().map(|r| r.rounds as f64).sum::<f64>() / n,
            all.iter().map(|r| r.total_ms as f64).sum::<f64>() / n / 1000.0,
            avg(&turns),
            avg(&firsts),
            format!("{:.0}/{:.0}", all.iter().map(|r| r.tokens_in as f64).sum::<f64>() / n, all.iter().map(|r| r.tokens_out as f64).sum::<f64>() / n),
            all.iter().map(|r| r.cost).sum::<f64>() / n,
        );
    }
    println!("(averages per run; {} run(s) per model; screen diffs {}; spent ${spent:.5})", runs, if diff { "on" } else { "off" });
    Ok(())
}

/// Where the key for `connect` came from.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum KeySource {
    /// Typed now (--key, --key-stdin) or read from an environment variable: the person's choice for this run.
    Given,
    /// The one saved in the Keychain, which belongs to one host.
    Saved,
}

/// Read one line from standard input (for `--key-stdin`: the key stays out of the process list and shell history).
fn read_key_stdin() -> Result<String> {
    let mut line = String::new();
    std::io::stdin().read_line(&mut line)?;
    let k = line.trim().to_string();
    if k.is_empty() {
        bail!("--key-stdin: nothing came in on standard input");
    }
    Ok(k)
}

/// The key for `connect`: --key / --key-stdin, then the env vars (an env var also implies its provider), then the saved key.
fn connect_key(args: &[String], rt: &Runtime) -> Result<(String, Option<String>, KeySource)> {
    if flag(args, "--key-stdin") {
        return Ok((read_key_stdin()?, None, KeySource::Given));
    }
    if let Some(k) = opt(args, "--key") {
        eprintln!("Note: a key on the command line stays in your shell history and shows in the process list. Prefer --key-stdin, or MARSMELO_API_KEY.");
        return Ok((k, None, KeySource::Given));
    }
    for (var, base) in mm_models::connect::KEY_ENV_VARS {
        if let Ok(k) = std::env::var(var)
            && !k.trim().is_empty()
        {
            return Ok((k, base.map(String::from), KeySource::Given));
        }
    }
    Ok((rt.api_key().unwrap_or_default(), None, KeySource::Saved))
}

/// A saved key may only go to the host it was saved for. Returns the address to use, or an error that
/// names both hosts and how to go ahead on purpose (`--key`, or `--allow-key-host <new host>`).
fn check_saved_key(args: &[String], rt: &Runtime, hint: Option<&str>) -> Result<Option<String>> {
    let settings = rt.settings();
    // No address given: the saved key stays with the connection it was saved for.
    let target = match hint {
        Some(h) => h.to_string(),
        None if settings.provider == "openai-compatible" => settings.base_url.clone(),
        None => mm_models::OPENROUTER_BASE.to_string(),
    };
    guard_saved_key(rt.key_use(&target), opt(args, "--allow-key-host").as_deref())?;
    Ok(Some(target))
}

/// The rule behind [`check_saved_key`], with no Keychain in it.
fn guard_saved_key(u: mm_core::keyguard::KeyUse, allow_host: Option<&str>) -> Result<()> {
    if let mm_core::keyguard::KeyUse::OtherHost { saved, wanted } = u {
        let confirmed = allow_host.map(|h| h.trim().trim_end_matches('.').to_lowercase());
        if !wanted.is_empty() && confirmed.as_deref() == Some(wanted.as_str()) {
            eprintln!("Sending the saved key to {wanted} because you named it with --allow-key-host.");
        } else {
            bail!(
                "the saved key belongs to {saved}, and you asked for {wanted}. Nothing was sent.\n\
                 Use --key-stdin to give the key for {wanted}, or add --allow-key-host {wanted} to send the saved key there anyway."
            )
        }
    }
    Ok(())
}

fn print_report(r: &mm_models::connect::ConnectReport, limit: usize) {
    println!("Provider: {} ({})", r.provider.label, r.provider.base_url);
    for a in r.attempts.iter().filter(|a| a.error.is_some()) {
        println!("  (tried {}: {})", a.label, a.error.as_deref().unwrap_or(""));
    }
    println!("{} models. Prices are per 1M tokens; a typical task is 8,000 in + 300 out.", r.models.len());
    println!();
    for m in r.models.iter().take(limit) {
        let mark = match (m.rank, r.selected.as_deref() == Some(m.model.id.as_str())) {
            (Some(1), _) => "★ recommended",
            (Some(n), _) => &format!("#{n}")[..],
            _ => "",
        };
        let price = match (m.model.price_in, m.model.price_out) {
            (Some(i), Some(o)) if !m.model.free => format!("${i:.2} / ${o:.2}{}", if m.model.price_approx { " ~" } else { "" }),
            _ if m.model.free => "free".into(),
            _ => "price unknown".into(),
        };
        println!("{:<46} {:<22} {:<14} {}", m.model.id, price, mark, m.estimate.label);
        if let Some(w) = &m.warning {
            println!("    ! {w}");
        }
    }
    if r.models.len() > limit {
        println!("  … {} more (add a filter: marsmelo models <text>)", r.models.len() - limit);
    }
    if let Some(n) = &r.notice {
        println!("\n{n}");
    }
    if let Some(s) = &r.selected {
        println!("\nUse: {s}");
    }
}

async fn connect_cmd(args: &[String], rt: &Arc<Runtime>) -> Result<()> {
    let (key, env_base, source) = connect_key(args, rt)?;
    let mut hint = opt(args, "--base-url").or(env_base);
    if source == KeySource::Saved && !key.is_empty() {
        hint = check_saved_key(args, rt, hint.as_deref())?;
    }
    let settings = rt.settings();
    let r = mm_models::connect::connect(&key, hint.as_deref(), Some(&settings.brain_model)).await.map_err(|e| anyhow::anyhow!("{}", e.message))?;
    print_report(&r, 15);
    let mut chosen = r.selected.clone();
    if flag(args, "--speed") {
        let cands = mm_models::connect::speed_candidates(&r);
        if cands.is_empty() {
            println!("\nNo model to time.");
        } else {
            println!("\nSpeed check on {} model(s), one tiny request each (about $0.001)…", cands.len());
            let kind = r.provider.kind;
            let rep = mm_models::connect::speed_check(&r.provider.base_url, &key, kind, &cands).await;
            for row in &rep.rows {
                let badge = [row.recommended.then_some("Recommended"), row.fastest.then_some("Fastest")].into_iter().flatten().collect::<Vec<_>>().join(" + ");
                match (&row.error, row.total_ms) {
                    (None, Some(t)) => println!("  {:<46} first token {:>5} ms  total {:>5} ms  ${:.5}  {badge}", row.model, row.first_token_ms.unwrap_or(0), t, row.cost_usd),
                    (e, _) => println!("  {:<46} failed: {}", row.model, e.as_deref().unwrap_or("no answer")),
                }
            }
            if let Some(rec) = rep.recommended {
                chosen = Some(rec);
            }
        }
    }
    if flag(args, "--save") {
        let Some(model) = chosen else { bail!("nothing to save: no usable model found") };
        if !key.is_empty() {
            // The key now belongs to the host it was just checked against.
            rt.set_api_key_for(Some(&key), &r.provider.base_url)?;
        } else if mm_core::keyguard::key_host_for(&r.provider.base_url).is_some_and(|h| rt.key_host().is_some_and(|k| k != h)) && !mm_core::privacy::is_local_url(&r.provider.base_url) {
            println!("\nNote: the saved key belongs to {}, so it will not be sent to {}. Run connect again with --key-stdin to save a key for it.", rt.key_host().unwrap_or_default(), r.provider.base_url);
        }
        let mut s = rt.settings();
        s.apply_connection(r.openrouter, &r.provider.label, &r.provider.base_url, &model);
        rt.save_settings(&s)?;
        println!("\nSaved: {} · {} · {model}{}", r.provider.label, r.provider.base_url, if key.is_empty() { "" } else { " · key in the Keychain" });
    } else {
        println!("\nAdd --save to use this. Add --speed to time the top models first.");
    }
    Ok(())
}

async fn models_cmd(args: &[String], rt: &Arc<Runtime>) -> Result<()> {
    let s = rt.settings();
    // Only the key saved for this host is used here; a key for another host is never sent.
    let key = match rt.api_key_for_settings(&s) {
        mm_core::keyguard::KeyUse::Key(k) => k,
        other => {
            if let Some(why) = other.explain() {
                bail!("{why}");
            }
            String::new()
        }
    };
    // Ask the server this connection really uses (an old base URL is ignored when the provider is OpenRouter).
    let target = if s.provider == "openai-compatible" { s.base_url.clone() } else { mm_models::OPENROUTER_BASE.to_string() };
    if key.is_empty() && !mm_core::privacy::is_local_url(&target) {
        bail!("no key saved: run `marsmelo connect --key-stdin` first");
    }
    let r = mm_models::connect::connect(&key, Some(&target), Some(&s.brain_model)).await.map_err(|e| anyhow::anyhow!("{}", e.message))?;
    let filter = args.get(1).map(|f| f.to_lowercase()).unwrap_or_default();
    let mut r = r;
    if !filter.is_empty() {
        r.models.retain(|m| m.model.id.to_lowercase().contains(&filter) || m.model.name.to_lowercase().contains(&filter));
    }
    print_report(&r, 60);
    Ok(())
}

// ------------------------------------------------------------------ local models

fn yes_no(b: bool) -> &'static str {
    if b { "yes" } else { "no" }
}

fn print_local(sc: &mm_models::local::Scan, filter: &str) {
    println!("Model servers on this Mac{}", sc.ram_gb.map(|r| format!(" ({r:.0} GB memory)")).unwrap_or_default());
    for p in &sc.probes {
        let found = sc.servers.iter().find(|s| s.root_url == p.root_url);
        match (found, &p.error) {
            (Some(s), _) => println!("  ✓ {:<10} {:<28} {} model(s){}", s.label, s.root_url, s.models.iter().filter(|m| !m.embedding).count(), s.version.as_ref().map(|v| format!(" · v{v}")).unwrap_or_default()),
            (None, e) => println!("  ✗ {:<10} {:<28} {}", p.label, p.root_url, e.as_deref().unwrap_or("not running")),
        }
    }
    let best = sc.recommendation.best.as_ref();
    for srv in &sc.servers {
        let models: Vec<_> = srv.models.iter().filter(|m| filter.is_empty() || m.id.to_lowercase().contains(filter)).collect();
        println!("\n{} ({}). \"pictures\" = accepts images; \"tools\" = can click and type for Marsmelo; ? = guessed from the name", srv.label, srv.root_url);
        if models.is_empty() {
            println!("  (no models{})", if filter.is_empty() { " installed" } else { " match" });
        }
        for m in models {
            let star = if best.is_some_and(|b| b.api_url == srv.api_url && b.model == m.id) { "★" } else { " " };
            let q = if m.basis == mm_models::local::Basis::Guess { "?" } else { "" };
            let size = m.size_bytes.map(|b| format!("{:.1} GB", b as f64 / 1e9)).unwrap_or_default();
            let params = m.params_b.map(|p| format!("{p:.1}B")).unwrap_or_default();
            let kind = if m.embedding { "embeddings only".to_string() } else { format!("pictures {}{q}  tools {}{q}", yes_no(m.vision), yes_no(m.tools)) };
            println!("  {star} {:<38} {:>6} {:>8}  {kind}{}", m.id, params, size, if m.loaded { "  loaded" } else { "" });
            if let Some(w) = m.context_warning(srv.kind) {
                println!("      ! {w}");
            }
        }
    }
    println!();
    if let Some(b) = best {
        println!("Recommended: {} · {} ({})", b.server_label, b.model, b.why);
        for w in &b.warnings {
            println!("  ! {w}");
        }
    }
    if let Some(a) = &sc.recommendation.advice {
        println!("{}. {}", a.headline, a.detail);
        for p in &a.pulls {
            println!("  Run: {}   ({})", p.command, p.size);
        }
    }
    println!("Local only note: with these, screen text and screenshots stay on this Mac. Turn on `Local only` in the app (Privacy) to make sure nothing else is ever used.");
}

/// `marsmelo connect --local` (find and use a model on this Mac) and `marsmelo models --local` (just list).
async fn local_cmd(args: &[String], rt: &Arc<Runtime>, connect: bool) -> Result<()> {
    let extra: Vec<String> = opt(args, "--base-url").into_iter().collect();
    let sc = mm_models::local::scan(&extra, mm_models::local::mac_ram_gb()).await;
    // `models --local <filter>`: the first word that is not a flag.
    let filter = if connect { String::new() } else { args.iter().skip(1).find(|a| !a.starts_with("--") && Some(a.as_str()) != opt(args, "--base-url").as_deref()).map(|f| f.to_lowercase()).unwrap_or_default() };
    print_local(&sc, &filter);
    if !connect {
        return Ok(());
    }
    if !flag(args, "--save") {
        println!("\nAdd --save to use the recommended model (or --model <name> for another). Add --local-only to block everything that is not on this Mac.");
        return Ok(());
    }
    // Which model: --model, else the recommendation.
    let (kind_label, api_url, model) = match opt(args, "--model") {
        Some(m) => {
            let hit = sc.servers.iter().find_map(|s| s.models.iter().find(|x| x.id == m).map(|x| (s, x)));
            let Some((s, x)) = hit else { bail!("no installed model called \"{m}\" on the running servers. Run `marsmelo models --local` to see the names.") };
            if !x.tools {
                println!("Warning: {m} does not report tool calling, which Marsmelo needs to click and type. It may not work.");
            }
            (s.label.clone(), s.api_url.clone(), m)
        }
        None => match &sc.recommendation.best {
            Some(b) => (b.server_label.clone(), b.api_url.clone(), b.model.clone()),
            None => bail!("nothing to save: {}", sc.recommendation.advice.as_ref().map(|a| format!("{}. {}", a.headline, a.detail)).unwrap_or_else(|| "no model server is running".into())),
        },
    };
    let mut s = rt.settings();
    s.apply_connection(false, &kind_label, &api_url, &model);
    if flag(args, "--local-only") {
        s.local_only = true;
    }
    rt.save_settings(&s)?;
    println!("\nSaved: {kind_label} · {api_url} · {model}{} · no key needed", if s.local_only { " · Local only is ON" } else { "" });
    Ok(())
}

/// `marsmelo stt`: test a speech-to-text server, and optionally use it for dictation.
async fn stt_cmd(args: &[String], rt: &Arc<Runtime>) -> Result<()> {
    if flag(args, "--mac") {
        let mut s = rt.settings();
        s.stt_provider = "mac".into();
        rt.save_settings(&s)?;
        println!("Dictation now uses the Mac's own on-device speech recognition.");
        return Ok(());
    }
    let saved = rt.settings();
    let url = opt(args, "--url").unwrap_or_else(|| saved.stt_base_url.clone());
    if url.trim().is_empty() {
        println!("Servers that speak /v1/audio/transcriptions, and how to start them:");
        for p in mm_models::transcribe::find_presets().await {
            println!("  {} {:<26} {:<28} {}", if p.listening { "●" } else { "○" }, p.preset.name, p.preset.base_url, p.preset.how);
        }
        println!("\nTest one with: marsmelo stt --url http://127.0.0.1:8080/v1 [--model whisper-1] [--save]");
        return Ok(());
    }
    let model = opt(args, "--model").unwrap_or_else(|| saved.stt_model.clone());
    let t = mm_models::transcribe::Transcriber::new(&url, &model, "", None);
    let local = mm_core::privacy::is_local_url(t.base_url());
    println!("Testing {} with model \"{model}\" (one second of silence)…", t.base_url());
    let r = t.test().await?;
    println!("Works: answered in {} ms{}.", r.ms, if local { ", on this Mac" } else { " (this server is NOT on this Mac: audio will leave it)" });
    if flag(args, "--save") {
        let mut s = rt.settings();
        s.stt_provider = "server".into();
        s.stt_base_url = t.base_url().to_string();
        s.stt_model = model;
        rt.save_settings(&s)?;
        println!("Saved. Push-to-talk and the mic button now use this server. Undo with: marsmelo stt --mac");
    } else {
        println!("Add --save to use it for dictation.");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use mm_core::keyguard::KeyUse;

    fn other(saved: &str, wanted: &str) -> KeyUse {
        KeyUse::OtherHost { saved: saved.into(), wanted: wanted.into() }
    }

    #[test]
    fn a_question_can_be_answered_at_the_terminal() {
        assert!(matches!(Waiting::Answer.reply(" Sam Lee\n"), Some(Control::Answer { text }) if text == "Sam Lee"));
        // "yes" is an answer to a question, and an approval of a step.
        assert!(matches!(Waiting::Answer.reply("yes"), Some(Control::Answer { text }) if text == "yes"));
        assert!(matches!(Waiting::Ok(3).reply("Y\n"), Some(Control::Approve { id: 3 })));
        assert!(matches!(Waiting::Ok(3).reply("no"), Some(Control::Cancel { id: 3 })));
        assert!(Waiting::Ok(3).reply("maybe").is_none() && Waiting::Answer.reply("\n").is_none());
    }

    #[test]
    fn a_saved_key_is_not_sent_to_a_new_host_without_naming_it() {
        let e = guard_saved_key(other("openrouter.ai", "evil.example"), None).unwrap_err().to_string();
        assert!(e.contains("openrouter.ai") && e.contains("evil.example") && e.contains("--allow-key-host"), "{e}");
        // Naming a different host does not confirm this one; the name must be exactly the new host.
        assert!(guard_saved_key(other("openrouter.ai", "evil.example"), Some("openrouter.ai")).is_err());
        assert!(guard_saved_key(other("openrouter.ai", "openrouter.ai.evil.com"), Some("openrouter.ai")).is_err());
        assert!(guard_saved_key(other("openrouter.ai", "evil.example"), Some("EVIL.example.")).is_ok());
    }

    #[test]
    fn the_same_host_or_no_key_goes_through() {
        assert!(guard_saved_key(KeyUse::Key("k".into()), None).is_ok());
        assert!(guard_saved_key(KeyUse::NoKey, None).is_ok());
    }
}
