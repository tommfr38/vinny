//! Moving a function's first instructions into a trampoline (platform-independent).

use crate::arm64;

pub const PATCH: usize = 16;
pub const BR_X16: u32 = 0xd61f_0200;
pub const BLR_X16: u32 = 0xd63f_0200;
pub const B_12: u32 = 0x1400_0003; // b #12 (over an 8-byte literal)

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

