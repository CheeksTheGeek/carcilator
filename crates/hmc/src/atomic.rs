// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Atomic request execution (HMC 2.1 "Atomic Request Commands", Tables 24 .. 96). The memory operand is the 16-byte block at ADRS[33:4]; for the 8-byte operations ADRS[3]
//! selects the low or the high 8-byte half (Table 26). The payload is the 16 data bytes of the request. Choices where the text leaves room are recorded in `history.md`:
//! the immediates of the add operations are sign-extended (two's complement signed integers), the atomic flag of the add family is the carry out of the most significant
//! bit ("If the result exceeds 2^64-1 the carry-out ... is dropped ... overflow occurs").

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Outcome {
    /// the new 16-byte block
    pub block: [u8; 16],
    /// the response data (16 bytes; the valid part depends on the command), empty when no data is returned
    pub resp: Vec<u8>,
    pub af: bool,
    /// does the operation write the block back
    pub writes: bool,
}

fn u64_at(b: &[u8], o: usize) -> u64 {
    u64::from_le_bytes(b[o..o + 8].try_into().unwrap())
}

fn u128_at(b: &[u8]) -> u128 {
    u128::from_le_bytes(b[..16].try_into().unwrap())
}

/// Execute command `name` (an atomic of `cmd::CMDS`) on `mem` with the request payload `pay` (16 bytes) and the request address `adrs`.
pub fn execute(name: &str, mem: [u8; 16], pay: &[u8], adrs: u64) -> Outcome {
    // INC8 has no payload; every other atomic carries one FLIT
    let mut padded = [0u8; 16];
    let n = pay.len().min(16);
    padded[..n].copy_from_slice(&pay[..n]);
    let pay = &padded[..];
    let half = if adrs & 8 != 0 { 8 } else { 0 };
    let m128 = u128::from_le_bytes(mem);
    let p128 = u128_at(pay);
    let mut out = Outcome { block: mem, resp: vec![], af: false, writes: true };
    let ret_orig16 = |o: &mut Outcome| o.resp = mem.to_vec();
    let set64 = |blk: &mut [u8; 16], o: usize, v: u64| blk[o..o + 8].copy_from_slice(&v.to_le_bytes());
    match name.trim_start_matches("P_") {
        "2ADD8" | "2ADDS8R" => {
            let ret = name == "2ADDS8R";
            let mut af = false;
            for k in 0..2 {
                let o = 8 * k;
                let imm: u64 = if ret { u64_at(pay, o) } else { (u32::from_le_bytes(pay[8 * k..8 * k + 4].try_into().unwrap()) as i32) as i64 as u64 };
                let (r, c) = u64_at(&mem, o).overflowing_add(imm);
                af |= c;
                set64(&mut out.block, o, r);
            }
            out.af = ret && af;
            if ret {
                ret_orig16(&mut out);
            }
        }
        "ADD16" | "ADDS16R" => {
            let ret = name == "ADDS16R";
            let imm: u128 = if ret { p128 } else { (u64_at(pay, 0) as i64) as i128 as u128 };
            let (r, c) = m128.overflowing_add(imm);
            out.block = r.to_le_bytes();
            out.af = ret && c;
            if ret {
                ret_orig16(&mut out);
            }
        }
        "INC8" => {
            let (r, c) = u64_at(&mem, half).overflowing_add(1);
            set64(&mut out.block, half, r);
            out.af = !name.starts_with("P_") && c;
        }
        "BWR" | "BWR8R" => {
            let wd = u64_at(pay, 0);
            let mask = u64_at(pay, 8);
            let old = u64_at(&mem, half);
            let new = (old & mask) | (wd & !mask);
            set64(&mut out.block, half, new);
            if name == "BWR8R" {
                out.af = new != old;
                let mut r = vec![0u8; 16];
                r[..8].copy_from_slice(&old.to_le_bytes());
                out.resp = r;
            }
        }
        "SWAP16" => {
            out.block = pay[..16].try_into().unwrap();
            ret_orig16(&mut out);
        }
        "XOR16" | "OR16" | "NOR16" | "AND16" | "NAND16" => {
            let r = match name {
                "XOR16" => m128 ^ p128,
                "OR16" => m128 | p128,
                "NOR16" => !(m128 | p128),
                "AND16" => m128 & p128,
                _ => !(m128 & p128),
            };
            out.block = r.to_le_bytes();
            out.af = r != m128;
            ret_orig16(&mut out);
        }
        "CASGT8" | "CASLT8" => {
            let imm = u64_at(pay, 0);
            let old = u64_at(&mem, half);
            let hit = if name == "CASGT8" { imm > old } else { imm < old };
            if hit {
                set64(&mut out.block, half, imm);
            }
            out.writes = hit;
            out.af = hit;
            let mut r = vec![0u8; 16];
            r[..8].copy_from_slice(&old.to_le_bytes());
            out.resp = r;
        }
        "CASGT16" | "CASLT16" => {
            let hit = if name == "CASGT16" { p128 > m128 } else { p128 < m128 };
            if hit {
                out.block = p128.to_le_bytes();
            }
            out.writes = hit;
            out.af = hit;
            ret_orig16(&mut out);
        }
        "CASEQ8" => {
            // Table 91: bytes 15:8 are the compare field, bytes 7:0 the immediate operand
            let (imm, cmp) = (u64_at(pay, 0), u64_at(pay, 8));
            let old = u64_at(&mem, half);
            let hit = cmp == old;
            if hit {
                set64(&mut out.block, half, imm);
            }
            out.writes = hit;
            out.af = hit;
            let mut r = vec![0u8; 16];
            r[..8].copy_from_slice(&old.to_le_bytes());
            out.resp = r;
        }
        "CASZERO16" => {
            let hit = m128 == 0;
            if hit {
                out.block = p128.to_le_bytes();
            }
            out.writes = hit;
            out.af = hit;
            ret_orig16(&mut out);
        }
        "EQ8" => {
            out.writes = false;
            out.af = u64_at(pay, 0) == u64_at(&mem, half);
        }
        "EQ16" => {
            out.writes = false;
            out.af = p128 == m128;
        }
        other => panic!("not an atomic: {other}"),
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn blk(lo: u64, hi: u64) -> [u8; 16] {
        let mut b = [0u8; 16];
        b[..8].copy_from_slice(&lo.to_le_bytes());
        b[8..].copy_from_slice(&hi.to_le_bytes());
        b
    }

    #[test]
    fn dual_add_uses_signed_32_bit_immediates() {
        let mut pay = [0u8; 16];
        pay[..4].copy_from_slice(&(-3i32).to_le_bytes());
        pay[8..12].copy_from_slice(&5i32.to_le_bytes());
        let o = execute("2ADD8", blk(10, 100), &pay, 0);
        assert_eq!(o.block, blk(7, 105));
        assert!(o.resp.is_empty() && !o.af);
    }

    #[test]
    fn dual_add_and_return_flags_a_carry() {
        let o = execute("2ADDS8R", blk(u64::MAX, 1), &blk(1, 1), 0);
        assert_eq!(o.block, blk(0, 2));
        assert!(o.af);
        assert_eq!(o.resp, blk(u64::MAX, 1).to_vec());
        let o = execute("2ADDS8R", blk(1, 1), &blk(1, 1), 0);
        assert!(!o.af);
    }

    #[test]
    fn single_add16_wraps() {
        let m = u128::MAX.to_le_bytes();
        let o = execute("ADDS16R", m, &blk(2, 0), 0);
        assert_eq!(u128::from_le_bytes(o.block), 1);
        assert!(o.af);
    }

    #[test]
    fn inc8_selects_the_half_by_adrs_bit_3() {
        let o = execute("INC8", blk(5, u64::MAX), &[0; 16], 8);
        assert_eq!(o.block, blk(5, 0));
        assert!(o.af);
        let o = execute("INC8", blk(5, 9), &[0; 16], 0);
        assert_eq!(o.block, blk(6, 9));
        assert!(!o.af);
    }

    #[test]
    fn bit_write_follows_the_spec_example() {
        // data mask 0x00FFFFFFFFFF00FF: bytes 7 and 1 of the write data are written
        let mask = 0x00FF_FFFF_FFFF_00FFu64;
        let wd = 0xAA11_2233_4455_66BBu64;
        let o = execute("BWR8R", blk(0x1111_1111_1111_1111, 0), &blk(wd, mask), 0);
        let want = (0x1111_1111_1111_1111u64 & mask) | (wd & !mask);
        assert_eq!(u64::from_le_bytes(o.block[..8].try_into().unwrap()), want);
        assert_eq!(want, 0xAA11_1111_1111_6611);
        assert!(o.af);
        let o = execute("BWR8R", blk(0x1111, 0), &blk(0, u64::MAX), 0);
        assert!(!o.af, "all-ones mask rewrites the original value");
    }

    #[test]
    fn boolean_operations_return_the_original() {
        let m = blk(0xF0F0, 0x0F0F);
        for (n, f) in [("XOR16", (|a: u128, b: u128| a ^ b) as fn(u128, u128) -> u128), ("OR16", |a, b| a | b), ("NOR16", |a, b| !(a | b)), ("AND16", |a, b| a & b), ("NAND16", |a, b| !(a & b))] {
            let p = blk(0x00FF, 0xFF00);
            let o = execute(n, m, &p, 0);
            assert_eq!(u128::from_le_bytes(o.block), f(u128::from_le_bytes(m), u128::from_le_bytes(p)), "{n}");
            assert_eq!(o.resp, m.to_vec());
        }
        // AND with 0 is "read and clear": the flag shows a change only when the memory was not zero
        let o = execute("AND16", m, &[0; 16], 0);
        assert!(o.af && o.block == [0; 16]);
        assert!(!execute("AND16", [0; 16], &[0; 16], 0).af);
    }

    #[test]
    fn compare_and_swap_family() {
        let o = execute("CASGT8", blk(5, 0), &blk(9, 0), 0);
        assert!(o.af && o.block == blk(9, 0) && o.resp[..8] == 5u64.to_le_bytes());
        let o = execute("CASGT8", blk(9, 0), &blk(5, 0), 0);
        assert!(!o.af && o.block == blk(9, 0));
        let o = execute("CASLT8", blk(9, 0), &blk(5, 0), 0);
        assert!(o.af && o.block == blk(5, 0));
        // compare field is bytes 15:8, immediate bytes 7:0
        let o = execute("CASEQ8", blk(7, 0), &blk(99, 7), 0);
        assert!(o.af && o.block == blk(99, 0));
        let o = execute("CASEQ8", blk(8, 0), &blk(99, 7), 0);
        assert!(!o.af && o.block == blk(8, 0));
        let o = execute("CASZERO16", [0; 16], &blk(1, 2), 0);
        assert!(o.af && o.block == blk(1, 2));
        let o = execute("EQ16", blk(1, 2), &blk(1, 2), 0);
        assert!(o.af && !o.writes);
        let o = execute("EQ8", blk(1, 2), &blk(2, 0), 8);
        assert!(o.af, "ADRS[3] selects the high half");
        let o = execute("SWAP16", blk(1, 2), &blk(3, 4), 0);
        assert!(!o.af && o.block == blk(3, 4) && o.resp == blk(1, 2).to_vec());
    }
}
