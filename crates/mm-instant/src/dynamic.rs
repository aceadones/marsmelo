//! Commands that carry a value: app and site names, text to type, a key
//! combination, a tab number, a volume level, a scroll amount, a search.

use crate::apps::Score;
use crate::sites;
use crate::text::{Tok, number};
use crate::types::{Action, Instant};
use crate::{Ctx, short};

fn inst(id: &str, label: String, actions: Vec<Action>) -> Instant {
    let reply = format!("{label}.");
    Instant { id: id.into(), label, reply, actions, risk: None, repeatable: false }
}

fn lows(toks: &[Tok]) -> Vec<&str> {
    toks.iter().map(|t| t.low.as_str()).collect()
}

fn starts_with(l: &[&str], pat: &[&str]) -> bool {
    l.len() >= pat.len() && l[..pat.len()] == *pat
}

/// Verbs that begin another step after "and" or "then".
const NEXT_STEP: &[&str] = &["press", "hit", "click", "tap", "send", "submit", "select", "choose", "open", "save", "go", "play", "copy", "paste", "reply", "tell", "close", "scroll", "add", "buy", "download", "delete", "read", "show"];

/// "... and open the first result": more than one step, so not only a search or only typing.
fn has_next_step(l: &[&str]) -> bool {
    l.windows(2).skip(1).any(|w| matches!(w[0], "and" | "then") && (NEXT_STEP.contains(&w[1]) || w[1] == "then"))
}

/// Words after "type" that describe the text instead of being it: "my email", "a reply to Sam",
/// "hello in the search box".
fn describes_text(l: &[&str]) -> bool {
    const MINE: &[&str] = &["name", "email", "address", "phone", "number", "password", "passcode", "pin", "birthday", "username"];
    const PIECE: &[&str] = &["message", "reply", "response", "email", "mail", "note", "summary", "list", "answer", "comment", "paragraph", "essay", "poem", "letter", "caption"];
    const PLACE: &[&str] = &["box", "field", "bar", "document", "doc", "chat", "note", "window", "editor", "cell", "form", "terminal", "page", "app", "message", "input", "file"];
    match l {
        ["my", rest @ ..] if rest.len() <= 3 && rest.iter().any(|w| MINE.contains(w)) => return true,
        ["a" | "an" | "the", rest @ ..] if rest.iter().take(3).any(|w| PIECE.contains(w)) => return true,
        _ => {}
    }
    let place = l.iter().rposition(|w| matches!(*w, "in" | "into" | "inside"));
    place.is_some_and(|p| p > 0 && matches!(l.get(p + 1), Some(&"the" | &"this" | &"that" | &"my")) && l.last().is_some_and(|w| PLACE.contains(w)))
}

// ------------------------------------------------------------------ type

pub fn type_text(toks: &[Tok]) -> Option<Instant> {
    if toks.first()?.low != "type" || toks.len() < 2 {
        return None;
    }
    let mut from = 1;
    if matches!(toks[1].low.as_str(), "out" | "in" | "this") && toks.len() > 2 {
        from = 2;
    }
    let mut end = toks.len();
    let mut enter = false;
    // "... and press enter"
    if end >= from + 4 {
        let l = lows(&toks[end - 3..end]);
        if matches!(l[0], "and" | "then") && matches!(l[1], "press" | "hit") && matches!(l[2], "enter" | "return") {
            end -= 3;
            enter = true;
        }
    }
    let text = toks[from..end].iter().map(|t| t.orig.as_str()).collect::<Vec<_>>().join(" ");
    let quoted = text.starts_with(['"', '“']) && text.ends_with(['"', '”']);
    let l = lows(&toks[from..end]);
    if !quoted && (has_next_step(&l) || describes_text(&l)) {
        return None;
    }
    let text = text.trim().trim_matches(['"', '“', '”']).to_string();
    if text.is_empty() || text.chars().count() > 400 {
        return None;
    }
    let mut actions = vec![Action::Type { text: text.clone() }];
    if enter {
        actions.push(Action::key("return"));
    }
    let mut i = inst("type", format!("Typing \"{}\"", short(&text, 30)), actions);
    i.reply = "Typed.".into();
    Some(i)
}

