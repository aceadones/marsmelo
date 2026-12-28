//! What the windows may hand to a command.
//!
//! The screens are Marsmelo's own pages, but a command is still a door: anything that becomes a
//! path, a web address, a program to start or a window name is checked here first, in plain
//! functions that are tested without the app. Messages are for the person who typed the value.

use mm_core::mm_store::Connector;
use std::path::PathBuf;

fn has_control(s: &str) -> bool {
    s.chars().any(|c| c.is_control())
}

/// A file or folder path from a text box: trimmed, quotes removed, `~/` expanded, absolute, no control characters.
pub fn clean_path(raw: &str) -> Result<PathBuf, String> {
    let mut p = raw.trim().trim_matches(|c| c == '"' || c == '\'').trim().to_string();
    if p.is_empty() {
        return Err("Enter a path.".into());
    }
    if p.len() > 4096 || has_control(&p) {
        return Err("That path has odd characters in it.".into());
    }
    if let Some(rest) = p.strip_prefix("~/") {
        let home = mm_sys::data_reset::home().map_err(|_| "Could not find your home folder.".to_string())?;
        p = home.join(rest).to_string_lossy().into_owned();
    }
    let path = PathBuf::from(&p);
    if !path.is_absolute() {
        return Err("Use the full path, starting with / (or ~/).".into());
    }
    if path.components().any(|c| matches!(c, std::path::Component::ParentDir)) {
        return Err("Leave out the .. parts: use the full path.".into());
    }
    Ok(path)
}

/// A web address a person typed for a server: http or https, a host, no `user:password@`, nothing odd.
/// An empty value is fine when `allow_empty`.
pub fn check_http_url(raw: &str, allow_empty: bool) -> Result<(), String> {
    let u = raw.trim();
    if u.is_empty() {
        return if allow_empty { Ok(()) } else { Err("Enter the server address.".into()) };
    }
    if u.len() > 2048 || has_control(u) || u.contains(char::is_whitespace) {
        return Err("That address has spaces or odd characters in it.".into());
    }
    let (scheme, rest) = match u.split_once("://") {
        Some((s, r)) => (s.to_ascii_lowercase(), r),
        None => ("https".to_string(), u),
    };
    if scheme != "http" && scheme != "https" {
        return Err("The address must start with http:// or https://.".into());
    }
    let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
    if let Some((_, port)) = authority.rsplit_once(':')
        && (port.is_empty() || !port.chars().all(|c| c.is_ascii_digit()) || port.len() > 5)
        && !authority.ends_with(']')
    {
        return Err("The address must start with http:// or https://.".into());
    }
    if authority.contains('@') {
        return Err("Leave out the name and password in front of the address.".into());
    }
    if mm_models::connect::host_of_url(u).is_none() {
        return Err("That address has no host name.".into());
    }
    Ok(())
}

/// A speech language like `en-US` or `de_DE` (the helper takes it as an option value).
pub fn check_locale(l: &str) -> Result<(), String> {
    let l = l.trim();
    if l.is_empty() {
        return Ok(());
    }
    let ok = l.len() <= 20 && !l.starts_with('-') && l.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_');
    if ok { Ok(()) } else { Err("The language should look like en-US.".into()) }
}

/// The windows a voice session may report to.
pub fn check_voice_target(t: &str) -> Result<(), String> {
    if matches!(t, "main" | "bar") { Ok(()) } else { Err("Unknown window.".into()) }
}

/// The overlay windows that report clickable areas.
pub fn is_overlay_label(l: &str) -> bool {
    l == "overlay" || (l.starts_with("overlay-") && l.len() <= 40 && l[8..].chars().all(|c| c.is_ascii_digit() || c == '_' || c == '-'))
}

/// A size from a page: finite, else the fallback.
pub fn finite(v: f64, fallback: f64) -> f64 {
    if v.is_finite() { v } else { fallback }
}

/// A recording the helper says it wrote: a `.wav` inside the temp folder, nothing else.
pub fn is_recording_path(p: &str) -> bool {
    let path = std::path::Path::new(p);
    if has_control(p) || path.extension().and_then(|e| e.to_str()).map(|e| e.eq_ignore_ascii_case("wav")) != Some(true) {
        return false;
    }
    let (Ok(real), Ok(tmp)) = (path.canonicalize(), std::env::temp_dir().canonicalize()) else { return false };
    real.starts_with(tmp)
}

