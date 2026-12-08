// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Tests that kill the region-mode mutation survivors of addr.rs, crc.rs, mem.rs, atomic.rs and cube.rs (lane hmcsurvD).
//! addr.rs: the whole of HMC 2.1 Tables 10 and 11 (every request address bit of every block size and both densities, transcribed from the spec text), the 34-bit ADRS field,
//!   the density, the user-defined map and the wrap of a request inside its maximum block ("Memory Addressing").
//! crc.rs: the Koopman CRC-32K from the polynomial exponents of "Packet Integrity", by independent GF(2) long division.
//! mem.rs: MODE register numbers / reset values / field writes ("Mode Read / Write", Table 97; the numbers are defined here).
//! atomic.rs: known answers of the atomic command tables (Tables 24 .. 96).
//! cube.rs: Address Configuration register encoding, response timing (`latency + vault % 4`, defined here), ERRSTAT of atomic / MODE responses, length checks, link retry registers.
use hmc::addr::{ADRS_BITS, Density, Map, MaxBlock};
use hmc::atomic::execute;
use hmc::cmd::{self, errstat};
use hmc::crc::{POLY, crc32k};
use hmc::cube::{Cube, CubeCfg};
use hmc::link::{Ev, LinkCfg, LinkEnd};
use hmc::mem::{self, Mem, REG_ADDR_CFG, REG_CUBE_ID, REG_LINK_RETRY, REG_SCRATCH, REG_STATUS, Regs};
use hmc::pkt::{Packet, Rev};

// ======================================================================== addr.rs
/// HMC 2.1 Table 10 (4 GB) and Table 11 (8 GB), request address bit 33 down to bit 0, one column per maximum block size. I = Ignored, Dn = DRAM[n] (also Byte[7:4] = DRAM[3:0]),
/// Bn = Bank[n], Vn = Vault[n], Y = Byte[3:0] = ignored. Generated from the spec text extract by a script, not typed.
const TABLES: [(Density, MaxBlock, &str); 8] = [
    (Density::G4, MaxBlock::B32, "I I D19 D18 D17 D16 D15 D14 D13 D12 D11 D10 D9 D8 D7 D6 D5 D4 D3 D2 D1 B2 B1 B0 V4 V3 V2 V1 V0 D0 Y Y Y Y"),
    (Density::G4, MaxBlock::B64, "I I D19 D18 D17 D16 D15 D14 D13 D12 D11 D10 D9 D8 D7 D6 D5 D4 D3 D2 B2 B1 B0 V4 V3 V2 V1 V0 D1 D0 Y Y Y Y"),
    (Density::G4, MaxBlock::B128, "I I D19 D18 D17 D16 D15 D14 D13 D12 D11 D10 D9 D8 D7 D6 D5 D4 D3 B2 B1 B0 V4 V3 V2 V1 V0 D2 D1 D0 Y Y Y Y"),
    (Density::G4, MaxBlock::B256, "I I D19 D18 D17 D16 D15 D14 D13 D12 D11 D10 D9 D8 D7 D6 D5 D4 B2 B1 B0 V4 V3 V2 V1 V0 D3 D2 D1 D0 Y Y Y Y"),
    (Density::G8, MaxBlock::B32, "I D19 D18 D17 D16 D15 D14 D13 D12 D11 D10 D9 D8 D7 D6 D5 D4 D3 D2 D1 B3 B2 B1 B0 V4 V3 V2 V1 V0 D0 Y Y Y Y"),
    (Density::G8, MaxBlock::B64, "I D19 D18 D17 D16 D15 D14 D13 D12 D11 D10 D9 D8 D7 D6 D5 D4 D3 D2 B3 B2 B1 B0 V4 V3 V2 V1 V0 D1 D0 Y Y Y Y"),
    (Density::G8, MaxBlock::B128, "I D19 D18 D17 D16 D15 D14 D13 D12 D11 D10 D9 D8 D7 D6 D5 D4 D3 B3 B2 B1 B0 V4 V3 V2 V1 V0 D2 D1 D0 Y Y Y Y"),
    (Density::G8, MaxBlock::B256, "I D19 D18 D17 D16 D15 D14 D13 D12 D11 D10 D9 D8 D7 D6 D5 D4 B3 B2 B1 B0 V4 V3 V2 V1 V0 D3 D2 D1 D0 Y Y Y Y"),
];

#[test]
fn addr_every_request_address_bit_of_tables_10_and_11() {
    for (density, block, col) in TABLES {
        let toks: Vec<&str> = col.split(' ').collect();
        assert_eq!(toks.len(), 34, "one entry per request address bit 33..0");
        let m = Map::new(density, block);
        for (i, t) in toks.iter().enumerate() {
            let bit = 33 - i as u32;
            let d = m.decode(1u64 << bit);
            let (v, b, dr) = if *t == "I" || *t == "Y" {
                (0, 0, 0)
            } else {
                let n: u32 = t[1..].parse().unwrap();
                match &t[..1] {
                    "V" => (1u8 << n, 0u8, 0u32),
                    "B" => (0, 1u8 << n, 0),
                    _ => (0, 0, 1u32 << n),
                }
            };
            assert_eq!((d.vault, d.bank, d.dram), (v, b, dr), "{density:?} {block:?} ADRS[{bit}] = {t}");
            let byte = if bit < block.bytes().trailing_zeros() { 1u16 << bit } else { 0 };
            assert_eq!(d.byte, byte, "{density:?} {block:?} byte offset of ADRS[{bit}]");
        }
        // all ones: every field full (the ignored bits change nothing)
        let d = m.decode((1u64 << 34) - 1);
        assert_eq!((d.vault, d.bank, d.dram, d.byte), (31, (1u8 << density.bank_bits()) - 1, 0xFFFFF, (block.bytes() - 1) as u16));
        assert_eq!(d.quadrant(), 3);
        // bits above ADRS[33] do not exist
        assert_eq!(m.decode(1u64 << 34), m.decode(0));
        assert_eq!(m.decode(1u64 << 35), m.decode(0));
    }
}

