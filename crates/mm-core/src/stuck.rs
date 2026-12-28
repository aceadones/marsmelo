//! Going round in circles.
//!
//! A model that closes a dialog and then presses the button that opens it again can do so for as long as
//! it is allowed to: every single step "works". (Figma's plan chooser did this: New design file, Close, New
//! design file, Close.) This keeps a short history of what was done on which screen. Doing the same thing on
//! the very same screen again, after it led away and back once already, is refused before it happens, and
//! the model is told what the screen says and what is left to try.

use crate::desktop::View;
use serde_json::Value;
use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::sync::Arc;

/// What a screen "is", ignoring what changes by itself (clocks, counters, "4 minutes ago"):
/// one number per element, sorted.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Print(Arc<Vec<u64>>);

impl Print {
    /// The same page, give or take what was still loading. `None` when something that was on it has gone:
    /// that is what clearing a list looks like, one item at a time.
    fn nearly(&self, later: &Print) -> bool {
        let (a, b) = (&*self.0, &*later.0);
        let (mut i, mut j, mut both) = (0, 0, 0);
        while i < a.len() && j < b.len() {
            match a[i].cmp(&b[j]) {
                std::cmp::Ordering::Equal => { both += 1; i += 1; j += 1; }
                std::cmp::Ordering::Less => i += 1,
                std::cmp::Ordering::Greater => j += 1,
            }
        }
        both == a.len() && both * 10 >= b.len() * 8
    }
}

/// Labels with the digits taken out, so a clock or a counter does not make a screen look new.
fn plain(s: &str) -> String {
    s.chars().filter(|c| !c.is_ascii_digit()).collect::<String>().split_whitespace().collect::<Vec<_>>().join(" ").to_lowercase()
}

pub fn print_of(v: &View) -> Print {
    let mut parts: Vec<u64> = v
        .nodes
        .iter()
        .map(|n| {
            // What is typed in a field counts; the words of a static text are its label or its value.
            let value = if n.role == "AXStaticText" { plain(n.value.as_deref().unwrap_or("")) } else { n.value.clone().unwrap_or_default() };
            let mut h = DefaultHasher::new();
            (&v.app, &n.role, plain(n.label.as_deref().unwrap_or("")), value).hash(&mut h);
            h.finish()
        })
        .collect();
    parts.sort_unstable();
    Print(Arc::new(parts))
}

/// An action as it reads to a person: the same button is the same action whatever its id is now.
pub fn action_key(tool: &str, args: &Value, label: Option<&str>) -> Option<String> {
    let s = |k: &str| args[k].as_str().unwrap_or("").trim().to_lowercase();
    Some(match tool {
        "press" | "click" => format!("press {}", label.map(plain).filter(|l| !l.is_empty())?),
        "click_at" => match label.map(plain).filter(|l| !l.is_empty()) {
            Some(l) => format!("press {l}"),
            None => format!("click {},{}", args["x"].as_f64()? as i64 / 12, args["y"].as_f64()? as i64 / 12),
        },
        "set_text" => format!("fill {} {}", label.unwrap_or(""), s("text")),
        "key" => format!("key {}", s("combo")),
        "open_app" => format!("open {}", s("name")),
        "open_url" => format!("go to {}", s("url")),
        "find_on_screen" => format!("look for {}", s("description")),
        "bridge" => format!("bridge {} {} {}", s("app"), s("action"), args["args"]),
        // Waiting, scrolling, talking and typing may well be the same twice.
        _ => return None,
    })
}

#[derive(Clone, Debug)]
struct Did {
    key: String,
    on: Print,
    /// The screen the round ended on, once known.
    led_to: Option<Print>,
}

#[derive(Default)]
pub struct Trail {
    did: Vec<Did>,
    refused: u32,
    /// Names pressed since the first refusal, so the same warning is not repeated word for word.
    warned: Vec<String>,
    /// The person asked for the same thing several times ("delete all of them", "make 5 folders").
    many: bool,
}

/// What to do about a step that is about to run.
#[derive(Debug, PartialEq, Eq)]
pub enum Say {
    Go,
    /// Refuse it and tell the model this.
    Refuse(String),
}

/// "Delete all of them", "like every post", "make 5 folders": the same steps over and over are the job.
fn wants_many(task: &str) -> bool {
    let l = task.to_lowercase();
    l.split(|c: char| !c.is_alphanumeric()).any(|w| {
        matches!(w, "all" | "every" | "each" | "again" | "times" | "twice" | "repeat" | "keep" | "both" | "two" | "three" | "four" | "five" | "six" | "seven" | "eight" | "nine" | "ten" | "several" | "many" | "until")
            || w.parse::<u32>().is_ok_and(|n| (2..=500).contains(&n))
    })
}

/// How often the same step may be done on nearly (not exactly) the same screen.
const NEARLY: usize = 3;

