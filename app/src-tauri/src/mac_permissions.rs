//! Request permissions from the application process, so macOS attributes the prompt to Marsmelo.app.
use block2::RcBlock;
use objc2::runtime::{AnyClass, AnyObject, Bool};
use objc2::{msg_send, rc::autoreleasepool};
use serde_json::{Value, json};
use std::sync::mpsc;
use std::time::Duration;

#[link(name = "AVFoundation", kind = "framework")]
unsafe extern "C" {
    static AVMediaTypeAudio: *const AnyObject;
}
#[link(name = "Speech", kind = "framework")]
unsafe extern "C" {}
#[link(name = "ScreenCaptureKit", kind = "framework")]
unsafe extern "C" {}

const PROMPT_TIMEOUT: Duration = Duration::from_secs(90);

fn microphone_status() -> &'static str {
    let Some(device) = AnyClass::get(c"AVCaptureDevice") else { return "unknown" };
    let state: isize = unsafe { msg_send![device, authorizationStatusForMediaType: AVMediaTypeAudio] };
    match state {
        0 => "notDetermined",
        1 => "restricted",
        2 => "denied",
        3 => "authorized",
        _ => "unknown",
    }
}

fn speech_status() -> &'static str {
    let Some(recognizer) = AnyClass::get(c"SFSpeechRecognizer") else { return "unknown" };
    let state: isize = unsafe { msg_send![recognizer, authorizationStatus] };
    match state {
        0 => "notDetermined",
        1 => "denied",
        2 => "restricted",
        3 => "authorized",
        _ => "unknown",
    }
}

pub fn request_microphone() {
    if microphone_status() != "notDetermined" { return; }
    let Some(device) = AnyClass::get(c"AVCaptureDevice") else { return };
    let (tx, rx) = mpsc::channel();
    let callback = RcBlock::new(move |_: Bool| { let _ = tx.send(()); });
    autoreleasepool(|_| unsafe {
        let _: () = msg_send![device, requestAccessForMediaType: AVMediaTypeAudio, completionHandler: &*callback];
    });
    let _ = rx.recv_timeout(PROMPT_TIMEOUT);
}

pub fn request_speech() {
    if speech_status() != "notDetermined" { return; }
    let Some(recognizer) = AnyClass::get(c"SFSpeechRecognizer") else { return };
    let (tx, rx) = mpsc::channel();
    let callback = RcBlock::new(move |_: isize| { let _ = tx.send(()); });
    autoreleasepool(|_| unsafe {
        let _: () = msg_send![recognizer, requestAuthorization: &*callback];
    });
    let _ = rx.recv_timeout(PROMPT_TIMEOUT);
}

pub fn voice_permissions(request: bool) -> Value {
    if request {
        request_microphone();
        // A person who declines microphone access does not need a second prompt yet.
        if microphone_status() == "authorized" { request_speech(); }
    }
    json!({"mic": microphone_status(), "speech": speech_status()})
}

// ------------------------------------------------------------------ Automation (Apple Events)
//
// macOS asks "Marsmelo wants to control <app>" the first time Marsmelo sends that app an Apple Event,
// one app at a time, in the middle of a task. These functions ask for every app Marsmelo drives in one go,
// while the person is setting it up. An app that is not running is opened hidden for the question and
// closed again afterwards.

#[link(name = "ApplicationServices", kind = "framework")]
unsafe extern "C" {
    fn AECreateDesc(type_code: u32, data: *const std::ffi::c_void, size: isize, result: *mut AeDesc) -> i16;
    fn AEDisposeDesc(desc: *mut AeDesc) -> i16;
    fn AEDeterminePermissionToAutomateTarget(target: *const AeDesc, class: u32, id: u32, ask: u8) -> i32;
}

// Same layout as the Finder check in timeline.rs, so the shared C declarations agree.
#[repr(C)]
struct AeDesc {
    kind: u32,
    data: *mut std::ffi::c_void,
}

const TYPE_BUNDLE_ID: u32 = u32::from_be_bytes(*b"bund");
const TYPE_WILDCARD: u32 = u32::from_be_bytes(*b"****");

