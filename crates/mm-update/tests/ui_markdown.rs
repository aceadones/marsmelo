//! The update sheet renders release notes in the web view. Check that renderer with node.

#[test]
fn release_notes_renderer_never_lets_html_through() {
    if std::process::Command::new("node").arg("--version").output().is_err() {
        eprintln!("node not installed: skipped");
        return;
    }
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    let out = std::process::Command::new("node")
        .arg(root.join("tests/ui_markdown.js"))
        .arg(root.join("../../app/ui/update.js"))
        .output()
        .unwrap();
    assert!(out.status.success(), "{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
}