#[test]
fn addr_density_sizes_and_range() {
    // "4GB" / "8GB" parts, Tables 10 / 11; the ADRS field of Table 12 is 34 bits
    assert_eq!(Density::G4.bytes(), 4 * 1024 * 1024 * 1024);
    assert_eq!(Density::G8.bytes(), 8 * 1024 * 1024 * 1024);
    assert_eq!((Density::G4.bank_bits(), Density::G8.bank_bits()), (3, 4));
    assert_eq!(ADRS_BITS, 34);
    let g4 = Map::new(Density::G4, MaxBlock::B64);
    let g8 = Map::new(Density::G8, MaxBlock::B64);
    assert!(g4.in_range(0) && g4.in_range((4u64 << 30) - 1) && !g4.in_range(4u64 << 30) && !g4.in_range((4u64 << 30) + 1));
    assert!(g8.in_range((8u64 << 30) - 1) && !g8.in_range(8u64 << 30));
    assert_eq!([32, 64, 128, 256], [MaxBlock::B32.bytes(), MaxBlock::B64.bytes(), MaxBlock::B128.bytes(), MaxBlock::B256.bytes()]);
    assert_eq!([5, 6, 7, 8], [MaxBlock::B32.vault_lsb(), MaxBlock::B64.vault_lsb(), MaxBlock::B128.vault_lsb(), MaxBlock::B256.vault_lsb()]);
}

#[test]
fn addr_byte_offset_and_low_bits() {
    // the byte offset is ADRS[block_bits-1:0]; ADRS[0] is a byte bit like the others
    let m = Map::new(Density::G4, MaxBlock::B64);
    assert_eq!(m.decode(0x3F).byte, 0x3F);
    assert_eq!(m.decode(0x7F).byte, 0x3F);
    assert_eq!(m.decode(1).byte, 1);
    assert_eq!(m.decode(0x40).byte, 0);
    assert_eq!(Map::new(Density::G8, MaxBlock::B256).decode(0x1FF).byte, 0xFF);
    assert_eq!(Map::new(Density::G4, MaxBlock::B32).decode(0x7F).byte, 0x1F);
}

#[test]
fn addr_user_map_fields() {
    // "Address Mapping Mode Register": user-defined 5-bit LSB positions of the vault and bank fields
    let u = |v, b| Map { density: Density::G4, block: MaxBlock::B64, user: Some((v, b)) };
    // vault at the top of the field: ADRS[33] is vault bit 3, ADRS[34] does not exist
    let m = u(30, 0);
    assert_eq!(m.decode(1u64 << 33).vault, 8);
    assert_eq!(m.decode(1u64 << 34).vault, 0);
    assert_eq!(m.decode(1u64 << 30).vault, 1);
    // bank field exactly 3 bits wide for 4 GB (4 for 8 GB): the bit above it belongs to the DRAM address
    let m = u(20, 28);
    let d = m.decode(1u64 << 31);
    assert_eq!((d.bank, d.dram), (0, 1 << 19));
    assert_eq!(m.decode(7u64 << 28).bank, 7);
    // the bit just above the vault field (vl + 5) is DRAM[16]: 4..19 are DRAM[0..15], vault 20..24, then 25
    assert_eq!(m.decode(1u64 << 25).dram, 1 << 16);
    assert_eq!(m.decode(1u64 << 24).vault, 16);
    assert_eq!(m.decode(1u64 << 24).dram, 0);
    // bank bit 3 exists for 8 GB only
    let m8 = Map { density: Density::G8, block: MaxBlock::B64, user: Some((20, 28)) };
    assert_eq!(m8.decode(1u64 << 31).bank, 8);
    assert_eq!(m8.decode(1u64 << 31).dram, 0);
    // vault 20..24, bank 28..30: bits 31..33 are DRAM[19] and two bits beyond the 20-bit DRAM address
    assert_eq!(u(20, 28).decode(3u64 << 32).dram, 0);
}

#[test]
fn addr_blocks_wrap_inside_the_maximum_block() {
    let m = Map::new(Density::G4, MaxBlock::B64);
    // the low four bits never matter: a block address is a 16-byte block address
    assert_eq!(m.blocks(0x1001, 16), vec![0x1000]);
    assert_eq!(m.blocks(0x100F, 16), vec![0x1000]);
    assert_eq!(m.blocks(0x101F, 16), vec![0x1010]);
    assert_eq!(m.blocks(0x1010, 16), vec![0x1010]);
    assert_eq!(m.blocks(0x1030, 32), vec![0x1030, 0x1000]);
    assert_eq!(m.blocks(0x1000, 64), vec![0x1000, 0x1010, 0x1020, 0x1030]);
    let m = Map::new(Density::G4, MaxBlock::B256);
    assert_eq!(m.blocks(0x10F0, 48), vec![0x10F0, 0x1000, 0x1010]);
    assert_eq!(m.blocks(0x1000, 256).len(), 16);
    let m = Map::new(Density::G8, MaxBlock::B32);
    assert_eq!(m.blocks(0x11, 48), vec![0x10, 0x00, 0x10]);
    assert_eq!(m.blocks(0x3_0000_0030, 16), vec![0x3_0000_0030]);
}

// ======================================================================== crc.rs
/// The polynomial of "Packet Integrity": x^32+x^30+x^29+x^28+x^26+x^20+x^19+x^17+x^16+x^15+x^11+x^10+x^7+x^6+x^4+x^2+x+1.
const EXPONENTS: [u32; 18] = [32, 30, 29, 28, 26, 20, 19, 17, 16, 15, 11, 10, 7, 6, 4, 2, 1, 0];

/// Independent definition: the packet is a polynomial over GF(2) whose highest coefficient is the first bit sent (each byte least significant bit first); the CRC is
/// M(x) * x^32 mod P(x). Long division on a bit vector, no shift register.
fn crc_by_division(bytes: &[u8]) -> u32 {
    let mut bits: Vec<bool> = Vec::new();
    for &b in bytes {
        for k in 0..8 {
            bits.push((b >> k) & 1 == 1);
        }
    }
    bits.extend([false; 32]);
    let mut p = [false; 33];
    for e in EXPONENTS {
        p[e as usize] = true;
    }
    for i in 0..bits.len() - 32 {
        if bits[i] {
            for j in 0..33 {
                bits[i + j] ^= p[32 - j];
            }
        }
    }
    let mut r = 0u32;
    for j in 0..32 {
        r |= (bits[bits.len() - 32 + j] as u32) << (31 - j);
    }
    r
}

