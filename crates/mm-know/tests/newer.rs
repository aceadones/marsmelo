//! In a program of its own: it changes the notes for everyone in the process.
#[test]
fn newer_notes_replace_the_built_in_ones() {
    let before = mm_know::all().len();
    mm_know::use_newer(vec![
        ("figma".into(), "---\nname: Figma\nbundle: com.figma.Desktop\naliases: figma\nkind: app\n---\nThe zebra menu makes a new file.".into()),
        ("brand-new".into(), "---\nname: Brand New\nbundle:\naliases:\nkind: app\n---\nPress cmd+b.".into()),
        ("broken".into(), "no header".into()),
    ]);
    assert_eq!(mm_know::all().len(), before + 1);
    assert!(mm_know::look_up("zebra menu", Some("Figma"), 900).contains("zebra"));
    assert!(mm_know::for_app(None, "Brand New").is_some());
}
