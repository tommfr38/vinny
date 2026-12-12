//! Vinny's rows in Discord's own settings sidebar (like Vencord's section).
//!
//! Discord rebuilds the sidebar every frame. Just before it builds Log Out,
//! Vinny builds its own rows with the same Discord functions Log Out uses, and
//! pushes them into the same list, so they look exactly like Discord's rows.
//!
//! Every address here belongs to one Phoenix build. Before anything is hooked,
//! the code at those addresses is compared with what it was in that build; on
//! any other build this module does nothing.

#![allow(unsafe_op_in_unsafe_fn)]

use std::cell::Cell;
use std::sync::atomic::{AtomicU64, Ordering};

/// Offsets from the start of Discord's executable (build 2026-12-12).
struct Build {
    /// Builds one action row: (id, id_len, &label, icon, a, b, &ctx) -> row in x8.
    row: u64,
    /// Makes a fresh row context: (src) -> ctx in x8.
    ctx: u64,
    /// Vec<Row>::push(list, &row).
    push: u64,
    /// "us-logout", Log Out's row id.
    logout_id: u64,
    /// Where the sidebar list sits relative to the row slot (x8) at Log Out.
    list_from_slot: i64,
    /// The Log Out section of the sidebar builder, and its expected FNV-1a hash.
    check: (u64, u64, u64),
}

const BUILD: Build = Build {
    row: 0x428c98,
    ctx: 0x4c3b94,
    push: 0x36aea0,
    logout_id: 0xbd753c4,
    list_from_slot: 0x170 - 0x10d0,
    check: (0x36f3b8, 0x36f4c8, 0x9bf11d1f61b70ec2),
};

/// Rows, in Vencord's order (Cloud and Donate left out): id, label, icon.
/// Discord's icon numbers are the alphabetical order of its icon names
/// (DoorExit, Log Out's icon, is 162).
const ROWS: &[(&str, &str, u32)] = &[
    ("vinny-settings", "Vinny", 547),          // Settings (gear)
    ("vinny-plugins", "Plugins", 506),         // PuzzlePiece
    ("vinny-themes", "Themes", 431),           // PaintbrushThick
    ("vinny-updater", "Updater", 166),         // Download
    ("vinny-backup", "Backup & Restore", 524), // Refresh
    ("vinny-patch-helper", "Patch Helper", 696), // Wrench
];

const ROW_SIZE: usize = 0xa8;
#[repr(C)] struct Row([u64; ROW_SIZE / 8]);
#[repr(C)] struct Ctx([u64; 4]);
#[repr(C)] struct RowVec { cap: usize, ptr: *mut Row, len: usize }

static SLIDE: AtomicU64 = AtomicU64::new(0);
static CTX_SRC_ID: AtomicU64 = AtomicU64::new(u64::MAX);
static ROW_ID: AtomicU64 = AtomicU64::new(u64::MAX);
static DUMPED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
static LISTED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
static ICON: AtomicU64 = AtomicU64::new(162);

thread_local! {
    /// The source the last row context was made from (on Discord's UI thread).
    static CTX_SRC: Cell<u64> = const { Cell::new(0) };
    static INSIDE: Cell<bool> = const { Cell::new(false) };
}

fn fnv(b: &[u8]) -> u64 { b.iter().fold(0xcbf29ce484222325u64, |h, &x| (h ^ x as u64).wrapping_mul(0x100000001b3)) }

/// The hash of Log Out's section in this build (for `BUILD.check`).
pub fn section_hash(m: &vinny_hook::macho::MachO) -> Option<u64> {
    let text = m.section("__TEXT", "__text")?;
    let (a, b, _) = BUILD.check;
    let off = (text.offset as u64 + a + m.text_base - text.addr) as usize;
    m.data.get(off..off + (b - a) as usize).map(fnv)
}

/// Hooks the two Discord functions, if this is the build the addresses are for.
/// `ids` are free probe ids for the callbacks.
pub fn install(m: &vinny_hook::macho::MachO, slide: u64, ids: (u64, u64), hit: extern "C" fn(u64, *const [u64; 9])) -> Result<(), String> {
    let expected = std::env::var("VINNY_MENU_HASH").ok().and_then(|h| u64::from_str_radix(h.trim_start_matches("0x"), 16).ok()).unwrap_or(BUILD.check.2);
    let found = section_hash(m).ok_or("Log Out section not in this executable")?;
    if found != expected { return Err(format!("this Phoenix build isn't the one Vinny's settings rows were made for (section {found:#x})")); }
    if let Some(i) = std::env::var("VINNY_MENU_ICON").ok().and_then(|v| v.parse().ok()) { ICON.store(i, Ordering::Relaxed); }
    SLIDE.store(slide, Ordering::Relaxed);
    CTX_SRC_ID.store(ids.0, Ordering::Relaxed);
    ROW_ID.store(ids.1, Ordering::Relaxed);
    for (f, id) in [(BUILD.ctx, ids.0), (BUILD.row, ids.1)] {
        let at = m.text_base + f;
        vinny_hook::points::hookable(m, at)?;
        let hook = unsafe { vinny_hook::inline::probe((at + slide) as usize, id, hit)? };
        std::mem::forget(hook);
    }
    Ok(())
}

