//! Puts every guide in `data/*.md` into the program, so looking something up needs no network.
use std::{env, fs, path::Path};

fn main() {
    println!("cargo:rerun-if-changed=data");
    let dir = Path::new(&env::var("CARGO_MANIFEST_DIR").unwrap()).join("data");
    let mut files: Vec<_> = fs::read_dir(&dir)
        .map(|rd| rd.flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|x| x == "md") && p.file_stem().is_some_and(|s| s != "INDEX")).collect())
        .unwrap_or_default();
    files.sort();
    let list: Vec<String> = files
        .iter()
        .map(|p| format!("({:?}, include_str!({:?}))", p.file_stem().unwrap().to_string_lossy(), p.to_string_lossy()))
        .collect();
    let out = Path::new(&env::var("OUT_DIR").unwrap()).join("guides.rs");
    fs::write(out, format!("pub static FILES: &[(&str, &str)] = &[{}];\n", list.join(",\n"))).unwrap();
}
