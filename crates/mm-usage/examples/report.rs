fn main() {
    let home = std::env::var_os("HOME").map(std::path::PathBuf::from).unwrap_or_default();
    let t = std::time::Instant::now();
    let r = mm_usage::collect_local(&home);
    eprintln!("collected in {:?}", t.elapsed());
    println!("{}", serde_json::to_string_pretty(&r).unwrap());
}
