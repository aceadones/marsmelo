//! Per-app and per-website rules: the one gate every action goes through.
//!
//! * Levels: `allowed`, `ask` (force the confirm countdown) and `never` (abort the step).
//!   When several rules match, `never` beats `ask` beats `allowed`.
//! * Some things are blocked whatever the rules say: secure/password text fields and
//!   macOS permission or authorization dialogs. Only the person answers those.
//! * Website rules match the host of the page in the front browser tab.
//!
//! Everything that decides is a pure function (`check`), so it is tested without a Mac.

use crate::Runtime;
use crate::desktop::Desktop;
use mm_ax::ElementInfo;
use mm_store::{AppRule, Store};
use serde_json::Value;
use std::sync::Arc;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Level {
    Allowed,
    Ask,
    Never,
}

impl Level {
    pub fn parse(s: &str) -> Level {
        match s {
            "never" => Level::Never,
            "ask" => Level::Ask,
            _ => Level::Allowed,
        }
    }
    pub fn as_str(self) -> &'static str {
        match self {
            Level::Allowed => "allowed",
            Level::Ask => "ask",
            Level::Never => "never",
        }
    }
}

/// A rule as the gate sees it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Rule {
    /// Bundle id (apps) or domain pattern (sites).
    pub key: String,
    pub is_site: bool,
    pub level: Level,
    /// Display name, also used to match an app by name.
    pub label: String,
}

impl From<&AppRule> for Rule {
    fn from(r: &AppRule) -> Rule {
        Rule { key: r.key.clone(), is_site: r.kind == "site", level: Level::parse(&r.level), label: r.label.clone() }
    }
}

/// A running process (the app that is being acted in, or the one in front).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ProcInfo {
    pub name: String,
    pub bundle_id: Option<String>,
    pub window: Option<String>,
}

/// Where an action would land right now.
#[derive(Clone, Debug, Default)]
pub struct FrontContext {
    /// The app Marsmelo acts in.
    pub target: ProcInfo,
    /// URL of the front browser tab, when the target is a browser.
    pub url: Option<String>,
    /// The app that really has keyboard focus, when it is not the target
    /// (a permission dialog can appear in front of any app).
    pub also_front: Option<ProcInfo>,
    /// URL of the front tab of the browser a `bridge` call names, when that browser is not the target.
    pub bridge_url: Option<String>,
}

/// What the gate decides for one action.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Verdict {
    Allow,
    /// Force the confirm countdown. `key` identifies the rule. `once` means the approval covers
    /// this one action only; otherwise it covers the rest of the run for that rule (scrolling,
    /// switching apps and the like).
    Ask { reason: String, key: String, once: bool },
    /// Abort the step. `code` is stable for the UI and tests.
    Block { reason: String, code: &'static str },
}

pub const CODE_SECURE_FIELD: &str = "secure_field";
pub const CODE_SYSTEM_DIALOG: &str = "system_dialog";
pub const CODE_RULE_NEVER: &str = "rule_never";
pub const CODE_BAD_URL: &str = "bad_url";
/// The gate could not look at the thing the step is about, so it refused.
pub const CODE_UNKNOWN_TARGET: &str = "unknown_target";

// ------------------------------------------------------------------ defaults

const DEFAULT_SITES: &[(&str, &str)] = &[
    ("chase.com", "Chase"),
    ("bankofamerica.com", "Bank of America"),
    ("wellsfargo.com", "Wells Fargo"),
    ("citi.com", "Citi"),
    ("citibank.com", "Citibank"),
    ("capitalone.com", "Capital One"),
    ("usbank.com", "U.S. Bank"),
    ("americanexpress.com", "American Express"),
    ("discover.com", "Discover"),
    ("hsbc.com", "HSBC"),
    ("barclays.co.uk", "Barclays"),
    ("lloydsbank.com", "Lloyds Bank"),
    ("natwest.com", "NatWest"),
    ("santander.com", "Santander"),
    ("revolut.com", "Revolut"),
    ("wise.com", "Wise"),
    ("paypal.com", "PayPal"),
    ("venmo.com", "Venmo"),
    ("stripe.com", "Stripe"),
    ("schwab.com", "Charles Schwab"),
    ("fidelity.com", "Fidelity"),
    ("vanguard.com", "Vanguard"),
    ("robinhood.com", "Robinhood"),
    ("coinbase.com", "Coinbase"),
    ("binance.com", "Binance"),
    ("kraken.com", "Kraken"),
];

const DEFAULT_APPS: &[(&str, &str)] = &[
    ("com.1password.1password", "1Password"),
    ("com.agilebits.onepassword7", "1Password 7"),
    ("com.agilebits.onepassword-osx", "1Password 6"),
    ("com.bitwarden.desktop", "Bitwarden"),
    ("com.apple.keychainaccess", "Keychain Access"),
    ("com.apple.systempreferences", "System Settings"),
    ("com.apple.Terminal", "Terminal"),
    ("com.googlecode.iterm2", "iTerm"),
];

/// The same idea on Windows. The key is the program's file name, which stands in for a bundle id.
const DEFAULT_APPS_WINDOWS: &[(&str, &str)] = &[
    ("1password.exe", "1Password"),
    ("bitwarden.exe", "Bitwarden"),
    ("keepass.exe", "KeePass"),
    ("keepassxc.exe", "KeePassXC"),
    ("lastpass.exe", "LastPass"),
    ("windowsterminal.exe", "Windows Terminal"),
    ("powershell.exe", "PowerShell"),
    ("cmd.exe", "Command Prompt"),
    ("regedit.exe", "Registry Editor"),
    ("mmc.exe", "Management Console"),
];

/// The rules a fresh install starts with: all `ask`.
pub fn defaults() -> Vec<(String, String, String, String)> {
    let site = DEFAULT_SITES.iter().map(|(k, l)| (k.to_string(), "site".to_string(), "ask".to_string(), l.to_string()));
    let apps = if cfg!(windows) { DEFAULT_APPS_WINDOWS } else { DEFAULT_APPS };
    let app = apps.iter().map(|(k, l)| (k.to_string(), "app".to_string(), "ask".to_string(), l.to_string()));
    app.chain(site).collect()
}

const SEEDED_KEY: &str = "app_rules_seeded";

/// Rules from the store. The first time, the defaults are written.
pub fn load(store: &Store) -> Vec<Rule> {
    if store.get_setting(SEEDED_KEY).ok().flatten().is_none() && store.reset_app_rules(&defaults()).is_ok() {
        let _ = store.set_setting(SEEDED_KEY, "1");
    }
    store.list_app_rules().unwrap_or_default().iter().map(Rule::from).collect()
}

pub fn reset(store: &Store) -> anyhow::Result<()> {
    store.reset_app_rules(&defaults())?;
    store.set_setting(SEEDED_KEY, "1")
}