#[test]
fn crc_polynomial_and_known_answers_from_the_spec_exponents() {
    let mut poly = 0u32;
    for e in EXPONENTS {
        if e < 32 {
            poly |= 1 << e;
        }
    }
    assert_eq!(POLY, poly);
    // every single-byte message: all 256 entries of the table
    for b in 0..=255u8 {
        assert_eq!(crc32k(&[b]), crc_by_division(&[b]), "byte {b:#x}");
    }
    // a pseudo-random packet of 17 FLITs and its prefixes
    let mut x = 0x2545_F491u32;
    let mut v = Vec::new();
    for _ in 0..272 {
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        v.push(x as u8);
    }
    for n in [2usize, 3, 16, 31, 32, 33, 128, 272] {
        assert_eq!(crc32k(&v[..n]), crc_by_division(&v[..n]), "{n} bytes");
    }
    assert_eq!(crc32k(&[]), 0);
    assert_eq!(crc32k(&[0u8; 32]), 0, "NULL FLITs have a zero CRC");
    assert_ne!(crc32k(&[1]), 0);
}

// ======================================================================== mem.rs
#[test]
fn mem_register_numbers_reset_values_and_reads() {
    // register numbers are defined here (the Register Addendum is not on disk): 1 cube id, 2 scratch, 3 address configuration, 4 link retry, 5 status
    assert_eq!([REG_CUBE_ID, REG_SCRATCH, REG_ADDR_CFG, REG_LINK_RETRY, REG_STATUS], [1, 2, 3, 4, 5]);
    for r in 0..8u32 {
        assert_eq!(Regs::exists(r), (1..=5).contains(&r), "register {r}");
    }
    let mut r = Regs::new(7);
    assert_eq!(r.read(1), 7);
    assert_eq!(r.read(2), 0);
    // "Because the MAX block size is defaulted to 64 bytes": addr_cfg 1; IRTRY packets to send 6, to receive 3
    assert_eq!(r.read(3), 1);
    assert_eq!(r.read(4), 6 | (3 << 8));
    assert_eq!(r.read(5), 0);
    assert_eq!((r.scratch, r.addr_cfg, r.link_retry, r.cube_id), (0, 1, 0x306, 7));
    // each register is written by its own number
    r.write(2, 0, 32, 0xA);
    r.write(3, 0, 32, 0xB);
    r.write(4, 0, 32, 0xC);
    r.write(5, 0, 32, 0xD);
    r.write(1, 0, 32, 0xE);
    assert_eq!((r.read(1), r.read(2), r.read(3), r.read(4), r.read(5)), (7, 0xA, 0xB, 0xC, 0));
    assert_eq!(r.read(0), 0);
    assert_eq!(r.read(6), 0);
}

#[test]
fn mem_register_write_field_edges() {
    let mut r = Regs::new(1);
    // a 31-bit field leaves bit 31 alone, a 32-bit field is the whole register
    r.write(REG_SCRATCH, 0, 32, 0);
    r.write(REG_SCRATCH, 0, 31, 0xFFFF_FFFF);
    assert_eq!(r.read(REG_SCRATCH), 0x7FFF_FFFF);
    r.write(REG_SCRATCH, 0, 32, 0xFFFF_FFFF);
    assert_eq!(r.read(REG_SCRATCH), 0xFFFF_FFFF);
    r.write(REG_SCRATCH, 0, 32, 0);
    r.write(REG_SCRATCH, 31, 1, 0xFFFF_FFFF);
    assert_eq!(r.read(REG_SCRATCH), 0x8000_0000);
    // a field in the middle (a start beyond bit 31 cannot be encoded: the START field of Table 97 is 5 bits)
    r.write(REG_SCRATCH, 0, 32, 0x1234_5678);
    r.write(REG_SCRATCH, 4, 8, 0xFFFF);
    assert_eq!(r.read(REG_SCRATCH), 0x1234_5FF8);
}

#[test]
fn mem_mode_adrs_fields_table_97() {
    // Table 97: ADRS[21:0] register, [26:22] size (0 = 32 bits), [31:27] start
    assert_eq!(mem::mode_fields(mem::mode_adrs(5, 3, 31)), (5, 3, 31));
    assert_eq!(mem::mode_fields(mem::mode_adrs(5, 3, 32)), (5, 3, 32));
    assert_eq!(mem::mode_fields(1u64 << 22), (0, 0, 1));
    assert_eq!(mem::mode_fields(1u64 << 27), (0, 1, 32));
    assert_eq!(mem::mode_fields((0x3F_FFFF) | (3u64 << 22)), (0x3F_FFFF, 0, 3));
    assert_eq!(mem::mode_adrs(0x7F_FFFF, 0, 0), 0x3F_FFFF);
    assert_eq!(mem::mode_adrs(0, 0, 33), 1 << 22);
    assert_eq!(mem::mode_adrs(0, 32, 0), 0);
}

#[test]
fn mem_blocks_are_sparse_and_poison_is_per_block() {
    let mut m = Mem::default();
    assert_eq!(m.read(0x10), ([0; 16], false));
    m.write(0x2F, [1; 16]);
    assert_eq!(m.read(0x20), ([1; 16], false));
    assert_eq!(m.read(0x30), ([0; 16], false));
    m.poison(0x25);
    assert_eq!(m.read(0x20), ([0; 16], true));
    assert_eq!(m.read(0x30), ([0; 16], false));
}

// ======================================================================== atomic.rs
fn blk(lo: u64, hi: u64) -> [u8; 16] {
    let mut b = [0u8; 16];
    b[..8].copy_from_slice(&lo.to_le_bytes());
    b[8..].copy_from_slice(&hi.to_le_bytes());
    b
}

#[test]
fn atomic_payload_is_one_flit() {
    // SWAP16 (Table 50) stores the 16 payload bytes, every one of them
    let pay: Vec<u8> = (1..=16).collect();
    let o = execute("SWAP16", blk(9, 9), &pay, 0);
    assert_eq!(o.block.to_vec(), pay);
    assert_eq!(o.resp, blk(9, 9).to_vec());
    // a longer payload is cut at one FLIT, a shorter one is zero extended (INC8 has none)
    let long: Vec<u8> = (1..=32).collect();
    assert_eq!(execute("SWAP16", blk(9, 9), &long, 0).block.to_vec(), long[..16].to_vec());
    assert_eq!(execute("SWAP16", blk(9, 9), &[], 0).block, [0u8; 16]);
    let mut short = [0u8; 16];
    short[..3].copy_from_slice(&[0xAA; 3]);
    assert_eq!(execute("SWAP16", blk(9, 9), &[0xAA; 3], 0).block, short);
}

