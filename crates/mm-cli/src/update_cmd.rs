//! `marsmelo update` and `marsmelo uninstall`.

use anyhow::{Result, bail};
use mm_core::{Channel, Runtime};
use mm_update::release::Arch;
use mm_update::{ApplyOptions, Progress, Updater, install, uninstall};
use std::io::{IsTerminal, Write};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

fn flag(args: &[String], name: &str) -> bool {
    args.iter().any(|a| a == name)
}

fn confirm(question: &str, yes: bool) -> Result<bool> {
    if yes {
        return Ok(true);
    }
    if !std::io::stdin().is_terminal() {
        bail!("{question} Run again with --yes to go ahead without asking.");
    }
    print!("{question} [y/N] ");
    std::io::stdout().flush()?;
    let mut a = String::new();
    std::io::stdin().read_line(&mut a)?;
    Ok(matches!(a.trim(), "y" | "Y" | "yes" | "YES"))
}

fn mb(n: u64) -> String {
    format!("{:.1} MB", n as f64 / 1_048_576.0)
}

/// Is a Marsmelo task running right now (in the app or another terminal)?
fn task_running(rt: &Runtime) -> bool {
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0);
    rt.store
        .list_runs(10)
        .map(|runs| runs.iter().any(|r| r.status == "running" && r.finished_at.is_none() && now - r.started_at < 3 * 3600))
        .unwrap_or(false)
}

/// The command-line tool to replace: this very binary, unless it is the one inside the app.
fn cli_target() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?;
    if install::bundle_of(&exe).is_some() {
        return None;
    }
    Some(exe)
}

/// The saved channel, read without creating anything (used by `--version`).
pub fn stored_channel(data: &Path) -> Channel {
    let db = data.join("marsmelo.db");
    if !db.exists() {
        return Channel::Stable;
    }
    mm_core::mm_store::Store::open(&db)
        .ok()
        .and_then(|s| s.get_setting("settings").ok().flatten())
        .and_then(|raw| mm_core::Settings::from_json(&raw).ok())
        .map(|s| s.update_channel)
        .unwrap_or_default()
}

/// `marsmelo verify-release <SHA256SUMS> <SHA256SUMS.sig>`: check a release signature with the key
/// compiled into this binary. `marsmelo verify-release --show-key` prints which key that is.
/// install.sh runs it as a second check; it answers "does this build agree with the release?", not
/// "was the release tampered with" (a replaced binary would answer yes), so install.sh also checks
/// the signature with the system's ssh-keygen first.
pub fn verify_release(args: &[String]) -> Result<()> {
    if flag(args, "--show-key") {
        let key = mm_update::sign::TrustedKey::release().map_err(|e| anyhow::anyhow!("{e}"))?;
        println!("{}", key.fingerprint());
        return Ok(());
    }
    let files: Vec<&String> = args.iter().skip(1).filter(|a| !a.starts_with("--")).collect();
    let [sums, sig] = files[..] else {
        bail!("usage: marsmelo verify-release <SHA256SUMS> <SHA256SUMS.sig>   (or --show-key)");
    };
    let sums = std::fs::read(sums).map_err(|e| anyhow::anyhow!("could not read {sums}: {e}"))?;
    let sig = std::fs::read(sig).map_err(|e| anyhow::anyhow!("could not read {sig}: {e}"))?;
    mm_update::sign::verify_release_sums(&sums, &sig).map_err(|e| anyhow::anyhow!("{e}"))?;
    println!("signature ok");
    Ok(())
}

pub async fn update(args: &[String], rt: &Runtime, data: &Path) -> Result<()> {
    if let Some(i) = args.iter().position(|a| a == "--channel") {
        let raw = args.get(i + 1).map(String::as_str).unwrap_or("");
        let ch: Channel = raw.parse().map_err(|e: String| anyhow::anyhow!("--channel: {e}"))?;
        let mut s = rt.settings();
        if s.update_channel != ch {
            s.update_channel = ch;
            rt.save_settings(&s)?;
            println!("✓ Release channel set to {}.", ch.label());
        } else {
            println!("Release channel: {} (unchanged).", ch.label());
        }
    }
    let channel = rt.settings().update_channel;
    let up = Updater::new(data, env!("CARGO_PKG_VERSION"))?.with_channel(channel);
    let (check_only, yes) = (flag(args, "--check"), flag(args, "--yes") || flag(args, "-y"));

    if flag(args, "--rollback") {
        if task_running(rt) {
            bail!("A task is running. Roll back when it finishes.");
        }
        let v = up.rollback()?;
        println!("✓ Back on v{v}. Quit and reopen Marsmelo to use it.");
        return Ok(());
    }

    println!("→ Checking GitHub for a newer Marsmelo ({} channel)…", channel.label());
    let st = up.check(true).await;
    let Some(latest) = st.latest.clone().filter(|_| st.update_available) else {
        if st.offline && st.latest.is_none() {
            bail!("Could not reach GitHub (offline, or the release feed is not published yet). Try again later.");
        }
        println!("✓ You are on the latest {} version (v{}).", channel.label().to_lowercase(), st.current);
        if let Some(n) = &st.note {
            println!("  {n}");
        }
        return Ok(());
    };
    let tag = if latest.prerelease { " (beta)" } else { "" };
    println!("→ Marsmelo v{}{tag} is available (you have v{}).", latest.version, st.current);
    for line in latest.body.lines().filter(|l| !l.trim().is_empty()).take(12) {
        println!("    {line}");
    }
    if st.skipped {
        println!("  (You chose to skip this version in the app; updating here installs it anyway.)");
    }
    if check_only {
        println!("  Run `marsmelo update` to install it.");
        return Ok(());
    }

    let app = install::default_app_path();
    if !app.exists() {
        bail!(
            "No Marsmelo found at {}. Install it first using the verified installer instructions in the Marsmelo README.",
            app.display()
        );
    }
    if task_running(rt) {
        bail!("A task is running. Update when it finishes.");
    }
    if !confirm(&format!("Install v{} now?", latest.version), yes)? {
        println!("Left everything as it was.");
        return Ok(());
    }

    let tty = std::io::stdout().is_terminal();
    let last_pct = Mutex::new(101u64);
    let progress = move |p: Progress| match p {
        Progress::Downloading { done, total } if total > 0 => {
            let pct = done * 100 / total;
            let mut l = last_pct.lock().unwrap();
            if tty {
                print!("\r  downloading {pct:>3}%  ({} of {})   ", mb(done), mb(total));
                let _ = std::io::stdout().flush();
                if done >= total {
                    println!();
                }
            } else if pct / 25 != *l / 25 {
                println!("  downloading {pct}%");
            }
            *l = pct;
        }
        Progress::Downloading { .. } => {}
        Progress::Verifying => println!("→ Checking the SHA-256 checksum…"),
        Progress::Installing => println!("→ Installing…"),
        Progress::Relaunching => {}
    };
    let opts = ApplyOptions { arch: Arch::current(), app_path: app.clone(), cli_path: cli_target(), force: false };
    let done = match up.apply(&latest, &opts, &|| false, &progress).await {
        Ok(d) => d,
        Err(e) => bail!("{e}"),
    };
    println!("✓ Marsmelo v{} is installed at {}.", done.version, done.app_path.display());
    match done.cli {
        Some(None) => println!("✓ The marsmelo command is updated too."),
        Some(Some(why)) => println!("  (The marsmelo command was left as it was: {why})"),
        None => {}
    }
    if cfg!(windows) {
        println!("  The installer is running and will reopen Marsmelo when it finishes.");
    } else {
        println!("  Quit and reopen Marsmelo to use it. Something wrong? `marsmelo update --rollback` goes back.");
    }
    Ok(())
}

