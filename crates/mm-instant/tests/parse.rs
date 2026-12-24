use mm_instant::apps::sample_apps;
use mm_instant::{Action, Ctx, Instant, Media, parse};

fn p(text: &str) -> Option<Instant> {
    let apps = sample_apps();
    parse(text, &Ctx { apps: &apps, last: None })
}

fn key(text: &str) -> String {
    match p(text).unwrap_or_else(|| panic!("not instant: {text}")).actions.as_slice() {
        [Action::Key { combo }] => combo.clone(),
        other => panic!("{text}: {other:?}"),
    }
}

fn acts(text: &str) -> Vec<Action> {
    p(text).unwrap_or_else(|| panic!("not instant: {text}")).actions
}

fn none(text: &str) {
    match p(text) {
        // A bare "click X" is only a guess: the runtime keeps it local only when X is on screen.
        Some(i) if matches!(i.actions.as_slice(), [Action::PressLabel { .. }]) => {}
        Some(i) => panic!("should go to the model: {text:?} -> {i:?}"),
        None => {}
    }
}

#[test]
fn apps() {
    assert_eq!(acts("open spotify"), [Action::OpenApp { name: "Spotify".into(), bundle: Some("com.spotify.client".into()) }]);
    for t in ["Open Spotify", "launch spotify", "hey marsmelo, can you please open Spotify for me?", "switch to Spotify", "go to spotify", "bring up spotify", "start spotify", "open the Spotify app", "pull up spotify", "open spotfy"] {
        match acts(t).as_slice() {
            [Action::OpenApp { name, .. }] => assert_eq!(name, "Spotify", "{t}"),
            o => panic!("{t}: {o:?}"),
        }
    }
    for (t, name) in [("open chrome", "Google Chrome"), ("open vs code", "Visual Studio Code"), ("open vscode", "Visual Studio Code"), ("open settings", "System Settings"), ("open whatsapp", "WhatsApp"), ("open face time", "FaceTime"), ("open notes", "Notes"), ("launch terminal", "Terminal"), ("open finder", "Finder"), ("open the calculator", "Calculator"), ("go to messages", "Messages"), ("open email", "Mail")] {
        match acts(t).as_slice() {
            [Action::OpenApp { name: n, .. }] => assert_eq!(n, name, "{t}"),
            o => panic!("{t}: {o:?}"),
        }
    }
}

#[test]
fn labels_and_replies() {
    let i = p("open spotify").unwrap();
    assert_eq!(i.label, "Opening Spotify");
    assert_eq!(i.reply, "Opening Spotify.");
    assert!(i.risk.is_none());
    assert_eq!(p("switch to notes").unwrap().label, "Switching to Notes");
}

#[test]
#[cfg_attr(windows, ignore = "written with the Mac's apps, keys or folders")]
fn quit_and_hide() {
    let q = p("quit spotify").unwrap();
    assert!(matches!(q.actions.as_slice(), [Action::QuitApp { name, .. }] if name == "Spotify"));
    assert_eq!(q.risk.as_deref(), Some("This quits Spotify"));
    assert!(matches!(acts("hide slack").as_slice(), [Action::HideApp { name, .. }] if name == "Slack"));
    assert_eq!(key("hide"), "cmd+h");
    assert_eq!(key("hide this"), "cmd+h");
    let q = p("quit").unwrap();
    assert!(q.risk.is_some());
    assert_eq!(key("quit"), "cmd+q");
    none("quit the thing that is broken");
    none("quit finder");
}

#[test]
fn sites_and_urls() {
    assert_eq!(acts("go to youtube.com"), [Action::OpenUrl { url: "https://youtube.com".into(), app: None }]);
    assert_eq!(acts("open https://example.org/a?b=1"), [Action::OpenUrl { url: "https://example.org/a?b=1".into(), app: None }]);
    assert_eq!(acts("go to youtube"), [Action::OpenUrl { url: "https://www.youtube.com".into(), app: None }]);
    assert_eq!(acts("open gmail"), [Action::OpenUrl { url: "https://mail.google.com".into(), app: None }]);
    assert_eq!(acts("go to github"), [Action::OpenUrl { url: "https://github.com".into(), app: None }]);
    assert_eq!(acts("go to localhost:3000"), [Action::OpenUrl { url: "http://localhost:3000".into(), app: None }]);
    assert_eq!(acts("visit youtube dot com"), [Action::OpenUrl { url: "https://youtube.com".into(), app: None }]);
    // an installed app beats the website of the same name
    assert!(matches!(acts("go to whatsapp").as_slice(), [Action::OpenApp { .. }]));
    assert_eq!(acts("open youtube in chrome"), [Action::OpenUrl { url: "https://www.youtube.com".into(), app: Some("Google Chrome".into()) }]);
}