/// After this many refusals the run is stuck: a stronger model or the person has to decide.
pub const STUCK_AFTER: u32 = 3;

impl Trail {
    pub fn for_task(task: &str) -> Trail {
        Trail { many: wants_many(task), ..Trail::default() }
    }

    /// May this step run on this screen?
    pub fn check(&mut self, key: Option<&str>, on: &Print) -> Say {
        let Some(key) = key.filter(|_| !self.many) else { return Say::Go };
        let same: Vec<&Did> = self.did.iter().filter(|d| d.key == key && d.on == *on).collect();
        // Once it led somewhere else and the run came back; or twice it did nothing at all.
        let came_back = same.iter().filter(|d| d.led_to.as_ref().is_some_and(|t| t != on)).count();
        let nothing = same.iter().filter(|d| d.led_to.as_ref() == Some(on)).count();
        // A page that was still loading is not exactly the same page each time round.
        let near = self.did.iter().filter(|d| d.key == key && d.on != *on && d.on.nearly(on) && d.led_to.as_ref().is_some_and(|t| *t != d.on)).count();
        let came_back = if came_back > 0 || near + came_back >= NEARLY { came_back + near } else { 0 };
        if came_back == 0 && nothing < 2 {
            return Say::Go;
        }
        self.refused += 1;
        let what = key.split_once(' ').map(|(_, w)| w).unwrap_or(key);
        let text = if came_back > 0 {
            let between = self.since(key, on);
            format!(
                "Not done: you already did \"{what}\" on this same screen and ended up back here{}. Doing it again goes in a circle. \
Something on the way stops you: a dialog, a plan or upgrade page, a sign-in, a limit. Next time it shows, READ it and choose the option in it that goes on (free, starter, continue, skip, not now, use as is) instead of closing it. \
Otherwise take another way: a menu item, a key, a different page, or something that already exists. \
If nothing can get past it, call done and say in one sentence what is in the way.",
                if between.is_empty() { String::new() } else { format!(" after {between}") }
            )
        } else {
            format!("Not done: \"{what}\" was tried twice on this screen and changed nothing. Use another control, a menu item or a key instead.")
        };
        if !self.warned.contains(&key.to_string()) {
            self.warned.push(key.to_string());
        }
        Say::Refuse(text)
    }

    /// What was done after the first time, up to being back on this screen: `"close"`.
    fn since(&self, key: &str, on: &Print) -> String {
        let Some(at) = self.did.iter().rposition(|d| d.key == key && (d.on == *on || d.on.nearly(on))) else { return String::new() };
        let mut names: Vec<String> = self.did[at + 1..].iter().map(|d| format!("\"{}\"", d.key.split_once(' ').map(|(_, w)| w).unwrap_or(&d.key))).collect();
        names.dedup();
        names.truncate(4);
        names.join(", then ")
    }

    /// A step ran and worked.
    pub fn did(&mut self, key: Option<String>, on: Print) {
        if let Some(key) = key {
            self.did.push(Did { key, on, led_to: None });
        }
    }

    /// The round is over and this is the screen now.
    pub fn now_on(&mut self, p: Print) {
        for d in self.did.iter_mut().rev() {
            if d.led_to.is_some() {
                break;
            }
            d.led_to = Some(p.clone());
        }
    }

    pub fn is_stuck(&self) -> bool {
        self.refused >= STUCK_AFTER
    }

    /// The steps that went round, for a note about the app ("New design file, Close").
    pub fn circle(&self) -> Vec<String> {
        self.warned.iter().map(|k| k.split_once(' ').map(|(_, w)| w).unwrap_or(k).to_string()).collect()
    }

    /// The circle in words, for the app's notes: `"new design file", then "close"`.
    pub fn round_words(&self, key: &str) -> String {
        let name = |k: &str| format!("\"{}\"", k.split_once(' ').map(|(_, w)| w).unwrap_or(k));
        let after: Vec<String> = match self.did.iter().rposition(|d| d.key == key) {
            Some(at) => self.did[at + 1..].iter().map(|d| name(&d.key)).take(3).collect(),
            None => vec![],
        };
        std::iter::once(name(key)).chain(after).collect::<Vec<_>>().join(", then ")
    }

