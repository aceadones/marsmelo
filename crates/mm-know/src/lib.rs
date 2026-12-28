//! What MarsMelo knows about macOS and common apps before it has ever used them: menu paths, keys, the
//! shortest way to do things, and the traps. One short guide per app or topic, written by hand in
//! `data/*.md`, built into the app and shown on the website under /docs/apps.
//!
//! The quick model gets the one or two guides that fit the task at the start, and can look up more.

use serde::Serialize;
use std::sync::RwLock;

include!(concat!(env!("OUT_DIR"), "/guides.rs"));

#[derive(Clone, Debug, Serialize, PartialEq)]
pub struct Guide {
    pub slug: &'static str,
    pub name: String,
    pub bundles: Vec<String>,
    /// Other words for it, lowercase.
    pub aliases: Vec<String>,
    /// "app", "macos" or "web".
    pub kind: String,
    pub body: &'static str,
}

/// Parse one guide file: a small header, then the text.
pub fn parse(slug: &'static str, text: &'static str) -> Option<Guide> {
    let rest = text.trim_start().strip_prefix("---")?;
    let (head, body) = rest.split_once("\n---")?;
    let get = |k: &str| {
        head.lines()
            .find_map(|l| l.trim().strip_prefix(k).and_then(|r| r.strip_prefix(':')))
            .map(|v| v.trim().to_string())
            .unwrap_or_default()
    };
    let list = |v: String| v.split(',').map(|x| x.trim().to_string()).filter(|x| !x.is_empty()).collect::<Vec<_>>();
    let name = get("name");
    (!name.is_empty()).then(|| Guide {
        slug,
        name,
        bundles: list(get("bundle")),
        aliases: list(get("aliases").to_lowercase()),
        kind: get("kind"),
        body: body.trim(),
    })
}

/// The date of the notes in `data/`. Change it whenever one of them changes: newer ones from the website
/// (`mm_update::notes`) replace these only when they are from a later day.
pub const DATED: &str = "2026-12-28";

static ALL: RwLock<Option<&'static [Guide]>> = RwLock::new(None);

pub fn all() -> &'static [Guide] {
    if let Some(a) = *ALL.read().unwrap() {
        return a;
    }
    ALL.write().unwrap().get_or_insert_with(|| FILES.iter().filter_map(|(s, t)| parse(s, t)).collect::<Vec<_>>().leak())
}

/// The text of a built-in note, as it is in `data/`.
pub fn built_in(slug: &str) -> Option<&'static str> {
    FILES.iter().find(|(s, _)| *s == slug).map(|(_, t)| *t)
}

/// Use these notes over the built-in ones with the same name. Happens at most once a day, so what they
/// replace is not given back.
pub fn use_newer(notes: Vec<(String, String)>) {
    let mut now: Vec<Guide> = FILES.iter().filter_map(|(s, t)| parse(s, t)).collect();
    for (slug, text) in notes {
        let Some(g) = parse(slug.leak(), text.leak()) else { continue };
        match now.iter_mut().find(|x| x.slug == g.slug) {
            Some(old) => *old = g,
            None => now.push(g),
        }
    }
    *ALL.write().unwrap() = Some(now.leak());
}

fn words(s: &str) -> Vec<String> {
    s.to_lowercase().split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).map(String::from).collect()
}

impl Guide {
    /// The name people say: "Claude" for "Claude desktop app" and for "Claude on the web".
    fn said(&self) -> &str {
        self.name.trim_end_matches(" desktop app").trim_end_matches(" on the web")
    }

    /// How surely a request is about this: 0 not at all, 1 an everyday word ("notes", "search"), 3 its name.
    fn named(&self, task: &[String]) -> i32 {
        std::iter::once(self.said()).chain(self.aliases.iter().map(String::as_str)).map(|n| said_as(task, n)).max().unwrap_or(0)
    }

    fn order(&self) -> i32 {
        match self.kind.as_str() {
            "app" => 0,
            "web" => 1,
            _ => 2,
        }
    }
}

/// Names that are also everyday words. They mean the app only when said as one: "open Notes", "in Pages".
const EVERYDAY: &[&str] = &[
    "music", "notes", "pages", "numbers", "messages", "mail", "maps", "photos", "contacts", "preview", "calendar", "reminders",
    "shortcuts", "cursor", "linear", "arc", "zoom", "search", "typing", "emoji", "tabs", "history", "downloads", "email", "events",
    "schedule", "meetings", "issues", "tickets", "tasks", "songs", "pictures", "videos", "pdf", "word", "teams", "sheets", "slides",
    "servers", "vault", "wiki", "board", "presentation", "share", "settings", "updates", "apps", "focus", "volume", "sleep",
    "restart", "texts", "navigation", "directions", "folders", "tags", "shopping", "episodes", "processes", "meet", "dock",
    "launcher", "console", "shell", "spreadsheet", "appointments", "brightness", "automations", "workflows", "whiteboard",
    "terminal", "finder", "repository", "chat", "servers", "todo", "zip", "handoff", "desktops",
];