// ------------------------------------------------------------------ hosts

/// The host of a URL, lowercase, without port, userinfo or trailing dot. Accepts "chase.com/login".
pub fn host_of(url: &str) -> Option<String> {
    let u = url.trim();
    let u = u.split_once("://").map(|(_, r)| r).unwrap_or(u);
    let authority = u.split(['/', '?', '#']).next().unwrap_or("");
    let authority = authority.rsplit_once('@').map(|(_, h)| h).unwrap_or(authority);
    let host = if let Some(rest) = authority.strip_prefix('[') {
        rest.split(']').next().unwrap_or("")
    } else {
        authority.split(':').next().unwrap_or("")
    };
    let host = host.trim_end_matches('.').to_lowercase();
    (!host.is_empty()).then_some(host)
}

/// Does a rule's domain pattern match a host?
/// `chase.com` matches the domain and its subdomains; `*.chase.com` only the subdomains;
/// other `*` act as wildcards (`bank.*`).
pub fn host_matches(pattern: &str, host: &str) -> bool {
    let p = pattern.trim().to_lowercase();
    let p = p.trim_end_matches('.');
    let h = host.trim().to_lowercase();
    let h = h.trim_end_matches('.');
    if p.is_empty() || h.is_empty() {
        return false;
    }
    if let Some(rest) = p.strip_prefix("*.")
        && !rest.contains('*')
    {
        return h.ends_with(&format!(".{rest}"));
    }
    if p.contains('*') {
        return glob(p, h);
    }
    let p = p.strip_prefix("www.").unwrap_or(p);
    h == p || h.ends_with(&format!(".{p}"))
}

fn glob(p: &str, s: &str) -> bool {
    let parts: Vec<&str> = p.split('*').collect();
    let mut rest = s;
    for (i, part) in parts.iter().enumerate() {
        if part.is_empty() {
            continue;
        }
        if i == 0 {
            let Some(r) = rest.strip_prefix(part) else { return false };
            rest = r;
        } else if i == parts.len() - 1 {
            return rest.ends_with(part) && rest.len() >= part.len();
        } else if let Some(at) = rest.find(part) {
            rest = &rest[at + part.len()..];
        } else {
            return false;
        }
    }
    parts.last().is_some_and(|l| l.is_empty()) || p.is_empty()
}

// ------------------------------------------------------------------ rule matching

fn eq(a: &str, b: &str) -> bool {
    !a.is_empty() && a.eq_ignore_ascii_case(b)
}

/// Does an app rule match this process (by bundle id, or by name against the key or label)?
pub fn app_matches(rule: &Rule, app: &ProcInfo) -> bool {
    !rule.is_site
        && (app.bundle_id.as_deref().is_some_and(|b| eq(&rule.key, b))
            || eq(&rule.key, &app.name)
            || eq(&rule.label, &app.name))
}

/// The strictest level among the rules that match, with the rule that decided it.
pub fn strictest<'a>(rules: &'a [Rule], app: Option<&ProcInfo>, host: Option<&str>) -> Option<&'a Rule> {
    rules
        .iter()
        .filter(|r| {
            if r.is_site {
                host.is_some_and(|h| host_matches(&r.key, h))
            } else {
                app.is_some_and(|a| app_matches(r, a))
            }
        })
        .max_by_key(|r| r.level)
}

/// Level for "what is in front right now", for tests and the UI.
pub fn evaluate(rules: &[Rule], ctx: &FrontContext) -> Level {
    let host = ctx.url.as_deref().and_then(host_of);
    strictest(rules, Some(&ctx.target), host.as_deref()).map(|r| r.level).unwrap_or(Level::Allowed)
}

// ------------------------------------------------------------------ always blocked

const PROTECTED_PROCESSES: &[&str] = &[
    "securityagent",
    "usernotificationcenter",
    "coreautha",
    "authorizationhost",
    "localauthenticationremoteservice",
    "coreservicesuiagent",
    "universalaccessauthwarn",
    "tccd",
];
const PROTECTED_BUNDLES: &[&str] = &[
    "com.apple.securityagent",
    "com.apple.usernotificationcenter",
    "com.apple.coreservices.uiagent",
    "com.apple.universalaccessauthwarn",
    "com.apple.localauthentication.uiagent",
    // Windows: the UAC consent prompt, credential dialogs and the lock screen.
    "consent.exe",
    "credentialuibroker.exe",
    "logonui.exe",
    "winlogon.exe",
    "lockapp.exe",
];
const PERMISSION_PHRASES: &[&str] = &[
    "wants to access",
    "would like to access",
    "wants to control",
    "would like to control",
    "wants access to",
    "would like to record",
    "wants to record",
    "is trying to modify",
    "wants to make changes",
    "user account control",
    "windows security",
];

/// A macOS or Windows permission or authorization prompt, by owning process and window title.
pub fn system_dialog(p: &ProcInfo) -> bool {
    let name = p.name.to_lowercase();
    if PROTECTED_PROCESSES.iter().any(|x| name == *x) {
        return true;
    }
    if p.bundle_id.as_deref().is_some_and(|b| PROTECTED_BUNDLES.iter().any(|x| b.eq_ignore_ascii_case(x))) {
        return true;
    }
    p.window.as_deref().is_some_and(|w| {
        let w = w.to_lowercase();
        PERMISSION_PHRASES.iter().any(|ph| w.contains(ph))
    })
}

/// A password or secure text field, by role, subrole, role description or label.
pub fn secure_element(e: &ElementInfo) -> bool {
    let lower = |s: &Option<String>| s.as_deref().map(str::to_lowercase).unwrap_or_default();
    if e.role == "AXSecureTextField" || e.subrole.as_deref() == Some("AXSecureTextField") {
        return true;
    }
    let rd = lower(&e.role_description);
    if rd.contains("password") || rd.contains("secure text") {
        return true;
    }
    let texty = ["AXTextField", "AXTextArea", "AXComboBox"].contains(&e.role.as_str());
    let label = lower(&e.label);
    texty && (label.contains("password") || label.contains("passcode"))
}

// ------------------------------------------------------------------ the gate

/// Everything the gate looks at for one action.
#[derive(Clone, Debug, Default)]
pub struct Subject {
    pub tool: String,
    pub args: Value,
    /// The element the step targets (press, set_text, click).
    pub node: Option<ElementInfo>,
    /// The element with keyboard focus (type_text, key).
    pub focused: Option<ElementInfo>,
    /// The element under a raw click's point.
    pub at: Option<ElementInfo>,
    pub ctx: FrontContext,
    /// The desktop can describe elements. When it can and did not, the gate refuses or asks
    /// instead of assuming the element is harmless.
    pub inspected: bool,
}

