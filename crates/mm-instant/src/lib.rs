//! mm-instant: requests that run locally in about a millisecond, with no model.
//!
//! [`parse`] turns a spoken or typed request ("hey marsmelo, open spotify",
//! "scroll down a little", "new tab", "go to youtube.com") into a list of
//! concrete [`Action`]s plus a short label and a spoken reply. Anything it is
//! not sure about returns `None`, and the request goes to the model instead.
//!
//! * The fixed commands live in one data-driven table: see [`table`].
//! * Commands with a value (apps, sites, text to type, key combinations, tab
//!   numbers, volume levels, scroll amounts, searches) live in `dynamic`.
//! * Installed apps are indexed and fuzzy-matched by [`apps::AppIndex`].
//!
//! The crate never touches the Mac: carrying the actions out (through the
//! normal safety checks) is up to mm-core.

pub mod apps;
mod dynamic;
pub mod sites;
pub mod steps;
pub mod table;
pub mod text;
pub mod types;

use apps::AppIndex;
use text::{Tok, key_of_toks, strip_fillers, tokenize};
pub use types::{Action, Instant, Media};

/// What the parser may look at besides the text.
pub struct Ctx<'a> {
    pub apps: &'a AppIndex,
    /// The last instant command that ran, for "again" and "a little more".
    pub last: Option<&'a Instant>,
}

pub(crate) fn short(s: &str, n: usize) -> String {
    if s.chars().count() <= n { s.to_string() } else { format!("{}…", s.chars().take(n).collect::<String>()) }
}

/// Try to handle a request locally. `None` means "ask the model".
pub fn parse(text: &str, ctx: &Ctx) -> Option<Instant> {
    let toks = strip_fillers(tokenize(text));
    if toks.is_empty() || toks.len() > 80 {
        return None;
    }
    if let Some(i) = parse_tokens(&toks, ctx) {
        return Some(i);
    }
    chain(&toks, ctx)
}

fn from_cmd(cmd: &table::Cmd, ctx: &Ctx) -> Option<Instant> {
    let actions: Vec<Action> = cmd
        .steps
        .iter()
        .map(|s| match s {
            table::Step::Key(k) => Some(Action::key(k)),
            table::Step::Scroll(dx, dy) => Some(Action::Scroll { dx: *dx, dy: *dy }),
            table::Step::Media(m) => Some(Action::Media { key: *m }),
            table::Step::Sys(op) => Some(Action::System { op: (*op).into() }),
            table::Step::Volume(v) => Some(Action::SetVolume { level: *v }),
            table::Step::App(name) => {
                let app = ctx.apps.find(name);
                Some(Action::OpenApp {
                    name: app.map(|a| a.name.clone()).unwrap_or_else(|| (*name).into()),
                    bundle: app.and_then(|a| a.bundle_id.clone()),
                })
            }
        })
        .collect::<Option<_>>()?;
    let reply = if cmd.reply.is_empty() { format!("{}.", cmd.label) } else { cmd.reply.to_string() };
    Some(Instant { id: cmd.id.into(), label: cmd.label.into(), reply, actions, risk: cmd.risk.map(String::from), repeatable: cmd.repeatable })
}

fn repeat(key: &str, ctx: &Ctx) -> Option<Instant> {
    const AGAIN: &[&str] = &["again", "repeat", "repeat last", "repeat command", "do again", "one more time", "once more", "same again", "go again", "and again", "one more"];
    const MORE: &[&str] = &["more", "even more", "keep going", "do more", "some more", "more please", "and more", "continue"];
    const LITTLE: &[&str] = &["little more", "little again", "slightly more", "little bit more", "just little more", "little further"];
    let last = ctx.last?;
    let (halve, need_repeatable) = if AGAIN.contains(&key) {
        (false, false)
    } else if MORE.contains(&key) {
        (false, true)
    } else if LITTLE.contains(&key) {
        (true, true)
    } else {
        return None;
    };
    if need_repeatable && !last.repeatable {
        return None;
    }
    let mut i = last.clone();
    if halve {
        i.actions = i.actions.iter().map(Action::halved).collect();
    }
    i.id = format!("again:{}", last.id.trim_start_matches("again:"));
    Some(i)
}

