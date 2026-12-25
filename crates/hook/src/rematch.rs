//! Finds the same functions again in another Phoenix build.
//!
//! Between builds, a function's code usually stays the same except for the
//! numbers that point elsewhere: branch distances, and the pages and offsets of
//! data it loads. `shape` blanks those out, so a function hashes the same in
//! both builds. An address inside a function maps to the same distance into its
//! match. Used by the patch helper (`vinny-locate --rematch`) to move Vinny's
//! addresses to a new build.

use std::collections::HashMap;

use crate::macho::MachO;

/// An instruction with its position-dependent numbers blanked out.
pub fn shape(insn: u32) -> u32 {
    if insn & 0x7c00_0000 == 0x1400_0000 { return insn & 0xfc00_0000; } // b, bl
    if insn & 0x1f00_0000 == 0x1000_0000 { return insn & 0x9f00_001f; } // adr, adrp
    if insn & 0xff00_0010 == 0x5400_0000 { return insn & 0xff00_001f; } // b.cond
    if insn & 0x7e00_0000 == 0x3400_0000 { return insn & 0xff00_001f; } // cbz, cbnz
    if insn & 0x7e00_0000 == 0x3600_0000 { return insn & 0xfff8_001f; } // tbz, tbnz
    if insn & 0x3b00_0000 == 0x1800_0000 { return insn & 0xff00_001f; } // literal loads
    if insn & 0x7f80_0000 == 0x1100_0000 { return insn & 0xffc0_03ff; } // add imm (page offsets)
    if insn & 0x3b00_0000 == 0x3900_0000 { return insn & 0xffc0_03ff; } // ldr/str unsigned offset
    insn
}

fn fnv(h: u64, x: u32) -> u64 { x.to_le_bytes().iter().fold(h, |h, &b| (h ^ b as u64).wrapping_mul(0x100000001b3)) }

/// The hash of a function's shape, from `start` up to the next function.
pub fn function_hash(m: &MachO, start: u64) -> Option<(u64, u64)> {
    let text = m.section("__TEXT", "__text")?;
    let next = m.functions.get(m.functions.partition_point(|&f| f <= start)).copied().unwrap_or(text.addr + text.size);
    let off = (text.offset + start - text.addr) as usize;
    let bytes = m.data.get(off..off + (next - start) as usize)?;
    let h = bytes.chunks_exact(4).fold(0xcbf29ce484222325u64, |h, w| fnv(h, shape(u32::from_le_bytes(w.try_into().unwrap()))));
    Some((h, next - start))
}

/// Every function in `m` by its shape hash. A hash shared by several functions
/// maps to all of them (only unique ones can be matched).
pub fn index(m: &MachO) -> HashMap<(u64, u64), Vec<u64>> {
    let mut out: HashMap<(u64, u64), Vec<u64>> = HashMap::new();
    for &f in &m.functions {
        if let Some(k) = function_hash(m, f) { out.entry(k).or_default().push(f); }
    }
    out
}

/// Where `old`'s address `at` (absolute) is in `new`, if its function matches exactly one.
pub enum Found { At(u64), Missing, Ambiguous(usize) }

pub fn find(old: &MachO, new_index: &HashMap<(u64, u64), Vec<u64>>, at: u64) -> Found {
    let Some(f) = old.function_of(at) else { return Found::Missing };
    let Some(k) = function_hash(old, f) else { return Found::Missing };
    match new_index.get(&k).map(Vec::as_slice) {
        Some([g]) => Found::At(g + (at - f)),
        Some(many) => Found::Ambiguous(many.len()),
        None => Found::Missing,
    }
}

/// The code of the function starting at `start`, as instructions.
fn words<'a>(m: &MachO<'a>, start: u64) -> Option<impl Iterator<Item = (u64, u32)> + 'a> {
    let text = m.section("__TEXT", "__text")?;
    let next = m.functions.get(m.functions.partition_point(|&f| f <= start)).copied().unwrap_or(text.addr + text.size);
    let off = (text.offset + start - text.addr) as usize;
    let bytes = m.data.get(off..off + (next - start) as usize)?;
    Some(bytes.chunks_exact(4).enumerate().map(move |(i, w)| (start + 4 * i as u64, u32::from_le_bytes(w.try_into().unwrap()))))
}

/// What each instruction points at: call targets, and data addresses built by adrp + add.
pub fn targets(m: &MachO, start: u64) -> Vec<(usize, u64)> {
    let mut out = Vec::new();
    let mut page: [Option<u64>; 32] = [None; 32];
    let Some(ws) = words(m, start) else { return out };
    for (i, (pc, w)) in ws.enumerate() {
        if let Some((true, d)) = crate::arm64::branch(w) { out.push((i, (pc as i64 + d) as u64)); }
        if let Some((r, d)) = crate::arm64::adrp(w) { page[r as usize] = Some(((pc & !0xfff) as i64 + d) as u64); continue; }
        if let Some((rd, rn, imm)) = crate::arm64::add_imm(w) {
            if let Some(p) = page[rn as usize].take() { out.push((i, p + imm)); let _ = rd; }
        }
    }
    out
}