pub fn uninstall(args: &[String], data: &Path) -> Result<()> {
    let (yes, purge) = (flag(args, "--yes") || flag(args, "-y"), flag(args, "--purge"));
    let mut plan = uninstall::plan(data, purge);
    if uninstall::is_empty(&plan) && !purge {
        println!("Nothing to remove: no app, command or data found.");
        return Ok(());
    }
    let home = mm_sys::data_reset::home()?;
    if let Some(d) = &plan.data {
        plan.data = Some(mm_sys::data_reset::checked_data_dir(d, &home)?);
    }
    let data_identity = plan.data.as_deref().map(mm_sys::data_reset::data_identity).transpose()?;
    println!("This will remove:");
    for a in &plan.apps {
        println!("  {}", a.display());
    }
    if let Some(c) = &plan.cli {
        println!("  {}", c.display());
    }
    if let Some(d) = &plan.data {
        println!("  {}  (chats, memories and settings: cannot be undone)", d.display());
    } else if !purge {
        println!("  (your chats, memories and settings stay; add --purge to delete them too)");
    }
    if purge {
        println!("  Saved keys and tokens, webview storage and caches (cannot be undone)");
    }
    if !confirm("Remove these?", yes)? {
        println!("Left everything as it was.");
        return Ok(());
    }
    if cfg!(windows) {
        let _ = std::process::Command::new("taskkill").args(["/IM", "marsmelo-app.exe", "/F"]).output();
    } else {
        let _ = std::process::Command::new("/usr/bin/osascript").args(["-e", "if application \"Marsmelo\" is running then tell application \"Marsmelo\" to quit"]).output();
    }
    let _data_lock = plan.data.as_deref().map(mm_sys::data_reset::lock_for_wipe).transpose()?;
    if let (Some(d), Some(lock)) = (plan.data.as_deref(), _data_lock.as_ref()) {
        mm_sys::data_reset::checked_data_dir(d, &home)?;
        mm_sys::data_reset::recheck_lock(d, lock)?;
        if Some(mm_sys::data_reset::data_identity(d)?) != data_identity {
            anyhow::bail!("Marsmelo data identity changed after confirmation");
        }
        mm_sys::data_reset::wipe_data(d, lock)?;
        println!("Deleted data in {}", d.display());
        plan.data = None;
    }
    if purge {
        #[cfg(target_os = "macos")]
        {
            if let Ok(status) = std::process::Command::new("/usr/bin/tccutil")
                .args(["reset", "All", "app.marsmelo.desktop"])
                .status()
                && !status.success()
            {
                eprintln!("Could not reset privacy permissions. Remove Marsmelo in System Settings if it remains listed.");
            }
        }
        mm_sys::secrets::wipe_all()?;
        mm_sys::data_reset::wipe_webview(&mm_sys::data_reset::home()?)?;
        println!("Deleted saved keys, tokens and webview data.");
    }
    for line in uninstall::run(&plan)? {
        println!("✓ {line}");
    }
    if cfg!(windows) {
        println!("To remove the app itself, use Settings > Apps > Installed apps > Marsmelo.");
        if !purge {
            println!("API keys live in Windows Credential Manager (search \"Marsmelo\" under Windows Credentials).");
        }
    } else {
        println!("Permissions: remove Marsmelo in System Settings > Privacy & Security (Accessibility, Screen Recording, Microphone).");
        if !purge {
            println!("API keys live in the macOS Keychain (Keychain Access, search \"marsmelo\").");
        }
    }
    Ok(())
}
