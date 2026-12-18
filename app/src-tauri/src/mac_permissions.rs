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