// ------------------------------------------------------------------ press

fn modifier(w: &str) -> Option<u8> {
    Some(match w {
        "ctrl" | "control" | "⌃" => 0,
        "alt" | "option" | "opt" | "⌥" => 1,
        "shift" | "⇧" => 2,
        "cmd" | "command" | "⌘" | "meta" | "super" => 3,
        "fn" | "function" => 4,
        _ => return None,
    })
}

fn key_name(words: &[String]) -> Option<(&'static str, usize)> {
    const SINGLE: &[(&str, &str)] = &[
        ("return", "return"), ("enter", "return"), ("tab", "tab"), ("space", "space"), ("spacebar", "space"),
        ("delete", "delete"), ("backspace", "delete"), ("escape", "escape"), ("esc", "escape"),
        ("up", "up"), ("down", "down"), ("left", "left"), ("right", "right"), ("home", "home"), ("end", "end"),
        ("pageup", "pageup"), ("pagedown", "pagedown"), ("comma", ","), ("period", "."), ("dot", "."),
        ("slash", "/"), ("minus", "-"), ("dash", "-"), ("equals", "="), ("equal", "="), ("backtick", "`"),
        ("grave", "`"), ("semicolon", ";"), ("quote", "'"), ("backslash", "\\"),
    ];
    let w0 = words.first()?.as_str();
    let w1 = words.get(1).map(String::as_str);
    match (w0, w1) {
        ("page", Some("up")) => return Some(("pageup", 2)),
        ("page", Some("down")) => return Some(("pagedown", 2)),
        ("forward", Some("delete")) => return Some(("forwarddelete", 2)),
        ("left", Some("bracket")) => return Some(("[", 2)),
        ("right", Some("bracket")) => return Some(("]", 2)),
        ("arrow", Some("up")) => return Some(("up", 2)),
        ("arrow", Some("down")) => return Some(("down", 2)),
        ("arrow", Some("left")) => return Some(("left", 2)),
        ("arrow", Some("right")) => return Some(("right", 2)),
        ("up" | "down" | "left" | "right", Some("arrow")) => {
            let k = SINGLE.iter().find(|(n, _)| *n == w0)?.1;
            return Some((k, 2));
        }
        _ => {}
    }
    if let Some((_, k)) = SINGLE.iter().find(|(n, _)| *n == w0) {
        return Some((k, 1));
    }
    // f1..f12
    if let Some(n) = w0.strip_prefix('f').and_then(|n| n.parse::<u32>().ok())
        && (1..=12).contains(&n)
    {
        const F: [&str; 12] = ["f1", "f2", "f3", "f4", "f5", "f6", "f7", "f8", "f9", "f10", "f11", "f12"];
        return Some((F[n as usize - 1], 1));
    }
    // single letters and digits
    const CHARS: &str = "abcdefghijklmnopqrstuvwxyz0123456789[]";
    if w0.chars().count() == 1 {
        let i = CHARS.find(w0)?;
        return Some((&CHARS[i..i + 1], 1));
    }
    None
}

/// "cmd+shift+t", "command shift t", "control tab", "page down" -> "shift+cmd+t".
pub fn parse_combo(words: &[&str]) -> Option<String> {
    let flat: Vec<String> = words
        .iter()
        .flat_map(|w| w.split('+').map(str::to_string).collect::<Vec<_>>())
        .filter(|w| !w.is_empty() && !matches!(w.as_str(), "the" | "key" | "keys" | "button" | "and" | "plus" | "then" | "a"))
        .collect();
    let mut mods = [false; 5];
    let mut key: Option<&'static str> = None;
    let mut i = 0;
    while i < flat.len() {
        if let Some(m) = modifier(&flat[i]) {
            mods[m as usize] = true;
            i += 1;
            continue;
        }
        if key.is_some() {
            return None;
        }
        let (k, n) = key_name(&flat[i..])?;
        key = Some(k);
        i += n;
    }
    let key = key?;
    const NAMES: [&str; 5] = ["ctrl", "alt", "shift", "cmd", "fn"];
    let mut out: Vec<&str> = (0..5).filter(|i| mods[*i]).map(|i| NAMES[i]).collect();
    out.push(key);
    Some(out.join("+"))
}