/// Old address → new address for functions and data, found by following the
/// calls and data references of functions that match exactly, a few rounds deep.
pub fn propagate(old: &MachO, new: &MachO, new_index: &HashMap<(u64, u64), Vec<u64>>, rounds: usize) -> HashMap<u64, u64> {
    let mut map: HashMap<u64, u64> = HashMap::new();
    let mut seeds: Vec<(u64, u64)> = Vec::new();
    for &f in &old.functions {
        if let Some(k) = function_hash(old, f) {
            if let Some([g]) = new_index.get(&k).map(Vec::as_slice) { map.insert(f, *g); seeds.push((f, *g)); }
        }
    }
    for _ in 0..rounds * 4 {
        // Votes: old target → new target → count.
        let mut votes: HashMap<u64, HashMap<u64, u32>> = HashMap::new();
        for &(f, g) in &seeds {
            let (a, b) = (targets(old, f), targets(new, g));
            for (t, u) in align(&a, &b, &map) {
                if !map.contains_key(&t) { *votes.entry(t).or_default().entry(u).or_default() += 1; }
            }
        }
        seeds.clear();
        for (t, us) in votes {
            if us.len() != 1 { continue; } // disagreeing votes: leave it
            let u = *us.keys().next().unwrap();
            // A function must also look like its match (votes alone can mislead).
            if old.function_of(t) == Some(t) && likeness(old, t, new, u).2 < 0.6 { continue; }
            map.insert(t, u);
            // A function start found this way can lead further, even if its code changed:
            // only its calls are compared, and only when their counts line up.
            if old.function_of(t) == Some(t) && new.function_of(u) == Some(u) { seeds.push((t, u)); }
        }
        if seeds.len() < 50 {
            // Settle functions shared by several identical copies by where they call.
            for &f in &old.functions {
                if map.contains_key(&f) { continue; }
                let Some(k) = function_hash(old, f) else { continue };
                let Some(c) = new_index.get(&k).filter(|c| c.len() > 1 && c.len() < 5000) else { continue };
                if let Some(g) = by_targets(old, f, new, c, &map) { map.insert(f, g); seeds.push((f, g)); }
            }
            if seeds.is_empty() { break; }
        }
    }
    map
}

/// Pairs up two functions' targets. Same count: one for one. Otherwise the
/// targets already known split both lists into runs, and runs of equal length
/// are paired one for one.
fn align(a: &[(usize, u64)], b: &[(usize, u64)], map: &HashMap<u64, u64>) -> Vec<(u64, u64)> {
    if a.len() == b.len() { return a.iter().zip(b).map(|(x, y)| (x.1, y.1)).collect(); }
    let mut out = Vec::new();
    let (mut i0, mut j0) = (0, 0);
    let mut j = 0;
    for (i, &(_, t)) in a.iter().enumerate() {
        let Some(&u) = map.get(&t) else { continue };
        let Some(k) = b[j..].iter().position(|y| y.1 == u) else { continue };
        let jj = j + k;
        if i - i0 == jj - j0 { out.extend(a[i0..i].iter().zip(&b[j0..jj]).map(|(x, y)| (x.1, y.1))); }
        i0 = i + 1; j0 = jj + 1; j = jj + 1;
    }
    if a.len() - i0 == b.len() - j0 { out.extend(a[i0..].iter().zip(&b[j0..]).map(|(x, y)| (x.1, y.1))); }
    out
}

/// How alike two functions are: (old size, new size, share of instruction shapes in common, 0..1).
pub fn likeness(old: &MachO, f: u64, new: &MachO, g: u64) -> (u64, u64, f32) {
    let shapes = |m: &MachO, s: u64| -> Vec<u32> { words(m, s).map(|w| w.map(|(_, x)| shape(x)).collect()).unwrap_or_default() };
    let (a, b) = (shapes(old, f), shapes(new, g));
    let mut counts: HashMap<u32, i32> = HashMap::new();
    for x in &a { *counts.entry(*x).or_default() += 1; }
    let common = b.iter().filter(|x| counts.get_mut(x).map(|c| { *c -= 1; *c >= 0 }).unwrap_or(false)).count();
    (4 * a.len() as u64, 4 * b.len() as u64, common as f32 / a.len().max(b.len()).max(1) as f32)
}