#[test]
fn atomic_8_byte_ops_select_the_half_with_adrs_3() {
    // Table 26: ADRS[3] selects the low (0) or high (1) 8-byte half; no other address bit does
    for (adrs, high) in [(0u64, false), (1, false), (7, false), (0x11, false), (8, true), (9, true), (0xF, true), (0x18, true)] {
        let o = execute("INC8", blk(5, 7), &[], adrs);
        let want = if high { blk(5, 8) } else { blk(6, 7) };
        assert_eq!(o.block, want, "adrs {adrs:#x}");
        assert!(o.resp.is_empty() && o.writes);
    }
    // carry out of the 8-byte counter flags AF, a posted INC8 reports nothing
    let o = execute("INC8", blk(u64::MAX, 1), &[], 0);
    assert_eq!((o.block, o.af), (blk(0, 1), true));
    assert!(!execute("INC8", blk(5, 1), &[], 0).af);
    assert!(!execute("P_INC8", blk(u64::MAX, 1), &[], 0).af);
}

#[test]
fn atomic_single_add16_tables_30_to_36() {
    // ADD16: the immediate is the first 8 payload bytes, sign extended to 128 bits (bytes 8..16 are not part of it)
    let mut pay = [0xEEu8; 16];
    pay[..8].copy_from_slice(&(-3i64).to_le_bytes());
    let o = execute("ADD16", 10u128.to_le_bytes(), &pay, 0);
    assert_eq!(u128::from_le_bytes(o.block), 7);
    assert!(o.resp.is_empty() && !o.af && o.writes);
    // no AF for the plain add even when the sum wraps
    let mut one = [0u8; 16];
    one[0] = 1;
    let o = execute("ADD16", u128::MAX.to_le_bytes(), &one, 0);
    assert_eq!((u128::from_le_bytes(o.block), o.af), (0, false));
    // ADDS16R: 128-bit immediate, the original block is returned, AF = carry out of bit 127
    let imm: Vec<u8> = (0..16).map(|i| 0x10 + i as u8).collect();
    let mem = 0x0102_0304_0506_0708_090A_0B0C_0D0E_0F10u128;
    let o = execute("ADDS16R", mem.to_le_bytes(), &imm, 0);
    assert_eq!(u128::from_le_bytes(o.block), mem.wrapping_add(u128::from_le_bytes(imm.clone().try_into().unwrap())));
    assert_eq!(o.resp, mem.to_le_bytes().to_vec());
    assert!(!o.af, "no carry");
    let mut two = [0u8; 16];
    two[0] = 2;
    let o = execute("ADDS16R", u128::MAX.to_le_bytes(), &two, 0);
    assert_eq!((u128::from_le_bytes(o.block), o.af), (1, true));
    assert_eq!(o.resp, u128::MAX.to_le_bytes().to_vec());
}

#[test]
fn atomic_bit_write_tables_43_to_49() {
    // new = (old & mask) | (data & !mask); data is bytes 7:0, mask bytes 15:8 of the payload
    let (wd, mask, old) = (0xFFFF_0000_FFFF_0000u64, 0x00FF_00FF_00FF_00FFu64, 0x1234_5678_9ABC_DEF0u64);
    let new = (old & mask) | (wd & !mask);
    let pay = blk(wd, mask);
    for (adrs, high) in [(0u64, false), (8, true)] {
        let mem = if high { blk(1, old) } else { blk(old, 1) };
        let want = if high { blk(1, new) } else { blk(new, 1) };
        let o = execute("BWR", mem, &pay, adrs);
        assert_eq!(o.block, want);
        assert!(o.resp.is_empty() && !o.af);
        let o = execute("BWR8R", mem, &pay, adrs);
        assert_eq!(o.block, want);
        // the response carries the original 8 bytes in the low half of the data FLIT, zero above; AF = the value changed
        assert_eq!(o.resp, blk(old, 0).to_vec());
        assert!(o.af);
    }
    let o = execute("BWR8R", blk(old, 0), &blk(old, u64::MAX), 0);
    assert!(!o.af, "nothing changes: mask all ones");
    assert_eq!(o.resp, blk(old, 0).to_vec());
}

#[test]
fn atomic_boolean_ops_table_57_onwards() {
    let (m, p) = (blk(0xF0F0_F0F0_F0F0_F0F0, 0x1234_5678_0000_FFFF), blk(0xFF00_FF00_FF00_FF00, 0x0000_FFFF_FFFF_0000));
    let (a, b) = (u128::from_le_bytes(m), u128::from_le_bytes(p));
    for (name, want) in [("XOR16", a ^ b), ("OR16", a | b), ("NOR16", !(a | b)), ("AND16", a & b), ("NAND16", !(a & b))] {
        let o = execute(name, m, &p, 0);
        assert_eq!(u128::from_le_bytes(o.block), want, "{name}");
        assert_eq!(o.resp, m.to_vec(), "{name} returns the original");
        assert_eq!(o.af, want != a, "{name} AF = block changed");
        assert!(o.writes);
    }
    // AF is clear when the result equals the original
    assert!(!execute("OR16", m, &m, 0).af);
}

