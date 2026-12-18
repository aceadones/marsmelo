//! Permission-related signing facts for the installed macOS app.

use serde_json::{Value, json};

#[derive(Default)]
pub struct Signing {
    hardened_runtime: Option<bool>,
    microphone_entitlement: Option<bool>,
    app_path: Option<std::path::PathBuf>,
}

impl Signing {
    pub fn read() -> Self {
        #[cfg(target_os = "macos")]
        {
            use std::process::Command;

            let running = mm_input::system::running_bundle_path("app.marsmelo.desktop");
            let current = std::env::current_exe().ok().and_then(|exe| mm_update::install::bundle_of(&exe));
            let explicit = std::env::var_os("MARSMELO_APP").map(std::path::PathBuf::from);
            let home = std::env::var_os("HOME").map(|h| std::path::PathBuf::from(h).join("Applications/Marsmelo.app"));
            let app_path = locate_bundle([running, current, explicit, Some("/Applications/Marsmelo.app".into()), home]);
            let codesign = |args: &[&str]| {
                Command::new("/usr/bin/codesign")
                    .args(args)
                    .arg(app_path.as_ref()?)
                    .output()
                    .ok()
                    .filter(|out| out.status.success())
            };
            Self {
                hardened_runtime: codesign(&["-dv"])
                    .and_then(|out| hardened_runtime(&String::from_utf8_lossy(&out.stderr))),
                microphone_entitlement: codesign(&["-d", "--entitlements", "-"])
                    .and_then(|out| microphone_entitlement(&out.stdout)),
                app_path: app_path.clone(),
            }
        }
        #[cfg(not(target_os = "macos"))]
        Self::default()
    }

    pub fn warning(&self) -> Option<&'static str> {
        (self.hardened_runtime == Some(true) && self.microphone_entitlement == Some(false))
            .then_some("Microphone entitlement missing: voice cannot work")
    }

    pub fn json(&self) -> Value {
        json!({
            "hardened_runtime": self.hardened_runtime,
            "microphone_entitlement": self.microphone_entitlement,
            "warning": self.warning(),
            "app_path": self.app_path,
        })
    }

    pub fn print(&self) {
        if let Some(path) = &self.app_path { println!("App bundle:         {}", path.display()); }
        if let Some(runtime) = self.hardened_runtime {
            println!("Hardened runtime:  {}", if runtime { "enabled" } else { "disabled" });
        }
        if let Some(mic) = self.microphone_entitlement {
            println!("Microphone entitlement: {}", if mic { "present" } else { "missing" });
        }
        if let Some(warning) = self.warning() {
            println!("Warning: {warning}");
        }
    }
}

#[cfg(target_os = "macos")]
fn locate_bundle(candidates: impl IntoIterator<Item = Option<std::path::PathBuf>>) -> Option<std::path::PathBuf> {
    candidates.into_iter().flatten().find(|p| {
        p.join("Contents/MacOS/marsmelo-app").is_file()
            && plist::Value::from_file(p.join("Contents/Info.plist")).ok().and_then(|v| v.as_dictionary()?.get("CFBundleIdentifier")?.as_string().map(str::to_owned)).as_deref() == Some("app.marsmelo.desktop")
    })
}

#[cfg(target_os = "macos")]
fn hardened_runtime(signature: &str) -> Option<bool> {
    // codesign -dv reports flags=0x10002(adhoc,runtime). CS_RUNTIME is 0x10000.
    let flags = signature.split_whitespace().find_map(|part| part.strip_prefix("flags=0x"))?;
    let hex = flags.split('(').next()?;
    Some(u32::from_str_radix(hex, 16).ok()? & 0x10000 != 0)
}

#[cfg(target_os = "macos")]
fn microphone_entitlement(entitlements: &[u8]) -> Option<bool> {
    // Successful codesign with no entitlement blob emits an empty stream.
    if entitlements.iter().all(u8::is_ascii_whitespace) {
        return Some(false);
    }
    let plist = plist::Value::from_reader(std::io::Cursor::new(entitlements)).ok()?;
    Some(
        plist.as_dictionary()?
            .get("com.apple.security.device.audio-input")
            .and_then(plist::Value::as_boolean)
            == Some(true),
    )
}

#[cfg(all(test, target_os = "macos"))]
mod tests {
    use super::*;

    #[test]
    fn finds_custom_and_running_bundles_before_the_default() {
        let temp = tempfile::tempdir().unwrap();
        let create = |name: &str| {
            let app = temp.path().join(name);
            std::fs::create_dir_all(app.join("Contents/MacOS")).unwrap();
            std::fs::write(app.join("Contents/MacOS/marsmelo-app"), "fixture").unwrap();
            let mut plist = plist::Dictionary::new();
            plist.insert("CFBundleIdentifier".into(), plist::Value::String("app.marsmelo.desktop".into()));
            plist::Value::Dictionary(plist).to_file_xml(app.join("Contents/Info.plist")).unwrap();
            app
        };
        let running = create("Running.app");
        let custom = create("Custom.app");
        let default = create("Marsmelo.app");
        assert_eq!(locate_bundle([Some(running.clone()), Some(custom.clone()), Some(default.clone())]), Some(running));
        assert_eq!(locate_bundle([None, Some(custom.clone()), Some(default)]), Some(custom));
    }

    #[test]
    fn parses_codesign_runtime_flags() {
        assert_eq!(hardened_runtime("Executable=/Applications/Marsmelo.app/Contents/MacOS/marsmelo-app\nCodeDirectory v=20500 size=123 flags=0x10002(adhoc,runtime) hashes=8+5"), Some(true));
        assert_eq!(hardened_runtime("CodeDirectory v=20400 size=123 flags=0x2(adhoc) hashes=8+5"), Some(false));
        assert_eq!(hardened_runtime("CodeDirectory flags=0x10000(runtime)"), Some(true));
        assert_eq!(hardened_runtime("invalid signature"), None);
    }

    #[test]
    fn parses_entitlements_and_warns_only_when_required() {
        let xml = |body| format!("<?xml version=\"1.0\" encoding=\"UTF-8\"?><plist version=\"1.0\"><dict>{body}</dict></plist>");
        let present = xml("<key>com.apple.security.device.audio-input</key><true/>");
        let disabled = xml("<key>com.apple.security.device.audio-input</key><false/>");
        let missing = xml("<key>com.apple.security.cs.allow-jit</key><true/>");
        assert_eq!(microphone_entitlement(present.as_bytes()), Some(true));
        assert_eq!(microphone_entitlement(disabled.as_bytes()), Some(false));
        assert_eq!(microphone_entitlement(missing.as_bytes()), Some(false));
        assert_eq!(microphone_entitlement(b""), Some(false));
        assert_eq!(microphone_entitlement(b"not a plist"), None);
        for (runtime, mic, warning) in [
            (Some(true), Some(false), true),
            (Some(true), Some(true), false),
            (Some(false), Some(false), false),
            (Some(true), None, false),
        ] {
            let signing = Signing { hardened_runtime: runtime, microphone_entitlement: mic, app_path: None };
            assert_eq!(signing.warning().is_some(), warning);
            assert_eq!(signing.json()["microphone_entitlement"], json!(mic));
        }
    }
}
