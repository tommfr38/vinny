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

/// Offsets from the start of Discord's executable, for one build (see `builds`).
pub struct MenuBuild {
    /// Builds one action row: (id, id_len, &label, icon, a, b, &ctx) -> row in x8.
    pub row: u64,
    /// Makes a fresh row context: (src) -> ctx in x8.
    pub ctx: u64,
    /// Vec<Row>::push(list, &row).
    pub push: u64,
    /// "us-logout", Log Out's row id.
    pub logout_id: u64,
    /// Where the sidebar list sits relative to the row slot (x8) at Log Out.
    pub list_from_slot: i64,
    /// The Log Out section of the sidebar builder, and its expected FNV-1a hash.
    pub check: (u64, u64, u64),
}

fn build() -> &'static MenuBuild { &crate::builds::get().menu }

/// Picks a row's icon out of the running build's numbers.
type RowIcon = fn(&crate::builds::Icons) -> u16;

/// Rows, in Vencord's order (Cloud and Donate left out): id, label, icon.
pub(crate) const ROWS: &[(&str, &str, RowIcon)] = &[
    ("vinny-settings", "Vinny", |i| i.settings),
    ("vinny-plugins", "Plugins", |i| i.puzzle),
    ("vinny-my-plugins", "My Plugins", |i| i.puzzle),
    ("vinny-themes", "Themes", |i| i.paintbrush),
    ("vinny-updater", "Updater", |i| i.download),
    ("vinny-backup", "Backup & Restore", |i| i.refresh),
    ("vinny-patch-helper", "Patch Helper", |i| i.wrench),
];

const ROW_SIZE: usize = 0xa8;
#[repr(C)] struct Row([u64; ROW_SIZE / 8]);
#[repr(C)] struct Ctx([u64; 4]);
#[repr(C)] struct RowVec { cap: usize, ptr: *mut Row, len: usize }

static SLIDE: AtomicU64 = AtomicU64::new(0);
static ROW_ID: AtomicU64 = AtomicU64::new(u64::MAX);
static DUMPED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
static LISTED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
static ICON: AtomicU64 = AtomicU64::new(162);

thread_local! {
    static INSIDE: Cell<bool> = const { Cell::new(false) };
}

pub(crate) fn fnv(b: &[u8]) -> u64 { b.iter().fold(0xcbf29ce484222325u64, |h, &x| (h ^ x as u64).wrapping_mul(0x100000001b3)) }

/// The hash of the code at `check`'s range in this executable.
pub fn section_hash(m: &vinny_hook::macho::MachO, check: (u64, u64, u64)) -> Option<u64> {
    let text = m.section("__TEXT", "__text")?;
    let (a, b, _) = check;
    let off = (text.offset as u64 + a + m.text_base - text.addr) as usize;
    m.data.get(off..off + (b - a) as usize).map(fnv)
}

/// Hooks the two Discord functions, if this is the build the addresses are for.
/// `ids` are free probe ids for the callbacks.
pub fn install(m: &vinny_hook::macho::MachO, slide: u64, ids: (u64, u64), hit: extern "C" fn(u64, *const [u64; 9])) -> Result<(), String> {
    let expected = std::env::var("VINNY_MENU_HASH").ok().and_then(|h| u64::from_str_radix(h.trim_start_matches("0x"), 16).ok()).unwrap_or(build().check.2);
    let found = section_hash(m, build().check).ok_or("Log Out section not in this executable")?;
    if found != expected { return Err(format!("this Phoenix build isn't the one Vinny's settings rows were made for (section {found:#x})")); }
    if let Some(i) = std::env::var("VINNY_MENU_ICON").ok().and_then(|v| v.parse().ok()) { ICON.store(i, Ordering::Relaxed); }
    SLIDE.store(slide, Ordering::Relaxed);
    ROW_ID.store(ids.1, Ordering::Relaxed);
    let _ = ids.0; // no longer used: `ctx` isn't hooked (see `add_rows`)
    for (f, id) in [(build().row, ids.1)] {
        let at = m.text_base + f;
        vinny_hook::points::hookable(m, at)?;
        let hook = unsafe { vinny_hook::inline::probe((at + slide) as usize, id, hit)? };
        std::mem::forget(hook);
    }
    Ok(())
}