#[test]
fn atomic_compare_and_swap_8_tables_67_to_74_and_89_to_92() {
    for (adrs, high) in [(0u64, false), (8, true)] {
        let at = |v: u64| if high { blk(0x77, v) } else { blk(v, 0x77) };
        // CASGT8: swap when the immediate is greater than the memory value (strictly)
        for (imm, old, hit) in [(6u64, 5u64, true), (5, 5, false), (4, 5, false)] {
            let o = execute("CASGT8", at(old), &blk(imm, 0), adrs);
            assert_eq!((o.writes, o.af), (hit, hit), "CASGT8 {imm} {old}");
            assert_eq!(o.block, if hit { at(imm) } else { at(old) });
            assert_eq!(o.resp, blk(old, 0).to_vec(), "original 8 bytes in the low half, zeros above");
        }
        for (imm, old, hit) in [(4u64, 5u64, true), (5, 5, false), (6, 5, false)] {
            let o = execute("CASLT8", at(old), &blk(imm, 0), adrs);
            assert_eq!((o.writes, o.af), (hit, hit), "CASLT8 {imm} {old}");
            assert_eq!(o.block, if hit { at(imm) } else { at(old) });
            assert_eq!(o.resp, blk(old, 0).to_vec());
        }
        // CASEQ8 (Table 91): bytes 15:8 compare, bytes 7:0 the new value
        for (cmp, hit) in [(5u64, true), (6, false), (4, false)] {
            let o = execute("CASEQ8", at(5), &blk(0x99, cmp), adrs);
            assert_eq!((o.writes, o.af), (hit, hit), "CASEQ8 cmp {cmp}");
            assert_eq!(o.block, if hit { at(0x99) } else { at(5) });
            assert_eq!(o.resp, blk(5, 0).to_vec());
        }
        // EQ8: no write, AF = equal
        let o = execute("EQ8", at(5), &blk(5, 0), adrs);
        assert_eq!((o.writes, o.af, o.block, o.resp.len()), (false, true, at(5), 0));
        assert!(!execute("EQ8", at(5), &blk(6, 0), adrs).af);
    }
}

#[test]
fn atomic_compare_and_swap_16_tables_78_to_96() {
    let big = |h: u64, l: u64| (((h as u128) << 64) | l as u128).to_le_bytes();
    // CASGT16 / CASLT16 compare all 128 bits: the high word decides first
    let cases = [(big(2, 0), big(1, u64::MAX), true, false), (big(1, 5), big(1, 5), false, false), (big(1, 4), big(1, 5), false, true), (big(0, u64::MAX), big(1, 0), false, true)];
    for (imm, old, gt, lt) in cases {
        let o = execute("CASGT16", old, &imm, 0);
        assert_eq!((o.writes, o.af), (gt, gt));
        assert_eq!(o.block, if gt { imm } else { old });
        assert_eq!(o.resp, old.to_vec());
        let o = execute("CASLT16", old, &imm, 0);
        assert_eq!((o.writes, o.af), (lt, lt));
        assert_eq!(o.block, if lt { imm } else { old });
        assert_eq!(o.resp, old.to_vec());
    }
    // CASZERO16: swap only when the 128-bit block is zero
    let o = execute("CASZERO16", [0; 16], &big(3, 4), 0);
    assert_eq!((o.writes, o.af, o.block), (true, true, big(3, 4)));
    assert_eq!(o.resp, vec![0u8; 16]);
    for z in [big(0, 1), big(1, 0)] {
        let o = execute("CASZERO16", z, &big(3, 4), 0);
        assert_eq!((o.writes, o.af, o.block), (false, false, z));
        assert_eq!(o.resp, z.to_vec());
    }
    // EQ16
    let o = execute("EQ16", big(3, 4), &big(3, 4), 0);
    assert_eq!((o.writes, o.af, o.resp.len()), (false, true, 0));
    assert!(!execute("EQ16", big(3, 4), &big(3, 5), 0).af);
}

// ======================================================================== cube.rs
fn rq(rev: Rev, name: &str, tag: u16, adrs: u64, data: Vec<u8>) -> Packet {
    let mut p = Packet::new(rev, cmd::by_name(name).code);
    p.set_tag(tag);
    p.set_adrs(adrs);
    p.set_cub(1);
    if !data.is_empty() {
        p.data = data;
    }
    p
}
fn rq21(name: &str, tag: u16, adrs: u64, data: Vec<u8>) -> Packet {
    rq(Rev::V2_1, name, tag, adrs, data)
}
fn word(p: &Packet) -> u32 {
    u32::from_le_bytes(p.data[..4].try_into().unwrap())
}
fn gold(c: &mut Cube, p: Packet) -> Packet {
    c.execute_golden(p).expect("a response")
}
fn cube() -> Cube {
    Cube::new(CubeCfg::new(Rev::V2_1))
}

#[test]
fn cube_defaults_and_address_configuration_register() {
    let cfg = CubeCfg::new(Rev::V2_1);
    assert_eq!((cfg.cube_id, cfg.density, cfg.block, cfg.latency, cfg.link_no), (1, Density::G4, MaxBlock::B64, 12, 0));
    let c = Cube::new(cfg);
    assert_eq!((c.executed, c.last_vault, c.last_bank), (0, 0, 0));
    // the register comes up with the configured block (bits 1:0: 0 = 32 B .. 3 = 256 B) and density (bit 2: 8 GB); no user map (bit 3)
    for (blk, bits) in [(MaxBlock::B32, 0u32), (MaxBlock::B64, 1), (MaxBlock::B128, 2), (MaxBlock::B256, 3)] {
        for (d, dbit) in [(Density::G4, 0u32), (Density::G8, 4)] {
            let mut cfg = CubeCfg::new(Rev::V2_1);
            cfg.block = blk;
            cfg.density = d;
            let c = Cube::new(cfg);
            assert_eq!(c.regs.addr_cfg, bits | dbit);
            assert_eq!(c.map(), Map::new(d, blk));
        }
    }
}

#[test]
fn cube_map_follows_the_register() {
    let mut c = cube();
    // bit 2 = 8 GB, also on a 4 GB part; bits 1:0 the block; no user map
    for (v, d, b) in [(1u32, Density::G4, MaxBlock::B64), (0, Density::G4, MaxBlock::B32), (2, Density::G4, MaxBlock::B128), (3, Density::G4, MaxBlock::B256), (4, Density::G8, MaxBlock::B32), (6, Density::G8, MaxBlock::B128), (7, Density::G8, MaxBlock::B256)] {
        c.regs.addr_cfg = v;
        assert_eq!(c.map(), Map::new(d, b), "addr_cfg {v:#x}");
    }
    // bit 3 = user map, vault LSB in 12:8 and bank LSB in 20:16 (5 bits each)
    c.regs.addr_cfg = 8 | (5 << 8) | (18 << 16);
    assert_eq!(c.map().user, Some((5, 18)));
    c.regs.addr_cfg = 8 | (0x3F << 8) | (0x3F << 16);
    assert_eq!(c.map().user, Some((31, 31)));
    c.regs.addr_cfg = 8 | (0x20 << 8) | (0x20 << 16);
    assert_eq!(c.map().user, Some((0, 0)));
    c.regs.addr_cfg = 7;
    assert_eq!(c.map().user, None);
    c.regs.addr_cfg = 0x1_0001;
    assert_eq!(c.map().user, None);
    c.regs.addr_cfg = 9;
    assert!(c.map().user.is_some());
    // a 8 GB part with bit 2 clear keeps the configured density
    let mut cfg = CubeCfg::new(Rev::V2_1);
    cfg.density = Density::G8;
    let mut c = Cube::new(cfg);
    c.regs.addr_cfg = 1;
    assert_eq!(c.map().density, Density::G8);
}