#[test]
fn compound_with_browser() {
    let i = p("open Safari and go to youtube.com").unwrap();
    assert_eq!(i.actions, [Action::OpenUrl { url: "https://youtube.com".into(), app: Some("Safari".into()) }]);
    assert_eq!(i.label, "Opening youtube.com in Safari");
    let i = p("open notes and scroll down").unwrap();
    assert_eq!(i.actions.len(), 2);
    assert_eq!(i.id, "chain");
    assert_eq!(i.label, "Opening Notes, then scrolling down");
    assert_eq!(acts("copy and paste").len(), 2);
}

#[test]
#[cfg_attr(windows, ignore = "written with the Mac's apps, keys or folders")]
fn windows() {
    assert_eq!(key("minimize"), "cmd+m");
    assert_eq!(key("minimise the window"), "cmd+m");
    assert_eq!(key("make it full screen"), "ctrl+cmd+f");
    assert_eq!(key("go fullscreen"), "ctrl+cmd+f");
    assert_eq!(key("exit full screen"), "ctrl+cmd+f");
    assert_eq!(key("close window"), "cmd+w");
    assert_eq!(key("close this"), "cmd+w");
    assert_eq!(key("next window"), "cmd+`");
    assert_eq!(key("show desktop"), "f11");
    assert_eq!(key("mission control"), "ctrl+up");
    assert_eq!(key("app expose"), "ctrl+down");
    assert_eq!(key("close all windows"), "cmd+alt+w");
    assert_eq!(acts("zoom window"), [Action::System { op: "zoom_window".into() }]);
    assert_eq!(acts("maximize"), [Action::System { op: "zoom_window".into() }]);
}

#[test]
#[cfg_attr(windows, ignore = "written with the Mac's apps, keys or folders")]
fn tabs_and_browser() {
    assert_eq!(key("new tab"), "cmd+t");
    assert_eq!(key("open a new tab please"), "cmd+t");
    assert_eq!(key("close tab"), "cmd+w");
    assert_eq!(key("reopen closed tab"), "cmd+shift+t");
    assert_eq!(key("restore the last closed tab"), "cmd+shift+t");
    assert_eq!(key("next tab"), "cmd+shift+]");
    assert_eq!(key("go to previous tab"), "cmd+shift+[");
    assert_eq!(key("go to tab 3"), "cmd+3");
    assert_eq!(key("switch to tab two"), "cmd+2");
    assert_eq!(key("third tab"), "cmd+3");
    assert_eq!(key("last tab"), "cmd+9");
    assert_eq!(key("go back"), "cmd+[");
    assert_eq!(key("forward"), "cmd+]");
    assert_eq!(key("reload"), "cmd+r");
    assert_eq!(key("refresh the page"), "cmd+r");
    assert_eq!(key("find"), "cmd+f");
    assert_eq!(key("focus the address bar"), "cmd+l");
    assert_eq!(key("hard refresh"), "cmd+shift+r");
    assert_eq!(key("bookmark this page"), "cmd+d");
    assert_eq!(key("new private window"), "cmd+shift+n");
}

#[test]
fn search() {
    assert_eq!(acts("search google for cute cats"), [Action::OpenUrl { url: "https://www.google.com/search?q=cute+cats".into(), app: None }]);
    assert_eq!(acts("google rust lifetimes"), [Action::OpenUrl { url: "https://www.google.com/search?q=rust+lifetimes".into(), app: None }]);
    assert_eq!(acts("search youtube for lofi beats"), [Action::OpenUrl { url: "https://www.youtube.com/results?search_query=lofi+beats".into(), app: None }]);
    assert_eq!(acts("look up tauri on wikipedia").len(), 1);
    none("search for the invoice");
    none("search my files for taxes");
}

#[test]
#[cfg_attr(windows, ignore = "written with the Mac's apps, keys or folders")]
fn page() {
    assert_eq!(acts("scroll down"), [Action::Scroll { dx: 0, dy: -400 }]);
    assert_eq!(acts("scroll up"), [Action::Scroll { dx: 0, dy: 400 }]);
    assert_eq!(acts("scroll down a little"), [Action::Scroll { dx: 0, dy: -160 }]);
    assert_eq!(acts("scroll down a lot"), [Action::Scroll { dx: 0, dy: -1200 }]);
    assert_eq!(acts("scroll down 3"), [Action::Scroll { dx: 0, dy: -240 }]);
    assert_eq!(key("scroll to the top"), "cmd+up");
    assert_eq!(key("go to the bottom"), "cmd+down");
    assert_eq!(key("page down"), "pagedown");
    assert_eq!(key("page up"), "pageup");
    assert_eq!(key("zoom in"), "cmd+=");
    assert_eq!(key("zoom out"), "cmd+-");
    assert_eq!(key("reset zoom"), "cmd+0");
    none("scroll to the pricing section");
}

