//! arm64 inline hooks (macOS, no hardened runtime, which is how Vinny's
//! launcher signs Phoenix).
//!
//! The target's first 16 bytes become `ldr x16, #8; br x16; .quad replacement`.
//! The instructions they replaced are copied to a trampoline (PC-relative ones
//! rewritten to absolute loads), followed by a jump back to target+16; calling
//! the trampoline runs the original function.

#![allow(unsafe_op_in_unsafe_fn)]

use std::ptr;

pub use crate::reloc::relocate;
use crate::reloc::{BLR_X16, BR_X16, LDR_X16_8};
#[cfg(test)]
use crate::reloc::B_12;

const PATCH: usize = 16;

unsafe extern "C" {
    fn mach_task_self() -> u32;
    fn sys_icache_invalidate(start: *mut libc::c_void, len: usize);
}

#[derive(Debug)]
pub struct Hook {
    pub target: usize,
    /// Call this (as the original's type) to run the original function.
    pub original: usize,
    saved: [u8; PATCH],
}

unsafe extern "C" {
    fn mach_vm_remap(target_task: u32, target_address: *mut u64, size: u64, mask: u64, flags: i32, src_task: u32, src_address: u64, copy: i32, cur: *mut i32, max: *mut i32, inherit: u32) -> i32;
}
const VM_FLAGS_FIXED: i32 = 0;
const VM_FLAGS_OVERWRITE: i32 = 0x4000;
const VM_INHERIT_COPY: u32 = 1;
const PAGE: usize = 0x4000;

/// Writes `bytes` over code at `addr`. The code pages are never unexecutable
/// (the code doing this may live on them): a patched copy is built elsewhere,
/// made executable, then remapped over the original in one step.
/// Patching copies whole pages: two patches at once on one page would undo each other.
static PATCHING: std::sync::Mutex<()> = std::sync::Mutex::new(());

unsafe fn write_code(addr: usize, bytes: &[u8]) -> Result<(), String> {
    let _one_at_a_time = PATCHING.lock().unwrap_or_else(|e| e.into_inner());
    let start = addr & !(PAGE - 1);
    let len = (addr + bytes.len() - start + PAGE - 1) & !(PAGE - 1);
    let copy = libc::mmap(ptr::null_mut(), len, libc::PROT_READ | libc::PROT_WRITE, libc::MAP_PRIVATE | libc::MAP_ANON, -1, 0);
    if copy == libc::MAP_FAILED { return Err("mmap failed".into()); }
    ptr::copy_nonoverlapping(start as *const u8, copy as *mut u8, len);
    ptr::copy_nonoverlapping(bytes.as_ptr(), (copy as usize + (addr - start)) as *mut u8, bytes.len());
    if libc::mprotect(copy, len, libc::PROT_READ | libc::PROT_EXEC) != 0 { libc::munmap(copy, len); return Err("mprotect failed".into()); }
    let (mut at, mut cur, mut max) = (start as u64, 0, 0);
    let kr = mach_vm_remap(mach_task_self(), &mut at, len as u64, 0, VM_FLAGS_FIXED | VM_FLAGS_OVERWRITE, mach_task_self(), copy as u64, 1, &mut cur, &mut max, VM_INHERIT_COPY);
    libc::munmap(copy, len);
    if kr != 0 { return Err(format!("mach_vm_remap: {kr}")); }
    sys_icache_invalidate(start as *mut _, len);
    Ok(())
}

/// Swaps one instruction for another, if it is still `expect`.
///
/// # Safety
/// `addr` must be an instruction in loaded code, and `new` must do the same
/// job there apart from what is meant to change.
pub unsafe fn patch_word(addr: usize, expect: u32, new: u32) -> Result<(), String> {
    let now = (addr as *const u32).read_unaligned();
    if now != expect { return Err(format!("found {now:#x}, not {expect:#x}")); }
    write_code(addr, &new.to_le_bytes())
}

