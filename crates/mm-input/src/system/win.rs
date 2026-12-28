//! Windows system helpers: media keys through `SendInput`, volume through the Core Audio
//! endpoint, quitting and hiding apps through window messages, brightness through WMI.

use super::{MediaKey, RunningApp};
use crate::win::{send, vk_event};
use anyhow::{Result, anyhow, bail};
use mm_sys::proc;
use std::os::windows::process::CommandExt;
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::Media::Audio::Endpoints::IAudioEndpointVolume;
use windows::Win32::Media::Audio::{IMMDeviceEnumerator, MMDeviceEnumerator, eMultimedia, eRender};
use windows::Win32::System::Com::{CLSCTX_ALL, CoCreateInstance};
use windows::Win32::UI::Shell::{SHERB_NOCONFIRMATION, SHERB_NOPROGRESSUI, SHERB_NOSOUND, SHEmptyRecycleBinW, ShellExecuteW};
use windows::Win32::UI::WindowsAndMessaging::{
    IsZoomed, PostMessageW, SW_MAXIMIZE, SW_MINIMIZE, SW_RESTORE, SW_SHOWNORMAL, ShowWindow, WM_CLOSE,
};
use windows::core::{PCWSTR, w};

const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// Virtual-key code of a media key (brightness has none: it goes through WMI).
fn media_vk(k: MediaKey) -> Option<u16> {
    Some(match k {
        MediaKey::VolumeUp => 0xAF,
        MediaKey::VolumeDown => 0xAE,
        MediaKey::Mute => 0xAD,
        MediaKey::Next => 0xB0,
        MediaKey::Previous => 0xB1,
        MediaKey::PlayPause => 0xB3,
        MediaKey::BrightnessUp | MediaKey::BrightnessDown => return None,
    })
}

/// Press and release a media key (volume, play/pause, ...).
pub fn media_key(key: MediaKey) -> Result<()> {
    match media_vk(key) {
        Some(vk) => send(&[vk_event(vk, false), vk_event(vk, true)]),
        None => brightness(if key == MediaKey::BrightnessUp { 10 } else { -10 }),
    }
}

/// PowerShell that nudges the built-in display's brightness by `delta` percent (laptops only).
pub fn brightness_script(delta: i32) -> String {
    format!(
        "$b=(Get-CimInstance -Namespace root/WMI -ClassName WmiMonitorBrightness).CurrentBrightness; \
         $n=[Math]::Min(100,[Math]::Max(0,$b+({delta}))); \
         Get-CimInstance -Namespace root/WMI -ClassName WmiMonitorBrightnessMethods | \
         Invoke-CimMethod -MethodName WmiSetBrightness -Arguments @{{Timeout=1;Brightness=$n}} | Out-Null"
    )
}

fn brightness(delta: i32) -> Result<()> {
    let st = std::process::Command::new("powershell")
        .args(["-NoProfile", "-NonInteractive", "-Command", &brightness_script(delta)])
        .creation_flags(CREATE_NO_WINDOW)
        .status()?;
    if st.success() { Ok(()) } else { Err(anyhow!("this screen does not allow brightness changes (only built-in laptop screens do)")) }
}

fn endpoint() -> Result<IAudioEndpointVolume> {
    mm_sys::com::ensure();
    unsafe {
        let en: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
        let dev = en.GetDefaultAudioEndpoint(eRender, eMultimedia)?;
        Ok(dev.Activate::<IAudioEndpointVolume>(CLSCTX_ALL, None)?)
    }
}

/// Output volume 0 to 100.
pub fn set_volume(level: u8) -> Result<()> {
    let v = endpoint()?;
    unsafe { v.SetMasterVolumeLevelScalar(level.min(100) as f32 / 100.0, std::ptr::null()) }.map_err(|e| anyhow!("could not set the volume: {e}"))
}

/// Empty the Recycle Bin without Windows asking again (the command already waited for a confirm).
pub fn empty_recycle_bin() -> Result<()> {
    unsafe { SHEmptyRecycleBinW(None, PCWSTR::null(), SHERB_NOCONFIRMATION | SHERB_NOPROGRESSUI | SHERB_NOSOUND) }
        .map_err(|e| anyhow!("could not empty the Recycle Bin: {e}"))
}

pub fn set_muted(muted: bool) -> Result<()> {
    let v = endpoint()?;
    unsafe { v.SetMute(muted, std::ptr::null()) }.map_err(|e| anyhow!("could not change mute: {e}"))
}

/// Dark or light colours for Windows and its apps.
pub fn set_dark(dark: bool) -> Result<()> {
    use std::os::windows::process::CommandExt;
    for name in ["AppsUseLightTheme", "SystemUsesLightTheme"] {
        let ok = std::process::Command::new("reg.exe")
            .args(["add", r"HKCU\Software\Microsoft\Windows\CurrentVersion\Themes\Personalize", "/v", name, "/t", "REG_DWORD", "/d", if dark { "0" } else { "1" }, "/f"])
            .creation_flags(0x0800_0000) // no console window
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status()?;
        if !ok.success() {
            return Err(anyhow!("Windows did not take the new colours"));
        }
    }
    Ok(())
}