pub fn press(toks: &[Tok]) -> Option<Instant> {
    if !matches!(toks.first()?.low.as_str(), "press" | "hit" | "push" | "tap" | "do") || toks.len() < 2 {
        return None;
    }
    // "do" only as "do cmd+t"
    let rest = &toks[1..];
    let words: Vec<&str> = rest.iter().map(|t| t.low.as_str()).collect();
    let combo = parse_combo(&words)?;
    Some(inst("press", format!("Pressing {combo}"), vec![Action::key(&combo)]))
}

// ------------------------------------------------------------------ tabs

pub fn tab_number(toks: &[Tok]) -> Option<Instant> {
    let mut l = lows(toks);
    for v in [&["go", "to"][..], &["switch", "to"], &["jump", "to"], &["move", "to"], &["open"], &["show"], &["select"], &["focus"], &["go"]] {
        if starts_with(&l, v) {
            l.drain(..v.len());
            break;
        }
    }
    l.retain(|w| !matches!(*w, "the" | "a" | "number" | "no" | "#"));
    let n = match l.as_slice() {
        ["tab", n] => number(n.trim_start_matches('#'))?,
        [n, "tab"] => number(n)?,
        _ => return None,
    };
    if !(1..=9).contains(&n) {
        return None;
    }
    let combo = format!("cmd+{n}");
    let label = if n == 9 { "Going to the last tab".to_string() } else { format!("Going to tab {n}") };
    Some(inst("go_tab", label, vec![Action::key(&combo)]))
}

// ------------------------------------------------------------------ volume

pub fn set_volume(toks: &[Tok]) -> Option<Instant> {
    let l: Vec<&str> = lows(toks).into_iter().filter(|w| !matches!(*w, "the" | "a" | "to" | "at" | "of" | "set" | "turn" | "change" | "put" | "make" | "it" | "percent" | "level" | "up" | "down" | "volume" | "sound")).collect();
    let had_volume = toks.iter().any(|t| t.low == "volume");
    if !had_volume || l.len() != 1 {
        return None;
    }
    // "turn volume up 20" is not a level.
    if toks.iter().any(|t| matches!(t.low.as_str(), "up" | "down")) {
        return None;
    }
    let n = number(l[0].trim_end_matches('%'))?;
    if n > 100 {
        return None;
    }
    let mut i = inst("set_volume", format!("Volume to {n}%"), vec![Action::SetVolume { level: n as u8 }]);
    i.reply = format!("Volume set to {n} percent.");
    Some(i)
}

// ------------------------------------------------------------------ scroll

pub fn scroll(toks: &[Tok]) -> Option<Instant> {
    let l = lows(toks);
    if l.first() != Some(&"scroll") {
        return None;
    }
    let (mut dir, mut notches, mut pages) = (None::<&str>, None::<i32>, false);
    for w in &l[1..] {
        match *w {
            "down" | "up" | "left" | "right" => dir = Some(w),
            "little" | "bit" | "slightly" | "tiny" | "abit" => notches = Some(2),
            "lot" | "far" | "way" | "much" | "fast" | "huge" => notches = Some(15),
            "page" | "pages" | "screen" | "screens" => pages = true,
            "the" | "a" | "an" | "by" | "times" | "time" | "notches" | "some" | "more" | "just" | "slowly" | "quickly" | "again" | "of" | "to" => {}
            w => match number(w) {
                Some(n) if n <= 30 => notches = Some(n as i32),
                _ => return None,
            },
        }
    }
    if dir.is_none() && notches.is_none() && !pages {
        return None;
    }
    let dir = dir.unwrap_or("down");
    if pages {
        let n = notches.unwrap_or(1).clamp(1, 5);
        let key = if dir == "up" { "pageup" } else { "pagedown" };
        let mut i = inst("scroll_pages", format!("Scrolling {dir}"), (0..n).map(|_| Action::key(key)).collect());
        i.repeatable = true;
        return Some(i);
    }
    let amount = notches.unwrap_or(5) * 80;
    let a = match dir {
        "up" => Action::Scroll { dx: 0, dy: amount },
        "left" => Action::Scroll { dx: amount, dy: 0 },
        "right" => Action::Scroll { dx: -amount, dy: 0 },
        _ => Action::Scroll { dx: 0, dy: -amount },
    };
    let mut i = inst("scroll", format!("Scrolling {dir}"), vec![a]);
    i.repeatable = true;
    Some(i)
}