/// Tools that read or change nothing on screen.
const PASSIVE: &[&str] = &["say", "remember", "done", "ask_user", "wait", "repeat", "watch"];
/// Tools that type or press keys into whatever has focus.
const KEYBOARD: &[&str] = &["type_text", "key"];
/// Tools whose app is named in their arguments.
const NAMED_APP: &[(&str, &str)] = &[("open_app", "name"), ("quit_app", "name"), ("hide_app", "name")];
const BROWSERS: &[&str] = &["safari", "google chrome", "chrome", "arc", "brave browser", "brave", "microsoft edge", "firefox", "opera", "vivaldi", "chromium"];

/// An approval for these covers the rest of the run for that rule. Everything else (typing,
/// keys, clicks, bridges, URLs, connectors) is asked again each time.
fn approval_covers_run(tool: &str) -> bool {
    matches!(tool, "scroll" | "find_on_screen" | "wait" | "open_app" | "hide_app" | "set_title" | "set_mode_intent")
}

fn app_by_name(name: &str, bundle: Option<&str>) -> ProcInfo {
    // A name that looks like a bundle id is matched as one.
    let bundle = bundle.filter(|b| !b.is_empty()).map(String::from).or_else(|| (name.contains('.') && !name.contains(' ')).then(|| name.to_string()));
    ProcInfo { name: name.into(), bundle_id: bundle, window: None }
}

/// Real app name and bundle id behind a bridge app id ("chrome" is Google Chrome).
/// `None` for System Events, which acts in whatever app is in front.
fn bridge_app(id: &str) -> Option<ProcInfo> {
    let (name, bundle) = match id.to_lowercase().as_str() {
        "mail" => ("Mail", "com.apple.mail"),
        "notes" => ("Notes", "com.apple.Notes"),
        "calendar" => ("Calendar", "com.apple.iCal"),
        "reminders" => ("Reminders", "com.apple.reminders"),
        "music" => ("Music", "com.apple.Music"),
        "spotify" => ("Spotify", "com.spotify.client"),
        "finder" => ("Finder", "com.apple.finder"),
        "safari" => ("Safari", "com.apple.Safari"),
        "chrome" => ("Google Chrome", "com.google.Chrome"),
        "brave" => ("Brave Browser", "com.brave.Browser"),
        "shortcuts" => ("Shortcuts", "com.apple.shortcuts"),
        "system_events" => return None,
        other => return Some(ProcInfo { name: other.into(), ..Default::default() }),
    };
    Some(ProcInfo { name: name.into(), bundle_id: Some(bundle.into()), window: None })
}

fn display(rule: &Rule) -> String {
    if rule.label.is_empty() { rule.key.clone() } else { rule.label.clone() }
}

fn blocked_by_rule(rule: &Rule) -> Verdict {
    let what = display(rule);
    Verdict::Block {
        reason: format!("Your rules say Marsmelo never works in {what}. You can change this under Apps."),
        code: CODE_RULE_NEVER,
    }
}

// ---- where typing and Return land

/// Apps made to run what you type.
const TERMINAL_BUNDLES: &[&str] = &[
    "com.apple.terminal", "com.googlecode.iterm2", "dev.warp.warp-stable", "dev.warp.warp", "com.mitchellh.ghostty", "org.alacritty", "net.kovidgoyal.kitty", "com.github.wez.wezterm", "co.zeit.hyper",
    "org.tabby", "com.apple.scripteditor2", "com.apple.automator", "io.alacritty", "com.raphaelamorim.rio", "dev.commandline.waveterm", "com.termius-dmg.mac", "windowsterminal.exe", "powershell.exe",
    "pwsh.exe", "cmd.exe", "conhost.exe", "wt.exe", "mintty.exe", "wsl.exe", "alacritty.exe", "wezterm-gui.exe", "warp.exe",
];
const TERMINAL_NAMES: &[&str] = &["terminal", "iterm", "iterm2", "warp", "ghostty", "alacritty", "kitty", "wezterm", "hyper", "tabby", "script editor", "windows terminal", "powershell", "command prompt", "termius", "wave"];
/// Editors with a terminal panel: judged by what has focus.
const IDE_BUNDLES: &[&str] = &["com.microsoft.vscode", "com.microsoft.vscodeinsiders", "com.todesktop.230313mzl4w4u92", "com.exafunction.windsurf", "dev.zed.zed", "com.panic.nova", "code.exe", "cursor.exe", "windsurf.exe"];
const IDE_NAMES: &[&str] = &["visual studio code", "code", "cursor", "windsurf", "zed", "nova"];
/// Apps where Return sends a message.
const CHAT_BUNDLES: &[&str] = &[
    "com.apple.mobilesms", "net.whatsapp.whatsapp", "desktop.whatsapp", "com.tinyspeck.slackmacgap", "ru.keepcoder.telegram", "org.telegram.desktop", "org.whispersystems.signal-desktop", "com.hnc.discord",
    "com.microsoft.teams", "com.microsoft.teams2", "us.zoom.xos", "com.facebook.archon", "com.readdle.smartemail-mac", "com.tencent.xinwechat", "jp.naver.line",
    "slack.exe", "discord.exe", "telegram.exe", "whatsapp.exe", "ms-teams.exe", "signal.exe",
];
const CHAT_NAMES: &[&str] = &["messages", "whatsapp", "slack", "telegram", "signal", "discord", "microsoft teams", "teams", "zoom", "messenger", "wechat", "line", "viber", "element", "skype"];
/// Web apps where Return sends or posts.
const SEND_SITES: &[&str] = &[
    "web.whatsapp.com", "app.slack.com", "slack.com", "discord.com", "web.telegram.org", "messenger.com",
    "facebook.com", "x.com", "twitter.com", "linkedin.com", "teams.microsoft.com", "teams.live.com", "instagram.com", "reddit.com", "web.skype.com", "bsky.app",
];
const SEND_LABELS: &[&str] = &["message", "reply", "comment", "chat", "tweet", "post", "send", "write a", "type a", "say something", "caption", "whats happening", "what's happening"];
/// Mail apps: Return in a message body is a new line, and sending is a button (judged by its label).
const MAIL_BUNDLES: &[&str] = &["com.apple.mail", "com.microsoft.outlook", "com.readdle.smartemail-mac", "outlook.exe", "olk.exe", "thunderbird.exe", "org.mozilla.thunderbird"];

fn app_in(p: &ProcInfo, bundles: &[&str], names: &[&str]) -> bool {
    let n = p.name.to_lowercase();
    p.bundle_id.as_deref().is_some_and(|b| bundles.iter().any(|x| x.eq_ignore_ascii_case(b))) || names.contains(&n.as_str())
}