/// Called from the loader's probe callback. Returns true if the id was ours.
pub fn hit(id: u64, regs: &[u64; 9]) -> bool {
    if id == CTX_SRC_ID.load(Ordering::Relaxed) {
        CTX_SRC.with(|c| c.set(regs[0]));
        return true;
    }
    if id != ROW_ID.load(Ordering::Relaxed) { return false; }
    let slide = SLIDE.load(Ordering::Relaxed);
    let base = slide + 0x100000000;
    if regs[0] != base + BUILD.logout_id || INSIDE.with(|i| i.get()) { return true; }
    INSIDE.with(|i| i.set(true));
    let _ = std::panic::catch_unwind(|| unsafe { add_rows(base, regs) });
    INSIDE.with(|i| i.set(false));
    true
}

unsafe fn add_rows(base: u64, regs: &[u64; 9]) {
    use vinny_hook::inline::safe_read;
    let label_src = regs[2];
    let slot = regs[8];
    let list = (slot as i64 + BUILD.list_from_slot) as u64;
    // The list must look like a Vec of rows, and the label like Discord's.
    let Some(v) = safe_read(list, 24) else { return };
    let w = |i: usize| u64::from_le_bytes(v[i * 8..i * 8 + 8].try_into().unwrap());
    let (cap, ptr, len) = (w(0), w(1), w(2));
    if len > cap || cap > 4096 || ptr == 0 || len > 0 && safe_read(ptr, 8).is_none() { return; }
    let Some(l) = safe_read(label_src, 32) else { return };
    let label: [u64; 4] = std::array::from_fn(|i| u64::from_le_bytes(l[i * 8..i * 8 + 8].try_into().unwrap()));
    if std::env::var_os("VINNY_MENU_DUMP").is_some() && !LISTED.swap(true, Ordering::Relaxed) {
        for i in 0..len.min(40) {
            if let Some(b) = safe_read(ptr + i * ROW_SIZE as u64, ROW_SIZE) {
                let w: Vec<String> = b.chunks_exact(8).map(|c| format!("{:x}", u64::from_le_bytes(c.try_into().unwrap()))).collect();
                crate::log(&format!("entry {i}: {}", w.join(" ")));
            }
        }
    }
    let src = CTX_SRC.with(|c| c.get());
    if src == 0 { return; }

    type RowFn = unsafe extern "C" fn(*const u8, usize, *const [u64; 4], u32, u32, u32, *const Ctx) -> Row;
    type CtxFn = unsafe extern "C" fn(u64) -> Ctx;
    type PushFn = unsafe extern "C" fn(*mut RowVec, *const Row);
    let row_fn: RowFn = std::mem::transmute((base + BUILD.row) as usize);
    let ctx_fn: CtxFn = std::mem::transmute((base + BUILD.ctx) as usize);
    let push_fn: PushFn = std::mem::transmute((base + BUILD.push) as usize);
    let icon = ICON.load(Ordering::Relaxed) as u32;
    for &(id, text, row_icon) in ROWS {
        let icon = if std::env::var_os("VINNY_MENU_ICON").is_some() { icon } else { row_icon };
        let mut lab = label;
        lab[1] = text.as_ptr() as u64;
        lab[2] = text.len() as u64;
        let ctx = ctx_fn(src);
        let mut row = row_fn(id.as_ptr(), id.len(), &lab, icon, 0, 0, &ctx);
        // The page the row opens: byte 0xa4 = kind (0 panel, 1 Log Out), 0xa5 = panel.
        // Never leave Log Out's: research override VINNY_MENU_PAGE="kind,panel".
        // (Tested: changing these two bytes does NOT change what a click does.)
        if let Some((kind, panel)) = std::env::var("VINNY_MENU_PAGE").ok().and_then(|v| { let mut p = v.split(','); Some((p.next()?.parse::<u8>().ok()?, p.next()?.parse::<u8>().ok()?)) }) {
            let bytes = &mut row.0[0xa0 / 8];
            *bytes = *bytes & !0xffff_0000_0000 | (kind as u64) << 32 | (panel as u64) << 40;
        }
        if std::env::var_os("VINNY_MENU_DUMP").is_some() && !DUMPED.swap(true, Ordering::Relaxed) {
            // Numbers only: which words point into Discord's executable (code/vtables).
            let words: Vec<String> = row.0.iter().enumerate().map(|(i, &w)| {
                let rel = w.wrapping_sub(base);
                if rel < 0x1_0000_0000 { format!("{:#x}:exe+{rel:#x}", i * 8) } else { format!("{:#x}:{w:#x}", i * 8) }
            }).collect();
            crate::log(&format!("menu row: {}", words.join(" ")));
        }
        // `push` moves the row into the list; `ctx` was moved into the row.
        push_fn(list as *mut RowVec, &row);
        std::mem::forget(row);
        std::mem::forget(ctx);
    }
}