/// Host side of a cube: sends packets from `reqs` and reports for every response the step at which the host received it.
struct Bench {
    c: Cube,
    h: LinkEnd,
    step: usize,
    wh: u128,
    wc: u128,
    got: Vec<(usize, Packet)>,
    /// the step at which `c.executed` first reached n (index n - 1)
    exec_at: Vec<usize>,
}
impl Bench {
    fn new(cfg: CubeCfg) -> Bench {
        let rev = cfg.rev;
        Bench { c: Cube::new(cfg), h: LinkEnd::new(LinkCfg::new(rev)), step: 0, wh: 0, wc: 0, got: vec![], exec_at: vec![] }
    }
    fn run(&mut self, n: usize) {
        for _ in 0..n {
            self.step += 1;
            let (rh, rc) = (self.wc, self.wh);
            for e in self.h.rx(rh) {
                if let Ev::Rx(p) = e {
                    self.h.release(p.flits() as u32);
                    self.got.push((self.step, p));
                }
            }
            let before = self.c.executed;
            self.wc = self.c.step(rc);
            if self.c.executed != before {
                self.exec_at.push(self.step);
            }
            self.wh = self.h.tx();
        }
    }
    fn send(&mut self, p: Packet) {
        self.h.send(p);
    }
}

/// Steps from the request being executed to the host receiving its response, for a read in `vault` (vault i is at ADRS[vl + 4 : vl]).
fn response_delay(cfg: CubeCfg, vault: u64) -> usize {
    let vl = cfg.block.vault_lsb();
    let mut b = Bench::new(cfg);
    b.send(rq21("RD16", 1, vault << vl, vec![]));
    b.run(200);
    assert_eq!((b.got.len(), b.exec_at.len()), (1, 1));
    b.got[0].0 - b.exec_at[0]
}

#[test]
fn cube_response_leaves_latency_plus_vault_mod_4_clocks_after_the_request() {
    let base = response_delay(CubeCfg::new(Rev::V2_1), 0);
    // vaults 0..7: +0 +1 +2 +3 +0 +1 +2 +3 (a vault 4 is not 4 clocks slower)
    for (v, extra) in [(0u64, 0usize), (1, 1), (2, 2), (3, 3), (4, 0), (5, 1), (7, 3), (8, 0), (15, 3), (31, 3)] {
        assert_eq!(response_delay(CubeCfg::new(Rev::V2_1), v), base + extra, "vault {v}");
    }
    // the configured latency is added exactly once, one clock per clock
    for l in [1u64, 2, 12, 13, 20] {
        let mut cfg = CubeCfg::new(Rev::V2_1);
        cfg.latency = l;
        assert_eq!(response_delay(cfg, 0) as i64 - base as i64, l as i64 - 12, "latency {l}");
    }
    // the default 12 clocks plus the fixed link / host receive path (measured on this model, a regression pin)
    assert_eq!(base, 12 + FIXED_PATH);
}
const FIXED_PATH: usize = 2;

#[test]
fn cube_atomic_responses_carry_errstat_zero_and_data() {
    let mut c = cube();
    let mut pay = vec![0u8; 16];
    pay[..8].copy_from_slice(&5u64.to_le_bytes());
    let r = gold(&mut c, rq21("2ADDS8R", 1, 0x100, pay.clone()));
    assert_eq!((r.cmd(), r.lng(), r.errstat(), r.af(), r.tag(), r.cub()), (cmd::RD_RS, 2, 0, false, 1, 1));
    assert_eq!(r.data, vec![0u8; 16]);
    let r = gold(&mut c, rq21("2ADDS8R", 2, 0x100, pay.clone()));
    assert_eq!((r.errstat(), r.data[..8].to_vec()), (0, 5u64.to_le_bytes().to_vec()));
    let r = gold(&mut c, rq21("INC8", 3, 0x100, vec![]));
    assert_eq!((r.cmd(), r.lng(), r.errstat(), r.af()), (cmd::WR_RS, 1, 0, false));
    // the response data is the atomic's own (not zeros)
    let r = gold(&mut c, rq21("SWAP16", 4, 0x100, (1..=16).collect()));
    assert_eq!((r.errstat(), r.data.len()), (0, 16));
    assert_eq!(&r.data[..8], &11u64.to_le_bytes()[..]);
    let r = gold(&mut c, rq21("SWAP16", 5, 0x100, vec![0; 16]));
    assert_eq!(r.data, (1..=16).collect::<Vec<u8>>());
    // a posted atomic answers nothing
    assert!(c.execute_golden(rq21("P_INC8", 6, 0x100, vec![])).is_none());
}

#[test]
fn cube_atomic_on_poisoned_data_is_not_executed() {
    // "The atomic operation will not be executed, and the ERRSTAT will indicate poisoned data"
    let mut c = cube();
    let mut w = rq21("WR16", 1, 0x200, vec![7; 16]);
    w.set_pb(true);
    assert_eq!(gold(&mut c, w).errstat(), 0);
    let r = gold(&mut c, rq21("2ADDS8R", 2, 0x200, vec![1; 16]));
    assert_eq!((r.cmd(), r.lng(), r.errstat(), r.af()), (cmd::RD_RS, 2, errstat::POISONED_DATA, false));
    assert_eq!(r.data, vec![0u8; 16], "no data is returned");
    let r = gold(&mut c, rq21("INC8", 3, 0x200, vec![]));
    assert_eq!((r.cmd(), r.errstat(), r.af()), (cmd::WR_RS, errstat::POISONED_DATA, false));
    // the block is still poisoned afterwards
    assert_eq!(gold(&mut c, rq21("RD16", 4, 0x200, vec![])).errstat(), errstat::POISONED_DATA);
    // a posted atomic reports with an unsolicited ERROR response carrying the cube id as its tag
    let r = gold(&mut c, rq21("P_INC8", 5, 0x200, vec![]));
    assert_eq!((r.cmd(), r.errstat(), r.tag(), r.cub()), (cmd::ERROR, errstat::POISONED_DATA, 1, 1));
}

