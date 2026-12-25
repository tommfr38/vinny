//! `vinny-locate <binary> <string>...`: which functions in Phoenix use each string.
//! `vinny-locate <binary> --fn <offset>...`: the strings each function uses.
//! `vinny-locate <binary> --survey`: which of Vinny's hook points this build has.
//! `vinny-locate <new binary> --rematch <old binary> <offset>...`: where each of the old
//!   build's addresses is in the new one (the patch helper's matcher).
//! `vinny-locate <new binary> --port <old binary> <offset>...`: the same, and what the function
//!   really differs in once its addresses are worked out ("PROVEN": in nothing). Start a port here.
//! `vinny-locate <binary> --lines <file>...`: the functions that name a source file
//!   (their panic locations), by line: what survives an update, so where to look first.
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
    if needles.first().map(String::as_str) == Some("--hash") {
        // `start` (whole function) or `start:end`: the range and its FNV-1a, as the loader checks it.
        let t = m.section("__TEXT", "__text").unwrap();
        for a in &needles[1..] {
            let h = |x: &str| u64::from_str_radix(x.trim_start_matches("0x"), 16).expect("hex offset");
            let (s0, e0) = match a.split_once(':') {
                Some((x, y)) => (h(x), h(y)),
                None => { let f = m.text_base + h(a); let n = m.functions[m.functions.partition_point(|&x| x <= f)]; (h(a), n - m.text_base) }
            };
            let o = (t.offset + s0 + m.text_base - t.addr) as usize;
            let fnv = m.data[o..o + (e0 - s0) as usize].iter().fold(0xcbf29ce484222325u64, |h, &x| (h ^ x as u64).wrapping_mul(0x100000001b3));
            println!("({s0:#x}, {e0:#x}, {fnv:#018x}),");
        }
        return;
    }
    if needles.first().map(String::as_str) == Some("--port") { return port(&m, &needles[1], &needles[2..]); }
    if needles.first().map(String::as_str) == Some("--rematch") {
        let old_file = std::fs::read(&needles[1]).unwrap_or_else(|e| { eprintln!("{}: {e}", needles[1]); std::process::exit(1) });
        let old = MachO::parse(&old_file).unwrap_or_else(|e| { eprintln!("{e}"); std::process::exit(1) });
        let index = vinny_hook::rematch::index(&m);
        let map = vinny_hook::rematch::propagate(&old, &m, &index, 12);
        let mut missing = 0;
        if let Ok(pair) = std::env::var("VINNY_PAIR") {
            // VINNY_PAIR=old_fn:new_fn → both functions' calls side by side.
            let (a, b) = pair.split_once(':').unwrap();
            let h = |x: &str| u64::from_str_radix(x.trim_start_matches("0x"), 16).unwrap();
            let (f, g) = (old.text_base + h(a), m.text_base + h(b));
            let (ta, tb) = (vinny_hook::rematch::targets(&old, f), vinny_hook::rematch::targets(&m, g));
            for k in 0..ta.len().max(tb.len()) {
                let l = ta.get(k).map_or(String::new(), |(i, t)| format!("{i:5} {:#x}{}", t - old.text_base, map.get(t).map_or(String::new(), |n| format!("={:#x}", n - m.text_base))));
                let r = tb.get(k).map_or(String::new(), |(i, t)| format!("{i:5} {:#x}", t - m.text_base));
                println!("{l:40} | {r}");
            }
            return;
        }
        for o in &needles[2..] {
            let v = u64::from_str_radix(o.trim_start_matches('+').trim_start_matches("0x"), 16).expect("hex offset");
            if let Some(n) = map.get(&(old.text_base + v)) {
                let (a, b, l) = vinny_hook::rematch::likeness(&old, old.text_base + v, &m, *n);
                let raw = |mm: &MachO, at: u64, len: u64| { let t = mm.section("__TEXT", "__text").unwrap(); let o = (t.offset + at - t.addr) as usize; vinny_hook::rematch::exact_shape(&mm.data[o..o + len as usize]) };
                let same = a == b && raw(&old, old.text_base + v, a) == raw(&m, *n, b);
                println!("{v:#x} -> {:#x}  ({a} -> {b} bytes, {:.0}% alike{})", n - m.text_base, l * 100.0, if same { ", fields the same" } else { "" });
                continue;
            }
            if std::env::var_os("VINNY_CALLERS").is_some() {
                for c in vinny_hook::rematch::callers(&old, old.text_base + v).into_iter().take(6) {
                    let to = map.get(&c).map_or("?".to_string(), |n| format!("{:#x}", n - m.text_base));
                    println!("    called from {:#x} -> {to}", c - old.text_base);
                }
            }
            match vinny_hook::rematch::find(&old, &index, old.text_base + v) {
                vinny_hook::rematch::Found::At(n) => println!("{v:#x} -> {:#x}", n - m.text_base),
                vinny_hook::rematch::Found::Ambiguous(k) => {
                    missing += 1;
                    println!("{v:#x} -> ? ({k} identical functions)");
                    if k <= 40 {
                        let f = old.function_of(old.text_base + v).unwrap();
                        let key = vinny_hook::rematch::function_hash(&old, f).unwrap();
                        let raw = |mm: &MachO, a: u64, n: u64| { let t = mm.section("__TEXT", "__text").unwrap(); let o = (t.offset + a - t.addr) as usize; vinny_hook::rematch::exact_shape(&mm.data[o..o + n as usize]) };
                        let want = raw(&old, f, key.1);
                        for g in &index[&key] { println!("    candidate {:#x}{}", g - m.text_base, if raw(&m, *g, key.1) == want { "  (same down to the numbers)" } else { "" }); }
                    }
                }
                vinny_hook::rematch::Found::Missing => { missing += 1; println!("{v:#x} -> ? (changed)") }
            }
        }
        std::process::exit(if missing == 0 { 0 } else { 1 });
    }
    let t = Instant::now();
    let refs = Refs::build(&m);
    if needles.first().map(String::as_str) == Some("--refs") {
        // Who uses an address: code that loads it (adrp+add, or bl/b to it) and data that points at it.
        let targets: Vec<u64> = needles[1..].iter().map(|a| m.text_base + u64::from_str_radix(a.trim_start_matches("0x"), 16).expect("hex offset")).collect();
        let text = m.section("__TEXT", "__text").unwrap();
        let code = m.bytes(text);
        let insn = |i: usize| u32::from_le_bytes(code[i * 4..i * 4 + 4].try_into().unwrap());
        let n = code.len() / 4;
        for i in 0..n {
            let pc = text.addr + i as u64 * 4;
            let w = insn(i);
            if w & 0x7c00_0000 == 0x1400_0000 {
                let off = (((w & 0x03ff_ffff) << 6) as i32 >> 6) as i64 * 4;
                let t = (pc as i64 + off) as u64;
                if targets.contains(&t) { println!("{:#x}: {} from +{:#x} (fn +{:#x})", t - m.text_base, if w >> 31 == 1 { "bl" } else { "b" }, pc - m.text_base, m.function_of(pc).unwrap_or(0) - m.text_base); }
            }
            if w & 0x9f00_0000 == 0x9000_0000 {
                let rd = w & 31;
                let imm = (((w >> 29) & 3) | (((w >> 5) & 0x7ffff) << 2)) as i64;
                let imm = (imm << 43) >> 43;
                let base = ((pc & !0xfff) as i64 + (imm << 12)) as u64;
                for j in i + 1..(i + 6).min(n) {
                    let a = insn(j);
                    if a & 0xffc0_0000 == 0x9100_0000 && (a >> 5) & 31 == rd {
                        let t = base + ((a >> 10) & 0xfff) as u64;
                        if targets.contains(&t) { println!("{:#x}: loaded at +{:#x} (fn +{:#x})", t - m.text_base, pc - m.text_base, m.function_of(pc).unwrap_or(0) - m.text_base); }
                        break;
                    }
                }
            }
        }
        for s in m.sections.iter().filter(|s| s.segment.starts_with("__DATA")) {
            for (k, w) in m.bytes(s).chunks_exact(8).enumerate() {
                let w = u64::from_le_bytes(w.try_into().unwrap()) & 0xf_ffff_ffff;
                let t = if w < m.text_base { w + m.text_base } else { w };
                if targets.contains(&t) { println!("{:#x}: in data {}.{} at {:#x}", t - m.text_base, s.segment, s.name, s.addr + k as u64 * 8 - m.text_base); }
            }
        }
        return;
    }
    if needles.first().map(String::as_str) == Some("--at") {
        // Return addresses (e.g. from malloc_history): the function holding each, and a few of its strings.
        for a in &needles[1..] {
            let a = m.text_base + u64::from_str_radix(a.trim_start_matches("+").trim_start_matches("0x"), 16).expect("hex offset");
            let i = m.functions.partition_point(|&x| x <= a);
            let Some(&f) = i.checked_sub(1).and_then(|i| m.functions.get(i)) else { continue };
            let size = m.functions.get(i).map_or(0, |&e| e - f);
            let s: Vec<String> = vinny_hook::locate::strings_in(&m, &refs, f).into_iter().map(|(_, d)| d.chars().take(70).collect()).take(4).collect();
            println!("+{:#x} in +{:#x} ({size} bytes): {}", a - m.text_base, f - m.text_base, s.join(" | "));
        }
        return;
    }
    if needles.first().map(String::as_str) == Some("--lines") {
        for n in &needles[1..] {
            let mut rows: Vec<(String, u64, u64)> = Vec::new();
            for f in refs.functions_using(&m, n.as_bytes()) {
                for (at, d) in vinny_hook::locate::strings_in(&m, &refs, f) {
                    let Some((path, line)) = d.strip_prefix("&\"").and_then(|d| d.rsplit_once("\":")) else { continue };
                    let Ok(line) = line.parse::<u64>() else { continue };
                    if path.contains(n.as_str()) { rows.push((path.to_string(), line, at)); }
                }
            }
            rows.sort();
            for (path, line, at) in rows {
                let f = m.function_of(at).unwrap_or(0);
                let end = m.functions.get(m.functions.partition_point(|&x| x <= f)).copied().unwrap_or(f);
                println!("{path}:{line}  +{:#x} ({} bytes)  at +{:#x}", f - m.text_base, end - f, at - m.text_base);
            }
        }
        return;
    }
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
            fns.iter().take(if std::env::var_os("ALL").is_some() { usize::MAX } else { 8 }).map(|f| format!("{:#x}", f - m.text_base)).collect::<Vec<_>>().join(" "));
    }
}