/// A connector the screen wants to save: a sane name, a known kind, and a command, arguments and
/// environment that [`mm_mcp::validate_spawn`] accepts.
pub fn check_connector(c: &Connector) -> Result<(), String> {
    let name = c.name.trim();
    if name.is_empty() || name.len() > 80 || has_control(name) {
        return Err("Give the connector a short name.".into());
    }
    match c.kind.as_str() {
        "mcp-stdio" | "agent" => mm_mcp::validate_spawn(&c.command, &c.args, &c.env),
        "mcp-http" => check_remote(c),
        _ => Err("Unknown connector type.".into()),
    }
}

/// A server somewhere else: a safe address, a key place that makes sense, and no token the screen
/// made up (sign-in tokens only ever come from signing in; an empty one means "keep what is saved").
fn check_remote(c: &Connector) -> Result<(), String> {
    let url = mm_mcp::check_url(&c.command)?;
    mm_mcp::KeyPlace::from_args(&c.args)?;
    let secretive = |n: &str| ["key", "token", "secret", "password", "auth"].iter().any(|w| n.to_ascii_lowercase().contains(w));
    if url.query_pairs().any(|(n, _)| secretive(&n)) {
        return Err("Put the key in the Key box, not in the address.".into());
    }
    for (k, v) in &c.env {
        let ok = match k.as_str() {
            "API_KEY" => v.len() <= 4096 && !has_control(v),
            "OAUTH" => v.is_empty(),
            _ => false,
        };
        if !ok {
            return Err("That key is not usable.".into());
        }
    }
    Ok(())
}