/// Hooks the function at `target` so it runs `replacement` instead.
///
/// # Safety
/// `target` must be the start of a function at least 16 bytes long, and
/// `replacement` must have the same signature. No thread may be executing the
/// first 16 bytes of `target` while this runs.
pub unsafe fn install(target: usize, replacement: usize) -> Result<Hook, String> {
    let mut saved = [0u8; PATCH];
    ptr::copy_nonoverlapping(target as *const u8, saved.as_mut_ptr(), PATCH);
    let code: [u32; 4] = std::array::from_fn(|i| u32::from_le_bytes(saved[i * 4..i * 4 + 4].try_into().unwrap()));
    let tramp = relocate(&code, target as u64)?;

    let page = libc::mmap(ptr::null_mut(), 0x4000, libc::PROT_READ | libc::PROT_WRITE, libc::MAP_PRIVATE | libc::MAP_ANON, -1, 0);
    if page == libc::MAP_FAILED { return Err("mmap failed".into()); }
    ptr::copy_nonoverlapping(tramp.as_ptr() as *const u8, page as *mut u8, tramp.len() * 4);
    if libc::mprotect(page, 0x4000, libc::PROT_READ | libc::PROT_EXEC) != 0 { return Err("mprotect trampoline failed".into()); }
    sys_icache_invalidate(page, tramp.len() * 4);

    let mut patch = [0u8; PATCH];
    patch[0..4].copy_from_slice(&LDR_X16_8.to_le_bytes());
    patch[4..8].copy_from_slice(&BR_X16.to_le_bytes());
    patch[8..16].copy_from_slice(&(replacement as u64).to_le_bytes());
    write_code(target, &patch)?;
    Ok(Hook { target, original: page as usize, saved })
}

/// Another hooker's patch, as Sunbird's writes it: `nop; ldr x17, #8; br x17`,
/// then the address it jumps to.
const FOREIGN: [u32; 3] = [0xd503_201f, 0x5800_0051, 0xd61f_0220];
const FOREIGN_QUAD: usize = 12;

/// Where `code` (a function's first 20 bytes or more) jumps, if another hooker
/// patched it that way.
pub fn foreign_detour(code: &[u8]) -> Option<u64> {
    let head: Vec<u8> = FOREIGN.iter().flat_map(|i| i.to_le_bytes()).collect();
    let quad = code.get(FOREIGN_QUAD..FOREIGN_QUAD + 8)?;
    code.starts_with(&head).then(|| u64::from_le_bytes(quad.try_into().unwrap()))
}

/// Hooks a function another hooker patched first, by taking over its jump.
/// Returns where it went: that hooker's replacement, which ends in the original
/// function. Call it (as the original's type) as the original.
///
/// # Safety
/// `target` must be a function with at least 20 readable bytes, `replacement`
/// must have its signature, and no thread may be running it while this patches.
pub unsafe fn chain(target: usize, replacement: usize) -> Result<usize, String> {
    let code = std::slice::from_raw_parts(target as *const u8, FOREIGN_QUAD + 8);
    let next = foreign_detour(code).ok_or("patched in a way Vinny doesn't know")?;
    write_code(target + FOREIGN_QUAD, &(replacement as u64).to_le_bytes())?;
    Ok(next as usize)
}

