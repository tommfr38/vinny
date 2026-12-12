//! arm64 inline hooks (macOS, no hardened runtime, which is how Vinny's
//! launcher signs Phoenix).
//!
//! The target's first 16 bytes become `ldr x16, #8; br x16; .quad replacement`.
//! The instructions they replaced are copied to a trampoline (PC-relative ones
//! rewritten to absolute loads), followed by a jump back to target+16; calling
//! the trampoline runs the original function.

#![allow(unsafe_op_in_unsafe_fn)]

use std::ptr;

use crate::arm64;

const PATCH: usize = 16;
const LDR_X16_8: u32 = 0x5800_0050; // ldr x16, #8
const BR_X16: u32 = 0xd61f_0200;
const BLR_X16: u32 = 0xd63f_0200;
const B_12: u32 = 0x1400_0003; // b #12 (over an 8-byte literal)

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

/// The trampoline code for the first 4 instructions of `target` (at address `pc`).
pub fn relocate(code: &[u32; 4], pc: u64) -> Result<Vec<u32>, String> {
    let mut out = Vec::new();
    let lit = |out: &mut Vec<u32>, ldr_reg: u32, value: u64| {
        out.extend([0x5800_0040 | ldr_reg, B_12, value as u32, (value >> 32) as u32]); // ldr xR, #8; b #12; .quad value
    };
    for (i, &insn) in code.iter().enumerate() {
        let at = pc + i as u64 * 4;
        if let Some((rd, page)) = arm64::adrp(insn) {
            lit(&mut out, rd as u32, ((at & !0xfff) as i64 + page) as u64);
        } else if let Some((rd, off)) = arm64::adr(insn) {
            lit(&mut out, rd as u32, (at as i64 + off) as u64);
        } else if let Some((link, off)) = arm64::branch(insn) {
            lit(&mut out, 16, (at as i64 + off) as u64);
            out.push(if link { BLR_X16 } else { BR_X16 });
            if !link { return Ok(out); } // an unconditional branch ends the copied code
        } else if let Some((rt, wide, off)) = arm64::ldr_literal(insn) {
            lit(&mut out, rt as u32, (at as i64 + off) as u64);
            // ldr xt/wt, [xt]
            out.push(if wide { 0xf940_0000 } else { 0xb940_0000 } | (rt as u32) << 5 | rt as u32);
        } else if arm64::other_pc_relative(insn) {
            return Err(format!("can't move instruction {insn:#010x} at +{}", i * 4));
        } else if insn == 0xd65f_03c0 && i < 3 {
            return Err("function is shorter than the 16-byte patch".into()); // ret
        } else {
            out.push(insn);
        }
    }
    lit(&mut out, 16, pc + PATCH as u64);
    out.push(BR_X16);
    Ok(out)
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
unsafe fn write_code(addr: usize, bytes: &[u8]) -> Result<(), String> {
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