#[test]
fn again_and_more() {
    let apps = sample_apps();
    let down = parse("scroll down", &Ctx { apps: &apps, last: None }).unwrap();
    let ctx = Ctx { apps: &apps, last: Some(&down) };
    assert_eq!(parse("again", &ctx).unwrap().actions, down.actions);
    assert_eq!(parse("more", &ctx).unwrap().actions, down.actions);
    assert_eq!(parse("a little more", &ctx).unwrap().actions, [Action::Scroll { dx: 0, dy: -200 }]);
    assert_eq!(parse("do it again", &ctx).unwrap().actions, down.actions);
    // nothing to repeat
    assert!(parse("again", &Ctx { apps: &apps, last: None }).is_none());
    // "more" only continues things that make sense to continue
    let open = parse("open notes", &Ctx { apps: &apps, last: None }).unwrap();
    assert!(parse("more", &Ctx { apps: &apps, last: Some(&open) }).is_none());
}

#[test]
#[cfg_attr(windows, ignore = "written with the Mac's apps, keys or folders")]
fn editing() {
    assert_eq!(key("copy"), "cmd+c");
    assert_eq!(key("paste"), "cmd+v");
    assert_eq!(key("cut"), "cmd+x");
    assert_eq!(key("undo"), "cmd+z");
    assert_eq!(key("redo"), "cmd+shift+z");
    assert_eq!(key("select all"), "cmd+a");
    assert_eq!(key("press enter"), "return");
    assert_eq!(key("escape"), "escape");
    assert_eq!(key("paste and match style"), "cmd+alt+shift+v");
}

#[test]
fn type_and_press() {
    assert_eq!(acts("type Hello World!"), [Action::Type { text: "Hello World!".into() }]);
    assert_eq!(acts("please type \"Dear Sam,\""), [Action::Type { text: "Dear Sam,".into() }]);
    assert_eq!(acts("type hello and press enter"), [Action::Type { text: "hello".into() }, Action::key("return")]);
    assert_eq!(key("press cmd+t"), "cmd+t");
    assert_eq!(key("press command shift t"), "shift+cmd+t");
    assert_eq!(key("hit control tab"), "ctrl+tab");
    assert_eq!(key("press the down arrow"), "down");
    assert_eq!(key("press page down"), "pagedown");
    assert_eq!(key("press F5"), "f5");
    assert_eq!(key("press cmd+q"), "cmd+q");
    none("press the red button");
    none("press cmd+t+t");
    none("type");
}

#[test]
#[cfg_attr(windows, ignore = "written with the Mac's apps, keys or folders")]
fn media_and_system() {
    assert_eq!(acts("play"), [Action::Media { key: Media::PlayPause }]);
    assert_eq!(acts("pause the music"), [Action::Media { key: Media::PlayPause }]);
    assert_eq!(acts("next song"), [Action::Media { key: Media::Next }]);
    assert_eq!(acts("previous track"), [Action::Media { key: Media::Previous }]);
    assert_eq!(acts("volume up").len(), 2);
    assert_eq!(acts("turn it down"), [Action::Media { key: Media::VolumeDown }, Action::Media { key: Media::VolumeDown }]);
    assert_eq!(acts("mute"), [Action::System { op: "mute".into() }]);
    assert_eq!(acts("unmute"), [Action::System { op: "unmute".into() }]);
    assert_eq!(acts("set volume to 40%"), [Action::SetVolume { level: 40 }]);
    assert_eq!(acts("volume to 75 percent"), [Action::SetVolume { level: 75 }]);
    assert_eq!(acts("max volume"), [Action::SetVolume { level: 100 }]);
    assert_eq!(acts("brightness up")[0], Action::Media { key: Media::BrightnessUp });
    assert_eq!(acts("make the screen dimmer")[0], Action::Media { key: Media::BrightnessDown });
    assert_eq!(key("take a screenshot"), "cmd+shift+3");
    assert_eq!(key("screenshot of an area"), "cmd+shift+4");
    assert_eq!(key("spotlight"), "cmd+space");
    let lock = p("lock screen").unwrap();
    assert_eq!(lock.actions, [Action::key("ctrl+cmd+q")]);
    assert!(lock.risk.is_some());
    let trash = p("empty the trash").unwrap();
    assert!(trash.risk.is_some());
    assert_eq!(trash.actions.len(), 2);
    none("set volume to 300");
}

