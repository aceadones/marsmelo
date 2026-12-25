//! The short list of bridge actions shown to the model.

/// Compact text list of every app, action and its args. `!` marks actions that pause for the person.
pub fn catalogue() -> String {
    "\
mail: compose{to,subject,body,cc?} (opens a draft, does not send) | send! (sends the open draft)\n\
notes: create{title?,body?}\n\
calendar: create_event{title,start,end?,calendar?,location?,notes?,all_day?} (dates \"YYYY-MM-DD HH:MM\")\n\
reminders: add{title,due?,list?,notes?}\n\
music: play | pause | next | previous | now_playing | search_play{query,kind?=songs|albums|artists|all} | play_playlist{name}\n\
spotify: play | pause | next | previous | now_playing | play_uri{uri=spotify:track:ID} | search{query} (opens the results, then click one)\n\
finder: open{path} | reveal{path} | trash!{path}\n\
safari, chrome, brave: open_url{url} | get_title | get_url | list_tabs | run_js!{script} (returns the script's text result)\n\
system_events: menu_click{app,path=[\"File\",\"New Window\"]} (any menu item of any app, at once, nothing opens on screen)\n\
shortcuts: run!{name,input?} | list"
        .to_string()
}

/// The prompt section that teaches the model to use bridges.
pub fn prompt_section() -> String {
    // The bridges drive Mac apps through AppleScript: nothing to offer on Windows.
    if cfg!(windows) {
        return String::new();
    }
    format!(
        "\nApp bridges: call `bridge{{app, action, args}}` for these ready-made actions. PREFER a bridge over clicking \
whenever one exists for what you need: it is faster and exact. If a bridge returns an error, or the code \
automation_denied (macOS has not allowed Marsmelo to control that app), fall back to clicking and typing. Actions \
marked ! pause for the person first. Mail compose never sends: only the separate send action does, and only when the \
task asks for it.\n{}\n",
        catalogue()
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn catalogue_is_compact_and_mentions_every_app() {
        let c = catalogue();
        for app in ["mail", "notes", "calendar", "reminders", "music", "spotify", "finder", "safari", "chrome", "system_events", "shortcuts"] {
            assert!(c.contains(app), "{app}");
        }
        assert!(c.len() < 1800, "{}", c.len());
        assert!(prompt_section().contains("PREFER a bridge"));
    }
}
