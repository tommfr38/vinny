//! The places in Phoenix Vinny hooks, each found by strings its code uses. A point
//! is found when exactly one function uses all of its strings: anything else
//! (none, or several) means this Phoenix build moved and the point is skipped.

use crate::locate::Refs;
use crate::macho::MachO;

pub struct Point { pub name: &'static str, pub strings: &'static [&'static str] }

/// Grown one point at a time, each checked against the Phoenix build on disk.
pub const POINTS: &[Point] = &[
    // Applies each batch of gateway events to the client's state ("panic while applying event").
    Point { name: "gateway.apply", strings: &["panic while applying event", "dispatch didn't apply"] },
    // Sends "you're typing" for the composer.
    Point { name: "ops.typing", strings: &["crates/client/src/ops/typing.rs", "typing failed"] },
    // Draws the user settings sidebar (each entry is a heading or an item).
    Point { name: "settings.sidebar", strings: &["user-settings-sidebar-scroller", "settings-side-item"] },
    // Draws one sidebar heading ("USER SETTINGS", ...).
    Point { name: "settings.heading", strings: &["settings-side-heading"] },
];

#[derive(Debug, PartialEq, Eq)]
pub enum Found { One(u64), Many(Vec<u64>), None }

/// Functions (file addresses) using every one of `strings`.
pub fn candidates(m: &MachO, refs: &Refs, strings: &[&str]) -> Vec<u64> {
    let mut sets = strings.iter().map(|s| refs.functions_using(m, s.as_bytes()));
    let Some(mut out) = sets.next() else { return vec![] };
    for s in sets { out.retain(|f| s.binary_search(f).is_ok()); }
    out
}

pub fn find(m: &MachO, refs: &Refs, p: &Point) -> Found {
    match candidates(m, refs, p.strings).as_slice() {
        [] => Found::None,
        [one] => Found::One(*one),
        many => Found::Many(many.to_vec()),
    }
}

/// The first 4 instructions of the function at file address `f`.
fn head(m: &MachO, f: u64) -> Option<[u32; 4]> {
    let text = m.section("__TEXT", "__text")?;
    let off = (text.offset + f.checked_sub(text.addr)?) as usize;
    let b = m.data.get(off..off + 16)?;
    Some(std::array::from_fn(|i| u32::from_le_bytes(b[i * 4..i * 4 + 4].try_into().unwrap())))
}

/// Whether a function's start can be moved into a trampoline (else hooking it is refused).
pub fn hookable(m: &MachO, f: u64) -> Result<(), String> {
    let code = head(m, f).ok_or("outside the code")?;
    crate::inline_check::relocatable(&code, f)
}

/// Each point that was found exactly once and is hookable: (index in POINTS, file address).
pub fn resolve(m: &MachO) -> Vec<(usize, u64)> {
    let refs = Refs::build(m);
    POINTS.iter().enumerate().filter_map(|(i, p)| match find(m, &refs, p) {
        Found::One(f) if hookable(m, f).is_ok() => Some((i, f)),
        _ => None,
    }).collect()
}

/// One line per point, for the loader log and `vinny-locate --survey`.
pub fn survey(m: &MachO) -> Vec<String> {
    let refs = Refs::build(m);
    POINTS.iter().map(|p| match find(m, &refs, p) {
        Found::One(f) => match hookable(m, f) {
            Ok(()) => format!("{}: found at +{:#x}, hookable", p.name, f - m.text_base),
            Err(e) => format!("{}: found at +{:#x}, NOT hookable: {e}", p.name, f - m.text_base),
        },
        Found::Many(v) => format!("{}: ambiguous ({} functions)", p.name, v.len()),
        Found::None => format!("{}: not found", p.name),
    }).collect()
}
