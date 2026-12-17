//! The Windows Start menu as a list of apps: every `.lnk` under the two "Programs" folders.
//! Plain file reading, so it compiles and is tested everywhere; on a Mac the folders simply
//! do not exist and the list is empty.

use std::path::{Path, PathBuf};

/// One Start-menu shortcut.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Shortcut {
    /// The name people see ("Spotify", "Visual Studio Code").
    pub name: String,
    /// The `.lnk` file; opening it starts the app.
    pub path: PathBuf,
}

/// The folders to search, given the values of `%ProgramData%` and `%APPDATA%`.
pub fn dirs_for(program_data: Option<&str>, app_data: Option<&str>) -> Vec<PathBuf> {
    let tail = Path::new("Microsoft").join("Windows").join("Start Menu").join("Programs");
    [program_data, app_data].into_iter().flatten().filter(|s| !s.is_empty()).map(|b| Path::new(b).join(&tail)).collect()
}

/// The folders on this machine.
pub fn dirs() -> Vec<PathBuf> {
    dirs_for(std::env::var("ProgramData").ok().as_deref(), std::env::var("APPDATA").ok().as_deref())
}

/// Shortcuts that are not apps ("Uninstall Foo", "Foo Help", "Release notes").
pub fn is_noise(name: &str) -> bool {
    let l = name.to_lowercase();
    ["uninstall", "readme", "release notes", "documentation", " help", "license", "website", "manual"].iter().any(|k| l.contains(k))
}

/// Every shortcut found, deduplicated by name, sorted by name.
pub fn scan() -> Vec<Shortcut> {
    let mut out = Vec::new();
    for d in dirs() {
        walk(&d, 0, &mut out);
    }
    out.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()).then(a.path.cmp(&b.path)));
    out.dedup_by(|a, b| a.name.eq_ignore_ascii_case(&b.name));
    out
}

fn walk(dir: &Path, depth: u32, out: &mut Vec<Shortcut>) {
    let Ok(rd) = std::fs::read_dir(dir) else { return };
    for e in rd.flatten() {
        let p = e.path();
        if p.is_dir() {
            if depth < 3 {
                walk(&p, depth + 1, out);
            }
        } else if p.extension().is_some_and(|x| x.eq_ignore_ascii_case("lnk"))
            && let Some(stem) = p.file_stem().and_then(|s| s.to_str())
            && !is_noise(stem)
        {
            out.push(Shortcut { name: stem.to_string(), path: p });
        }
    }
}

/// Lower-case letters and digits with single spaces ("Visual Studio Code" -> "visual studio code").
pub fn norm(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut space = true;
    for c in s.to_lowercase().replace('&', " and ").chars() {
        if c.is_alphanumeric() {
            out.push(c);
            space = false;
        } else if !space {
            out.push(' ');
            space = true;
        }
    }
    out.trim().to_string()
}

/// The best shortcut for a spoken name: exact, then starts-with, then contains (3+ letters);
/// shorter names win ties so "Code" beats "Code Helper Settings".
pub fn best<'a>(query: &str, list: &'a [Shortcut]) -> Option<&'a Shortcut> {
    let q = norm(query);
    if q.is_empty() {
        return None;
    }
    let nospace = q.replace(' ', "");
    let pick = |f: &dyn Fn(&str, &str) -> bool| list.iter().filter(|s| f(&norm(&s.name), &nospace)).min_by_key(|s| s.name.len());
    pick(&|n, ns| n == q || n.replace(' ', "") == ns)
        .or_else(|| pick(&|n, _| n.starts_with(&q)))
        .or_else(|| if q.len() >= 3 { pick(&|n, _| n.contains(&q)) } else { None })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(name: &str) -> Shortcut {
        Shortcut { name: name.into(), path: PathBuf::from(format!("C:\\Start\\{name}.lnk")) }
    }

    #[test]
    fn folders_come_from_the_environment() {
        let d = dirs_for(Some("C:\\ProgramData"), Some("C:\\Users\\a\\AppData\\Roaming"));
        assert_eq!(d.len(), 2);
        assert!(d[0].ends_with("Start Menu/Programs") || d[0].ends_with("Start Menu\\Programs"));
        assert!(dirs_for(None, Some("")).is_empty());
    }

    #[test]
    fn best_prefers_exact_then_prefix_then_contains() {
        let list = [s("Spotify"), s("Visual Studio Code"), s("Code Helper Settings"), s("Google Chrome"), s("Microsoft Edge")];
        assert_eq!(best("spotify", &list).unwrap().name, "Spotify");
        assert_eq!(best("vs code", &list), None); // aliases are not this layer's job
        assert_eq!(best("visual studio code", &list).unwrap().name, "Visual Studio Code");
        assert_eq!(best("chrome", &list).unwrap().name, "Google Chrome");
        assert_eq!(best("edge", &list).unwrap().name, "Microsoft Edge");
        assert_eq!(best("googlechrome", &list).unwrap().name, "Google Chrome");
        assert_eq!(best("", &list), None);
        assert_eq!(best("zz", &list), None);
    }

    #[test]
    fn noise_is_skipped() {
        assert!(is_noise("Uninstall Spotify"));
        assert!(is_noise("Foo Help"));
        assert!(!is_noise("Spotify"));
    }
}