#[test]
fn cube_poisoned_write_poisons_every_second_block() {
    // "Poisoned Data Feature": blocks 0 and 2 of a poisoned 64-byte write are marked, 1 and 3 hold their data
    let mut c = cube();
    let mut w = rq21("WR64", 1, 0x1000, (0..64).collect());
    w.set_pb(true);
    gold(&mut c, w);
    for (i, bad) in [true, false, true, false].into_iter().enumerate() {
        let r = gold(&mut c, rq21("RD16", 2, 0x1000 + 16 * i as u64, vec![]));
        assert_eq!(r.errstat(), if bad { errstat::POISONED_DATA } else { 0 }, "block {i}");
        if !bad {
            assert_eq!(r.data, (16 * i as u8..16 * i as u8 + 16).collect::<Vec<u8>>());
        }
    }
    // a 128-byte write needs a 128-byte (or larger) maximum block to reach 8 distinct blocks
    let mut cfg = CubeCfg::new(Rev::V2_1);
    cfg.block = MaxBlock::B256;
    let mut c = Cube::new(cfg);
    let mut w = rq21("WR128", 3, 0x2000, (0..128).map(|i| i as u8).collect());
    w.set_pb(true);
    gold(&mut c, w);
    for i in 0..8u64 {
        let r = gold(&mut c, rq21("RD16", 2, 0x2000 + 16 * i, vec![]));
        assert_eq!(r.errstat() == errstat::POISONED_DATA, i % 2 == 0, "block {i}");
    }
}

#[test]
fn cube_packet_length_must_match_both_the_field_and_the_flits() {
    let mut c = cube();
    // LNG says 2 FLITs but only one is present
    let mut p = rq21("RD16", 1, 0, vec![]);
    p.set_lng(2);
    assert_eq!(gold(&mut c, p).errstat(), errstat::INVALID_LENGTH);
    // LNG says 1 but two FLITs are present
    let mut p = rq21("RD16", 2, 0, vec![]);
    p.data = vec![0; 16];
    assert_eq!(gold(&mut c, p).errstat(), errstat::INVALID_LENGTH);
    assert_eq!(gold(&mut c, rq21("RD16", 3, 0, vec![])).cmd(), cmd::RD_RS);
}

#[test]
fn cube_response_carries_the_request_slid_in_revision_2_only() {
    // Table 14: RSP SLID[41:39] answers the request's SLID (tail [28:26], Table 13)
    let mut c = cube();
    let mut p = rq21("RD16", 1, 0, vec![]);
    p.set_req_slid(5);
    let r = gold(&mut c, p);
    assert_eq!(r.rsp_slid(), 5);
    // revision 1.1 has no such field: the response header bits 41:39 stay zero
    let mut c = Cube::new(CubeCfg::new(Rev::V1_1));
    let mut p = rq(Rev::V1_1, "RD16", 1, 0, vec![]);
    p.tail |= 5 << 26;
    let r = gold(&mut c, p);
    assert_eq!(r.cmd(), cmd::RD_RS);
    assert_eq!((r.hdr >> 39) & 7, 0);
}

#[test]
fn cube_mode_read_masks_exactly_size_bits() {
    let mut c = cube();
    let mut w = rq21("MD_WR", 1, mem::mode_adrs(REG_SCRATCH, 0, 32), vec![]);
    w.data[..4].copy_from_slice(&0xFFFF_FFFFu32.to_le_bytes());
    assert_eq!(gold(&mut c, w).cmd(), cmd::MD_WR_RS);
    for (start, size, want) in [(0u32, 32u32, 0xFFFF_FFFFu32), (0, 31, 0x7FFF_FFFF), (1, 31, 0x7FFF_FFFF), (0, 1, 1), (4, 5, 0x1F), (31, 1, 1), (0, 16, 0xFFFF), (8, 24, 0xFF_FFFF)] {
        let r = gold(&mut c, rq21("MD_RD", 2, mem::mode_adrs(REG_SCRATCH, start, size), vec![]));
        assert_eq!((r.cmd(), r.lng(), word(&r)), (cmd::MD_RD_RS, 2, want), "start {start} size {size}");
    }
    // register 2 holds what was written; the reply data beyond the 4 register bytes is zero
    let r = gold(&mut c, rq21("MD_RD", 3, mem::mode_adrs(REG_CUBE_ID, 0, 32), vec![]));
    assert_eq!((word(&r), r.data[4..].to_vec()), (1, vec![0u8; 12]));
}

#[test]
fn cube_link_retry_register_programs_the_irtry_counts() {
    // link retry register (defined here): bits 4:0 IRTRY packets to send, 12:8 to receive; at least one each
    let mut c = cube();
    assert_eq!((c.link.cfg.irtry_tx, c.link.cfg.irtry_rx), (6, 3));
    for (v, tx, rx) in [(5u32 | (9 << 8), 5u32, 9u32), (31 | (31 << 8), 31, 31), (0x3F | (0x3F << 8), 31, 31), (0, 1, 1), (1 | (1 << 8), 1, 1), (2 | (2 << 8), 2, 2), (0x20 | (0x20 << 8), 1, 1)] {
        let mut w = rq21("MD_WR", 1, mem::mode_adrs(REG_LINK_RETRY, 0, 32), vec![]);
        w.data[..4].copy_from_slice(&v.to_le_bytes());
        assert_eq!(gold(&mut c, w).cmd(), cmd::MD_WR_RS);
        assert_eq!((c.link.cfg.irtry_tx, c.link.cfg.irtry_rx), (tx, rx), "register {v:#x}");
    }
}

