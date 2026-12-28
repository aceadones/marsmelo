//! What MarsMelo knows about the app it is about to work in: the built-in guide (mm-know), the app's own
//! menus, what it has done there before, and what went round in circles. All of it is on this computer,
//! and all of what is learned comes from MarsMelo's own work, never from watching the person.

use crate::{Runtime, tools};

/// Room for guides in the instructions: about 600 tokens, or half of that for a small local model. They go
/// with every step; the rest is a free `look_up` away.
const GUIDE_CHARS: usize = 2_400;
const GUIDE_CHARS_SMALL: usize = 1_100;

/// A step worth remembering for an app: buttons, keys and menu items, never what was typed or a row that
/// names the person's own things ("Design MSC1 4 minutes ago").
pub fn habit(tool: &str, label: &str) -> Option<String> {
    let s = match tool {
        // "Fill "Prompt" with "Design a cozy …"" keeps only the name of the field.
        "set_text" => label.split(" with ").next().unwrap_or(label).to_string(),
        "press" | "click" | "key" | "bridge" => label.to_string(),
        _ => return None,
    };
    let own_thing = s.chars().any(|c| c.is_ascii_digit()) && tool != "key";
    (s.chars().count() <= 48 && !own_thing && !tools::credential_like(&s)).then_some(s)
}

impl Runtime {
    /// The part of the instructions about apps: guides that fit the task, and what was learned before.
    pub(crate) fn app_brief(&self, task: &str, front: Option<&str>, small: bool) -> String {
        let (guides, chars) = if small { (1, GUIDE_CHARS_SMALL) } else { (2, GUIDE_CHARS) };
        let mut out = String::new();
        let guide = front.and_then(|f| mm_know::for_app(self.store.app_bundle(f).ok().flatten().as_deref(), f));
        let found = mm_know::for_task(task, guide, guides, chars);
        if !found.is_empty() {
            out.push_str("\nWhere things are (written for this app version or a close one; the screen is right if they differ):\n");
            for (name, text) in &found {
                out.push_str(&format!("### {name}\n{text}"));
            }
        }
        // The apps this task is about: the ones it names, else the one in front.
        let mut apps: Vec<String> = found.iter().map(|(n, _)| n.to_string()).collect();
        if let Some(f) = front.filter(|f| !apps.iter().any(|a| a.eq_ignore_ascii_case(f))) {
            apps.push(f.to_string());
        }
        for app in apps.iter().take(3) {
            let habits = self.store.app_habits(app, 2, 6).unwrap_or_default();
            if !habits.is_empty() {
                let list: Vec<String> = habits.iter().map(|(s, _)| tools::sanitize_memory(s)).collect();
                out.push_str(&format!("\nWhat usually works in {app}: {}.\n", list.join("; ")));
            }
            for t in self.store.app_traps(app).unwrap_or_default().iter().take(2) {
                let trap = tools::sanitize_memory(&t.trap);
                out.push_str(&if t.way_out.is_empty() {
                    format!("\nIn {app}, this went round in circles before: {trap}. Take another way.\n")
                } else {
                    format!("\nIn {app}, this went round in circles before: {trap}. What worked instead: {}.\n", tools::sanitize_memory(&t.way_out))
                });
            }
        }
        out
    }

    /// The `look_up` tool: the built-in guides, then what the app's own menus say.
    pub(crate) fn look_up(&self, question: &str, app: Option<&str>) -> String {
        // The guide is found by its own name: the app may call itself "Code" or "zoom.us".
        let guide = app.and_then(|a| mm_know::for_app(self.store.app_bundle(a).ok().flatten().as_deref(), a));
        let mut out = mm_know::look_up(question, guide.map(|g| g.name.as_str()).or(app), 1_800);
        if let Some(a) = app
            && let Ok(Some(menus)) = self.store.app_menus(a)
        {
            let want: Vec<String> = question.to_lowercase().split(|c: char| !c.is_alphanumeric()).filter(|w| w.len() > 2).map(String::from).collect();
            let lines: Vec<&str> = menus.lines().filter(|l| { let l = l.to_lowercase(); want.iter().any(|w| l.contains(w)) }).take(6).collect();
            if !lines.is_empty() {
                out.push_str(&format!("\nMenus of {a}:\n{}\n", lines.join("\n")));
            }
        }
        if out.trim().is_empty() {
            return "Nothing about that in the guides. Try the app's Help menu (its search box finds menu items), or open_url with a web search for it.".into();
        }
        out
    }

    /// Take the app notes fetched before into use, and look on the website for newer ones when Marsmelo may
    /// look for updates. Nothing about the person or the task is sent: it fetches one public list.
    pub async fn refresh_notes(&self, look: bool) {
        let dir = self.data_dir.join("notes");
        let s = self.settings();
        if look && s.auto_check_updates && !s.local_only {
            let has = |slug: &str| mm_know::built_in(slug).map(|t| mm_update::verify::sha256_bytes(t.as_bytes()));
            // Offline, or nothing published yet: the built-in notes stay.
            let _ = mm_update::notes::refresh(&dir, mm_know::DATED, &has).await;
        }
        let newer = mm_update::notes::load(&dir, mm_know::DATED);
        if !newer.is_empty() {
            mm_know::use_newer(newer);
        }
    }

    /// Notice the apps on this computer. Returns the ones installed since the last time, so the person can
    /// be told that MarsMelo knows its way around them. Nothing is opened.
    pub async fn note_installed_apps(&self) -> Vec<String> {
        let apps: Vec<(String, String)> = self.app_index().await.apps().iter().map(|a| (a.name.clone(), a.bundle_id.clone().unwrap_or_default())).collect();
        self.store.note_apps(&apps).unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_buttons_keys_and_menus_become_habits() {
        assert_eq!(habit("set_text", "Fill \"Prompt\" with \"Design a cozy survival game\"").as_deref(), Some("Fill \"Prompt\""));
        assert_eq!(habit("press", "Press \"New session\"").as_deref(), Some("Press \"New session\""));
        assert_eq!(habit("press", "Press \"Design MSC1 4 minutes ago\""), None, "the person's own file");
        assert_eq!(habit("type_text", "Type \"my diary\""), None);
        assert_eq!(habit("open_app", "Open Claude"), None);
        assert_eq!(habit("key", "Press cmd+1").as_deref(), Some("Press cmd+1"));
    }

    #[test]
    fn what_was_learned_comes_back_with_the_task() {
        let rt = Runtime::open_in_memory().unwrap();
        rt.store.add_app_steps("Figma", &["Press \"Drafts\"".into()]).unwrap();
        assert!(!rt.app_brief("make a logo", Some("Figma"), false).contains("usually works"), "once is not a habit");
        rt.store.add_app_steps("Figma", &["Press \"Drafts\"".into()]).unwrap();
        rt.store.add_app_trap("Figma", "\"New design file\" and \"Close\"", "Press \"Starter\"").unwrap();
        let b = rt.app_brief("make a logo", Some("Figma"), false);
        assert!(b.contains("What usually works in Figma: Press \"Drafts\"."), "{b}");
        assert!(b.contains("went round in circles before: \"New design file\" and \"Close\". What worked instead: Press \"Starter\"."), "{b}");
    }
}