fn said_as(task: &[String], name: &str) -> i32 {
    let n = words(name);
    let Some(at) = (!n.is_empty()).then(|| task.windows(n.len()).position(|w| w == n)).flatten() else { return 0 };
    if n.len() > 1 || !EVERYDAY.contains(&n[0].as_str()) {
        return 3;
    }
    let before = at.checked_sub(1).map(|i| task[i].as_str()).unwrap_or("");
    let after = task.get(at + 1).map(String::as_str).unwrap_or("");
    let as_app = matches!(before, "open" | "launch" | "in" | "into" | "on" | "using" | "via" | "switch" | "start") || matches!(after, "app" | "window");
    if as_app { 3 } else { 1 }
}

/// The guide for an app, by bundle id or by the name it shows.
pub fn for_app(bundle: Option<&str>, name: &str) -> Option<&'static Guide> {
    let by_id = bundle.and_then(|b| all().iter().find(|g| g.bundles.iter().any(|x| x.eq_ignore_ascii_case(b))));
    by_id.or_else(|| {
        let n = name.trim().to_lowercase();
        all().iter().filter(|g| g.kind == "app").find(|g| g.said().to_lowercase() == n || g.aliases.contains(&n))
    })
}

/// Guides whose name or other names are in the request, the surest first.
pub fn named_in(task: &str) -> Vec<&'static Guide> {
    let t = words(task);
    let mut hits: Vec<(i32, &Guide)> = all().iter().map(|g| (g.named(&t), g)).filter(|(n, _)| *n > 0).collect();
    hits.sort_by_key(|(n, g)| (-n, g.order()));
    hits.into_iter().map(|(_, g)| g).collect()
}

const COMMON: &[&str] = &["the", "a", "an", "to", "in", "on", "of", "and", "or", "for", "my", "me", "is", "it", "this", "that", "how", "do", "i", "you", "with", "from", "can", "please", "open", "go", "where", "what", "show", "find", "make", "new"];

/// The lines that fit a question best, each under the name of its guide. `app` narrows it to one app when
/// it is known. Empty when nothing fits: a wrong hint is worse than none.
pub fn look_up(question: &str, app: Option<&str>, max_chars: usize) -> String {
    let want: Vec<String> = words(question).into_iter().filter(|w| !COMMON.contains(&w.as_str())).collect();
    let only = app.and_then(|a| all().iter().find(|g| g.name == a).or_else(|| for_app(None, a)).or_else(|| named_in(a).into_iter().next()));
    if want.is_empty() {
        return only.map(|g| format!("{}\n{}", g.name, clip(g.body, max_chars))).unwrap_or_default();
    }
    let named = named_in(question);
    let mut hits: Vec<(i32, &Guide, &str, &str)> = vec![];
    for g in all() {
        let bonus = if only.is_some_and(|o| o.slug == g.slug) { 6 } else if named.iter().any(|n| n.slug == g.slug) { 4 } else { 0 };
        let mut head = "";
        for line in g.body.lines().map(str::trim).filter(|l| !l.is_empty()) {
            if let Some(h) = line.strip_prefix("## ") {
                head = h;
                continue;
            }
            let have = words(line);
            let n = want.iter().filter(|w| have.iter().any(|h| h == *w || stem(h) == stem(w))).count() as i32;
            if n > 0 {
                hits.push((n * 3 + bonus, g, head, line));
            }
        }
    }
    hits.sort_by_key(|h| -h.0);
    let best = hits.first().map(|h| h.0).unwrap_or(0);
    let mut out = String::new();
    let mut last = "";
    for (_, g, head, line) in hits.into_iter().filter(|h| h.0 * 2 >= best).take(14) {
        let title = if g.slug == last { String::new() } else { format!("{}:\n", g.name) };
        let add = format!("{title}{line}{}\n", if head == "Watch out" { " (watch out)" } else { "" });
        if out.len() + add.len() > max_chars {
            break;
        }
        last = g.slug;
        out.push_str(&add);
    }
    if out.is_empty() && let Some(g) = only {
        return format!("{}\n{}", g.name, clip(g.body, max_chars));
    }
    out
}