/// The probe stub: saves argument registers (x0-x8, q0-q7), calls
/// `callback(id, regs)` (`regs[0..9]` = x0..x8 as the hooked function got them),
/// restores them, then jumps to `original`. Signature-agnostic: the hooked
/// function sees exactly the arguments it was called with.
pub fn probe_stub(id: u64, callback: u64, original: u64) -> Vec<u32> {
    let stp_x = |a: u32, b: u32, off: u32| 0xa900_0000 | ((off / 8) & 0x7f) << 15 | b << 10 | 31 << 5 | a;
    let ldp_x = |a: u32, b: u32, off: u32| 0xa940_0000 | ((off / 8) & 0x7f) << 15 | b << 10 | 31 << 5 | a;
    let stp_q = |a: u32, b: u32, off: u32| 0xad00_0000 | ((off / 16) & 0x7f) << 15 | b << 10 | 31 << 5 | a;
    let ldp_q = |a: u32, b: u32, off: u32| 0xad40_0000 | ((off / 16) & 0x7f) << 15 | b << 10 | 31 << 5 | a;
    const FRAME: u32 = 0xe0; // fp/lr + x0..x8 (80) + q0..q7 (128)
    let mut c = vec![
        0xa980_0000 | (((0u32.wrapping_sub(FRAME / 8)) & 0x7f) << 15) | 30 << 10 | 31 << 5 | 29, // stp x29, x30, [sp, #-FRAME]!
        0x9100_03fd, // mov x29, sp
        stp_x(0, 1, 0x10), stp_x(2, 3, 0x20), stp_x(4, 5, 0x30), stp_x(6, 7, 0x40),
        0xf900_0000 | (0x50 / 8) << 10 | 31 << 5 | 8, // str x8, [sp, #0x50]
        stp_q(0, 1, 0x60), stp_q(2, 3, 0x80), stp_q(4, 5, 0xa0), stp_q(6, 7, 0xc0),
    ];
    // x1 = sp+0x10 (the saved x0..x8) ; ldr x0, =id ; ldr x16, =callback ; blr x16
    c.push(0x9100_43e1); // add x1, sp, #0x10
    let ldr0 = c.len(); c.push(0); let ldr16 = c.len(); c.push(0); c.push(BLR_X16);
    c.extend([
        ldp_q(6, 7, 0xc0), ldp_q(4, 5, 0xa0), ldp_q(2, 3, 0x80), ldp_q(0, 1, 0x60),
        0xf940_0000 | (0x50 / 8) << 10 | 31 << 5 | 8, // ldr x8, [sp, #0x50]
        ldp_x(6, 7, 0x40), ldp_x(4, 5, 0x30), ldp_x(2, 3, 0x20), ldp_x(0, 1, 0x10),
        0xa8c0_0000 | ((FRAME / 8) & 0x7f) << 15 | 30 << 10 | 31 << 5 | 29, // ldp x29, x30, [sp], #FRAME
    ]);
    let ldr_orig = c.len(); c.push(0); c.push(BR_X16);
    if c.len() % 2 == 1 { c.push(0xd503_201f); } // nop: 8-byte align the literals
    let lits = c.len();
    for v in [id, callback, original] { c.push(v as u32); c.push((v >> 32) as u32); }
    let ldr = |at: usize, rt: u32, lit: usize| 0x5800_0000 | (((lits + lit * 2 - at) as u32) & 0x7ffff) << 5 | rt;
    c[ldr0] = ldr(ldr0, 0, 0);
    c[ldr16] = ldr(ldr16, 16, 1);
    c[ldr_orig] = ldr(ldr_orig, 16, 2);
    c
}

/// Hooks `target` with a probe: `callback(id, regs)` runs on every call, then the
/// original continues with untouched arguments.
///
/// # Safety
/// As for [`install`]; `callback` must not unwind.
pub unsafe fn probe(target: usize, id: u64, callback: extern "C" fn(u64, *const [u64; 9])) -> Result<Hook, String> {
    let mut saved = [0u8; PATCH];
    ptr::copy_nonoverlapping(target as *const u8, saved.as_mut_ptr(), PATCH);
    let code: [u32; 4] = std::array::from_fn(|i| u32::from_le_bytes(saved[i * 4..i * 4 + 4].try_into().unwrap()));
    let tramp = relocate(&code, target as u64)?;
    let page = libc::mmap(ptr::null_mut(), 0x4000, libc::PROT_READ | libc::PROT_WRITE, libc::MAP_PRIVATE | libc::MAP_ANON, -1, 0);
    if page == libc::MAP_FAILED { return Err("mmap failed".into()); }
    let stub_at = (tramp.len() * 4 + 15) & !15;
    let stub = probe_stub(id, callback as usize as u64, page as u64);
    ptr::copy_nonoverlapping(tramp.as_ptr() as *const u8, page as *mut u8, tramp.len() * 4);
    ptr::copy_nonoverlapping(stub.as_ptr() as *const u8, (page as usize + stub_at) as *mut u8, stub.len() * 4);
    if libc::mprotect(page, 0x4000, libc::PROT_READ | libc::PROT_EXEC) != 0 { return Err("mprotect failed".into()); }
    sys_icache_invalidate(page, 0x4000);
    let mut patch = [0u8; PATCH];
    patch[0..4].copy_from_slice(&LDR_X16_8.to_le_bytes());
    patch[4..8].copy_from_slice(&BR_X16.to_le_bytes());
    patch[8..16].copy_from_slice(&((page as usize + stub_at) as u64).to_le_bytes());
    write_code(target, &patch)?;
    Ok(Hook { target, original: page as usize, saved })
}