// ------------------------------------------------------------------ search

pub fn search(toks: &[Tok]) -> Option<Instant> {
    let l = lows(toks);
    if has_next_step(&l) {
        return None;
    }
    let join = |a: usize, b: usize| toks[a..b].iter().map(|t| t.orig.as_str()).collect::<Vec<_>>().join(" ");
    let engine_of = |name: &str| sites::SEARCH.iter().find(|(names, _)| names.contains(&name)).map(|(n, u)| (n[0], *u));
    let (engine, q): ((&str, &str), String);
    if l.first() == Some(&"google") && l.len() >= 2 && l[1] != "chrome" && l[1] != "search" && l[1] != "maps" && l[1] != "mail" && l[1] != "docs" && l[1] != "drive" {
        engine = engine_of("google")?;
        q = join(1, toks.len());
    } else if matches!(l.first(), Some(&"search" | &"look" | &"lookup" | &"find")) {
        let mut i = if l[0] == "look" && l.get(1) == Some(&"up") { 2 } else { 1 };
        if l[0] == "find" && l.get(1) != Some(&"on") {
            return None;
        }
        if l[0] == "find" {
            i = 2;
        }
        // "search <engine> for X" / "search the web for X"
        let rest: Vec<&str> = l[i..].to_vec();
        let mut found = None;
        for len in [2usize, 1] {
            if rest.len() > len + 1 && rest[len] == "for" {
                let name = rest[..len].join(" ");
                if let Some(e) = engine_of(&name) {
                    found = Some((e, join(i + len + 1, toks.len())));
                    break;
                }
            }
        }
        // "search for X on <engine>" / "look up X on google"
        if found.is_none() {
            let body_start = if rest.first() == Some(&"for") { i + 1 } else { i };
            for len in [2usize, 1] {
                if l.len() > body_start + len + 1 && l[l.len() - len - 1] == "on" {
                    let name = l[l.len() - len..].join(" ");
                    if let Some(e) = engine_of(&name) {
                        found = Some((e, join(body_start, toks.len() - len - 1)));
                        break;
                    }
                }
            }
        }
        let (e, query) = found?;
        engine = e;
        q = query;
    } else {
        return None;
    }
    let q = q.trim().trim_matches(['"', '“', '”']).to_string();
    if q.is_empty() || q.split_whitespace().count() > 30 {
        return None;
    }
    let url = format!("{}{}", engine.1, sites::encode(&q));
    let label = format!("Searching {} for {}", cap(engine.0), short(&q, 40));
    Some(inst("search", label, vec![Action::OpenUrl { url, app: None }]))
}

fn cap(s: &str) -> String {
    match s {
        "the web" | "web" | "the internet" | "internet" | "online" => "the web".into(),
        other => {
            let mut c = other.chars();
            c.next().map(|f| f.to_uppercase().collect::<String>() + c.as_str()).unwrap_or_default()
        }
    }
}

// ------------------------------------------------------------------ apps and sites

const OPEN_VERBS: &[&[&str]] = &[
    &["open"], &["launch"], &["start"], &["run"], &["fire", "up"], &["bring", "up"], &["pull", "up"],
    &["switch", "over", "to"], &["switch", "to"], &["go", "to"], &["goto"], &["jump", "to"], &["take", "me", "to"],
    &["navigate", "to"], &["visit"], &["load"], &["activate"], &["focus"], &["get", "me", "to"], &["head", "to"],
];

const BROWSERS: &[&str] = &["safari", "google chrome", "chrome", "firefox", "brave browser", "brave", "arc", "microsoft edge", "edge", "opera", "vivaldi", "orion", "duckduckgo"];

pub fn is_browser(name: &str) -> bool {
    let n = crate::apps::norm_name(name);
    BROWSERS.contains(&n.as_str())
}