fn focus_text(e: &ElementInfo) -> String {
    [e.label.as_deref(), e.role_description.as_deref(), Some(e.role.as_str())].iter().flatten().map(|s| s.to_lowercase()).collect::<Vec<_>>().join(" | ")
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Lands {
    /// What is typed runs as a command.
    Terminal,
    /// Return sends a message or posts.
    Message,
}

/// Where typing and Return in the front app would land, when that is somewhere that runs or sends.
fn lands(s: &Subject) -> Option<(Lands, String)> {
    let t = &s.ctx.target;
    let name = if t.name.is_empty() { "this app".to_string() } else { t.name.clone() };
    let focus = s.focused.as_ref().map(focus_text).unwrap_or_default();
    if app_in(t, TERMINAL_BUNDLES, TERMINAL_NAMES) {
        return Some((Lands::Terminal, name));
    }
    // An editor's terminal panel, or any field that calls itself a terminal.
    if focus.contains("terminal") || (app_in(t, IDE_BUNDLES, IDE_NAMES) && (focus.contains("shell") || focus.contains("console"))) {
        return Some((Lands::Terminal, format!("the terminal in {name}")));
    }
    if app_in(t, MAIL_BUNDLES, &["mail", "outlook", "thunderbird"]) {
        return None;
    }
    if app_in(t, CHAT_BUNDLES, CHAT_NAMES) {
        return Some((Lands::Message, name));
    }
    if let Some(h) = s.ctx.url.as_deref().and_then(host_of)
        && SEND_SITES.iter().any(|d| host_matches(d, &h))
    {
        return Some((Lands::Message, h));
    }
    if SEND_LABELS.iter().any(|w| focus.contains(w)) {
        return Some((Lands::Message, name));
    }
    None
}

fn clip(s: &str, n: usize) -> String {
    let flat = s.split_whitespace().collect::<Vec<_>>().join(" ");
    if flat.chars().count() <= n { flat } else { format!("{}…", flat.chars().take(n).collect::<String>()) }
}

/// A pause for typed text, key presses and pastes that would run or send something.
fn keyboard_ask(s: &Subject) -> Option<Verdict> {
    let tool = s.tool.as_str();
    let once = |reason: String, key: &str| Some(Verdict::Ask { reason, key: key.into(), once: true });
    let place = lands(s);
    match tool {
        "type_text" | "set_text" => {
            let text = s.args["text"].as_str().unwrap_or("");
            if text.is_empty() {
                return None;
            }
            let shown = clip(text, 160);
            let breaks = crate::tools::has_line_break(text);
            match &place {
                Some((Lands::Terminal, w)) => once(format!("This will run: {shown} (typed in {w})"), "keyboard:terminal"),
                Some((Lands::Message, w)) if breaks => once(format!("This will send: {shown} (typed in {w}, a line break sends it)"), "keyboard:message"),
                _ if s.inspected && s.focused.is_none() && tool == "type_text" && breaks => {
                    once(format!("This will type: {shown}. Marsmelo could not tell which field has focus, and the text ends a line"), "keyboard:unknown")
                }
                _ => None,
            }
        }
        "key" => {
            let combo = s.args["combo"].as_str().unwrap_or("");
            let ret = crate::tools::is_return_combo(combo);
            let paste = crate::tools::is_paste_combo(combo);
            if !ret && !paste {
                return None;
            }
            let what = if ret { "Return" } else { "the clipboard" };
            match &place {
                Some((Lands::Terminal, w)) if ret => once(format!("This will run: the command in {w} (presses {what})"), "keyboard:terminal"),
                Some((Lands::Terminal, w)) => once(format!("This will paste: the clipboard into {w}, where it may run"), "keyboard:terminal"),
                Some((Lands::Message, w)) if ret => once(format!("This will send: the message in {w} (presses {what})"), "keyboard:message"),
                Some((Lands::Message, w)) => once(format!("This will paste: the clipboard into {w}"), "keyboard:message"),
                _ if s.inspected && s.focused.is_none() => once(format!("This will press {what}. Marsmelo could not tell which field has focus"), "keyboard:unknown"),
                _ => None,
            }
        }
        _ => None,
    }
}

// ---- URLs

/// The scheme of an address: `https` for "https://x", `javascript` for "javascript:alert(1)",
/// None for "example.com" or "localhost:3000/x".
pub fn url_scheme(url: &str) -> Option<String> {
    let u = url.trim();
    let end = u.find(':')?;
    let scheme = &u[..end];
    if scheme.is_empty() || !scheme.chars().next().is_some_and(|c| c.is_ascii_alphabetic()) || !scheme.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.')) {
        return None;
    }
    let rest = &u[end + 1..];
    // "host:8080/path" is a host and port, not a scheme.
    if !rest.starts_with("//") && rest.split('/').next().is_some_and(|p| !p.is_empty() && p.chars().all(|c| c.is_ascii_digit())) {
        return None;
    }
    Some(scheme.to_lowercase())
}

/// May Marsmelo open this address at all? Only web addresses (and a new-mail link): never `file:`,
/// `javascript:`, `data:`, app schemes or anything else that can launch or run something.
pub fn open_url_scheme_ok(url: &str) -> Result<(), String> {
    match url_scheme(url).as_deref() {
        None | Some("http") | Some("https") | Some("mailto") => Ok(()),
        Some(other) => Err(format!("Marsmelo only opens web addresses, not {other}: links. Open it yourself if you meant it.")),
    }
}

fn is_ip_host(h: &str) -> bool {
    h.contains(':') || (h.split('.').count() == 4 && h.split('.').all(|p| p.parse::<u8>().is_ok()))
}

/// The pause an address needs, if any (the scheme was already checked).
fn url_ask(url: &str) -> Option<String> {
    let u = url.trim();
    let scheme = url_scheme(u).unwrap_or_else(|| "https".into());
    if scheme == "mailto" {
        return None;
    }
    let host = host_of(u)?;
    let local = crate::privacy::is_local_host(&host);
    let rest = u.split_once("://").map(|(_, r)| r).unwrap_or(u);
    let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
    let tail = rest.len().saturating_sub(authority.len());
    let shown = clip(u, 90);
    if scheme == "http" && !local {
        return Some(format!("This will open: {shown}. It is not encrypted (http), and Marsmelo does not know this site"));
    }
    if authority.contains('@') || host.starts_with("xn--") || host.contains(".xn--") {
        return Some(format!("This will open: {shown}. The address hides who it really goes to"));
    }
    if !local && is_ip_host(&host) {
        return Some(format!("This will open: {shown}. It is a bare network address, not a named site"));
    }
    // A long query can carry the person's data out to whoever owns the site.
    if !local && tail > 200 {
        return Some(format!("This will open: {shown}. The address is very long and could carry information out"));
    }
    None
}

// ---- connectors