/// Called from the loader's probe callback. Returns true if the id was ours.
pub fn hit(id: u64, regs: &[u64; 9]) -> bool {
    if id != ROW_ID.load(Ordering::Relaxed) { return false; }
    let slide = SLIDE.load(Ordering::Relaxed);
    let base = slide + 0x100000000;
    if regs[0] != base + build().logout_id || INSIDE.with(|i| i.get()) { return true; }
    INSIDE.with(|i| i.set(true));
    let _ = std::panic::catch_unwind(|| unsafe { add_rows(base, regs) });
    INSIDE.with(|i| i.set(false));
    true
}

/// A row context: two u32s, then an `Arc`-like pointer (-1 for none) and 16 bytes.
fn context_looks_right(src: u64) -> bool {
    use vinny_hook::inline::safe_read;
    let Some(b) = safe_read(src, 32) else { return false };
    let shared = u64::from_le_bytes(b[8..16].try_into().unwrap());
    shared == u64::MAX || shared % 8 == 0 && safe_read(shared, 16).is_some()
}

unsafe fn add_rows(base: u64, regs: &[u64; 9]) {
    use vinny_hook::inline::safe_read;
    let label_src = regs[2];
    let slot = regs[8];
    let list = (slot as i64 + build().list_from_slot) as u64;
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
                let w: Vec<String> = b.chunks_exact(8).map(|c| format!("{:#x}", u64::from_le_bytes(c.try_into().unwrap()))).collect();
                crate::log(&format!("entry {i}: {}", w.join(" ")));
                let e: Vec<u64> = b.chunks_exact(8).map(|c| u64::from_le_bytes(c.try_into().unwrap())).collect();
                if e[0] == 0 && e[11] != 0 && (e[1] >> 8).to_le_bytes()[..7] == *b"sunbird" {
                    let fns: Vec<String> = safe_read(e[11], 48).map(|t| t.chunks_exact(8).map(|c| { let v = u64::from_le_bytes(c.try_into().unwrap()); crate::image_offset(v).filter(|_| v > 0x1000).map(|o| format!("lib+{o:#x}")).unwrap_or(format!("{v:#x}")) }).collect()).unwrap_or_default();
                    let data: Vec<String> = safe_read(e[10], 64).map(|t| t.chunks_exact(8).map(|c| { let v = u64::from_le_bytes(c.try_into().unwrap()); crate::image_offset(v).filter(|_| v > 0x10000).map(|o| format!("img+{o:#x}")).unwrap_or(format!("{v:#x}")) }).collect()).unwrap_or_default();
                    crate::log(&format!("entry {i} foreign click: {} | {}", fns.join(" "), data.join(" ")));
                }
                if e[0] == 0 && e[11] != 0 {
                    let hx = |a: u64, n: usize| safe_read(a, n * 8).map(|b| b.chunks_exact(8).map(|c| { let v = u64::from_le_bytes(c.try_into().unwrap()); let r = v.wrapping_sub(base); if r < 0x1_0000_0000 { format!("exe+{r:#x}") } else { format!("{v:#x}") } }).collect::<Vec<_>>().join(" ")).unwrap_or_default();
                    crate::log(&format!("entry {i} click: vt exe+{:#x} [{}] data [{}]", e[11].wrapping_sub(base), hx(e[11], 6), hx(e[10], 12)));
                }
            }
        }
    }
    // Clicking any other row closes Vinny's page. While it is open, only
    // Vinny's row is highlighted.
    let open = CLICKED.load(Ordering::Relaxed);
    for i in 0..len {
        let row = (ptr + i * ROW_SIZE as u64) as *mut Row;
        if open != 0 { unhighlight(row); }
        wrap_click(row);
    }
    // Each row gets a clone of Log Out's own context (`&ctx`, the row function's
    // 7th argument): same type, made by the builder for this very list. (Taking
    // the last value `ctx` was called with broke on stable: `ctx` is a generic
    // clone with ~1700 callers, so a click could leave another type's value.)
    let src = regs[6];
    if !context_looks_right(src) { return; }

    type RowFn = unsafe extern "C" fn(*const u8, usize, *const [u64; 4], u32, u32, u32, *const Ctx) -> Row;
    type CtxFn = unsafe extern "C" fn(u64) -> Ctx;
    type PushFn = unsafe extern "C" fn(*mut RowVec, *const Row);
    let row_fn: RowFn = std::mem::transmute((base + build().row) as usize);
    let ctx_fn: CtxFn = std::mem::transmute((base + build().ctx) as usize);
    let push_fn: PushFn = std::mem::transmute((base + build().push) as usize);
    let icon = ICON.load(Ordering::Relaxed) as u32;
    let heading = plain(2, Some(HEADING));
    push_fn(list as *mut RowVec, &heading);
    for (index, &(id, text, row_icon)) in ROWS.iter().enumerate() {
        let icon = if std::env::var_os("VINNY_MENU_ICON").is_some() { icon } else { row_icon(&crate::builds::get().icons) as u32 };
        let mut lab = label;
        lab[1] = text.as_ptr() as u64;
        lab[2] = text.len() as u64;
        let test_id = std::env::var("VINNY_TEST_ID").ok().filter(|_| id == "vinny-plugins").map(|v| &*Box::leak(v.into_boxed_str()));
        let id: &str = test_id.unwrap_or(id);
        let ctx = ctx_fn(src);
        let selected = (open == index as u64 + 1) as u32;
        let mut row = row_fn(id.as_ptr(), id.len(), &lab, icon, selected, 0, &ctx);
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
            let hex = |a: u64, n: usize| vinny_hook::inline::safe_read(a, n * 8).map(|b| b.chunks_exact(8).map(|c| format!("{:#x}", u64::from_le_bytes(c.try_into().unwrap()))).collect::<Vec<_>>().join(" ")).unwrap_or_default();
            crate::log(&format!("menu click data: {}", hex(row.0[10], 4)));
            crate::log(&format!("menu click vtable: {}", hex(row.0[11], 6)));
            crate::log(&format!("menu click vtable rel: {:#x}", row.0[11].wrapping_sub(base)));
        }
        // Swap Log Out's click handler (a Box<dyn Fn>: data, vtable) for Vinny's.
        swap_click(&mut row, index);
        // `push` moves the row into the list; `ctx` was moved into the row.
        push_fn(list as *mut RowVec, &row);
        std::mem::forget(row);
        std::mem::forget(ctx);
    }
    let sep = plain(7, None);
    push_fn(list as *mut RowVec, &sep);
    // Like Vencord: the section sits above Billing (else it stays above Log Out).
    move_above_billing(list, ROWS.len() + 2);
}