/// The around stub: like [`probe_stub`], `before(id, regs)` runs first with the
/// arguments; then the original runs (called, not jumped to); then
/// `after(id, results)` runs (`results[0..8]` = x0..x7 as the original returned
/// them), and the original's results go back to the caller untouched.
///
/// Only for functions that take no arguments on the stack (at most eight in
/// registers, plus x8): the original runs one frame deeper. A panic unwinding
/// out of the original through this stub aborts.
pub fn around_stub(id: u64, before: u64, after: u64, original: u64) -> Vec<u32> {
    let stp_x = |a: u32, b: u32, off: u32| 0xa900_0000 | ((off / 8) & 0x7f) << 15 | b << 10 | 31 << 5 | a;
    let ldp_x = |a: u32, b: u32, off: u32| 0xa940_0000 | ((off / 8) & 0x7f) << 15 | b << 10 | 31 << 5 | a;
    let stp_q = |a: u32, b: u32, off: u32| 0xad00_0000 | ((off / 16) & 0x7f) << 15 | b << 10 | 31 << 5 | a;
    let ldp_q = |a: u32, b: u32, off: u32| 0xad40_0000 | ((off / 16) & 0x7f) << 15 | b << 10 | 31 << 5 | a;
    const FRAME: u32 = 0xe0;
    let save_x = [stp_x(0, 1, 0x10), stp_x(2, 3, 0x20), stp_x(4, 5, 0x30), stp_x(6, 7, 0x40)];
    let load_x = [ldp_x(6, 7, 0x40), ldp_x(4, 5, 0x30), ldp_x(2, 3, 0x20), ldp_x(0, 1, 0x10)];
    let mut c = vec![
        0xa980_0000 | (((0u32.wrapping_sub(FRAME / 8)) & 0x7f) << 15) | 30 << 10 | 31 << 5 | 29, // stp x29, x30, [sp, #-FRAME]!
        0x9100_03fd, // mov x29, sp
    ];
    c.extend(save_x);
    c.extend([
        0xf900_0000 | (0x50 / 8) << 10 | 31 << 5 | 8, // str x8, [sp, #0x50]
        stp_q(0, 1, 0x60), stp_q(2, 3, 0x80), stp_q(4, 5, 0xa0), stp_q(6, 7, 0xc0),
        0x9100_43e1, // add x1, sp, #0x10
    ]);
    let mut lit_loads = vec![];
    lit_loads.push((c.len(), 0, 0)); c.push(0); // ldr x0, =id
    lit_loads.push((c.len(), 16, 1)); c.push(0); // ldr x16, =before
    c.push(BLR_X16);
    c.extend([
        ldp_q(6, 7, 0xc0), ldp_q(4, 5, 0xa0), ldp_q(2, 3, 0x80), ldp_q(0, 1, 0x60),
        0xf940_0000 | (0x50 / 8) << 10 | 31 << 5 | 8, // ldr x8, [sp, #0x50]
    ]);
    c.extend(load_x);
    lit_loads.push((c.len(), 16, 3)); c.push(0); // ldr x16, =original
    c.push(BLR_X16);
    c.extend(save_x);
    c.extend([stp_q(0, 1, 0x60), stp_q(2, 3, 0x80), 0x9100_43e1]); // results saved; add x1, sp, #0x10
    lit_loads.push((c.len(), 0, 0)); c.push(0); // ldr x0, =id
    lit_loads.push((c.len(), 16, 2)); c.push(0); // ldr x16, =after
    c.push(BLR_X16);
    c.extend([ldp_q(2, 3, 0x80), ldp_q(0, 1, 0x60)]);
    c.extend(load_x);
    c.push(0xa8c0_0000 | ((FRAME / 8) & 0x7f) << 15 | 30 << 10 | 31 << 5 | 29); // ldp x29, x30, [sp], #FRAME
    c.push(0xd65f_03c0); // ret
    if c.len() % 2 == 1 { c.push(0xd503_201f); }
    let lits = c.len();
    for v in [id, before, after, original] { c.push(v as u32); c.push((v >> 32) as u32); }
    for (at, rt, lit) in lit_loads {
        c[at] = 0x5800_0000 | (((lits + lit * 2 - at) as u32) & 0x7ffff) << 5 | rt;
    }
    c
}