/// First words of connector tools that only look things up.
const READ_FIRST: &[&str] = &["get", "list", "read", "search", "find", "fetch", "query", "view", "show", "describe", "lookup", "count", "check", "status", "ping", "whoami", "info", "browse", "preview", "stat", "tree"];
/// Words in a tool's name that mean it changes something.
const WRITE_WORDS: &[&str] = &[
    "send", "delete", "remove", "create", "update", "write", "post", "publish", "put", "set", "edit", "move", "rename", "upload", "execute", "exec", "run", "invoke", "pay", "transfer", "buy", "order", "commit",
    "push", "merge", "approve", "append", "insert", "drop", "kill", "install", "deploy", "reply", "forward", "share", "grant", "revoke", "add", "clear", "reset", "trash", "archive", "import",
];

/// Does this connector tool only read? Anything else is asked about each time.
pub fn connector_is_read_only(tool: &str) -> bool {
    let name = tool.split_once("__").map(|(_, t)| t).unwrap_or(tool).to_lowercase();
    let words: Vec<&str> = name.split(|c: char| !c.is_ascii_alphanumeric()).filter(|w| !w.is_empty()).collect();
    words.first().is_some_and(|w| READ_FIRST.contains(w)) && !words.iter().any(|w| WRITE_WORDS.contains(w))
}

fn connector_verdict(s: &Subject) -> Verdict {
    if connector_is_read_only(&s.tool) {
        return Verdict::Allow;
    }
    let args = clip(&s.args.to_string(), 120);
    Verdict::Ask { reason: format!("This will use a connector tool that may change things: {} {args}", s.tool), key: format!("connector:{}", s.tool), once: true }
}

// ---- titles

/// Strictest site rule whose domain shows up in a window title ("Chase Online - chase.com").
/// For an app that is not a browser but shows a web page (a webview), or a browser whose address
/// could not be read, this is how a ruled site is still noticed.
fn title_site_rules<'a>(rules: &'a [Rule], title: Option<&str>, by_label: bool) -> Option<&'a Rule> {
    let t = title?.to_lowercase();
    rules
        .iter()
        .filter(|r| r.is_site && r.level >= Level::Ask)
        .filter(|r| {
            let key = r.key.trim().to_lowercase();
            let key = key.trim_start_matches("*.").trim_start_matches("www.");
            let by_domain = !key.is_empty() && !key.contains('*') && t.contains(key);
            let label = r.label.trim().to_lowercase();
            let by_name = by_label && label.chars().count() >= 5 && t.split(|c: char| !c.is_alphanumeric()).any(|w| w == label);
            by_domain || by_name
        })
        .max_by_key(|r| r.level)
}

fn is_browser_proc(p: &ProcInfo) -> bool {
    p.bundle_id.as_deref().is_some_and(crate::webctx::is_browser) || BROWSERS.contains(&p.name.to_lowercase().as_str())
}

/// Decide one action. Always-blocked things come first and ignore the rules.
pub fn check(rules: &[Rule], s: &Subject) -> Verdict {
    let tool = s.tool.as_str();
    // Passive tools touch nothing; delegates work outside the UI (and confirm on their own).
    if PASSIVE.contains(&tool) || tool == "delegate" {
        return Verdict::Allow;
    }
    // Connector tools go through the gate too: reads pass, anything that may change something asks.
    if tool.starts_with("mcp_") {
        return connector_verdict(s);
    }
    // Volume and media keys touch no app; only zooming the front window does.
    if matches!(tool, "media" | "set_volume") || (tool == "system" && s.args["op"].as_str() != Some("zoom_window")) {
        return Verdict::Allow;
    }
    // 1. permission and authorization dialogs: only the person answers them.
    let mut procs = vec![&s.ctx.target];
    procs.extend(s.ctx.also_front.as_ref());
    if procs.into_iter().any(system_dialog) {
        return Verdict::Block {
            reason: "A macOS permission or authorization prompt is open. Only you can answer it, so Marsmelo stopped this step.".into(),
            code: CODE_SYSTEM_DIALOG,
        };
    }
    // 2. secure text fields.
    let secure = match tool {
        "press" | "set_text" | "click" => s.node.as_ref(),
        "click_at" => s.at.as_ref(),
        t if KEYBOARD.contains(&t) => s.focused.as_ref(),
        _ => None,
    };
    if secure.is_some_and(secure_element) {
        return Verdict::Block {
            reason: "That is a password field. Marsmelo never touches those: please type it yourself.".into(),
            code: CODE_SECURE_FIELD,
        };
    }
    // The element a step is about must be readable, or the check above proves nothing.
    if s.inspected && matches!(tool, "press" | "set_text" | "click") && s.node.is_none() {
        return Verdict::Block {
            reason: "Marsmelo could not tell what that control is (it might be a password field), so it stopped this step.".into(),
            code: CODE_UNKNOWN_TARGET,
        };
    }
    // Addresses: only web addresses are ever opened.
    if tool == "open_url" {
        if let Err(reason) = open_url_scheme_ok(s.args["url"].as_str().unwrap_or("")) {
            return Verdict::Block { reason, code: CODE_BAD_URL };
        }
    }
    // 3. rules. Where the action lands, and what it names.
    let mut hit: Vec<&Rule> = vec![];
    let host = s.ctx.url.as_deref().and_then(host_of);
    let named = if tool == "bridge" {
        s.args["app"].as_str().and_then(bridge_app)
    } else {
        NAMED_APP.iter().find(|(t, _)| *t == tool).and_then(|(_, k)| s.args[*k].as_str()).map(|n| app_by_name(n, s.args["bundle"].as_str()))
    };
    let acts_in_front = tool != "open_url" && named.is_none();
    if acts_in_front {
        hit.extend(strictest(rules, Some(&s.ctx.target), host.as_deref()));
        // A page shown by an app that is not a browser (or a browser whose address could not be read).
        let by_label = is_browser_proc(&s.ctx.target) && host.is_none();
        hit.extend(title_site_rules(rules, s.ctx.target.window.as_deref(), by_label));
        hit.extend(title_site_rules(rules, s.ctx.also_front.as_ref().and_then(|p| p.window.as_deref()), false));
    }
    // menu_click and friends act in the app the call names, not the one in front.
    if tool == "bridge"
        && s.args["app"].as_str().is_some_and(|a| a.eq_ignore_ascii_case("system_events"))
        && let Some(n) = s.args["args"]["app"].as_str().filter(|n| !n.trim().is_empty())
    {
        hit.extend(strictest(rules, Some(&app_by_name(n, None)), None));
    }
    let mut unknown_page: Option<String> = None;
    if let Some(app) = &named {
        hit.extend(strictest(rules, Some(app), None));
        // JavaScript or navigation in a browser lands on the page that browser shows, which is the
        // target's page only when the target is that browser.
        let browser = is_browser_proc(app);
        if browser && tool == "bridge" {
            let same = s.ctx.target.bundle_id.is_some() && s.ctx.target.bundle_id.as_deref().map(str::to_lowercase) == app.bundle_id.as_deref().map(str::to_lowercase);
            let page = if same { s.ctx.url.as_deref() } else { s.ctx.bridge_url.as_deref() };
            match page.and_then(host_of) {
                Some(h) => hit.extend(strictest(rules, None, Some(&h))),
                None if s.args["action"].as_str() != Some("open_url") => unknown_page = Some(app.name.clone()),
                None => {}
            }
        }
    }
    if tool == "open_url" {
        let url = s.args["url"].as_str().unwrap_or("");
        hit.extend(strictest(rules, None, host_of(url).as_deref()));
    }
    if let Some(u) = s.args["args"]["url"].as_str().filter(|_| tool == "bridge") {
        hit.extend(strictest(rules, None, host_of(u).as_deref()));
    }
    match hit.iter().copied().max_by_key(|r| r.level) {
        Some(r) if r.level == Level::Never => return blocked_by_rule(r),
        _ => {}
    }
    // The page's address could not be read, so no site rule could be checked. Treat every site
    // rule as "ask".
    let has_site_rules = rules.iter().any(|r| r.is_site && r.level >= Level::Ask);
    let blind_target = acts_in_front && has_site_rules && is_browser_proc(&s.ctx.target) && host.is_none();
    let blind = unknown_page.clone().or_else(|| blind_target.then(|| s.ctx.target.name.clone())).filter(|_| has_site_rules);
    // 4. typing, Return and paste where they would run or send something.
    if let Some(v) = keyboard_ask(s) {
        return v;
    }
    // 5. addresses that need a look.
    if tool == "open_url"
        && let Some(reason) = url_ask(s.args["url"].as_str().unwrap_or(""))
    {
        return Verdict::Ask { reason, key: "open_url".into(), once: true };
    }
    // 6. the front app could not even be named.
    if s.inspected && acts_in_front && s.ctx.target.name.is_empty() && !matches!(tool, "scroll" | "wait" | "find_on_screen") {
        return Verdict::Ask { reason: "Marsmelo could not tell which app is in front. Go ahead?".into(), key: "unknown_app".into(), once: true };
    }
    if let Some(b) = blind {
        let once = !approval_covers_run(tool) && matches!(tool, "type_text" | "key" | "set_text" | "bridge");
        return Verdict::Ask {
            reason: format!("Marsmelo could not read the page address in {b}, so it cannot tell if your site rules apply. Allow this task to work there?"),
            key: format!("blind:{b}"),
            once,
        };
    }
    match hit.into_iter().max_by_key(|r| r.level) {
        Some(r) if r.level == Level::Ask => {
            let once = !approval_covers_run(tool);
            Verdict::Ask { reason: format!("{} is set to ask first", display(r)), key: r.key.clone(), once }
        }
        _ => Verdict::Allow,
    }
}