/// One line per address: old, new, then PROVEN, "calls" (only addresses nothing vouches for),
/// "fields" (other numbers or registers), "code" (another length), data or lost; details below it.
fn port(m: &MachO, old_path: &str, offsets: &[String]) {
    let old_file = std::fs::read(old_path).unwrap_or_else(|e| { eprintln!("{old_path}: {e}"); std::process::exit(1) });
    let old = MachO::parse(&old_file).unwrap_or_else(|e| { eprintln!("{e}"); std::process::exit(1) });
    let index = vinny_hook::rematch::index(m);
    let mut map = vinny_hook::rematch::propagate(&old, m, &index, 12);
    let data: Vec<u64> = offsets.iter().map(|x| old.text_base + u64::from_str_radix(x.trim_start_matches("0x"), 16).expect("hex offset")).collect();
    vinny_hook::rematch::between(&old, m, &mut map, &data);
    let (o, n) = (|a: u64| a - old.text_base, |a: u64| a - m.text_base);
    for offset in offsets {
        let v = u64::from_str_radix(offset.trim_start_matches("0x"), 16).expect("hex offset");
        let at = old.text_base + v;
        let text = old.section("__TEXT", "__text").unwrap();
        if at < text.addr || at >= text.addr + text.size {
            println!("{v:#x} {}", map.get(&at).map_or("? data".into(), |u| format!("{:#x} data", n(*u))));
            continue;
        }
        let Some(f) = old.function_of(at) else { println!("{v:#x} ? lost"); continue };
        let Some(&g) = map.get(&f) else { println!("{v:#x} ? lost (in {:#x})", o(f)); continue };
        let Some(d) = vinny_hook::rematch::differences(&old, f, m, g, &map) else {
            let (a, b, l) = vinny_hook::rematch::likeness(&old, f, m, g);
            println!("{v:#x} {} code ({a} -> {b} bytes, {:.0}% alike, function {:#x} -> {:#x})", if at == f { format!("{:#x}", n(g)) } else { "?".into() }, l * 100.0, o(f), n(g));
            continue;
        };
        let kind = if !d.real.is_empty() { "fields" } else if !d.unproven.is_empty() { "calls" } else { "PROVEN" };
        println!("{v:#x} {:#x} {kind}{}", n(g + (at - f)), if at == f { String::new() } else { format!(" (in {:#x} -> {:#x})", o(f), n(g)) });
        if at != f { continue; }
        for (i, x, y) in d.real.iter().take(24) { println!("    +{i:#x}: {x:08x} -> {y:08x}"); }
        for (i, t, u) in d.unproven.iter().take(24) { println!("    +{i:#x}: {:#x} -> {:#x} ?", o(*t), n(*u)); }
    }
}