/// The functions in `m` that call `target`.
pub fn callers(m: &MachO, target: u64) -> Vec<u64> {
    let Some(text) = m.section("__TEXT", "__text") else { return Vec::new() };
    let bytes = m.bytes(text);
    let mut out = Vec::new();
    for (i, w) in bytes.chunks_exact(4).enumerate() {
        let pc = text.addr + 4 * i as u64;
        if let Some((true, d)) = crate::arm64::branch(u32::from_le_bytes(w.try_into().unwrap())) {
            if (pc as i64 + d) as u64 == target { if let Some(f) = m.function_of(pc) { out.push(f); } }
        }
    }
    out.dedup();
    out
}

/// Of several functions with the same shape, the ones whose calls and data
/// references go where `old_fn`'s go (as far as `map` knows), when that leaves one.
pub fn by_targets(old: &MachO, old_fn: u64, new: &MachO, candidates: &[u64], map: &HashMap<u64, u64>) -> Option<u64> {
    let a = targets(old, old_fn);
    let known: Vec<(usize, u64)> = a.iter().filter_map(|&(i, t)| map.get(&t).map(|&u| (i, u))).collect();
    if known.is_empty() { return None; }
    // Score each by how many known targets agree; the best must agree on most
    // of them and beat the runner-up.
    let mut scored: Vec<(usize, u64)> = candidates.iter().map(|&g| {
        let b = targets(new, g);
        (known.iter().filter(|&&(i, u)| b.iter().any(|&(j, v)| j == i && v == u)).count(), g)
    }).collect();
    scored.sort_unstable_by(|x, y| y.0.cmp(&x.0));
    let best = scored[0];
    let second = scored.get(1).map_or(0, |s| s.0);
    (best.0 * 2 > known.len() && best.0 > second).then_some(best.1)
}

/// A hash of code with only branch and page targets blanked (field offsets and
/// constants kept): tells apart copies that `shape` can't.
pub fn exact_shape(code: &[u8]) -> u64 {
    code.chunks_exact(4).fold(0xcbf29ce484222325u64, |h, w| {
        let x = u32::from_le_bytes(w.try_into().unwrap());
        let s = shape(x);
        // Keep add/ldr/str immediates unless they follow from a page (can't tell here: keep all).
        let keep = if x & 0x7f80_0000 == 0x1100_0000 || x & 0x3b00_0000 == 0x3900_0000 { x } else { s };
        fnv(h, keep)
    })
}

/// What a function and its match in another build really differ in, once every
/// address in them is worked out.
#[derive(Default)]
pub struct Differences {
    /// (bytes into the function, old instruction, new instruction): another field,
    /// constant or register. What the old code showed doesn't hold there.
    pub real: Vec<(u64, u32, u32)>,
    /// (bytes into the function, old address, new address): called or loaded, and
    /// nothing else says that they are the same thing.
    pub unproven: Vec<(u64, u64, u64)>,
}

/// Compares `f` in `old` with `g` in `new`, one instruction at a time; `None` if one has more.
pub fn differences(old: &MachO, f: u64, new: &MachO, g: u64, map: &HashMap<u64, u64>) -> Option<Differences> {
    let (a, b): (Vec<_>, Vec<_>) = (words(old, f)?.collect(), words(new, g)?.collect());
    if a.len() != b.len() { return None; }
    let size = 4 * a.len() as u64;
    let mut out = Differences::default();
    let mut page: [Option<(u64, u64)>; 32] = [None; 32];
    for (&(p, x), &(q, y)) in a.iter().zip(&b) {
        let at = p - f;
        if shape(x) != shape(y) { out.real.push((at, x, y)); page = [None; 32]; continue; }
        let mut points = |t: u64, u: u64| {
            let inside = t.wrapping_sub(f) < size || u.wrapping_sub(g) < size;
            let same = if inside { t.wrapping_sub(f) == u.wrapping_sub(g) } else { map.get(&t).map_or_else(|| same_text(old, t, new, u), |m| *m == u) };
            if !same { out.unproven.push((at, t, u)); }
        };
        if let (Some((r, d)), Some((_, e))) = (crate::arm64::adrp(x), crate::arm64::adrp(y)) {
            page[r as usize] = Some((((p & !0xfff) as i64 + d) as u64, ((q & !0xfff) as i64 + e) as u64));
            continue;
        }
        if let (Some((link, d)), Some((_, e))) = (crate::arm64::branch(x), crate::arm64::branch(y)) {
            points((p as i64 + d) as u64, (q as i64 + e) as u64);
            if link { page[..19].fill(None); }
            continue;
        }
        let add = x & 0x7f80_0000 == 0x1100_0000;
        let memory = x & 0x3b00_0000 == 0x3900_0000;
        let rn = (x >> 5 & 31) as usize;
        if add || memory {
            // Through a page's address: where it leads counts, not the number.
            let scale = if add { if x >> 22 & 1 == 1 { 12 } else { 0 } } else if x >> 26 & 1 == 1 && x >> 23 & 1 == 1 { 4 } else { x >> 30 };
            let number = |w: u32| ((w >> 10 & 0xfff) as u64) << scale;
            match page[rn] {
                Some((s, t)) => points(s + number(x), t + number(y)),
                None if x != y => out.real.push((at, x, y)),
                None => {}
            }
        } else if x != y {
            // Short branches and literals: the distance, which must be the same within the function.
            out.real.push((at, x, y));
        }
        // Whatever this wrote is no page's address any more. (A page forgotten too early hides a difference in what is loaded through it.)
        page[(x & 31) as usize] = None;
        if x & 0x3a00_0000 == 0x2800_0000 { page[(x >> 10 & 31) as usize] = None; page[rn] = None; }
        if x & 0x3b20_0400 == 0x3800_0400 { page[rn] = None; }
    }
    Some(out)
}