/// What the gate saw when it decided: the app, the page host and the elements. If this is different
/// after the countdown, the thing the person agreed to is no longer the thing under the cursor.
fn fingerprint(s: &Subject) -> String {
    let el = |e: &Option<ElementInfo>| e.as_ref().map(|e| format!("{}/{}/{}", e.role, e.role_description.as_deref().unwrap_or(""), e.label.as_deref().unwrap_or(""))).unwrap_or_default();
    format!(
        "{}|{}|{}|{}|{}|{}",
        s.ctx.target.bundle_id.as_deref().unwrap_or(&s.ctx.target.name).to_lowercase(),
        s.ctx.url.as_deref().and_then(host_of).unwrap_or_default(),
        s.ctx.bridge_url.as_deref().and_then(host_of).unwrap_or_default(),
        el(&s.node),
        el(&s.focused),
        el(&s.at),
    )
}

/// The result of looking at the desktop and deciding: the verdict, and a fingerprint of what was seen.
#[derive(Clone, Debug)]
pub struct Gated {
    pub verdict: Verdict,
    pub seen: String,
}

fn refuse_unchecked() -> Verdict {
    // If the check itself could not run, refuse: a gate that fails open is no gate.
    Verdict::Block { reason: "Marsmelo could not check its rules for this step, so it stopped.".into(), code: CODE_SYSTEM_DIALOG }
}

/// Gather what the gate needs from the desktop and decide. Blocking calls run off the async thread.
pub async fn gate_seen(desktop: &Arc<dyn Desktop>, rules: Vec<Rule>, tool: &str, args: &Value, node_id: Option<u32>) -> Gated {
    let d = desktop.clone();
    let tool = tool.to_string();
    let args = args.clone();
    let res = tokio::task::spawn_blocking(move || {
        let at = (tool == "click_at").then(|| d.info_at(args["x"].as_f64().unwrap_or(0.0), args["y"].as_f64().unwrap_or(0.0))).flatten();
        let mut ctx = d.front_context();
        // A bridge call to a browser that is not the target lands on that browser's page.
        if tool == "bridge"
            && let Some(app) = args["app"].as_str().and_then(bridge_app)
            && is_browser_proc(&app)
        {
            ctx.bridge_url = d.browser_url_of(&app.name, app.bundle_id.as_deref().unwrap_or(""));
        }
        let s = Subject {
            node: node_id.and_then(|i| d.element_info(i)),
            focused: KEYBOARD.contains(&tool.as_str()).then(|| d.focused_info()).flatten(),
            at,
            ctx,
            inspected: d.can_inspect(),
            tool,
            args,
        };
        Gated { verdict: check(&rules, &s), seen: fingerprint(&s) }
    })
    .await;
    res.unwrap_or(Gated { verdict: refuse_unchecked(), seen: String::new() })
}

/// [`gate_seen`] without the fingerprint.
pub async fn gate(desktop: &Arc<dyn Desktop>, rules: Vec<Rule>, tool: &str, args: &Value, node_id: Option<u32>) -> Verdict {
    gate_seen(desktop, rules, tool, args, node_id).await.verdict
}