fn parse_tokens(toks: &[Tok], ctx: &Ctx) -> Option<Instant> {
    let key = key_of_toks(toks);
    if key.is_empty() {
        return None;
    }
    if let Some(i) = repeat(&key, ctx) {
        return Some(i);
    }
    let t = table::table();
    if let Some(cmd) = t.exact(&key) {
        return from_cmd(cmd, ctx);
    }
    // Commands with a value, most specific first.
    dynamic::type_text(toks)
        .or_else(|| dynamic::press(toks))
        .or_else(|| dynamic::tab_number(toks))
        .or_else(|| dynamic::set_volume(toks))
        .or_else(|| dynamic::scroll(toks))
        .or_else(|| dynamic::search(toks))
        .or_else(|| dynamic::quit_app(toks, ctx))
        .or_else(|| dynamic::hide_app(toks, ctx))
        .or_else(|| dynamic::open_target(toks, ctx))
        .or_else(|| if key.len() <= 40 { t.fuzzy(&key).and_then(|c| from_cmd(c, ctx)) } else { None })
}

/// "open safari and go to youtube.com", "copy and paste": every part must be
/// an instant command, otherwise the whole request goes to the model.
fn chain(toks: &[Tok], ctx: &Ctx) -> Option<Instant> {
    let mut parts: Vec<Vec<Tok>> = vec![vec![]];
    for (i, t) in toks.iter().enumerate() {
        let boundary = matches!(t.low.as_str(), "and" | "then" | "also") && i > 0 && i + 1 < toks.len();
        if boundary {
            parts.push(vec![]);
            continue;
        }
        parts.last_mut()?.push(t.clone());
        if t.comma && i + 1 < toks.len() {
            parts.push(vec![]);
        }
    }
    let parts: Vec<Vec<Tok>> = parts.into_iter().map(strip_fillers).filter(|p| !p.is_empty()).collect();
    if parts.len() < 2 || parts.len() > 4 {
        return None;
    }
    let mut got: Vec<Instant> = vec![];
    for p in &parts {
        got.push(parse_tokens(p, ctx)?);
    }
    // "open Safari" + "go to youtube.com" -> one step that opens the page in Safari
    let mut merged: Vec<Instant> = vec![];
    for g in got {
        if let (Some(prev), [Action::OpenUrl { url, app: None }]) = (merged.last_mut(), g.actions.as_slice())
            && let [Action::OpenApp { name, .. }] = prev.actions.as_slice()
            && dynamic::is_browser(name)
        {
            let name = name.clone();
            let host = url.split("://").nth(1).unwrap_or(url).trim_start_matches("www.").trim_end_matches('/').to_string();
            prev.id = "open_url".into();
            prev.label = format!("Opening {host} in {name}");
            prev.reply = format!("{}.", prev.label);
            prev.actions = vec![Action::OpenUrl { url: url.clone(), app: Some(name) }];
            continue;
        }
        merged.push(g);
    }
    if merged.len() == 1 {
        return merged.pop();
    }
    let label = merged
        .iter()
        .enumerate()
        .map(|(i, m)| if i == 0 { m.label.clone() } else { lower_first(&m.label) })
        .collect::<Vec<_>>()
        .join(", then ");
    let risk = merged.iter().find_map(|m| m.risk.clone());
    Some(Instant {
        id: "chain".into(),
        reply: format!("{label}."),
        label,
        actions: merged.iter().flat_map(|m| m.actions.clone()).collect(),
        risk,
        repeatable: merged.iter().all(|m| m.repeatable),
    })
}

fn lower_first(s: &str) -> String {
    let mut c = s.chars();
    match (c.next(), c.next()) {
        (Some(a), Some(b)) if a.is_uppercase() && b.is_lowercase() => a.to_lowercase().collect::<String>() + &s[a.len_utf8()..],
        _ => s.to_string(),
    }
}
