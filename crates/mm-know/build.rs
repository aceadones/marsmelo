//! Lists every reference file in `data/`, so a new file is built in without editing a list by hand.

use std::{env, fs, path::PathBuf};

fn main() {
    let data = PathBuf::from(env::var("CARGO_MANIFEST_DIR").expect("cargo sets this")).join("data");
    println!("cargo:rerun-if-changed=data");
    let mut slugs: Vec<String> = fs::read_dir(&data)
        .expect("data/ is part of the crate")
        .filter_map(|e| e.ok()?.file_name().to_str()?.strip_suffix(".md").map(String::from))
        .filter(|s| s != "INDEX")
        .collect();
    slugs.sort();
    let rows: String = slugs
        .iter()
        .map(|s| format!("    ({s:?}, include_str!({:?})),\n", data.join(format!("{s}.md")).display().to_string()))
        .collect();
    let out = PathBuf::from(env::var("OUT_DIR").expect("cargo sets this")).join("files.rs");
    fs::write(out, format!("&[\n{rows}]\n")).expect("OUT_DIR can be written");
}
