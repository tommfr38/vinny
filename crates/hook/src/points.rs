//! The places in Phoenix Vinny hooks, each found by strings its code uses. A point
//! is found when exactly one function uses all of its strings: anything else
//! (none, or several) means this Phoenix build moved and the point is skipped.

use crate::locate::Refs;
use crate::macho::MachO;

pub struct Point { pub name: &'static str, pub strings: &'static [&'static str] }

/// Grown one point at a time, each checked against the Phoenix build on disk.
pub const POINTS: &[Point] = &[
    Point { name: "gateway.dispatch", strings: &["MESSAGE_CREATE", "TYPING_START"] },
    Point { name: "ops.typing", strings: &["crates/client/src/ops/typing.rs"] },
    Point { name: "chat.composer", strings: &["desktop/discord-desktop-chat/src/chat/composer.rs"] },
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

/// One line per point, for the loader log and `vinny-locate --survey`.
pub fn survey(m: &MachO) -> Vec<String> {
    let refs = Refs::build(m);
    POINTS.iter().map(|p| match find(m, &refs, p) {
        Found::One(f) => format!("{}: found at +{:#x}", p.name, f - m.text_base),
        Found::Many(v) => format!("{}: ambiguous ({} functions)", p.name, v.len()),
        Found::None => format!("{}: not found", p.name),
    }).collect()
}
