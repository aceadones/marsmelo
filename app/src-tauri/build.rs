//! Every command the app registers gets its own permission (`allow-<command>`), so each window's
//! capability file (capabilities/*.json) lists exactly the commands that window may call.
//!
//! The list is read from the `generate_handler![...]` block in src/main.rs, so a new command can
//! never be forgotten here: until a capability names it, no window can call it.

fn handler_commands(source: &str) -> Vec<String> {
    let Some(start) = source.find("generate_handler![") else { return vec![] };
    let body = &source[start + "generate_handler![".len()..];
    let Some(end) = body.find(']') else { return vec![] };
    body[..end]
        .lines()
        .map(|l| l.split("//").next().unwrap_or("").trim())
        .flat_map(|l| l.split(','))
        .map(|c| c.trim().rsplit("::").next().unwrap_or("").trim().to_string())
        .filter(|c| !c.is_empty())
        .collect()
}

fn main() {
    println!("cargo:rerun-if-changed=src/main.rs");
    let source = std::fs::read_to_string("src/main.rs").expect("src/main.rs");
    let commands = handler_commands(&source);
    assert!(commands.len() > 50, "found only {} commands in generate_handler!", commands.len());
    // tauri-build wants 'static strings; the build script lives for one run, so leaking them is fine.
    let leaked: Vec<&'static str> = commands.into_iter().map(|c| &*Box::leak(c.into_boxed_str())).collect();
    let leaked: &'static [&'static str] = Box::leak(leaked.into_boxed_slice());
    let attrs = tauri_build::Attributes::new().app_manifest(tauri_build::AppManifest::new().commands(leaked));
    tauri_build::try_build(attrs).expect("tauri build");
}