const HEADING: &str = "Vinny Settings";

/// A heading (kind 2, with text) or divider (kind 7): plain data, nothing owned.
fn plain(kind: u64, text: Option<&'static str>) -> Row {
    let mut r = Row([0; ROW_SIZE / 8]);
    r.0[0] = kind;
    if let Some(t) = text { r.0[1] = 0x18; r.0[2] = t.as_ptr() as u64; r.0[3] = t.len() as u64; }
    r
}

/// Which Vinny row was clicked last (index + 1; 0 = none).
pub static CLICKED: AtomicU64 = AtomicU64::new(0);

unsafe extern "C" fn click_drop(_: *mut u8) {}
/// A click on a Vinny row. Arguments after `data` are gpui's (event, window, app).
unsafe extern "C-unwind" fn click_call(data: *const u8, a1: u64, a2: u64, a3: u64) {
    let i = data as u64;
    CLICKED.store(i, Ordering::Relaxed);
    if let Some(r) = ROWS.get((i as usize).wrapping_sub(1)) { crate::log(&format!("settings: opened {}", r.1)); }
    crate::settings_page::open([a1, a2, a3]);
}

#[repr(C)] struct VTable([*const (); 6]);
unsafe impl Sync for VTable {}
/// drop, size, align, call_once, call_mut, call: a zero-sized closure.
static CLICK_VTABLE: VTable = VTable([
    click_drop as *const (), std::ptr::null(), 1 as *const (),
    click_call as *const (), click_call as *const (), click_call as *const (),
]);

