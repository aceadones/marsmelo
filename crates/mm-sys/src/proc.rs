//! Processes and top-level windows (Windows). Process ids are `u32` here and `i32` in the
//! rest of Marsmelo (a pid fits easily), so callers cast at the edge.

use std::path::PathBuf;
use windows::Win32::Foundation::{CloseHandle, HWND, LPARAM, MAX_PATH};
use windows::Win32::System::Diagnostics::ToolHelp::{CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS};
use windows::Win32::System::Threading::{
    GetExitCodeProcess, OpenProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW,
};
use windows::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GWL_EXSTYLE, GetForegroundWindow, GetWindow, GetWindowLongW, GetWindowTextW, GetWindowThreadProcessId, GW_OWNER, IsWindowVisible,
    WS_EX_TOOLWINDOW,
};
use windows::core::{BOOL, PWSTR};

const STILL_ACTIVE: u32 = 259;

/// Full path of the program a process runs.
pub fn exe_path(pid: u32) -> Option<PathBuf> {
    unsafe {
        let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let mut buf = [0u16; MAX_PATH as usize * 2];
        let mut len = buf.len() as u32;
        let ok = QueryFullProcessImageNameW(h, PROCESS_NAME_WIN32, PWSTR(buf.as_mut_ptr()), &mut len).is_ok();
        let _ = CloseHandle(h);
        ok.then(|| PathBuf::from(String::from_utf16_lossy(&buf[..len as usize])))
    }
}

/// The program's file name, lower-case ("spotify.exe"). This is the Windows stand-in for a
/// Mac bundle id: stable per app, and what the Apps rules match on.
pub fn exe_name(pid: u32) -> Option<String> {
    exe_path(pid)?.file_name().map(|n| n.to_string_lossy().to_lowercase())
}

/// A readable app name from the file name: "Spotify.exe" -> "Spotify", "chrome.exe" -> "Chrome".
pub fn display_name(pid: u32) -> Option<String> {
    let stem = exe_path(pid)?.file_stem()?.to_string_lossy().into_owned();
    Some(pretty(&stem))
}

/// "chrome" -> "Chrome"; names that already have capitals are left alone.
pub fn pretty(stem: &str) -> String {
    if stem.chars().any(|c| c.is_uppercase()) {
        return stem.to_string();
    }
    let mut cs = stem.chars();
    match cs.next() {
        Some(f) => f.to_uppercase().collect::<String>() + cs.as_str(),
        None => String::new(),
    }
}

/// Is a process with this id still running?
pub fn alive(pid: u32) -> bool {
    unsafe {
        let Ok(h) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) else { return false };
        let mut code = 0u32;
        let ok = GetExitCodeProcess(h, &mut code).is_ok() && code == STILL_ACTIVE;
        let _ = CloseHandle(h);
        ok
    }
}

/// The process that owns the window with keyboard focus, and that window.
pub fn foreground() -> Option<(isize, u32)> {
    unsafe {
        let hwnd = GetForegroundWindow();
        if hwnd.0.is_null() {
            return None;
        }
        let mut pid = 0u32;
        GetWindowThreadProcessId(hwnd, Some(&mut pid));
        (pid != 0).then_some((hwnd.0 as isize, pid))
    }
}

/// Every running process as (pid, lower-case exe file name).
pub fn processes() -> Vec<(u32, String)> {
    let mut out = Vec::new();
    unsafe {
        let Ok(snap) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else { return out };
        let mut e = PROCESSENTRY32W { dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32, ..Default::default() };
        if Process32FirstW(snap, &mut e).is_ok() {
            loop {
                let len = e.szExeFile.iter().position(|c| *c == 0).unwrap_or(e.szExeFile.len());
                out.push((e.th32ProcessID, String::from_utf16_lossy(&e.szExeFile[..len]).to_lowercase()));
                if Process32NextW(snap, &mut e).is_err() {
                    break;
                }
            }
        }
        let _ = CloseHandle(snap);
    }
    out
}

/// One window a person can see and switch to (what the taskbar lists).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TopWindow {
    pub hwnd: isize,
    pub pid: u32,
    pub title: String,
}

/// Visible top-level windows with a title, front to back, without tool windows and owned
/// pop-ups.
pub fn top_windows() -> Vec<TopWindow> {
    unsafe extern "system" fn each(hwnd: HWND, lparam: LPARAM) -> BOOL {
        let out = unsafe { &mut *(lparam.0 as *mut Vec<TopWindow>) };
        unsafe {
            if !IsWindowVisible(hwnd).as_bool() {
                return true.into();
            }
            if GetWindowLongW(hwnd, GWL_EXSTYLE) as u32 & WS_EX_TOOLWINDOW.0 != 0 {
                return true.into();
            }
            if GetWindow(hwnd, GW_OWNER).is_ok_and(|o| !o.0.is_null()) {
                return true.into();
            }
            let mut buf = [0u16; 512];
            let n = GetWindowTextW(hwnd, &mut buf);
            if n <= 0 {
                return true.into();
            }
            let mut pid = 0u32;
            GetWindowThreadProcessId(hwnd, Some(&mut pid));
            out.push(TopWindow { hwnd: hwnd.0 as isize, pid, title: String::from_utf16_lossy(&buf[..n as usize]) });
        }
        true.into()
    }
    let mut out: Vec<TopWindow> = Vec::new();
    unsafe {
        let _ = EnumWindows(Some(each), LPARAM(&mut out as *mut _ as isize));
    }
    out
}

/// Does `query` name this exe ("spotify", "Spotify.exe", "visual studio code" vs "code.exe")?
pub fn name_matches(query: &str, exe: &str) -> bool {
    let q = query.trim().to_lowercase();
    let q = q.strip_suffix(".exe").unwrap_or(&q);
    let stem = exe.strip_suffix(".exe").unwrap_or(exe);
    !q.is_empty() && (stem == q || q.replace(' ', "") == stem)
}

/// Processes with a window that carries this app name in its title.
pub fn windows_titled(name: &str) -> Vec<u32> {
    let mut v: Vec<u32> = top_windows().into_iter().filter(|w| crate::launch::title_is_of(&w.title, name)).map(|w| w.pid).collect();
    v.dedup();
    v
}

/// A running app's process id by name or exe file name. Prefers a process that has a window.
pub fn find_pid(name: &str) -> Option<u32> {
    let wins = top_windows();
    let procs = processes();
    let hit = |p: &&(u32, String)| name_matches(name, &p.1);
    procs
        .iter()
        .filter(hit)
        .find(|p| wins.iter().any(|w| w.pid == p.0))
        .or_else(|| procs.iter().find(hit))
        .map(|p| p.0)
        .or_else(|| {
            // "Visual Studio Code" is a window title, not an exe name.
            windows_titled(name).first().copied()
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_match_exes() {
        assert!(name_matches("Spotify", "spotify.exe"));
        assert!(name_matches("spotify.exe", "spotify.exe"));
        assert!(name_matches("Google Chrome", "googlechrome.exe"));
        assert!(!name_matches("", "spotify.exe"));
        assert!(!name_matches("spot", "spotify.exe"));
    }

    #[test]
    fn pretty_names() {
        assert_eq!(pretty("chrome"), "Chrome");
        assert_eq!(pretty("VLC"), "VLC");
    }
}
