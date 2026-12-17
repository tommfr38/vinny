//! Finds functions in a stripped binary by the strings they use.
//!
//! Phoenix keeps its Rust source paths, UI strings and event names. Code that
//! uses a string loads its address with `adrp xN, page` + `add xN, xN, #off`; the
//! function containing that pair is the one that uses the string. Strings are
//! matched anywhere in read-only data (Rust strings aren't NUL-terminated).

use std::collections::{BTreeMap, HashMap};

use crate::arm64;
use crate::macho::MachO;

/// Every address in read-only data where `needle` occurs.
pub fn find_bytes(m: &MachO, needle: &[u8]) -> Vec<u64> {
    let mut out = Vec::new();
    if needle.is_empty() { return out; }
    for s in m.sections.iter().filter(|s| matches!(s.name.as_str(), "__cstring" | "__const" | "__rodata" | "__text_cstring" | "__oslogstring")) {
        let bytes = m.bytes(s);
        let first = needle[0];
        let mut i = 0;
        while let Some(p) = bytes[i..].iter().position(|&b| b == first) {
            let at = i + p;
            if bytes[at..].starts_with(needle) { out.push(s.addr + at as u64); }
            i = at + 1;
        }
    }
    out
}

/// All ADRP+ADD address computations in __text: target → the ADD instructions' addresses.
/// Built once per binary; Phoenix's ~150 MB of code takes a couple of seconds.
pub struct Refs {
    pub by_target: HashMap<u64, Vec<u64>>,
    /// Pointers stored in data (e.g. Rust's panic `Location { file: &str, .. }`):
    /// pointed-to address → (address of the pointer, the word after it: a `&str`'s length).
    pub data_ptrs: BTreeMap<u64, Vec<(u64, u64)>>,
}

/// The target of a pointer stored in the file: chained-fixup rebases keep the
/// target (an address or an offset from __TEXT) in the low 36 bits.
fn pointer_target(word: u64, text_base: u64) -> u64 {
    let t = word & 0xf_ffff_ffff;
    if t < text_base { t + text_base } else { t }
}

impl Refs {
    pub fn build(m: &MachO) -> Refs {
        let mut by_target: HashMap<u64, Vec<u64>> = HashMap::new();
        let mut data_ptrs: BTreeMap<u64, Vec<(u64, u64)>> = BTreeMap::new();
        let ro: Vec<(u64, u64)> = m.sections.iter().filter(|s| s.segment == "__TEXT" && s.name != "__text").map(|s| (s.addr, s.addr + s.size)).collect();
        for s in m.sections.iter().filter(|s| s.segment.starts_with("__DATA") && matches!(s.name.as_str(), "__const" | "__data")) {
            let words: Vec<u64> = m.bytes(s).chunks_exact(8).map(|w| u64::from_le_bytes(w.try_into().unwrap())).collect();
            for (i, &w) in words.iter().enumerate() {
                let t = pointer_target(w, m.text_base);
                if ro.iter().any(|&(a, b)| t >= a && t < b) {
                    data_ptrs.entry(t).or_default().push((s.addr + i as u64 * 8, words.get(i + 1).copied().unwrap_or(0)));
                }
            }
        }
        let Some(text) = m.section("__TEXT", "__text") else { return Refs { by_target, data_ptrs } };
        let code = m.bytes(text);
        let n = code.len() / 4;
        let insn = |i: usize| u32::from_le_bytes(code[i * 4..i * 4 + 4].try_into().unwrap());
        for i in 0..n {
            let Some((rd, page)) = arm64::adrp(insn(i)) else { continue };
            let pc = text.addr + (i as u64) * 4;
            let base = ((pc & !0xfff) as i64 + page) as u64;
            // The matching ADD is usually right after, sometimes a few instructions later.
            for j in i + 1..(i + 6).min(n) {
                if let Some((d, s, imm)) = arm64::add_imm(insn(j)) {
                    if s == rd {
                        by_target.entry(base + imm).or_default().push(text.addr + j as u64 * 4);
                        if d == rd { break; }
                    }
                }
                if arm64::adrp(insn(j)).is_some_and(|(r, _)| r == rd) { break; }
            }
        }
        Refs { by_target, data_ptrs }
    }