unsafe fn swap_click(row: &mut Row, index: usize) {
    let (data, vt) = (row.0[10], row.0[11]);
    if vinny_hook::inline::safe_read(vt, 16).is_none() { return; }
    // Free Log Out's handler.
    drop_box_contents(data, vt as *const u64);
    // A zero-sized box: its data pointer only says which row it is (1-based).
    row.0[10] = index as u64 + 1;
    row.0[11] = &CLICK_VTABLE as *const VTable as u64;
}

/// What a wrapped row's click box holds: Discord's (or Sunbird's) own handler.
#[repr(C)] struct Wrapped { data: u64, vtable: u64 }

type Click = unsafe extern "C-unwind" fn(u64, u64, u64, u64, u64, u64, u64, u64);

unsafe extern "C-unwind" fn wrap_call(this: *const Wrapped, a1: u64, a2: u64, a3: u64, a4: u64, a5: u64, a6: u64, a7: u64) {
    let was_open = CLICKED.swap(0, Ordering::Relaxed);
    let Wrapped { data, vtable } = this.read();
    let call: Click = std::mem::transmute(*(vtable as *const u64).add(5) as usize);
    call(data, a1, a2, a3, a4, a5, a6, a7);
    // Discord doesn't redraw for a click on the page it already shows.
    if was_open != 0 { crate::settings_page::redraw([a1, a2, a3]); }
}

/// Drops the wrapped handler. The `Wrapped` box itself is freed by its owner.
unsafe extern "C-unwind" fn wrap_drop(this: *mut Wrapped) {
    let Wrapped { data, vtable } = this.read();
    drop_box_contents(data, vtable as *const u64);
}

/// Frees what a Box<dyn Fn> owns the way Rust does: drop it, then free (system malloc).
unsafe fn drop_box_contents(data: u64, vtable: *const u64) {
    let (drop_fn, size) = (*vtable, *vtable.add(1));
    if drop_fn != 0 { let f: unsafe extern "C-unwind" fn(u64) = std::mem::transmute(drop_fn as usize); f(data); }
    if size != 0 { libc_free(data as *mut std::ffi::c_void); }
}

unsafe extern "C" {
    #[link_name = "free"] fn libc_free(p: *mut std::ffi::c_void);
    #[link_name = "malloc"] fn libc_malloc(n: usize) -> *mut std::ffi::c_void;
}

static WRAP_VTABLE: VTable = VTable([
    wrap_drop as *const (), 16 as *const (), 8 as *const (),
    wrap_call as *const (), wrap_call as *const (), wrap_call as *const (),
]);

/// Puts Vinny's wrapper around a row's click handler, so a click on it closes
/// Vinny's page first. Only item rows (kind 0) with a handler that looks like a
/// Box<dyn Fn> are touched.
unsafe fn wrap_click(row: *mut Row) {
    use vinny_hook::inline::safe_read;
    let e = (*row).0;
    let (kind, data, vt) = (e[0], e[10], e[11]);
    if kind != 0 || vt == 0 || vt % 8 != 0 || data == 0 { return; }
    if vt == &WRAP_VTABLE as *const VTable as u64 || vt == &CLICK_VTABLE as *const VTable as u64 { return; }
    let Some(t) = safe_read(vt, 48) else { return };
    let w = |i: usize| u64::from_le_bytes(t[i * 8..i * 8 + 8].try_into().unwrap());
    let (size, align, call) = (w(1), w(2), w(5));
    if size > 0x1000 || !align.is_power_of_two() || align > 16 || crate::image_offset(call).is_none() { return; }
    let boxed = libc_malloc(16) as *mut Wrapped;
    if boxed.is_null() { return; }
    boxed.write(Wrapped { data, vtable: vt });
    (*row).0[10] = boxed as u64;
    (*row).0[11] = &WRAP_VTABLE as *const VTable as u64;
}