/// The apps Marsmelo scripts: the ready-made actions (Mail, Notes, Calendar, Reminders, Music, Spotify, Finder,
/// Safari, Chrome, System Events) and the browsers it reads the page address from.
const AUTOMATION_APPS: &[(&str, &str)] = &[
    ("com.apple.systemevents", "System Events"),
    ("com.apple.finder", "Finder"),
    ("com.apple.Safari", "Safari"),
    ("com.google.Chrome", "Google Chrome"),
    ("com.brave.Browser", "Brave Browser"),
    ("com.microsoft.edgemac", "Microsoft Edge"),
    ("company.thebrowser.Browser", "Arc"),
    ("com.apple.mail", "Mail"),
    ("com.apple.Notes", "Notes"),
    ("com.apple.iCal", "Calendar"),
    ("com.apple.reminders", "Reminders"),
    ("com.apple.Music", "Music"),
    ("com.spotify.client", "Spotify"),
];

/// macOS's answer for one app: 0 allowed, -1743 refused, -1744 not asked yet, -600 the app is not running.
/// With `ask` the question is shown and this waits for the person to answer.
fn automation_code(bundle: &str, ask: bool) -> i32 {
    let mut desc = AeDesc { kind: 0, data: std::ptr::null_mut() };
    let bytes = bundle.as_bytes();
    unsafe {
        if AECreateDesc(TYPE_BUNDLE_ID, bytes.as_ptr().cast(), bytes.len() as isize, &mut desc) != 0 {
            return -1;
        }
        let code = AEDeterminePermissionToAutomateTarget(&desc, TYPE_WILDCARD, TYPE_WILDCARD, ask as u8);
        AEDisposeDesc(&mut desc);
        code
    }
}

fn automation_state(code: i32) -> &'static str {
    match code {
        0 => "authorized",
        -1743 => "denied",
        -1744 => "notDetermined",
        -600 => "notRunning",
        _ => "unknown",
    }
}

fn automation_installed() -> impl Iterator<Item = &'static (&'static str, &'static str)> {
    AUTOMATION_APPS.iter().filter(|(bundle, _)| mm_input::system::installed_bundle_path(bundle).is_some())
}

/// What macOS says about each installed app right now, without asking anything. Apps that are not
/// running cannot be checked (`notRunning`); they are asked when the person presses Allow.
pub fn check_automation() -> Value {
    let apps: Vec<Value> = automation_installed()
        .map(|(bundle, name)| {
            let running = mm_input::system::running_bundle_path(bundle).is_some();
            let state = if running { automation_state(automation_code(bundle, false)) } else { "notRunning" };
            json!({"bundle": bundle, "name": name, "state": state})
        })
        .collect();
    json!({"supported": true, "apps": apps})
}

/// Ask for every installed app, one macOS question each. Blocks until the person has answered them all.
pub fn request_automation() -> Value {
    let mut apps = Vec::new();
    for (bundle, name) in automation_installed() {
        let was_running = mm_input::system::running_bundle_path(bundle).is_some();
        if !was_running {
            let _ = std::process::Command::new("/usr/bin/open").args(["-g", "-j", "-b", bundle]).status();
            for _ in 0..60 {
                if mm_input::system::running_bundle_path(bundle).is_some() {
                    break;
                }
                std::thread::sleep(Duration::from_millis(100));
            }
        }
        let running = mm_input::system::running_bundle_path(bundle).is_some();
        let code = if running { automation_code(bundle, true) } else { -600 };
        if !was_running && running {
            let _ = mm_input::system::quit_app(bundle);
        }
        apps.push(json!({"bundle": bundle, "name": name, "state": automation_state(code)}));
    }
    json!({"supported": true, "apps": apps})
}

/// Ask CoreGraphics, then request the shareable content list through ScreenCaptureKit if
/// still unapproved. The framework's response is discarded and nothing is recorded or stored.
pub fn request_screen_recording() {
    mm_core::desktop::request_screen_recording();
    if mm_core::desktop::permissions().screen_recording { return; }
    let Some(content) = AnyClass::get(c"SCShareableContent") else { return };
    let (tx, rx) = mpsc::channel();
    let callback = RcBlock::new(move |_: *mut AnyObject, _: *mut AnyObject| { let _ = tx.send(()); });
    autoreleasepool(|_| unsafe {
        let _: () = msg_send![content, getShareableContentWithCompletionHandler: &*callback];
    });
    let _ = rx.recv_timeout(Duration::from_secs(5));
}
