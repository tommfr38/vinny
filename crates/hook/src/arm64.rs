//! The few arm64 instructions the locator and the hook engine need to understand.

/// `adrp xd, label`: (register, page offset in bytes).
pub fn adrp(insn: u32) -> Option<(u8, i64)> {
    if insn & 0x9f00_0000 != 0x9000_0000 { return None; }
    let immlo = ((insn >> 29) & 3) as i64;
    let immhi = ((insn >> 5) & 0x7ffff) as i64;
    let imm = sign((immhi << 2) | immlo, 21) << 12;
    Some(((insn & 31) as u8, imm))
}

/// `adr xd, label`: (register, byte offset).
pub fn adr(insn: u32) -> Option<(u8, i64)> {
    if insn & 0x9f00_0000 != 0x1000_0000 { return None; }
    let immlo = ((insn >> 29) & 3) as i64;
    let immhi = ((insn >> 5) & 0x7ffff) as i64;
    Some(((insn & 31) as u8, sign((immhi << 2) | immlo, 21)))
}

/// `add xd, xn, #imm` (64-bit, optionally shifted by 12): (rd, rn, imm).
pub fn add_imm(insn: u32) -> Option<(u8, u8, u64)> {
    if insn & 0xff80_0000 != 0x9100_0000 { return None; }
    let sh = (insn >> 22) & 1;
    let imm = ((insn >> 10) & 0xfff) as u64;
    Some(((insn & 31) as u8, ((insn >> 5) & 31) as u8, if sh == 1 { imm << 12 } else { imm }))
}

/// `b`/`bl label`: (is_bl, byte offset).
pub fn branch(insn: u32) -> Option<(bool, i64)> {
    match insn & 0xfc00_0000 {
        0x1400_0000 => Some((false, sign((insn & 0x03ff_ffff) as i64, 26) << 2)),
        0x9400_0000 => Some((true, sign((insn & 0x03ff_ffff) as i64, 26) << 2)),
        _ => None,
    }
}

/// `ldr xt/wt, label` (literal, GPR): (rt, is_64bit, byte offset).
pub fn ldr_literal(insn: u32) -> Option<(u8, bool, i64)> {
    match insn & 0xbf00_0000 {
        0x1800_0000 => Some(((insn & 31) as u8, insn & 0x4000_0000 != 0, sign(((insn >> 5) & 0x7ffff) as i64, 19) << 2)),
        _ => None,
    }
}

/// Anything PC-relative the relocator doesn't handle (conditional branches, cbz, tbz, prfm/SIMD literals).
pub fn other_pc_relative(insn: u32) -> bool {
    insn & 0xff00_0010 == 0x5400_0000 // b.cond
        || insn & 0x7e00_0000 == 0x3400_0000 // cbz/cbnz
        || insn & 0x7e00_0000 == 0x3600_0000 // tbz/tbnz
        || insn & 0x3b00_0000 == 0x1800_0000 && ldr_literal(insn).is_none() // other literal loads
}

fn sign(v: i64, bits: u32) -> i64 { let s = 64 - bits; (v << s) >> s }

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decodes() {
        // adrp x8, #0x1000 ; add x8, x8, #0x123 ; bl #-8 ; ldr x0, #16 ; b.eq #8
        assert_eq!(adrp(0xb000_0008), Some((8, 0x1000)));
        assert_eq!(add_imm(0x9104_8d08), Some((8, 8, 0x123)));
        assert_eq!(branch(0x97ff_fffe), Some((true, -8)));
        assert_eq!(ldr_literal(0x5800_0080), Some((0, true, 16)));
        assert!(other_pc_relative(0x5400_0040));
        assert!(!other_pc_relative(0xa9bf_7bfd), "stp x29, x30, [sp, #-16]!");
    }
}
