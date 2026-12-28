//! A right press on one of Discord's boxes: an element of Vinny's laid over the box, with the
//! mouse-down listener of `better_role_context.rs`. It takes no room and blocks no mouse.

use std::sync::atomic::{AtomicU64, Ordering};

use crate::better_role_context::{HOVERED, LISTEN, MOUSE_DOWN, RIGHT};
use crate::name_extras::{Picture, Table};

/// `(data, event, phase, hitbox, window, app)`.
pub(crate) type Down = unsafe extern "C-unwind" fn(*const u64, u64, u64, u64, u64, u64);

/// `Box<dyn Fn>`'s table: drop, size, align, call_once, call_mut, call.
#[repr(C)]
pub(crate) struct VTable([*const (); 6]);
unsafe impl Sync for VTable {}
unsafe extern "C" fn nothing_to_drop(_: *mut u8) {}
impl VTable {
    pub(crate) const fn new(down: Down) -> VTable { VTable::with(down, nothing_to_drop, 8) }
    /// For a listener of another kind, without data.
    pub(crate) const fn plain(call: *const ()) -> VTable { VTable([nothing_to_drop as *const (), std::ptr::null(), 1 as *const (), call, call, call]) }
    /// For data of `size` bytes that `drop` is told about before it is freed.
    pub(crate) const fn with(down: Down, drop: unsafe extern "C" fn(*mut u8), size: usize) -> VTable {
        let down = down as *const ();
        VTable([drop as *const (), size as *const (), 8 as *const (), down, down, down])
    }
}

static LISTEN_AT: AtomicU64 = AtomicU64::new(0);
static HOVERED_AT: AtomicU64 = AtomicU64::new(0);

pub(crate) fn prepare(m: &vinny_hook::macho::MachO, slide: u64) -> Result<(), String> {
    if let Some(r) = [LISTEN, HOVERED].into_iter().find(|r| crate::settings_menu::section_hash(m, *r) != Some(r.2)) {
        return Err(format!("this Discord's code at +{:#x} isn't what Vinny knows", r.0));
    }
    crate::name_extras::prepare(m, slide)?;
    HOVERED_AT.store(m.text_base + slide + HOVERED.0, Ordering::Release);
    LISTEN_AT.store(m.text_base + slide + LISTEN.0, Ordering::Release);
    Ok(())
}

/// `node` with `table`'s element over all of it, as large as the box is.
///
/// # Safety
/// While Discord builds the box, on its UI thread.
pub(crate) unsafe fn over(node: u64, number: u64, table: &'static Table) -> u64 {
    if LISTEN_AT.load(Ordering::Acquire) == 0 || !crate::panel::ready() || !crate::ui::enabled() { return node; }
    unsafe {
        let mut layer = crate::panel::new();
        crate::panel::style(&mut layer).cover().flex_row();
        let mut part = crate::panel::new();
        crate::panel::style(&mut part).cover();
        crate::panel::child(node, crate::name_extras::part_on(layer, part, number, table))
    }
}

/// The element of [`over`]: nothing to see, one listener, which is given `number`.
///
/// # Safety
/// From a [`Table`]'s draw.
pub(crate) unsafe fn element(picture: *const Picture, down: &'static VTable) -> crate::settings_page::Element {
    unsafe extern "C" { fn malloc(n: usize) -> *mut std::ffi::c_void; }
    unsafe {
        let mut over = crate::ui::div();
        crate::ui::style(&mut over).cover();
        // The system's memory: Discord frees it with the listener.
        let data = malloc(8) as *mut u64;
        if !data.is_null() {
            data.write((*picture).number());
            listen(&mut over, data, down);
        }
        crate::ui::finish(over)
    }
}

/// Gives `div` a mouse-down listener with `data`, which becomes Discord's.
///
/// # Safety
/// After [`prepare`], while Discord draws; `data` is from the system's `malloc` and fits `table`.
pub(crate) unsafe fn listen(div: &mut crate::ui::Div, data: *mut u64, table: &'static VTable) { unsafe { listen_in(div, MOUSE_DOWN, data, table) } }

/// The same in another of the box's lists of mouse listeners.
///
/// # Safety
/// As [`listen`]; `list` is where such a list is.
pub(crate) unsafe fn listen_in(div: &mut crate::ui::Div, list: usize, data: *mut u64, table: &'static VTable) {
    unsafe {
        let listen: unsafe extern "C-unwind" fn(*mut u8, *mut u64, *const VTable) = std::mem::transmute(LISTEN_AT.load(Ordering::Acquire) as usize);
        listen(crate::ui::interactivity(div).add(list), data, table);
    }
}

/// Whether the mouse is on a listener's element.
///
/// # Safety
/// From a [`Down`], with its arguments.
pub(crate) unsafe fn hovered(hitbox: u64, window: u64) -> bool {
    let hovered: unsafe extern "C-unwind" fn(u64, u64) -> bool = unsafe { std::mem::transmute(HOVERED_AT.load(Ordering::Acquire) as usize) };
    unsafe { hovered(hitbox, window) }
}

/// Where a listener's call is a right press on its element.
///
/// # Safety
/// From a [`Down`], with its arguments.
pub(crate) unsafe fn right(event: u64, phase: u64, hitbox: u64, window: u64) -> Option<[f32; 2]> {
    if phase as u8 != 0 || !unsafe { hovered(hitbox, window) } { return None; }
    crate::message_click::event(event).filter(|e| e.button == RIGHT).map(|e| [e.x, e.y])
}