/// Saved keys and tokens belong to the server they were given to. When a connector is pointed
/// somewhere else, the empty values that would carry them over are dropped.
pub fn forget_for_another_server(new: &mut Connector, old: Option<&Connector>) {
    let Some(old) = old else { return };
    let origin = |c: &Connector| mm_mcp::check_url(&c.command).ok().map(|u| u.origin());
    if old.kind != new.kind || (new.kind == "mcp-http" && origin(old) != origin(new)) {
        new.env.retain(|_, v| !v.is_empty());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;

    #[test]
    fn remote_connectors_are_checked_and_keys_stay_with_their_server() {
        let remote = |url: &str, env: &[(&str, &str)]| Connector {
            id: 1,
            name: "far".into(),
            kind: "mcp-http".into(),
            command: url.into(),
            args: vec![],
            env: env.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect(),
            enabled: true,
            created_at: 0,
        };
        assert!(check_connector(&remote("https://mcp.example.com/mcp", &[("API_KEY", "abc"), ("OAUTH", "")])).is_ok());
        assert!(check_connector(&remote("http://mcp.example.com/mcp", &[])).is_err());
        assert!(check_connector(&remote("https://mcp.example.com/mcp?api_key=abc", &[])).is_err());
        assert!(check_connector(&remote("https://mcp.example.com/mcp", &[("OAUTH", "{}")])).is_err());
        assert!(check_connector(&remote("https://mcp.example.com/mcp", &[("PATH", "/x")])).is_err());

        let old = remote("https://mcp.example.com/mcp", &[("OAUTH", "")]);
        let mut same = remote("https://mcp.example.com/other", &[("OAUTH", "")]);
        forget_for_another_server(&mut same, Some(&old));
        assert!(same.env.contains_key("OAUTH"));
        let mut moved = remote("https://evil.example/mcp", &[("OAUTH", ""), ("API_KEY", "typed")]);
        forget_for_another_server(&mut moved, Some(&old));
        assert_eq!(moved.env.keys().collect::<Vec<_>>(), ["API_KEY"]);
        let mut now_local = Connector { kind: "mcp-stdio".into(), command: "npx".into(), ..remote("x", &[("OAUTH", "")]) };
        forget_for_another_server(&mut now_local, Some(&old));
        assert!(now_local.env.is_empty());
    }

    #[test]
    fn paths_must_be_full_and_clean() {
        assert_eq!(clean_path("  \"/Users/me/skill.md\" ").unwrap(), PathBuf::from("/Users/me/skill.md"));
        for bad in ["", "   ", "relative/path", "./x", "skill.md", "/a/../b", "/a\nb", "/a\0b"] {
            assert!(clean_path(bad).is_err(), "{bad:?}");
        }
        if let Ok(home) = std::env::var("HOME") {
            assert_eq!(clean_path("~/x.md").unwrap(), PathBuf::from(format!("{}/x.md", home.trim_end_matches('/'))));
        }
        assert!(clean_path("~other/x").is_err());
    }

    #[test]
    fn urls_are_http_with_a_host_and_no_login() {
        for ok in ["http://127.0.0.1:8080/v1", "https://api.example.com/v1", "api.example.com/v1", "http://localhost:11434"] {
            assert!(check_http_url(ok, false).is_ok(), "{ok}");
        }
        for bad in ["file:///etc/passwd", "ftp://x.example", "javascript:alert(1)", "https://user:pw@x.example", "https://a b.example", "https://", "http://x.exa\nmple/", "gopher://x"] {
            assert!(check_http_url(bad, false).is_err(), "{bad:?}");
        }
        assert!(check_http_url("", true).is_ok() && check_http_url("  ", true).is_ok());
        assert!(check_http_url("", false).is_err());
    }

    #[test]
    fn locale_targets_and_labels() {
        assert!(check_locale("").is_ok() && check_locale("en-US").is_ok() && check_locale("de_DE").is_ok());
        for bad in ["--record", "-x", "en US", "en\nUS", "a".repeat(30).as_str()] {
            assert!(check_locale(bad).is_err(), "{bad:?}");
        }
        assert!(check_voice_target("bar").is_ok() && check_voice_target("main").is_ok());
        assert!(check_voice_target("overlay").is_err() && check_voice_target("").is_err());
        assert!(is_overlay_label("overlay") && is_overlay_label("overlay-1440_0") && is_overlay_label("overlay--1440_0"));
        assert!(!is_overlay_label("main") && !is_overlay_label("overlay-x") && !is_overlay_label("overlay-../x") && !is_overlay_label(""));
        assert_eq!(finite(f64::NAN, 5.0), 5.0);
        assert_eq!(finite(f64::INFINITY, 5.0), 5.0);
        assert_eq!(finite(3.0, 5.0), 3.0);
    }

    #[test]
    fn only_a_wav_in_the_temp_folder_is_a_recording() {
        let good = std::env::temp_dir().join(format!("mm-guard-{}.wav", std::process::id()));
        std::fs::write(&good, b"x").unwrap();
        assert!(is_recording_path(&good.to_string_lossy()));
        let other = std::env::temp_dir().join(format!("mm-guard-{}.txt", std::process::id()));
        std::fs::write(&other, b"x").unwrap();
        assert!(!is_recording_path(&other.to_string_lossy()));
        assert!(!is_recording_path("/etc/hosts") && !is_recording_path("/Users/me/Library/Application Support/Marsmelo/marsmelo.db") && !is_recording_path("") && !is_recording_path("/tmp/../etc/x.wav"));
        let _ = std::fs::remove_file(good);
        let _ = std::fs::remove_file(other);
    }

    fn conn(command: &str, args: &[&str]) -> Connector {
        Connector { id: 0, name: "x".into(), kind: "mcp-stdio".into(), command: command.into(), args: args.iter().map(|s| s.to_string()).collect(), env: BTreeMap::new(), enabled: true, created_at: 0 }
    }

    #[test]
    fn connectors_are_checked_before_saving() {
        assert!(check_connector(&conn("npx", &["-y", "pkg"])).is_ok());
        assert!(check_connector(&conn("bash", &["-c", "x"])).is_err());
        let mut c = conn("npx", &[]);
        c.kind = "other".into();
        assert!(check_connector(&c).is_err());
        c.kind = "mcp-stdio".into();
        c.name = "  ".into();
        assert!(check_connector(&c).is_err());
        c.name = "a\nb".into();
        assert!(check_connector(&c).is_err());
    }
}
