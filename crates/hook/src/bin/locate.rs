//! `vinny-locate <binary> <string>...`: which functions in Phoenix use each string.
//! `vinny-locate <binary> --fn <offset>...`: the strings each function uses.
//! `vinny-locate <binary> --survey`: which of Vinny's hook points this build has.
//! Offline: reads the file on disk, so it works without running Discord.

use std::time::Instant;

use vinny_hook::locate::{find_bytes, Refs};
use vinny_hook::macho::MachO;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let Some((path, needles)) = args.split_first() else { eprintln!("usage: vinny-locate <binary> <string>..."); std::process::exit(2) };
    let file = std::fs::read(path).unwrap_or_else(|e| { eprintln!("{path}: {e}"); std::process::exit(1) });
    let t = Instant::now();
    let m = MachO::parse(&file).unwrap_or_else(|e| { eprintln!("{e}"); std::process::exit(1) });
    let text = m.section("__TEXT", "__text").map_or(0, |s| s.size);
    println!("{} sections, {} functions, {} MB of code ({:?})", m.sections.len(), m.functions.len(), text >> 20, t.elapsed());
    if needles.first().map(String::as_str) == Some("--survey") {
        for line in vinny_hook::points::survey(&m) { println!("{line}"); }
        return;
    }
    let t = Instant::now();
    let refs = Refs::build(&m);
    if needles.first().map(String::as_str) == Some("--fn") {
        for f in &needles[1..] {
            let f = m.text_base + u64::from_str_radix(f.trim_start_matches("+").trim_start_matches("0x"), 16).expect("hex offset");
            let end = m.functions.get(m.functions.partition_point(|&x| x <= f)).copied().unwrap_or(f);
            println!("function +{:#x} ({} bytes):", f - m.text_base, end - f);
            for (i, d) in vinny_hook::locate::strings_in(&m, &refs, f) { println!("  +{:#x}  {d}", i - m.text_base); }
        }
        return;
    }
    println!("{} address loads indexed ({:?})", refs.by_target.len(), t.elapsed());
    for n in needles {
        let at = find_bytes(&m, n.as_bytes());
        let fns = refs.functions_using(&m, n.as_bytes());
        println!("{n:?}: {} occurrence(s), used by {} function(s): {}", at.len(), fns.len(),
            fns.iter().take(8).map(|f| format!("{:#x}", f - m.text_base)).collect::<Vec<_>>().join(" "));
    }
}
