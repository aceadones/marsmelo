//! `marsmelo uninstall`: what would be removed, and removing it.

use std::path::{Path, PathBuf};

#[derive(Debug, Clone)]
pub struct Plan {
    pub apps: Vec<PathBuf>,
    pub cli: Option<PathBuf>,
    pub data: Option<PathBuf>,
}

fn home() -> PathBuf {
    std::env::var("HOME").or_else(|_| std::env::var("USERPROFILE")).map(PathBuf::from).unwrap_or_else(|_| PathBuf::from("/tmp"))
}

/// Find what is installed. `data` is only listed when `purge` is true.
pub fn plan(data_dir: &Path, purge: bool) -> Plan {
    // On Windows the app is removed with the uninstaller (Settings > Apps), not by deleting its folder.
    let apps = if cfg!(windows) {
        vec![]
    } else {
        [PathBuf::from("/Applications/Marsmelo.app"), home().join("Applications/Marsmelo.app")].into_iter().filter(|p| p.exists()).collect()
    };
    let cli = if cfg!(windows) { home().join("AppData/Local/Marsmelo/bin/marsmelo.exe") } else { home().join(".local/bin/marsmelo") };
    Plan {
        apps,
        cli: cli.exists().then_some(cli),
        data: (purge && data_dir.exists()).then(|| data_dir.to_path_buf()),
    }
}

pub fn is_empty(p: &Plan) -> bool {
    p.apps.is_empty() && p.cli.is_none() && p.data.is_none()
}

/// Remove everything in the plan; returns one line per thing removed.
pub fn run(p: &Plan) -> std::io::Result<Vec<String>> {
    if p.data.is_some() {
        return Err(std::io::Error::new(std::io::ErrorKind::PermissionDenied, "Data purge requires the checked, locked reset operation"));
    }
    let mut done = vec![];
    for a in &p.apps {
        std::fs::remove_dir_all(a)?;
        let _ = std::fs::remove_dir_all(crate::install::backup_path(a));
        done.push(format!("Removed {}", a.display()));
    }
    if let Some(c) = &p.cli {
        std::fs::remove_file(c)?;
        done.push(format!("Removed {}", c.display()));
    }
    Ok(done)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn run_removes_only_what_the_plan_names() {
        let t = tempfile::tempdir().unwrap();
        let app = t.path().join("Marsmelo.app");
        let data = t.path().join("data");
        let keep = t.path().join("keep");
        for d in [&app, &data, &keep] {
            std::fs::create_dir_all(d).unwrap();
        }
        let out = run(&Plan { apps: vec![app.clone()], cli: None, data: None }).unwrap();
        assert_eq!(out.len(), 1);
        assert!(!app.exists() && data.exists() && keep.exists());
        assert!(is_empty(&Plan { apps: vec![], cli: None, data: None }));
    }
}
