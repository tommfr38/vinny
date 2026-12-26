//! Moving a function's first instructions into a trampoline (platform-independent).

use crate::arm64;

pub const PATCH: usize = 16;
pub const LDR_X16_8: u32 = 0x5800_0050; // ldr x16, #8
pub const BR_X16: u32 = 0xd61f_0200;
pub const BLR_X16: u32 = 0xd63f_0200;
pub const B_12: u32 = 0x1400_0003; // b #12 (over an 8-byte literal)

/// The trampoline code for the first 4 instructions of `target` (at address `pc`).
pub fn relocate(code: &[u32; 4], pc: u64) -> Result<Vec<u32>, String> {
    // Already hooked by Vinny: go on to that hook. A copy of its patch would load
    // whatever stands behind the function's start by then, which is the new hook itself.
    if code[..2] == [LDR_X16_8, BR_X16] { return Ok(code.to_vec()); }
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
        } else if let Some((target, rewrite)) = conditional(insn, at) {
            // A conditional branch: keep the condition, aim it at a jump to the real target.
            if (pc..pc + PATCH as u64).contains(&target) { return Err(format!("branch at +{} jumps into the patched bytes", i * 4)); }
            out.push(rewrite(8)); // taken: to the stub below
            out.push(0x1400_0006); // not taken: b over the 5-word stub
            lit(&mut out, 16, target);
            out.push(BR_X16);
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


/// b.cond, cbz/cbnz, tbz/tbnz: the absolute target, and a way to re-encode the
/// same instruction with a new byte offset.
pub fn conditional(insn: u32, at: u64) -> Option<(u64, Box<dyn Fn(i64) -> u32>)> {
    let sext = |v: u32, bits: u32| ((v << (32 - bits)) as i32 >> (32 - bits)) as i64;
    if insn & 0xff00_0010 == 0x5400_0000 || insn & 0x7e00_0000 == 0x3400_0000 {
        // b.cond / cbz / cbnz: imm19 at bits 5..24
        let off = sext((insn >> 5) & 0x7ffff, 19) * 4;
        return Some(((at as i64 + off) as u64, Box::new(move |o: i64| insn & !(0x7ffff << 5) | (((o / 4) as u32 & 0x7ffff) << 5))));
    }
    if insn & 0x7e00_0000 == 0x3600_0000 {
        // tbz / tbnz: imm14 at bits 5..19
        let off = sext((insn >> 5) & 0x3fff, 14) * 4;
        return Some(((at as i64 + off) as u64, Box::new(move |o: i64| insn & !(0x3fff << 5) | (((o / 4) as u32 & 0x3fff) << 5))));
    }
    None
}

#[cfg(test)]
mod cond_tests {
    use super::*;
    #[test]
    fn conditional_branches_are_moved() {
        // b.eq +0x14 at 0x1000+12 (the case Phoenix needs: 0x540000a0)
        let code = [0xd503201f, 0xd503201f, 0xd503201f, 0x540000a0];
        let out = relocate(&code, 0x1000).unwrap();
        assert_eq!(out[3], 0x54000040, "b.eq now jumps 8 bytes ahead");
        assert_eq!(out[4], 0x14000006);
        let target = out[7] as u64 | (out[8] as u64) << 32;
        assert_eq!(target, 0x1000 + 12 + 0x14);
        // cbz x0 and tbnz w1,#3 round-trip their targets.
        for insn in [0xb4000100u32, 0x37180081] {
            let (t, re) = conditional(insn, 0x2000).unwrap();
            let (t2, _) = conditional(re((t - 0x2000) as i64), 0x2000).unwrap();
            assert_eq!(t, t2);
        }
    }
}