/// Words that may trail an app or site name without being part of it.
fn trim_target(mut l: Vec<String>) -> (Vec<String>, bool) {
    let mut web = false;
    while let Some(first) = l.first() {
        if matches!(first.as_str(), "the" | "a" | "an" | "my" | "app" | "application" | "up") {
            l.remove(0);
        } else {
            break;
        }
    }
    while let Some(last) = l.last() {
        match last.as_str() {
            "app" | "application" | "please" | "again" => {
                l.pop();
            }
            "website" | "site" | "page" | "web" | "homepage" | "online" => {
                web = true;
                l.pop();
            }
            _ => break,
        }
    }
    (l, web)
}

/// "youtube", "youtube.com" or "youtube dot com" as a URL.
fn url_for(target: &[Tok], words: &[String]) -> Option<String> {
    // a single raw word keeps its case and path ("github.com/Foo/bar")
    if words.len() == 1 {
        let raw = target.iter().find(|t| t.low == words[0]).map(|t| t.orig.trim_matches(['"', ',', '!', '?', '“', '”']).to_string())?;
        return sites::to_url(&raw);
    }
    if words.iter().any(|w| w == "dot") {
        return sites::to_url(&words.join(" "));
    }
    None
}

fn site_label(url: &str) -> String {
    url.split("://").nth(1).unwrap_or(url).trim_start_matches("www.").trim_end_matches('/').split('/').next().unwrap_or(url).to_string()
}

pub fn open_target(toks: &[Tok], ctx: &Ctx) -> Option<Instant> {
    let l = lows(toks);
    let verb = OPEN_VERBS.iter().find(|v| starts_with(&l, v))?;
    let switch = verb[0] == "switch" || verb[0] == "focus" || verb[0] == "activate";
    let rest = &toks[verb.len()..];
    if rest.is_empty() || rest.len() > 8 {
        return None;
    }
    // "<what> in <browser>"
    let mut where_app: Option<String> = None;
    let mut what: &[Tok] = rest;
    if let Some(p) = rest.iter().rposition(|t| matches!(t.low.as_str(), "in" | "on" | "with" | "using" | "via"))
        && p > 0
        && p + 1 < rest.len()
    {
        let (tw, _) = trim_target(rest[p + 1..].iter().map(|t| t.low.clone()).collect());
        let app = ctx.apps.find_scored(&tw.join(" ")).filter(|(_, s)| s.0 >= 70)?.0;
        if !is_browser(&app.name) {
            return None;
        }
        where_app = Some(app.name.clone());
        what = &rest[..p];
    }
    let (words, web) = trim_target(what.iter().map(|t| t.low.clone()).collect());
    if words.is_empty() {
        return None;
    }
    let joined = words.join(" ");
    // 1. an address
    if let Some(url) = url_for(what, &words) {
        let h = site_label(&url);
        let mut i = inst("open_url", format!("Opening {h}"), vec![Action::OpenUrl { url, app: where_app.clone() }]);
        if let Some(a) = &where_app {
            i.label = format!("Opening {h} in {a}");
            i.reply = format!("{}.", i.label);
        }
        return Some(i);
    }
    let app = if where_app.is_some() || web { None } else { ctx.apps.find_scored(&joined) };
    let site = sites::site(&joined);
    // 2. an installed app, unless it is a weak match for a well-known site
    if let Some((a, Score(s))) = app
        && (s >= 90 || site.is_none() || switch)
        && s >= 55
    {
        let (label, id) = if switch && verb[0] == "switch" { (format!("Switching to {}", a.name), "switch_app") } else { (format!("Opening {}", a.name), "open_app") };
        return Some(inst(id, label, vec![Action::OpenApp { name: a.name.clone(), bundle: a.bundle_id.clone() }]));
    }
    // 3. a well-known site
    if let Some(url) = site
        && !switch
    {
        let h = site_label(url);
        let mut i = inst("open_url", format!("Opening {h}"), vec![Action::OpenUrl { url: url.into(), app: where_app.clone() }]);
        if let Some(a) = &where_app {
            i.label = format!("Opening {h} in {a}");
            i.reply = format!("{}.", i.label);
        }
        return Some(i);
    }
    None
}

// ------------------------------------------------------------------ on-screen targets

