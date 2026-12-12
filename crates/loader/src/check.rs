//! Runs vinny.wasm with the loader's host outside Discord, to check stage 2.
//!   cargo run -p vinny-loader --bin vinny-loader-check -- dist/vinny.wasm
fn main() -> std::process::ExitCode {
    let wasm = std::env::args().nth(1).unwrap_or_else(|| "dist/vinny.wasm".into());
    let dir = std::env::temp_dir().join(format!("vinny-loader-check-{}", std::process::id()));
    let _ = std::fs::create_dir_all(&dir);
    let storage = dir.join("storage.json");
    // ClearURLs needs a send hook; Phoenix hooks don't exist yet, so it must fail cleanly.
    let _ = std::fs::write(&storage, r#"{"vinny.plugins":"{\"version\":1,\"enabled\":{\"ClearURLs\":true},\"options\":{}}"}"#);
    let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
    let code = rt.block_on(async {
        let first = match vinny_loader::boot(wasm.as_ref(), storage.clone()).await {
            Ok(v) => v,
            Err(e) => { eprintln!("FAIL boot: {e:#}"); return 1; }
        };
        let logs = first.store.data().logs.clone();
        for l in logs.iter().filter(|l| l.contains("ClearURLs")) { println!("     {l}"); }
        let running = logs.iter().find(|l| l.contains("plugins running")).cloned();
        println!("ok   booted: {}", running.as_deref().unwrap_or("(no summary line)"));
        let saved = std::fs::read_to_string(&storage).unwrap_or_default();
        println!("{}  storage file written ({} bytes)", if saved.contains("vinny.") { "ok  " } else { "FAIL" }, saved.len());
        drop(first);
        match vinny_loader::boot(wasm.as_ref(), storage.clone()).await {
            Ok(_) => { println!("ok   boots again from saved storage"); if running.is_some() && saved.contains("vinny.") { 0 } else { 1 } }
            Err(e) => { eprintln!("FAIL second boot: {e:#}"); 1 }
        }
    });
    let _ = std::fs::remove_dir_all(&dir);
    std::process::ExitCode::from(code)
}