    /// Functions that load the address of any occurrence of `needle`, or of an
    /// address inside it (a string that's part of a longer constant).
    pub fn functions_using(&self, m: &MachO, needle: &[u8]) -> Vec<u64> {
        let at = find_bytes(m, needle);
        // Direct loads of the string, and loads of data that points at it.
        // A `&str` in data whose text contains the match (it may start up to 4 KB before it).
        let n = needle.len() as u64;
        let via_data: Vec<u64> = at.iter().flat_map(|&a| {
            self.data_ptrs.range(a.saturating_sub(4096)..=a)
                .flat_map(move |(&t, ps)| ps.iter().filter(move |(_, len)| *len < 1 << 20 && t + len >= a + n).map(|(p, _)| *p))
        }).collect();
        let mut out: Vec<u64> = at.iter().copied().chain(via_data)
            .flat_map(|a| self.by_target.get(&a).into_iter().flatten().copied())
            .filter_map(|insn| m.function_of(insn))
            .collect();
        out.sort_unstable();
        out.dedup();
        out
    }
}

#[cfg(all(test, target_os = "macos", target_arch = "aarch64"))]
mod tests {
    use super::*;

    unsafe extern "C" { fn _dyld_get_image_vmaddr_slide(image: u32) -> isize; }

    #[inline(never)]
    fn uses_marker() -> &'static str { std::hint::black_box("vinny-locate-self-test-marker-7f3a") }

    #[test]
    fn finds_the_function_using_a_string_in_this_binary() {
        assert_eq!(uses_marker().len(), 34);
        let file = std::fs::read(std::env::current_exe().unwrap()).unwrap();
        let m = MachO::parse(&file).unwrap();
        assert!(m.functions.len() > 100, "function starts read");
        let refs = Refs::build(&m);
        let found = refs.functions_using(&m, b"vinny-locate-self-test-marker-7f3a");
        let slide = unsafe { _dyld_get_image_vmaddr_slide(0) } as u64;
        let want = uses_marker as *const () as u64 - slide;
        assert!(found.contains(&want), "{found:x?} should contain {want:#x}");
    }
}

/// What a loaded address points at, for reading: a string preview, or a `&str` in data.
pub fn describe(m: &MachO, refs: &Refs, addr: u64) -> Option<String> {
    let read = |a: u64, len: usize| -> Option<&[u8]> {
        let s = m.sections.iter().find(|s| a >= s.addr && a < s.addr + s.size)?;
        let off = (s.offset + a - s.addr) as usize;
        m.data.get(off..off + len.min((s.addr + s.size - a) as usize))
    };
    let text = |b: &[u8]| -> Option<String> {
        let n = b.iter().take_while(|&&c| (0x20..0x7f).contains(&c)).count();
        (n >= 4).then(|| String::from_utf8_lossy(&b[..n.min(200)]).replace("external/+desktop_crates+ld_desktop_src/misc/incubator/libdiscord/", ""))
    };
    let sec = m.sections.iter().find(|s| addr >= s.addr && addr < s.addr + s.size)?;
    if sec.segment == "__TEXT" && sec.name != "__text" { return text(read(addr, 200)?); }
    if sec.segment.starts_with("__DATA") {
        // A &str (ptr, len) or a panic Location whose first field is one.
        // (Shorter than asked for at the very end of a section.)
        let w = read(addr, 16).filter(|w| w.len() == 16)?;
        let ptr = u64::from_le_bytes(w[0..8].try_into().ok()?) & 0xf_ffff_ffff;
        let ptr = if ptr < m.text_base { ptr + m.text_base } else { ptr };
        let len = u64::from_le_bytes(w[8..16].try_into().ok()?) as usize;
        if len > 0 && len < 512 {
            let t = read(ptr, len).and_then(text)?;
            // A panic Location: the line and column follow the file name.
            let line = read(addr + 16, 8).filter(|b| b.len() == 8).map(|b| (u32::from_le_bytes(b[0..4].try_into().unwrap()), u32::from_le_bytes(b[4..8].try_into().unwrap())));
            return Some(match line { Some((l, c)) if t.ends_with(".rs") && l > 0 && l < 100_000 && c < 1000 => format!("&{t:?}:{l}"), _ => format!("&{t:?}") });
        }
    }
    let _ = refs;
    None
}

/// Every described address a function loads, in order: (instruction address, description).
pub fn strings_in(m: &MachO, refs: &Refs, function: u64) -> Vec<(u64, String)> {
    let end = m.functions.get(m.functions.partition_point(|&f| f <= function)).copied().unwrap_or(function + 0x4000);
    let mut out: Vec<(u64, String)> = refs.by_target.iter()
        .flat_map(|(t, insns)| insns.iter().filter(|&&i| i >= function && i < end).map(move |&i| (i, *t)))
        .filter_map(|(i, t)| describe(m, refs, t).map(|d| (i, d)))
        .collect();
    out.sort();
    out
}