#[test]
#[cfg_attr(windows, ignore = "written with the Mac's apps, keys or folders")]
fn typos_still_match() {
    assert_eq!(key("minimze"), "cmd+m");
    assert_eq!(key("full screan"), "ctrl+cmd+f");
    assert_eq!(acts("scrol down"), [Action::Scroll { dx: 0, dy: -400 }]);
    assert_eq!(key("reolad"), "cmd+r");
}

#[test]
fn not_instant() {
    for t in [
        "open the email from Sam and reply",
        "reply to Sam's email",
        "write an email to Sam about Friday",
        "play some jazz on spotify",
        "what's the weather",
        "find the cheapest flight to Paris",
        "open the pdf and summarize it",
        "send a message to Sam",
        "go to the settings page and change my password",
        "open notes and write a shopping list",
        "book a table for two",
        "close the deal",
        "scroll until you see the checkout button",
        "",
        "   ",
        "...",
        "hello",
        "open",
        "tell me a joke",
        "remind me to call mom at 5",
        "go to sleep",
        "turn the lights off",
        "delete all my files",
        "click the blue button",
        "open the third email in my inbox",
    ] {
        none(t);
    }
}

#[test]
fn polite_and_noisy_forms() {
    for t in ["Hey Marsmelo, could you please open a new tab?", "ok marsmelo new tab", "NEW TAB!!", "  new   tab  ", "can you new tab for me", "please, just open a new tab now"] {
        assert_eq!(key(t), "cmd+t", "{t}");
    }
}

#[test]
fn casual_phrasing_and_on_screen_names() {
    for t in ["yo bro can you open Spotify", "bro open spotify", "sweetheart open spotify please", "dude, could you please open spotify for me bro"] {
        assert!(matches!(acts(t).as_slice(), [Action::OpenApp { name, .. }] if name == "Spotify"), "{t}");
    }
    let label = |t: &str| match acts(t).as_slice() {
        [Action::PressLabel { label }] => label.clone(),
        other => panic!("{t}: {other:?}"),
    };
    assert_eq!(label("click on Liked Songs"), "Liked Songs");
    assert_eq!(label("open liked"), "liked");
    assert_eq!(label("go to my library"), "library");
    assert_eq!(label("tap the Downloads folder"), "Downloads");
    assert_eq!(label("click on the like button"), "like");
    assert_eq!(label("select Inbox"), "Inbox");
    // App names and table commands still win over a screen name.
    assert!(matches!(acts("open spotify and click on liked songs").as_slice(), [Action::OpenApp { .. }, Action::PressLabel { label }] if label == "liked songs"));
    for t in ["click the blue button", "press the red button", "click the first result", "open the pdf and summarize it"] {
        assert!(!matches!(p(t).map(|i| i.actions), Some(a) if matches!(a.as_slice(), [Action::PressLabel { .. }])), "{t}");
    }
}

/// These say more than one thing, or describe the text instead of giving it: the model does them.
#[test]
fn half_understood_requests_go_to_the_model() {
    for t in [
        "search google for cats and open the first result",
        "google lofi beats and play the first one",
        "type my email address",
        "type a reply to Sam saying yes",
        "type hello in the search box",
    ] {
        none(t);
    }
    // Two plain steps stay two steps, instead of one long text.
    assert!(matches!(acts("type hello and click send").as_slice(), [Action::Type { text }, Action::PressLabel { label }] if text == "hello" && label == "send"));
    assert_eq!(acts("type the quick brown fox"), [Action::Type { text: "the quick brown fox".into() }]);
    assert_eq!(acts("type salt and pepper"), [Action::Type { text: "salt and pepper".into() }]);
    assert_eq!(acts("search google for rock and roll")[0], Action::OpenUrl { url: "https://www.google.com/search?q=rock+and+roll".into(), app: None });
}

#[test]
#[cfg_attr(windows, ignore = "written with the Mac's apps, keys or folders")]
fn open_downloads_uses_the_finder_shortcut_for_downloads() {
    // Shift-Command-L is the Library.
    assert!(matches!(&acts("open downloads")[1], Action::Key { combo } if combo == "cmd+alt+l"));
}