/// "windows" and "window", "screenshots" and "screenshot" are the same word here.
fn stem(w: &str) -> &str {
    w.strip_suffix("ing").filter(|s| s.len() > 3).or_else(|| w.strip_suffix('s').filter(|s| s.len() > 2)).unwrap_or(w)
}

/// Whole lines up to `max` characters.
pub fn clip(s: &str, max: usize) -> String {
    let mut out = String::new();
    for l in s.lines() {
        if out.len() + l.len() + 1 > max {
            break;
        }
        out.push_str(l);
        out.push('\n');
    }
    out
}

/// What a task should start with: the guide of the app it works in and of the things it names,
/// `max_guides` at most.
pub fn for_task(task: &str, front: Option<&'static Guide>, max_guides: usize, max_chars: usize) -> Vec<(&'static str, String)> {
    let t = words(task);
    // What the request names, then the app in front, then what it may only be hinting at.
    let mut picked: Vec<(i32, &Guide)> = all().iter().map(|g| (g.named(&t).max(if front.is_some_and(|f| f.slug == g.slug) { 2 } else { 0 }), g)).filter(|(n, _)| *n > 0).collect();
    picked.sort_by_key(|(n, g)| (-n, g.order()));
    picked.into_iter().map(|(_, g)| g).take(max_guides).map(|g| (g.name.as_str(), clip(g.body, max_chars / max_guides.max(1)))).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_guide_file_is_read() {
        let g = parse("x", "---\nname: Finder\nbundle: com.apple.finder\naliases: Files, file manager\nkind: app\nchecked: 2026-12-28\n---\n## Keys\n- a: b\n").unwrap();
        assert_eq!((g.name.as_str(), g.kind.as_str()), ("Finder", "app"));
        assert_eq!(g.aliases, ["files", "file manager"]);
        assert_eq!(g.body, "## Keys\n- a: b");
        assert!(parse("y", "no header").is_none());
    }

    #[test]
    fn every_built_in_guide_is_well_formed() {
        assert_eq!(all().len(), FILES.len(), "a file could not be read");
        let mut names: Vec<String> = all().iter().map(|g| g.name.to_lowercase()).collect();
        names.sort();
        let n = names.len();
        names.dedup();
        assert_eq!(n, names.len(), "two guides with one name");
        for g in all() {
            assert!(["app", "macos", "web"].contains(&g.kind.as_str()), "{}", g.slug);
            assert!(g.body.contains("## ") && g.body.len() <= 2600, "{} is {} long", g.slug, g.body.len());
            assert!(g.kind != "app" || !g.bundles.is_empty(), "{} has no bundle id", g.slug);
        }
    }

    fn names(task: &str, front: Option<&str>) -> Vec<&'static str> {
        for_task(task, front.and_then(|f| for_app(None, f)), 2, 4400).into_iter().map(|(n, _)| n).collect()
    }

    #[test]
    fn the_right_guides_come_with_a_task() {
        assert_eq!(names("create a new design in Figma", None)[0], "Figma");
        assert_eq!(names("make me a logo", Some("Figma")), ["Figma"], "the app in front");
        assert_eq!(names("open Notes and write a poem", Some("Figma")), ["Notes", "Figma"]);
        assert_eq!(names("take notes on this file", Some("Figma"))[0], "Figma", "\"notes\" is only a word here");
        assert_eq!(names("ask claude to fix the bug", Some("Finder"))[0], "Claude desktop app");
        assert_eq!(names("tell me a joke", None), Vec::<&str>::new());
        assert_eq!(for_app(Some("com.microsoft.VSCode"), "Code").map(|g| g.slug), Some("vs-code"));
        assert_eq!(for_app(None, "Claude").map(|g| g.slug), Some("claude"));
    }

    #[test]
    fn a_question_finds_the_line_that_answers_it() {
        let a = look_up("how do I record the screen", None, 900);
        assert!(a.contains("cmd+5"), "{a}");
        let a = look_up("free plan limit", Some("Figma"), 900);
        assert!(a.starts_with("Figma") && a.contains("3 design files"), "{a}");
        assert!(look_up("zebra quantum lasagne", None, 900).is_empty());
        assert!(look_up("screenshot", None, 300).len() <= 300);
    }

    #[test]
    fn stems() {
        assert_eq!(stem("windows"), stem("window"));
        assert_eq!(stem("tabs"), "tab");
        assert_eq!(stem("is"), "is");
    }
}