    /// A stronger model takes over: it may try things once more.
    pub fn fresh_start(&mut self) {
        self.refused = 0;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::desktop::ViewNode;

    fn screen(labels: &[&str]) -> View {
        View {
            app: "Figma".into(),
            window: None,
            text: String::new(),
            nodes: labels
                .iter()
                .enumerate()
                .map(|(i, l)| ViewNode { id: i as u32, role: "AXButton".into(), label: Some(l.to_string()), value: None, frame: None, actionable: true, focused: false, disabled: false })
                .collect(),
            took_ms: 0,
        }
    }

    fn act(t: &mut Trail, name: &str, on: &View, to: &View) -> Say {
        let key = action_key("press", &Value::Null, Some(name));
        let say = t.check(key.as_deref(), &print_of(on));
        if say == Say::Go {
            t.did(key, print_of(on));
            t.now_on(print_of(to));
        }
        say
    }

    /// Run 30 on 28 December: New Design file, Close, New Design file, Close, New Design file, Close …
    #[test]
    fn the_figma_circle_is_broken_the_second_time_round() {
        let (files, plans) = (screen(&["New Design file", "Design MSC1 4 minutes ago"]), screen(&["Starter", "Professional", "Close"]));
        let files_later = screen(&["New Design file", "Design MSC1 5 minutes ago"]);
        let mut t = Trail::default();
        assert_eq!(act(&mut t, "New Design file", &files, &plans), Say::Go);
        assert_eq!(act(&mut t, "Close", &plans, &files_later), Say::Go);
        let Say::Refuse(why) = act(&mut t, "New Design file", &files_later, &plans) else { panic!("went round again") };
        assert!(why.contains("after \"close\"") && why.contains("READ it"), "{why}");
        assert!(!t.is_stuck());
        // Another way on the same screen is fine, and so is a choice in the dialog.
        assert_eq!(act(&mut t, "Design MSC1 5 minutes ago", &files_later, &plans), Say::Go);
        assert_eq!(act(&mut t, "Starter", &plans, &files), Say::Go);
    }

    #[test]
    fn the_same_button_on_changing_screens_is_ordinary_work() {
        let mut t = Trail::default();
        for i in 0..8 {
            let (a, b) = (screen(&["Next", &"page ".repeat(i + 1)]), screen(&["Next", &"page ".repeat(i + 2)]));
            assert_eq!(act(&mut t, "Next", &a, &b), Say::Go, "{i}");
        }
        assert!(!t.is_stuck());
    }

    #[test]
    fn a_page_that_keeps_loading_does_not_hide_the_circle() {
        let plans = screen(&["Starter", "Close"]);
        let mut t = Trail::default();
        let mut held = None;
        for i in 0..6 {
            // One more file has appeared in the list every time round.
            let mut l = vec!["New Design file", "Home", "Drafts", "Projects", "Trash", "Search", "Help", "Share", "Recent", "Team"];
            let names: Vec<String> = (0..i).map(|n| format!("file {}", "x".repeat(n + 1))).collect();
            l.extend(names.iter().take(2).map(String::as_str));
            let files = screen(&l);
            if act(&mut t, "New Design file", &files, &plans) != Say::Go {
                held = Some(i);
                break;
            }
            act(&mut t, "Close", &plans, &files);
        }
        assert!(held.is_some_and(|i| i <= 3), "{held:?}");
    }

    #[test]
    fn clearing_a_list_and_asking_for_many_are_not_circles() {
        let ask = screen(&["Cancel", "OK"]);
        let mut t = Trail::for_task("clean up my list");
        let names: Vec<String> = (0..12).map(|n| format!("item {}", "x".repeat(n + 1))).collect();
        for i in 0..8 {
            let l: Vec<&str> = std::iter::once("Remove").chain(names[i..].iter().map(String::as_str)).collect();
            assert_eq!(act(&mut t, "Remove", &screen(&l), &ask), Say::Go, "{i}");
        }
        let (s, u) = (screen(&["New Folder"]), screen(&["Name"]));
        let mut t = Trail::for_task("make 5 folders");
        for _ in 0..5 {
            assert_eq!(act(&mut t, "New Folder", &s, &u), Say::Go);
            act(&mut t, "Name", &u, &s);
        }
    }

    #[test]
    fn a_button_that_does_nothing_gets_a_second_try_but_not_a_third() {
        let s = screen(&["Save"]);
        let mut t = Trail::default();
        assert_eq!(act(&mut t, "Save", &s, &s), Say::Go);
        assert_eq!(act(&mut t, "Save", &s, &s), Say::Go, "the app may just have been slow");
        assert!(matches!(act(&mut t, "Save", &s, &s), Say::Refuse(_)));
    }

    #[test]
    fn it_gives_up_after_three_refusals() {
        let s = screen(&["Save"]);
        let mut t = Trail::default();
        for _ in 0..5 {
            act(&mut t, "Save", &s, &s);
        }
        assert!(t.is_stuck());
        assert_eq!(t.circle(), ["save"]);
        t.fresh_start();
        assert!(!t.is_stuck());
    }

    #[test]
    fn typing_waiting_and_scrolling_are_never_held_back() {
        for tool in ["type_text", "wait", "scroll", "say", "repeat"] {
            assert_eq!(action_key(tool, &serde_json::json!({"text": "x"}), None), None);
        }
    }
}