/// Hooks `target` so `before(id, args)` runs before every call and
/// `after(id, results)` after it; see [`around_stub`] for the limits.
///
/// # Safety
/// As for [`install`]; the callbacks must not unwind, and `target` must take
/// no arguments on the stack.
pub unsafe fn around(target: usize, id: u64, before: extern "C" fn(u64, *const [u64; 9]), after: extern "C" fn(u64, *const [u64; 9])) -> Result<Hook, String> {
    let mut saved = [0u8; PATCH];
    ptr::copy_nonoverlapping(target as *const u8, saved.as_mut_ptr(), PATCH);
    let code: [u32; 4] = std::array::from_fn(|i| u32::from_le_bytes(saved[i * 4..i * 4 + 4].try_into().unwrap()));
    let tramp = relocate(&code, target as u64)?;
    let page = libc::mmap(ptr::null_mut(), 0x4000, libc::PROT_READ | libc::PROT_WRITE, libc::MAP_PRIVATE | libc::MAP_ANON, -1, 0);
    if page == libc::MAP_FAILED { return Err("mmap failed".into()); }
    let stub_at = (tramp.len() * 4 + 15) & !15;
    let stub = around_stub(id, before as usize as u64, after as usize as u64, page as u64);
    ptr::copy_nonoverlapping(tramp.as_ptr() as *const u8, page as *mut u8, tramp.len() * 4);
    ptr::copy_nonoverlapping(stub.as_ptr() as *const u8, (page as usize + stub_at) as *mut u8, stub.len() * 4);
    if libc::mprotect(page, 0x4000, libc::PROT_READ | libc::PROT_EXEC) != 0 { return Err("mprotect failed".into()); }
    sys_icache_invalidate(page, 0x4000);
    let mut patch = [0u8; PATCH];
    patch[0..4].copy_from_slice(&LDR_X16_8.to_le_bytes());
    patch[4..8].copy_from_slice(&BR_X16.to_le_bytes());
    patch[8..16].copy_from_slice(&((page as usize + stub_at) as u64).to_le_bytes());
    write_code(target, &patch)?;
    Ok(Hook { target, original: page as usize, saved })
}