/// Turns off a row's highlight: byte 0xa2 of an item row is "selected".
unsafe fn unhighlight(row: *mut Row) {
    if (*row).0[0] != 0 || (*row).0[11] == 0 { return; }
    (*row).0[0xa0 / 8] &= !(0xff << 16);
}

/// Moves the last `n` entries to just before the "Billing" heading.
unsafe fn move_above_billing(list: u64, n: usize) {
    use vinny_hook::inline::safe_read;
    let Some(v) = safe_read(list, 24) else { return };
    let ptr = u64::from_le_bytes(v[8..16].try_into().unwrap()) as *mut u8;
    let len = u64::from_le_bytes(v[16..24].try_into().unwrap()) as usize;
    if ptr.is_null() || len < n { return; }
    let entry = |i: usize| std::slice::from_raw_parts(ptr.add(i * ROW_SIZE) as *const u64, ROW_SIZE / 8);
    let at = (0..len - n).find(|&i| {
        let e = entry(i);
        e[0] as u32 == 2 && e[3] == 7 && safe_read(e[2], 7).as_deref() == Some(b"Billing")
    });
    let Some(at) = at else { return };
    let block = std::slice::from_raw_parts(ptr.add((len - n) * ROW_SIZE), n * ROW_SIZE).to_vec();
    std::ptr::copy(ptr.add(at * ROW_SIZE), ptr.add((at + n) * ROW_SIZE), (len - n - at) * ROW_SIZE);
    std::ptr::copy_nonoverlapping(block.as_ptr(), ptr.add(at * ROW_SIZE), n * ROW_SIZE);
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    #[test]
    fn unhighlight_clears_only_the_selected_byte_of_item_rows() {
        let mut row = Row([0; ROW_SIZE / 8]);
        row.0[11] = 1;
        row.0[0xa0 / 8] = 0x0102_0301_00a2; // icon 0x00a2, selected, red, page bytes
        unsafe { unhighlight(&mut row) };
        assert_eq!(row.0[0xa0 / 8], 0x0102_0300_00a2);
        let mut heading = plain(2, Some("x"));
        heading.0[0xa0 / 8] = 0x0001_0000;
        unsafe { unhighlight(&mut heading) };
        assert_eq!(heading.0[0xa0 / 8], 0x0001_0000, "not an item row");
    }

    #[test]
    fn a_wrapped_row_still_clicks_closes_vinnys_page_and_frees() {
        let token = Arc::new(AtomicU64::new(0));
        let seen = token.clone();
        let handler: Box<dyn Fn()> = Box::new(move || { seen.fetch_add(1, Ordering::SeqCst); });
        let [data, vt]: [u64; 2] = unsafe { std::mem::transmute(handler) };
        let mut row = Row([0; ROW_SIZE / 8]);
        row.0[10] = data;
        row.0[11] = vt;
        unsafe { wrap_click(&mut row) };
        assert_eq!(row.0[11], &WRAP_VTABLE as *const VTable as u64, "wrapped");
        unsafe { wrap_click(&mut row) };
        CLICKED.store(3, Ordering::SeqCst);
        // Call and drop it the way Discord does: as a Box<dyn Fn>.
        let wrapped: Box<dyn Fn()> = unsafe { std::mem::transmute([row.0[10], row.0[11]]) };
        wrapped();
        assert_eq!(CLICKED.load(Ordering::SeqCst), 0);
        assert_eq!(token.load(Ordering::SeqCst), 1, "the original handler ran");
        drop(wrapped);
        assert_eq!(Arc::strong_count(&token), 1, "the original handler was dropped");
    }
}