impl Runtime {
    /// The current rules (seeding the defaults the first time).
    pub fn app_rules(&self) -> Vec<Rule> {
        load(&self.store)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn site(key: &str, level: Level) -> Rule {
        Rule { key: key.into(), is_site: true, level, label: key.into() }
    }
    fn app(key: &str, label: &str, level: Level) -> Rule {
        Rule { key: key.into(), is_site: false, level, label: label.into() }
    }
    fn proc(name: &str, bundle: &str) -> ProcInfo {
        ProcInfo { name: name.into(), bundle_id: (!bundle.is_empty()).then(|| bundle.into()), window: None }
    }
    fn subj(tool: &str, args: Value, ctx: FrontContext) -> Subject {
        Subject { tool: tool.into(), args, ctx, ..Default::default() }
    }
    fn ctx(name: &str, bundle: &str, url: Option<&str>) -> FrontContext {
        FrontContext { target: proc(name, bundle), url: url.map(String::from), ..Default::default() }
    }

    #[test]
    fn hosts_are_parsed_safely() {
        assert_eq!(host_of("https://www.Chase.com:8443/login?x=1").as_deref(), Some("www.chase.com"));
        assert_eq!(host_of("chase.com/login").as_deref(), Some("chase.com"));
        assert_eq!(host_of("https://chase.com@evil.example/").as_deref(), Some("evil.example"));
        assert_eq!(host_of("http://[::1]:3000/x").as_deref(), Some("::1"));
        assert_eq!(host_of("https://chase.com./").as_deref(), Some("chase.com"));
        assert_eq!(host_of(""), None);
    }

    #[test]
    fn domain_patterns_and_wildcards() {
        assert!(host_matches("chase.com", "chase.com"));
        assert!(host_matches("chase.com", "secure.chase.com"));
        assert!(host_matches("chase.com", "WWW.CHASE.COM"));
        assert!(!host_matches("chase.com", "notchase.com"));
        assert!(!host_matches("chase.com", "chase.com.evil.example"));
        assert!(host_matches("*.chase.com", "secure.chase.com"));
        assert!(!host_matches("*.chase.com", "chase.com"));
        assert!(host_matches("bank.*", "bank.example"));
        assert!(host_matches("*bank*", "mybank.co.uk"));
        assert!(!host_matches("bank.*", "mybank.example"));
        assert!(!host_matches("", "x.com"));
    }

    #[test]
    fn rules_match_apps_by_bundle_and_by_name() {
        let r = app("com.apple.Terminal", "Terminal", Level::Ask);
        assert!(app_matches(&r, &proc("Whatever", "com.apple.terminal")));
        assert!(app_matches(&r, &proc("Terminal", "")));
        assert!(!app_matches(&r, &proc("Safari", "com.apple.Safari")));
        assert!(!app_matches(&site("terminal", Level::Ask), &proc("Terminal", "")));
    }

    #[test]
    fn never_beats_ask_beats_allowed() {
        let rules = vec![
            app("com.apple.Safari", "Safari", Level::Allowed),
            site("chase.com", Level::Ask),
            site("*.chase.com", Level::Never),
        ];
        let c = |u: &str| ctx("Safari", "com.apple.Safari", Some(u));
        assert_eq!(evaluate(&rules, &c("https://example.com")), Level::Allowed);
        assert_eq!(evaluate(&rules, &c("https://chase.com/")), Level::Ask);
        assert_eq!(evaluate(&rules, &c("https://secure.chase.com/")), Level::Never);
        assert_eq!(evaluate(&[], &c("https://chase.com/")), Level::Allowed);
    }

    #[test]
    fn check_asks_and_blocks_by_app_and_site() {
        let rules = vec![app("com.apple.Terminal", "Terminal", Level::Ask), app("com.bitwarden.desktop", "Bitwarden", Level::Never), site("paypal.com", Level::Ask)];
        let v = check(&rules, &subj("press", json!({"id": 1}), ctx("Terminal", "com.apple.Terminal", None)));
        assert!(matches!(v, Verdict::Ask { ref key, .. } if key == "com.apple.Terminal"), "{v:?}");
        let v = check(&rules, &subj("type_text", json!({"text": "x"}), ctx("Bitwarden", "com.bitwarden.desktop", None)));
        assert!(matches!(v, Verdict::Block { code: CODE_RULE_NEVER, .. }), "{v:?}");
        let v = check(&rules, &subj("press", json!({}), ctx("Google Chrome", "com.google.Chrome", Some("https://www.paypal.com/signin"))));
        assert!(matches!(v, Verdict::Ask { .. }));
        assert_eq!(check(&rules, &subj("press", json!({}), ctx("Mail", "com.apple.mail", None))), Verdict::Allow);
        // Passive tools never trip a rule.
        assert_eq!(check(&rules, &subj("say", json!({}), ctx("Bitwarden", "com.bitwarden.desktop", None))), Verdict::Allow);
    }

    #[test]
    fn open_app_and_open_url_check_what_they_name_not_what_is_in_front() {
        let rules = vec![app("com.apple.Terminal", "Terminal", Level::Never), site("chase.com", Level::Never)];
        let front = ctx("Mail", "com.apple.mail", None);
        assert!(matches!(check(&rules, &subj("open_app", json!({"name": "terminal"}), front.clone())), Verdict::Block { .. }));
        assert!(matches!(check(&rules, &subj("open_app", json!({"name": "com.apple.Terminal"}), front.clone())), Verdict::Block { .. }));
        assert_eq!(check(&rules, &subj("open_app", json!({"name": "Notes"}), front.clone())), Verdict::Allow);
        assert!(matches!(check(&rules, &subj("open_url", json!({"url": "chase.com/login"}), front.clone())), Verdict::Block { .. }));
        assert_eq!(check(&rules, &subj("open_url", json!({"url": "https://example.com"}), front.clone())), Verdict::Allow);
        // A never-app in front does not block opening something else.
        let in_terminal = ctx("Terminal", "com.apple.Terminal", None);
        assert_eq!(check(&rules, &subj("open_app", json!({"name": "Notes"}), in_terminal)), Verdict::Allow);
    }

    #[test]
    fn bridge_in_a_browser_also_checks_the_page_in_front() {
        let rules = vec![site("chase.com", Level::Never)];
        let c = ctx("Safari", "com.apple.Safari", Some("https://chase.com/accounts"));
        let v = check(&rules, &subj("bridge", json!({"app": "safari", "action": "run_js"}), c));
        assert!(matches!(v, Verdict::Block { code: CODE_RULE_NEVER, .. }), "{v:?}");
        let other = ctx("Safari", "com.apple.Safari", Some("https://example.com"));
        assert_eq!(check(&rules, &subj("bridge", json!({"app": "safari", "action": "run_js"}), other)), Verdict::Allow);
        // A bridge to Notes is not about the browser in front.
        let c = ctx("Safari", "com.apple.Safari", Some("https://chase.com/accounts"));
        assert_eq!(check(&rules, &subj("bridge", json!({"app": "notes", "action": "create"}), c)), Verdict::Allow);
    }

    fn el(role: &str, sub: Option<&str>, rd: Option<&str>, label: Option<&str>) -> ElementInfo {
        ElementInfo { role: role.into(), subrole: sub.map(Into::into), role_description: rd.map(Into::into), label: label.map(Into::into) }
    }

    #[test]
    fn bridge_ids_map_to_real_apps_and_system_events_acts_in_front() {
        let rules = vec![app("com.apple.mail", "Mail", Level::Never), app("com.google.Chrome", "Google Chrome", Level::Ask), app("com.apple.Terminal", "Terminal", Level::Ask)];
        let front = ctx("Finder", "com.apple.finder", None);
        assert!(matches!(check(&rules, &subj("bridge", json!({"app": "mail", "action": "compose"}), front.clone())), Verdict::Block { .. }));
        assert!(matches!(check(&rules, &subj("bridge", json!({"app": "chrome", "action": "get_title"}), front.clone())), Verdict::Ask { .. }));
        assert_eq!(check(&rules, &subj("bridge", json!({"app": "notes", "action": "create"}), front)), Verdict::Allow);
        let term = ctx("Terminal", "com.apple.Terminal", None);
        assert!(matches!(check(&rules, &subj("bridge", json!({"app": "system_events", "action": "menu_click"}), term)), Verdict::Ask { .. }));
        let site = vec![site("chase.com", Level::Never)];
        let v = check(&site, &subj("bridge", json!({"app": "safari", "action": "open_url", "args": {"url": "https://chase.com"}}), ctx("Finder", "com.apple.finder", None)));
        assert!(matches!(v, Verdict::Block { .. }), "{v:?}");
    }

    #[test]
    fn secure_fields_are_found_by_role_subrole_description_and_label() {
        assert!(secure_element(&el("AXSecureTextField", None, None, None)));
        assert!(secure_element(&el("AXTextField", Some("AXSecureTextField"), None, None)));
        assert!(secure_element(&el("AXTextField", None, Some("Password text field"), None)));
        assert!(secure_element(&el("AXTextField", None, None, Some("Enter your Password"))));
        assert!(!secure_element(&el("AXTextField", None, Some("text field"), Some("Subject"))));
        assert!(!secure_element(&el("AXButton", None, None, Some("Forgot password?"))));
        assert!(!secure_element(&el("AXStaticText", None, None, Some("Password"))));
    }

    #[test]
    fn secure_fields_are_blocked_even_when_the_rule_says_allowed() {
        let rules = vec![app("com.apple.mail", "Mail", Level::Allowed)];
        let mut s = subj("set_text", json!({"id": 3, "text": "hunter2"}), ctx("Mail", "com.apple.mail", None));
        s.node = Some(el("AXSecureTextField", None, None, Some("Password")));
        assert!(matches!(check(&rules, &s), Verdict::Block { code: CODE_SECURE_FIELD, .. }));
        // type_text goes to the focused field.
        let mut t = subj("type_text", json!({"text": "hunter2"}), ctx("Mail", "com.apple.mail", None));
        t.focused = Some(el("AXTextField", Some("AXSecureTextField"), None, None));
        assert!(matches!(check(&rules, &t), Verdict::Block { code: CODE_SECURE_FIELD, .. }));
        let mut k = subj("key", json!({"combo": "return"}), ctx("Mail", "com.apple.mail", None));
        k.focused = Some(el("AXTextField", None, Some("password field"), None));
        assert!(matches!(check(&rules, &k), Verdict::Block { .. }));
        // A raw click on a password field.
        let mut c = subj("click_at", json!({"x": 1, "y": 2}), ctx("Mail", "com.apple.mail", None));
        c.at = Some(el("AXSecureTextField", None, None, None));
        assert!(matches!(check(&rules, &c), Verdict::Block { .. }));
        // An ordinary field is fine.
        t.focused = Some(el("AXTextField", None, Some("text field"), Some("To")));
        assert_eq!(check(&rules, &t), Verdict::Allow);
    }

    #[test]
    fn permission_dialogs_are_blocked_by_process_bundle_and_title() {
        for (name, bundle, window) in [
            ("SecurityAgent", "", None),
            ("UserNotificationCenter", "", None),
            ("Anything", "com.apple.SecurityAgent", None),
            ("System Settings", "", Some("“Marsmelo” wants to access your contacts")),
            ("Foo", "", Some("Foo would like to control this computer using accessibility features")),
        ] {
            let p = ProcInfo { name: name.into(), bundle_id: (!bundle.is_empty()).then(|| bundle.into()), window: window.map(Into::into) };
            let c = FrontContext { target: p, ..Default::default() };
            let v = check(&[], &subj("press", json!({"id": 1}), c));
            assert!(matches!(v, Verdict::Block { code: CODE_SYSTEM_DIALOG, .. }), "{name}: {v:?}");
        }
        // The dialog can be in front while Marsmelo works in another app.
        let c = FrontContext { target: proc("Mail", "com.apple.mail"), also_front: Some(proc("SecurityAgent", "")), url: None, bridge_url: None };
        assert!(matches!(check(&[], &subj("key", json!({"combo": "return"}), c)), Verdict::Block { code: CODE_SYSTEM_DIALOG, .. }));
        assert!(!system_dialog(&proc("Mail", "com.apple.mail")));
        assert!(!system_dialog(&ProcInfo { name: "Notes".into(), bundle_id: None, window: Some("Shopping list".into()) }));
    }

    #[test]
    fn defaults_cover_banks_and_sensitive_apps_as_ask() {
        let rules: Vec<Rule> = defaults().into_iter().map(|(key, kind, level, label)| Rule { key, is_site: kind == "site", level: Level::parse(&level), label }).collect();
        assert!(rules.iter().all(|r| r.level == Level::Ask));
        for (name, bundle, url) in [
            ("1Password", "com.1password.1password", None),
            ("Bitwarden", "com.bitwarden.desktop", None),
            ("Keychain Access", "com.apple.keychainaccess", None),
            ("System Settings", "com.apple.systempreferences", None),
            ("Terminal", "com.apple.Terminal", None),
            ("iTerm2", "com.googlecode.iterm2", None),
            ("Safari", "com.apple.Safari", Some("https://secure.chase.com/web/auth")),
            ("Google Chrome", "com.google.Chrome", Some("https://www.paypal.com/")),
        ] {
            assert_eq!(evaluate(&rules, &ctx(name, bundle, url)), Level::Ask, "{name} {url:?}");
        }
        assert_eq!(evaluate(&rules, &ctx("Safari", "com.apple.Safari", Some("https://example.com"))), Level::Allowed);
    }

    #[test]
    fn the_store_is_seeded_once_and_reset_restores_defaults() {
        let store = Store::open_in_memory().unwrap();
        let first = load(&store);
        assert!(first.len() > 20);
        store.upsert_app_rule("com.apple.Terminal", "app", "never", "Terminal").unwrap();
        store.delete_app_rule("chase.com").unwrap();
        let again = load(&store);
        assert!(again.iter().any(|r| r.key == "com.apple.Terminal" && r.level == Level::Never));
        assert!(!again.iter().any(|r| r.key == "chase.com"), "a deleted default stays deleted");
        reset(&store).unwrap();
        let back = load(&store);
        assert!(back.iter().any(|r| r.key == "chase.com"));
        assert!(back.iter().any(|r| r.key == "com.apple.Terminal" && r.level == Level::Ask));
    }
}