/// Whether both addresses hold the same read-only bytes (a text or a constant), for a few words.
fn same_text(old: &MachO, t: u64, new: &MachO, u: u64) -> bool {
    let bytes = |m: &MachO, a: u64| -> Option<Vec<u8>> {
        let s = m.sections.iter().find(|s| s.segment == "__TEXT" && s.name != "__text" && s.name != "__stubs" && a >= s.addr && a < s.addr + s.size)?;
        let o = (s.offset + a - s.addr) as usize;
        Some(m.data.get(o..o + 16)?.to_vec())
    };
    bytes(old, t).is_some_and(|x| bytes(new, u) == Some(x))
}

/// Adds what lies between two matched functions, or two matched places in the data, to `map`.
/// Functions: as many between them in both builds, each with its counterpart's shape.
/// Data: the same distance to both, and the same content (numbers alike, addresses matched).
pub fn between(old: &MachO, new: &MachO, map: &mut HashMap<u64, u64>, data: &[u64]) {
    let mut last: Option<(usize, usize)> = None;
    let mut found = Vec::new();
    for (i, f) in old.functions.iter().enumerate() {
        let Some(j) = map.get(f).and_then(|g| new.functions.binary_search(g).ok()) else { continue };
        if let Some((a, b)) = last {
            if j > b && j - b == i - a && i - a > 1 {
                let pairs = (1..i - a).map(|k| (old.functions[a + k], new.functions[b + k]));
                if pairs.clone().all(|(f, g)| function_hash(old, f).is_some() && function_hash(old, f) == function_hash(new, g)) { found.extend(pairs); }
            }
        }
        last = Some((i, j));
    }
    map.extend(found);

    let text = |m: &MachO, a: u64| m.section("__TEXT", "__text").is_some_and(|s| a >= s.addr && a < s.addr + s.size);
    let mut known: Vec<(u64, u64)> = map.iter().filter(|(t, _)| !text(old, **t)).map(|(t, u)| (*t, *u)).collect();
    known.sort_unstable();
    for &d in data {
        if map.contains_key(&d) || text(old, d) { continue; }
        let i = known.partition_point(|k| k.0 < d);
        let near = known[i.saturating_sub(4)..(i + 4).min(known.len())].iter().map(|(t, u)| u.wrapping_sub(*t));
        let mut fits: Vec<u64> = near.map(|by| d.wrapping_add(by)).filter(|u| same_content(old, d, new, *u, map)).collect();
        fits.sort_unstable();
        fits.dedup();
        if let [u] = fits[..] { map.insert(d, u); }
    }
}

/// Whether four words are the same: equal, or addresses that are matched. All zeros say nothing.
fn same_content(old: &MachO, t: u64, new: &MachO, u: u64, map: &HashMap<u64, u64>) -> bool {
    let words = |m: &MachO, a: u64| -> Option<(String, Vec<u64>)> {
        let s = m.sections.iter().find(|s| a >= s.addr && a < s.addr + s.size && s.offset != 0)?;
        let o = (s.offset + a - s.addr) as usize;
        Some((s.name.clone(), m.data.get(o..o + 32)?.chunks_exact(8).map(|w| u64::from_le_bytes(w.try_into().unwrap())).collect()))
    };
    let (Some((n, a)), Some((k, b))) = (words(old, t), words(new, u)) else { return false };
    // An address in the file: its low 36 bits are the target, from the start of the executable.
    let to = |m: &MachO, w: u64| { let v = w & 0xf_ffff_ffff; if v < m.text_base { v + m.text_base } else { v } };
    n == k && a.iter().any(|w| *w != 0) && a.iter().zip(&b).all(|(x, y)| x == y || map.get(&to(old, *x)) == Some(&to(new, *y)))
}
