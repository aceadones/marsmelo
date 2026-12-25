//! An app's menu bar: what is in it, and choosing one item without opening anything on screen.
//!
//! The tree is read through a small trait, so finding an item is tested with made-up menus.

use crate::NotYet;
use anyhow::{Result, bail};

/// How long an app that is starting may take to put up its menus.
const STARTING_MS: u64 = 2500;
/// How long an item may take to stop being grey after something was selected or opened.
const GREY_MS: u64 = 400;

/// A menu bar, a menu or one item in it.
pub(crate) trait Menu: Sized {
    /// The items one level down, with their names. Separators have no name and are left out.
    fn items(&self) -> Vec<(String, Self)>;
    fn enabled(&self) -> bool;
    fn choose(&self) -> Result<()>;
}

/// What a name says, without case and punctuation: "Export…" is "export". The safety check on a
/// menu path reads it the same way, so what it allowed is what gets chosen.
fn words(s: &str) -> Vec<String> {
    s.to_lowercase().split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).map(String::from).collect()
}

fn same(a: &str, b: &str) -> bool {
    let (x, y) = (words(a), words(b));
    if x.is_empty() || y.is_empty() { a.trim() == b.trim() } else { x == y }
}

/// Menus that show what the person opened or visited: their items are never listed.
fn private(name: &str) -> bool {
    words(name).iter().any(|w| ["recent", "recently", "history", "bookmarks", "favorites", "favourites", "services"].contains(&w.as_str()))
}

/// Follow `path` (["File", "New", "Playlist"]) and choose the last one. A name that is not there is
/// an error that lists what is, so the next try can be right.
pub(crate) fn choose_in<M: Menu>(bar: M, path: &[String]) -> Result<()> {
    // Only the Apple menu so far: the app is still starting.
    if bar.items().len() < 2 {
        bail!(NotYet { why: "This app has no menus (yet). Nothing was chosen.".into(), ms: STARTING_MS });
    }
    let mut at = bar;
    for (depth, name) in path.iter().enumerate() {
        let mut items = at.items();
        let Some(i) = items.iter().position(|(n, _)| same(n, name)) else {
            let place = if depth == 0 { "The menu bar".to_string() } else { format!("The menu {}", path[..depth].join(" > ")) };
            if path[..depth].iter().any(|p| private(p)) {
                bail!("{place} has no \"{name}\". Nothing was chosen.");
            }
            let names: Vec<&str> = items.iter().map(|(n, _)| n.as_str()).take(40).collect();
            bail!("{place} has no \"{name}\". It has: {}. Nothing was chosen.", if names.is_empty() { "nothing".to_string() } else { names.join(", ") });
        };
        at = items.swap_remove(i).1;
    }
    if !at.items().is_empty() {
        if path.iter().any(|p| private(p)) {
            bail!("{} opens another menu. Nothing was chosen.", path.join(" > "));
        }
        let names: Vec<String> = at.items().into_iter().map(|(n, _)| n).take(40).collect();
        bail!("{} opens another menu: {}. Add one of those to the path.", path.join(" > "), names.join(", "));
    }
    if !at.enabled() {
        bail!(NotYet { why: format!("{} is greyed out right now, so nothing was chosen. Something may have to be selected or opened first.", path.join(" > ")), ms: GREY_MS });
    }
    at.choose()
}

/// The longest list of menus worth showing a model.
const MAX_LISTED: usize = 1800;
/// A submenu longer than this is a list of files, fonts or windows, not of things to do.
const MAX_SUBMENU: usize = 14;

/// The menus of an app on one line each: "File: New (Playlist, Folder), Close". Leaves out the Apple
/// menu and the app's own menu, and anything that lists what the person opened lately.
pub(crate) fn list<M: Menu>(bar: M) -> String {
    let mut out = String::new();
    for (title, menu) in bar.items().into_iter().skip(2) {
        if private(&title) || same(&title, "Window") || same(&title, "Help") {
            continue;
        }
        let names: Vec<String> = menu
            .items()
            .into_iter()
            .filter(|(n, _)| !private(n))
            .map(|(n, m)| {
                let sub: Vec<String> = m.items().into_iter().map(|(s, _)| s).collect();
                if sub.is_empty() || sub.len() > MAX_SUBMENU { n } else { format!("{n} ({})", sub.join(", ")) }
            })
            .collect();
        if names.is_empty() {
            continue;
        }
        let line = format!("{title}: {}\n", names.join(", "));
        if out.len() + line.len() > MAX_LISTED {
            break;
        }
        out.push_str(&line);
    }
    out
}

#[cfg(target_os = "macos")]
mod real {
    use super::Menu;
    use crate::{Element, NotYet};
    use anyhow::Result;