/// Apps with a window on the taskbar, without this process.
pub fn running_apps() -> Vec<RunningApp> {
    let me = std::process::id();
    let mut seen = std::collections::HashSet::new();
    let mut out: Vec<RunningApp> = proc::top_windows()
        .into_iter()
        .filter(|w| w.pid != me && seen.insert(w.pid))
        .filter_map(|w| Some(RunningApp { name: proc::display_name(w.pid)?, bundle_id: proc::exe_name(w.pid), pid: w.pid as i32 }))
        .collect();
    out.sort_by_key(|a| a.name.to_lowercase());
    out
}

/// Process ids whose program is called `target` ("spotify", "Spotify.exe").
/// Falls back to windows whose title ends with the name ("Google Chrome" is not "chrome.exe").
fn pids_named(target: &str) -> Vec<u32> {
    let by_exe: Vec<u32> = proc::processes().into_iter().filter(|(_, exe)| proc::name_matches(target, exe)).map(|(p, _)| p).collect();
    if !by_exe.is_empty() {
        return by_exe;
    }
    proc::windows_titled(target)
}

/// Ask an app to close its windows, like Alt+F4 / Cmd+Q: it may still ask to save.
pub fn quit_app(target: &str) -> Result<()> {
    let pids = pids_named(target);
    if pids.is_empty() {
        bail!("{target} is not running");
    }
    let wins: Vec<_> = proc::top_windows().into_iter().filter(|w| pids.contains(&w.pid)).collect();
    if wins.is_empty() {
        bail!("{target} has no window to close");
    }
    for w in wins {
        let _ = unsafe { PostMessageW(Some(HWND(w.hwnd as *mut _)), WM_CLOSE, WPARAM(0), LPARAM(0)) };
    }
    Ok(())
}

/// Minimise an app's windows (Windows has no "hide app").
pub fn hide_app(target: &str) -> Result<()> {
    let pids = pids_named(target);
    if pids.is_empty() {
        bail!("{target} is not running");
    }
    for w in proc::top_windows().into_iter().filter(|w| pids.contains(&w.pid)) {
        let _ = unsafe { ShowWindow(HWND(w.hwnd as *mut _), SW_MINIMIZE) };
    }
    Ok(())
}

/// The program that opens a browser by the name people use. ShellExecute finds these through
/// the "App Paths" registry entries the browsers install.
pub fn browser_exe(name: &str) -> Option<&'static str> {
    let n = mm_sys::startmenu::norm(name);
    Some(match n.as_str() {
        "chrome" | "google chrome" | "com google chrome" => "chrome.exe",
        "edge" | "microsoft edge" | "msedge" => "msedge.exe",
        "firefox" | "mozilla firefox" => "firefox.exe",
        "brave" | "brave browser" => "brave.exe",
        "opera" => "opera.exe",
        "vivaldi" => "vivaldi.exe",
        _ => return None,
    })
}

/// Open a web page in a specific browser.
pub fn open_url_in(app: &str, url: &str) -> Result<()> {
    if !(url.starts_with("http://") || url.starts_with("https://")) {
        bail!("only http(s) links can be opened");
    }
    mm_sys::com::ensure();
    let exe = browser_exe(app).map(String::from).unwrap_or_else(|| mm_sys::launch::resolve(app));
    let (f, u): (Vec<u16>, Vec<u16>) = (exe.encode_utf16().chain([0]).collect(), url.encode_utf16().chain([0]).collect());
    let r = unsafe { ShellExecuteW(None, w!("open"), PCWSTR(f.as_ptr()), PCWSTR(u.as_ptr()), PCWSTR::null(), SW_SHOWNORMAL) };
    if (r.0 as isize) > 32 { Ok(()) } else { Err(anyhow!("could not open {url} in {app}")) }
}

/// Process id of a running app by name.
pub fn find_pid(name: &str) -> Option<i32> {
    proc::find_pid(name).map(|p| p as i32)
}

/// Maximise the front window of an app, or restore it when it already is (the green button).
pub fn toggle_zoom(pid: i32) -> Result<()> {
    let w = proc::top_windows().into_iter().find(|w| w.pid == pid as u32).ok_or_else(|| anyhow!("no window to zoom"))?;
    let h = HWND(w.hwnd as *mut _);
    let _ = unsafe { ShowWindow(h, if IsZoomed(h).as_bool() { SW_RESTORE } else { SW_MAXIMIZE }) };
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn media_keys_have_codes() {
        assert_eq!(media_vk(MediaKey::PlayPause), Some(0xB3));
        assert_eq!(media_vk(MediaKey::BrightnessUp), None);
    }

    #[test]
    fn browsers_by_name() {
        assert_eq!(browser_exe("Google Chrome"), Some("chrome.exe"));
        assert_eq!(browser_exe("Microsoft Edge"), Some("msedge.exe"));
        assert_eq!(browser_exe("netscape"), None);
    }

    #[test]
    fn brightness_script_moves_by_the_delta() {
        assert!(brightness_script(-10).contains("$b+(-10)"));
        assert!(brightness_script(10).contains("WmiSetBrightness"));
    }
}
