//! What a parsed instant command looks like.

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

/// A media or system key (sent as a "system defined" key event).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Media {
    PlayPause,
    Next,
    Previous,
    VolumeUp,
    VolumeDown,
    Mute,
    BrightnessUp,
    BrightnessDown,
}

impl Media {
    pub fn name(self) -> &'static str {
        match self {
            Media::PlayPause => "play_pause",
            Media::Next => "next",
            Media::Previous => "previous",
            Media::VolumeUp => "volume_up",
            Media::VolumeDown => "volume_down",
            Media::Mute => "mute",
            Media::BrightnessUp => "brightness_up",
            Media::BrightnessDown => "brightness_down",
        }
    }
}

/// One concrete thing to do. The desktop layer carries each out.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "do", rename_all = "snake_case")]
pub enum Action {
    /// A keyboard shortcut like "cmd+shift+t".
    Key { combo: String },
    Type { text: String },
    /// Pixels; positive `dy` scrolls up, negative down.
    Scroll { dx: i32, dy: i32 },
    OpenApp { name: String, bundle: Option<String> },
    /// Open a web address, in a given app (a browser) or the default browser.
    OpenUrl { url: String, app: Option<String> },
    QuitApp { name: String, bundle: Option<String> },
    HideApp { name: String, bundle: Option<String> },
    Media { key: Media },
    /// 0 to 100.
    SetVolume { level: u8 },
    /// Named system helpers: "mute", "unmute", "zoom_window".
    System { op: String },
    /// Press the on-screen element (button, link, row, tab) whose name matches, read from the
    /// accessibility tree at run time: "click on Liked Songs", "open Downloads".
    PressLabel { label: String },
}

impl Action {
    pub fn key(c: &str) -> Action {
        Action::Key { combo: c.into() }
    }

    /// The tool name and arguments this action stands for, in the same shape
    /// the agent's own tools use (so the safety checks see the same thing).
    pub fn tool(&self) -> (&'static str, Value) {
        match self {
            Action::Key { combo } => ("key", json!({"combo": combo})),
            Action::Type { text } => ("type_text", json!({"text": text})),
            Action::Scroll { dx, dy } => {
                let (direction, amount) = if *dy > 0 {
                    ("up", *dy)
                } else if *dy < 0 {
                    ("down", -*dy)
                } else if *dx > 0 {
                    ("left", *dx)
                } else {
                    ("right", -*dx)
                };
                ("scroll", json!({"direction": direction, "amount": (amount / 80).max(1)}))
            }
            Action::OpenApp { name, bundle } => ("open_app", json!({"name": name, "bundle": bundle})),
            Action::OpenUrl { url, app } => ("open_url", json!({"url": url, "app": app})),
            Action::QuitApp { name, bundle } => ("quit_app", json!({"name": name, "bundle": bundle})),
            Action::HideApp { name, bundle } => ("hide_app", json!({"name": name, "bundle": bundle})),
            Action::Media { key } => ("media", json!({"key": key.name()})),
            Action::SetVolume { level } => ("set_volume", json!({"level": level})),
            Action::System { op } => ("system", json!({"op": op})),
            Action::PressLabel { label } => ("press", json!({"label": label})),
        }
    }

    /// Short human text for a step list.
    pub fn describe(&self) -> String {
        match self {
            Action::Key { combo } => format!("Press {combo}"),
            Action::Type { text } => format!("Type \"{}\"", crate::short(text, 40)),
            Action::Scroll { dx, dy } => {
                let d = if *dy > 0 {
                    "up"
                } else if *dy < 0 {
                    "down"
                } else if *dx > 0 {
                    "left"
                } else {
                    "right"
                };
                format!("Scroll {d}")
            }
            Action::OpenApp { name, .. } => format!("Open {name}"),
            Action::OpenUrl { url, app: Some(a) } => format!("Open {url} in {a}"),
            Action::OpenUrl { url, .. } => format!("Go to {url}"),
            Action::QuitApp { name, .. } => format!("Quit {name}"),
            Action::HideApp { name, .. } => format!("Hide {name}"),
            Action::Media { key } => format!("Media key {}", key.name()),
            Action::SetVolume { level } => format!("Set volume to {level}%"),
            Action::System { op } => format!("System: {op}"),
            Action::PressLabel { label } => format!("Click \"{}\"", crate::short(label, 40)),
        }
    }

    /// Does this action need to scale when asked for "a little more"?
    pub fn halved(&self) -> Action {
        match self {
            Action::Scroll { dx, dy } => Action::Scroll { dx: dx / 2, dy: dy / 2 },
            other => other.clone(),
        }
    }
}

/// A request the local commands can handle, ready to run.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Instant {
    /// Which command matched ("new_tab", "open_app", "chain", ...).
    pub id: String,
    /// What the pill and step list say: "Opening Spotify".
    pub label: String,
    /// What to say out loud afterwards.
    pub reply: String,
    pub actions: Vec<Action>,
    /// Set when it must wait for a confirm (quit, lock, empty trash).
    pub risk: Option<String>,
    /// "again" / "more" may repeat it.
    pub repeatable: bool,
}