const CLICK_VERBS: &[&[&str]] = &[
    &["click", "on"], &["click"], &["tap", "on"], &["tap"], &["hit"], &["press", "on"], &["press"], &["select"],
    &["choose"], &["pick"], &["open", "up"], &["open"], &["go", "into"], &["go", "to"], &["goto"], &["jump", "to"],
    &["switch", "to"], &["take", "me", "to"], &["navigate", "to"], &["show", "me"], &["show"], &["head", "to"],
];

/// Words around a name that are not part of it ("the Liked Songs playlist button").
const TARGET_NOISE_FRONT: &[&str] = &["the", "a", "an", "my", "on", "that", "this", "your"];
const TARGET_NOISE_BACK: &[&str] = &["button", "link", "tab", "option", "icon", "item", "menu", "section", "page", "folder", "playlist", "please", "one"];

const BY_LOOK: &[&str] = &[
    "and", "then", "also", "until", "after", "before", "with", "from", "to", "into", "if", "when", "where", "which",
    "red", "blue", "green", "yellow", "orange", "purple", "pink", "black", "white", "grey", "gray", "top", "bottom",
    "left", "right", "middle", "first", "second", "third", "last", "next", "previous", "big", "small", "little", "it",
    "them", "something", "anything", "everything",
];

/// "click on Liked Songs", "open downloads", "go to library": press whatever on screen has
/// that name. Resolved against the accessibility tree when it runs (or before, by the runtime);
/// it only parses when nothing more specific (an app, a site, a table command) matched.
pub fn press_label(toks: &[Tok]) -> Option<Instant> {
    let l = lows(toks);
    let verb = CLICK_VERBS.iter().find(|v| starts_with(&l, v))?;
    let mut words: Vec<&Tok> = toks[verb.len()..].iter().collect();
    while words.first().is_some_and(|t| TARGET_NOISE_FRONT.contains(&t.low.as_str())) {
        words.remove(0);
    }
    while words.len() > 1 && words.last().is_some_and(|t| TARGET_NOISE_BACK.contains(&t.low.as_str())) {
        words.pop();
    }
    if words.is_empty() || words.len() > 6 {
        return None;
    }
    // Several steps, or a target picked by look or place ("the red button", "the first result"):
    // the chain parser or the model handles those.
    if words.iter().any(|t| t.comma || BY_LOOK.contains(&t.low.as_str())) {
        return None;
    }
    let label = words.iter().map(|t| t.orig.trim_matches(|c: char| !c.is_alphanumeric())).filter(|w| !w.is_empty()).collect::<Vec<_>>().join(" ");
    if label.is_empty() {
        return None;
    }
    Some(inst("press_label", format!("Clicking {label}"), vec![Action::PressLabel { label }]))
}

fn app_verb(toks: &[Tok], verbs: &[&[&str]], ctx: &Ctx) -> Option<(String, Option<String>)> {
    let l = lows(toks);
    let verb = verbs.iter().find(|v| starts_with(&l, v))?;
    let rest = &toks[verb.len()..];
    if rest.is_empty() || rest.len() > 5 {
        return None;
    }
    let (words, _) = trim_target(rest.iter().map(|t| t.low.clone()).collect());
    let (a, s) = ctx.apps.find_scored(&words.join(" "))?;
    (s.0 >= 70).then(|| (a.name.clone(), a.bundle_id.clone()))
}

pub fn quit_app(toks: &[Tok], ctx: &Ctx) -> Option<Instant> {
    let (name, bundle) = app_verb(toks, &[&["quit"], &["exit"], &["close", "out"]], ctx)?;
    if name == "Finder" || name == "File Explorer" {
        return None;
    }
    let mut i = inst("quit_app", format!("Quitting {name}"), vec![Action::QuitApp { name: name.clone(), bundle }]);
    i.risk = Some(format!("This quits {name}"));
    Some(i)
}

pub fn hide_app(toks: &[Tok], ctx: &Ctx) -> Option<Instant> {
    let (name, bundle) = app_verb(toks, &[&["hide"]], ctx)?;
    Some(inst("hide_app", format!("Hiding {name}"), vec![Action::HideApp { name, bundle }]))
}