impl Hook {
    /// Puts the original bytes back. The trampoline stays mapped (calls may still be in flight).
    ///
    /// # Safety
    /// As for [`install`].
    pub unsafe fn remove(&self) -> Result<(), String> { write_code(self.target, &self.saved) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::hint::black_box;
    use std::sync::atomic::{AtomicUsize, Ordering};

    static GREETING: &str = "hello from the original";

    // Long enough for the patch, and starts with PC-relative loads of GREETING.
    #[inline(never)]
    extern "C" fn target(n: u64) -> u64 {
        let s = black_box(GREETING);
        let mut acc = s.len() as u64;
        for i in 0..black_box(n) { acc = acc.wrapping_mul(31).wrapping_add(i ^ s.as_bytes()[(i as usize) % s.len()] as u64); }
        acc
    }

    static ORIGINAL: AtomicUsize = AtomicUsize::new(0);

    extern "C" fn replacement(n: u64) -> u64 {
        let original: extern "C" fn(u64) -> u64 = unsafe { std::mem::transmute(ORIGINAL.load(Ordering::SeqCst)) };
        original(n) + 1_000_000
    }

    #[test]
    fn hooks_and_unhooks_a_real_function() {
        let f: extern "C" fn(u64) -> u64 = black_box(target);
        let before = f(10);
        let hook = unsafe { install(target as *const () as usize, replacement as *const () as usize) }.expect("install");
        ORIGINAL.store(hook.original, Ordering::SeqCst);
        assert_eq!(f(10), before + 1_000_000, "runs Vinny, which runs the original");
        unsafe { hook.remove() }.expect("remove");
        assert_eq!(f(10), before);
    }

    #[inline(never)]
    extern "C" fn taken(n: u64) -> u64 {
        let mut acc = 3u64;
        for i in 0..black_box(n) { acc = acc.wrapping_mul(33).wrapping_add(i); }
        black_box(acc)
    }

    static NEXT: AtomicUsize = AtomicUsize::new(0);
    extern "C" fn theirs(n: u64) -> u64 { n + 1 }
    extern "C" fn ours(n: u64) -> u64 {
        let next: extern "C" fn(u64) -> u64 = unsafe { std::mem::transmute(NEXT.load(Ordering::SeqCst)) };
        next(n) + 1000
    }

    #[test]
    fn chains_in_front_of_another_hook() {
        let f: extern "C" fn(u64) -> u64 = black_box(taken);
        let at = taken as *const () as usize;
        assert!(unsafe { chain(at, ours as *const () as usize) }.is_err(), "not patched by anyone");
        let mut patch: Vec<u8> = FOREIGN.iter().flat_map(|i| i.to_le_bytes()).collect();
        patch.extend((theirs as *const () as u64).to_le_bytes());
        unsafe { write_code(at, &patch) }.expect("the other hook");
        assert_eq!(f(5), 6);
        let next = unsafe { chain(at, ours as *const () as usize) }.expect("chain");
        assert_eq!(next, theirs as *const () as usize);
        NEXT.store(next, Ordering::SeqCst);
        assert_eq!(f(5), 1006, "Vinny runs, then theirs");
    }

    #[inline(never)]
    extern "C" fn mixed(a: u64, x: f64, b: u64, y: f64, c: u64, d: u64, e: u64, f: u64, g: u64) -> f64 {
        let mut acc = black_box(x) * 3.0 + y;
        for v in [a, b, c, d, e, f, g] { acc = acc * 1.5 + v as f64; }
        acc
    }

    static CALLS: AtomicUsize = AtomicUsize::new(0);
    static SEEN_A: AtomicUsize = AtomicUsize::new(0);
    extern "C" fn count(id: u64, regs: *const [u64; 9]) {
        CALLS.fetch_add(id as usize, Ordering::SeqCst);
        SEEN_A.store(unsafe { (*regs)[0] } as usize, Ordering::SeqCst);
    }

    #[test]
    fn probes_keep_every_argument() {
        let f: extern "C" fn(u64, f64, u64, f64, u64, u64, u64, u64, u64) -> f64 = black_box(mixed);
        let before = f(1, 2.5, 3, 4.25, 5, 6, 7, 8, 9);
        let hook = unsafe { probe(mixed as *const () as usize, 7, count) }.expect("probe");
        assert_eq!(f(1, 2.5, 3, 4.25, 5, 6, 7, 8, 9), before, "same result through the probe");
        assert_eq!(f(1, 2.5, 3, 4.25, 5, 6, 7, 8, 9), before);
        assert_eq!(CALLS.load(Ordering::SeqCst), 14, "callback ran twice with id 7");
        assert_eq!(SEEN_A.load(Ordering::SeqCst), 1, "callback sees the arguments (x0 = a)");
        unsafe { hook.remove() }.unwrap();
        f(1, 2.5, 3, 4.25, 5, 6, 7, 8, 9);
        assert_eq!(CALLS.load(Ordering::SeqCst), 14, "removed");
    }

    #[repr(C)]
    #[derive(Debug, PartialEq, Clone, Copy)]
    struct Big([u64; 6]);
    #[inline(never)]
    extern "C" fn big(a: u64, x: f64, b: u64) -> Big {
        let mut out = [0u64; 6];
        for (i, o) in out.iter_mut().enumerate() { *o = black_box(a) * (i as u64 + 1) + b + (x * 10.0) as u64; }
        Big(out)
    }
    // Like `mixed`, but its own function: tests run in parallel, and two of
    // them patching one function at once restore each other's bytes.
    #[inline(never)]
    extern "C" fn mixed_too(a: u64, x: f64, b: u64, y: f64, c: u64, d: u64, e: u64, f: u64, g: u64) -> f64 {
        let mut acc = black_box(x) * 5.0 - y;
        for v in [a, b, c, d, e, f, g] { acc = acc * 1.25 + v as f64; }
        acc
    }
    static ORDER: std::sync::Mutex<Vec<(u64, u64)>> = std::sync::Mutex::new(Vec::new());
    extern "C" fn first(id: u64, regs: *const [u64; 9]) { ORDER.lock().unwrap().push((id, unsafe { (*regs)[0] })); }
    extern "C" fn then(id: u64, _: *const [u64; 9]) { ORDER.lock().unwrap().push((id + 100, 0)); }

    #[test]
    fn around_runs_before_and_after_and_keeps_results() {
        let f: extern "C" fn(u64, f64, u64) -> Big = black_box(big);
        let want = f(3, 1.5, 4);
        let g: extern "C" fn(u64, f64, u64, f64, u64, u64, u64, u64, u64) -> f64 = black_box(mixed_too);
        let float = g(1, 2.5, 3, 4.25, 5, 6, 7, 8, 9);
        let hook = unsafe { around(big as *const () as usize, 5, first, then) }.expect("around");
        let hook2 = unsafe { around(mixed_too as *const () as usize, 6, first, then) }.expect("around");
        assert_eq!(f(3, 1.5, 4), want, "results returned through x8 arrive");
        assert_eq!(g(1, 2.5, 3, 4.25, 5, 6, 7, 8, 9), float, "floating results arrive");
        assert_eq!(*ORDER.lock().unwrap(), [(5, 3), (105, 0), (6, 1), (106, 0)]);
        unsafe { hook.remove() }.unwrap();
        unsafe { hook2.remove() }.unwrap();
    }

    #[inline(never)]
    extern "C" fn twice(n: u64) -> u64 {
        let mut acc = 5u64;
        for i in 0..black_box(n) { acc = acc.wrapping_mul(37).wrapping_add(i); }
        black_box(acc)
    }
    static BOTH: std::sync::Mutex<Vec<u64>> = std::sync::Mutex::new(Vec::new());
    extern "C" fn enter(id: u64, _: *const [u64; 9]) { BOTH.lock().unwrap().push(id); }
    extern "C" fn leave(id: u64, _: *const [u64; 9]) { BOTH.lock().unwrap().push(id + 100); }

    #[test]
    fn two_hooks_on_one_function_both_run() {
        let f: extern "C" fn(u64) -> u64 = black_box(twice);
        let want = f(6);
        let at = twice as *const () as usize;
        let first = unsafe { around(at, 1, enter, leave) }.expect("around");
        let second = unsafe { around(at, 2, enter, leave) }.expect("around, on a hooked function");
        let third = unsafe { probe(at, 3, enter) }.expect("probe, on a hooked function");
        assert_eq!(f(6), want);
        assert_eq!(*BOTH.lock().unwrap(), [3, 2, 1, 101, 102]);
        for hook in [third, second, first] { unsafe { hook.remove() }.unwrap(); }
        assert_eq!(f(6), want);
    }

    #[test]
    fn relocates_pc_relative_code() {
        // adrp x8, #0x1000 ; add x8, x8, #0x123 ; bl #-8 ; stp x29, x30, [sp, #-16]!
        let t = relocate(&[0xb000_0008, 0x9104_8d08, 0x97ff_fffe, 0xa9bf_7bfd], 0x1_0000_0ff0).unwrap();
        assert_eq!(&t[0..4], &[0x5800_0048, B_12, 0x0000_1000, 0x1], "adrp → x8 = 0x100001000");
        assert_eq!(t[4], 0x9104_8d08, "add copied");
        assert_eq!(&t[5..10], &[0x5800_0050, B_12, 0x0000_0ff0, 0x1, BLR_X16], "bl → blr to pc-8 (insn at +8 → 0x100000ff0)");
        assert_eq!(t[10], 0xa9bf_7bfd);
        assert_eq!(&t[11..16], &[0x5800_0050, B_12, 0x0000_1000, 0x1, BR_X16], "back to target+16");
        assert!(relocate(&[0x5400_0040, 0, 0, 0], 0).is_err(), "b.cond refused");
    }
}

/// Reads memory that may not be mapped: `None` instead of a crash.
pub fn safe_read(addr: u64, len: usize) -> Option<Vec<u8>> {
    unsafe extern "C" { fn mach_vm_read_overwrite(task: u32, addr: u64, size: u64, data: u64, out: *mut u64) -> i32; }
    if addr < 0x1000 || len == 0 { return None; }
    let mut buf = vec![0u8; len];
    let mut got = 0u64;
    let kr = unsafe { mach_vm_read_overwrite(mach_task_self(), addr, len as u64, buf.as_mut_ptr() as u64, &mut got) };
    (kr == 0 && got as usize == len).then_some(buf)
}