#[test]
fn cube_response_or_flow_command_in_a_request_slot_is_an_invalid_command() {
    // golden path: a response or flow command is answered by an INVALID_CMD WR_RS without being executed
    for name in ["WR_RS", "RD_RS", "PRET", "TRET"] {
        let mut c = cube();
        let mut p = rq21(name, 9, 0x40, vec![]);
        p.set_req_slid(5);
        let r = gold(&mut c, p);
        assert_eq!((r.cmd(), r.errstat(), r.tag(), r.cub(), r.rsp_slid()), (cmd::WR_RS, errstat::INVALID_CMD, 9, 1, 0), "{name}");
        assert_eq!((c.executed, c.last_vault), (0, 0), "{name} is not executed");
    }
}

#[test]
fn cube_response_in_a_request_packet_over_the_link_answers_like_a_request_at_vault_0() {
    // a response command received as a request is answered with INVALID_CMD at the latency of vault 0, and is not executed
    let mut bad = Bench::new(CubeCfg::new(Rev::V2_1));
    let mut p = rq21("WR_RS", 9, 0x1F << 6, vec![]);
    p.set_req_slid(5);
    bad.send(p);
    bad.run(200);
    assert_eq!((bad.got.len(), bad.c.executed), (1, 0));
    let r = &bad.got[0].1;
    assert_eq!((r.cmd(), r.errstat(), r.tag(), r.rsp_slid()), (cmd::WR_RS, errstat::INVALID_CMD, 9, 0));
    let mut good = Bench::new(CubeCfg::new(Rev::V2_1));
    good.send(rq21("INC8", 9, 0, vec![]));
    good.run(200);
    assert_eq!(bad.got[0].0, good.got[0].0, "same clock as a one-FLIT request answered by a one-FLIT response, vault 0");
}

#[test]
fn cube_mode_command_before_the_previous_response_is_an_input_buffer_overrun() {
    for link_no in [0u8, 2] {
        let mut cfg = CubeCfg::new(Rev::V2_1);
        cfg.link_no = link_no;
        let mut b = Bench::new(cfg);
        b.send(rq21("MD_RD", 1, mem::mode_adrs(REG_SCRATCH, 0, 32), vec![]));
        b.send(rq21("MD_RD", 2, mem::mode_adrs(REG_SCRATCH, 0, 32), vec![]));
        b.run(300);
        let err = b.got.iter().find(|(_, p)| p.cmd() == cmd::ERROR).expect("an error response").1.clone();
        assert_eq!((err.errstat(), err.tag(), err.cub()), (errstat::INPUT_OVERRUN + link_no, 1, 1));
        assert!(b.got.iter().any(|(_, p)| p.cmd() == cmd::MD_RD_RS && p.tag() == 1));
    }
}

#[test]
fn cube_every_read_response_atomic_returns_a_full_data_flit() {
    // the `is_empty` fallback of finish_atomic can never run: every atomic with a read response sets 16 bytes
    let mut seen = 0;
    for info in cmd::CMDS.iter().filter(|c| c.atomic && c.resp == cmd::Resp::Rd) {
        let o = execute(info.name, [0x5A; 16], &[0xA5; 16], 0);
        assert_eq!(o.resp.len(), 16, "{}", info.name);
        seen += 1;
    }
    assert!(seen >= 10, "{seen} read-response atomics");
}

#[test]
fn cube_atomic_block_is_selected_by_adrs_4_and_up() {
    // the atomic's memory operand is the 16-byte block of ADRS[33:4]; ADRS[3] picks the half of an 8-byte operation, ADRS[2:0] nothing
    let mut c = cube();
    for (adrs, tag) in [(0x110u64, 1u16), (0x11C, 2), (0x120, 3)] {
        let r = gold(&mut c, rq21("INC8", tag, adrs, vec![]));
        assert_eq!((r.cmd(), r.errstat()), (cmd::WR_RS, 0));
    }
    let rd = |c: &mut Cube, adrs: u64| {
        let r = gold(c, rq21("RD16", 9, adrs, vec![]));
        (u64::from_le_bytes(r.data[..8].try_into().unwrap()), u64::from_le_bytes(r.data[8..].try_into().unwrap()))
    };
    // 0x110 (low half) and 0x11C (ADRS[3] set: high half) are the same block
    assert_eq!(rd(&mut c, 0x110), (1, 1));
    assert_eq!(rd(&mut c, 0x100), (0, 0));
    assert_eq!(rd(&mut c, 0x120), (1, 0));
    assert_eq!(rd(&mut c, 0x130), (0, 0));
}

#[test]
fn cube_command_table_invariants_behind_the_equivalence_arguments() {
    // (mutation-region-d.md D5) no command is newer than revision 2, and the revision 2 commands all have a code of 0x40 or more (a revision 1.1 CMD is 6 bits)
    assert!(cmd::CMDS.iter().all(|c| c.since == 1 || c.since == 2));
    assert!(cmd::CMDS.iter().filter(|c| c.since == 2).all(|c| c.code >= 0x40));
    // (D6) every command is a request, a response or a flow packet, and `is_response` / `is_flow` are exactly the other two kinds
    for c in cmd::CMDS {
        let p = Packet::new(Rev::V2_1, c.code);
        assert_eq!((p.is_response(), p.is_flow()), (c.kind == cmd::Kind::Response, c.kind == cmd::Kind::Flow), "{}", c.name);
    }
}

#[test]
fn crc_bitwise_reference_agrees_with_the_division() {
    // the bit-serial definition kept in the crate for its own tests
    let mut x = 0x1357_9BDFu32;
    let mut v = Vec::new();
    for _ in 0..80 {
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        v.push(x as u8);
    }
    for n in [0usize, 1, 2, 7, 16, 17, 80] {
        assert_eq!(hmc::crc::crc32k_bitwise(&v[..n]), crc_by_division(&v[..n]), "{n} bytes");
    }
    for b in 0..=255u8 {
        assert_eq!(hmc::crc::crc32k_bitwise(&[b]), crc_by_division(&[b]), "byte {b:#x}");
    }
    assert_ne!(hmc::crc::crc32k_bitwise(&[1]), 0);
    assert_ne!(hmc::crc::crc32k_bitwise(&[0x80]), hmc::crc::crc32k_bitwise(&[1]));
}
