fn main() -> anyhow::Result<()> {
    let args: Vec<String> = std::env::args().collect();
    println!("trusted: {}", mm_ax::is_trusted(false));
    let pid = args.get(1).and_then(|p| p.parse().ok());
    let s = mm_ax::snapshot(pid, &Default::default())?;
    println!("{} nodes, visited {}, {} ms", s.nodes.len(), s.visited, s.took_ms);
    print!("{}", s.to_prompt());
    Ok(())
}