    impl Menu for Element {
        fn items(&self) -> Vec<(String, Element)> {
            let children = self.attr_elements("AXChildren");
            // A menu bar holds its items; an item holds one menu, and that holds the items.
            let menus: Vec<Element> = match children.iter().find(|c| c.attr_string("AXRole").as_deref() == Some("AXMenu")) {
                Some(menu) => menu.attr_elements("AXChildren"),
                None => children,
            };
            menus.into_iter().filter_map(|m| m.attr_string("AXTitle").map(|t| (t, m))).collect()
        }
        fn enabled(&self) -> bool {
            self.attr_bool("AXEnabled") != Some(false)
        }
        fn choose(&self) -> Result<()> {
            // An item that opens a dialog does not answer until the dialog is closed.
            self.set_timeout(1.0);
            match self.perform("AXPress") {
                Err(e) if e.to_string().contains("(-25204)") => Ok(()),
                r => r,
            }
        }
    }

    fn bar(pid: i32) -> Result<Element> {
        Element::application(pid).attr_element("AXMenuBar").ok_or_else(|| NotYet { why: "This app has no menus (yet). Nothing was chosen.".into(), ms: super::STARTING_MS }.into())
    }

    pub fn choose_menu(pid: i32, path: &[String]) -> Result<()> {
        super::choose_in(bar(pid)?, path)
    }

    pub fn menu_list(pid: i32) -> Result<String> {
        Ok(super::list(bar(pid)?))
    }
}
#[cfg(target_os = "macos")]
pub use real::{choose_menu, menu_list};

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;
    use std::rc::Rc;

    #[derive(Clone)]
    struct Fake {
        items: Vec<(&'static str, Fake)>,
        enabled: bool,
        name: &'static str,
        chosen: Rc<RefCell<Vec<&'static str>>>,
    }

    impl Menu for Fake {
        fn items(&self) -> Vec<(String, Fake)> {
            self.items.iter().map(|(n, f)| (n.to_string(), f.clone())).collect()
        }
        fn enabled(&self) -> bool {
            self.enabled
        }
        fn choose(&self) -> Result<()> {
            self.chosen.borrow_mut().push(self.name);
            Ok(())
        }
    }

    fn music() -> (Fake, Rc<RefCell<Vec<&'static str>>>) {
        let log: Rc<RefCell<Vec<&'static str>>> = Rc::default();
        let item = |name, enabled| (name, Fake { items: vec![], enabled, name, chosen: log.clone() });
        let menu = |name, items| (name, Fake { items, enabled: true, name, chosen: log.clone() });
        let bar = Fake {
            items: vec![
                menu("Apple", vec![item("Shut Down…", true)]),
                menu("Music", vec![item("Quit Music", true)]),
                menu("File", vec![
                    menu("New", vec![item("Playlist", true), item("Playlist from Selection", true)]),
                    menu("Open Recent", vec![item("private.m4a", true)]),
                    item("Export…", true),
                    item("Delete from Library", true),
                    item("Burn Playlist to Disc…", false),
                ]),
                menu("Window", vec![item("My secret window", true)]),
            ],
            enabled: true,
            name: "bar",
            chosen: log.clone(),
        };
        (bar, log)
    }

    fn path(p: &[&str]) -> Vec<String> {
        p.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn an_item_is_found_by_its_words_and_chosen_once() {
        let (bar, log) = music();
        choose_in(bar.clone(), &path(&["File", "New", "Playlist from Selection"])).unwrap();
        choose_in(bar.clone(), &path(&["file", "export..."])).unwrap();
        assert_eq!(*log.borrow(), ["Playlist from Selection", "Export…"]);
    }

    #[test]
    fn a_name_that_is_not_there_lists_what_is_and_chooses_nothing() {
        let (bar, log) = music();
        let why = |p: &[&str]| choose_in(bar.clone(), &path(p)).unwrap_err().to_string();
        let e = why(&["File", "New Playlist"]);
        assert!(e.contains("The menu File has no \"New Playlist\"") && e.contains("New, Open Recent, Export…"), "{e}");
        assert!(why(&["Song", "Love"]).contains("The menu bar has no \"Song\""));
        // Never a longer or shorter name than the one that was checked: "Delete" is not "Delete from Library".
        assert!(why(&["File", "Delete"]).contains("Delete from Library"));
        assert!(why(&["File", "New"]).contains("opens another menu: Playlist, Playlist from Selection"));
        assert!(why(&["File", "Burn Playlist to Disc"]).contains("greyed out"));
        for p in [&["File", "Open Recent"][..], &["File", "Open Recent", "x"]] {
            assert!(!why(p).contains("private.m4a"), "{}", why(p));
        }
        assert!(log.borrow().is_empty());
    }

    #[test]
    fn only_what_may_still_change_is_worth_another_try() {
        let (bar, _) = music();
        let again = |b: Fake, p: &[&str]| choose_in(b, &path(p)).unwrap_err().downcast_ref::<NotYet>().map(|n| n.ms);
        assert_eq!(again(bar.clone(), &["File", "Burn Playlist to Disc"]), Some(GREY_MS));
        assert_eq!(again(bar.clone(), &["File", "Nope"]), None);
        let mut starting = bar;
        starting.items.truncate(1);
        assert_eq!(again(starting, &["File", "Export"]), Some(STARTING_MS));
    }

    #[test]
    fn the_list_for_the_model_is_short_and_leaves_private_things_out() {
        let (bar, _) = music();
        assert_eq!(list(bar), "File: New (Playlist, Playlist from Selection), Export…, Delete from Library, Burn Playlist to Disc…\n");
    }
}
