// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! An independent transcription of IHI0050 E.b Table 8-8 ("DVMOp and SnpDVMOp request payloads", 8.2.2) and Table 8-9 (Range / Num in `FwdNID`), used as the
//! oracle of the SnpDVMOp tests. It is written field by field (a field is moved by NAME from the DVMOp column to the SnpDVMOp column of its row), not as the
//! shifted ranges of `amba::chi::snp_dvm_parts`, and the golden vectors of `GOLDEN` were produced by a second transcription in another language.
#![allow(dead_code)]

/// One SnpDVMOp part: `(Snp.Addr as a byte address, FwdNID, VMIDExt)`.
pub type Part = (u64, u16, u8);

/// `Req.Addr[x]` of the DVMOp request: (field, lowest bit, highest bit).
pub const REQ: &[(&str, u32, u32)] = &[
    ("VAValid", 4, 4),
    ("VMIDValid", 5, 5),
    ("ASIDValid", 6, 6),
    ("Security0", 7, 7),
    ("Security1", 8, 8),
    ("EL0", 9, 9),
    ("EL1", 10, 10),
    ("Type", 11, 13),
    ("VMID7_0", 14, 21),
    ("ASID", 22, 37),
    ("Staged", 38, 39),
    ("Leaf", 40, 40),
    ("Range", 41, 41),
    ("Num4", 42, 42),
];

/// `Dat.Data[x]` of the DVMOp write data (the VA / PA column of Table 8-8).
pub const DATA: &[(&str, u32, u32)] = &[
    ("Num2_0", 0, 2),
    ("Num3", 3, 3),
    ("Scale0", 4, 4),
    ("Scale1", 5, 5),
    ("TTL0", 6, 6),
    ("TTL1", 7, 7),
    ("TG0", 8, 8),
    ("TG1", 9, 9),
    ("VA12", 10, 10),
    ("VA15_13", 11, 13),
    ("VA23_16", 14, 21),
    ("VA39_24", 22, 37),
    ("VA41_40", 38, 39),
    ("VA42", 40, 40),
    ("VA43", 41, 41),
    ("VA44", 42, 42),
    ("VA45", 43, 43),
    ("VA46", 44, 44),
    ("VA47", 45, 45),
    ("VA48", 46, 46),
    ("VA49", 47, 47),
    ("VA50", 48, 48),
    ("VA51", 49, 49),
    ("VA52", 50, 50),
    ("VMID15_8", 56, 63),
];

/// `Snp.Addr[x]` of part 1.
pub const SNP1: &[(&str, u32, u32)] = &[
    ("VAValid", 1, 1),
    ("VMIDValid", 2, 2),
    ("ASIDValid", 3, 3),
    ("Security0", 4, 4),
    ("Security1", 5, 5),
    ("EL0", 6, 6),
    ("EL1", 7, 7),
    ("Type", 8, 10),
    ("VMID7_0", 11, 18),
    ("ASID", 19, 34),
    ("Staged", 35, 36),
    ("Leaf", 37, 37),
    ("VA46", 38, 38),
    ("VA47", 39, 39),
    ("VA48", 40, 40),
    ("VA50", 41, 41),
    ("VA52", 42, 42),
];

/// `Snp.Addr[x]` of part 2 (PA[50:48] and PA[51] are the Data bits of VA[50:48] and VA[51]).
pub const SNP2: &[(&str, u32, u32)] = &[
    ("Scale0", 1, 1),
    ("Scale1", 2, 2),
    ("TTL0", 3, 3),
    ("TTL1", 4, 4),
    ("TG0", 5, 5),
    ("TG1", 6, 6),
    ("VA12", 7, 7),
    ("VA15_13", 8, 10),
    ("VA23_16", 11, 18),
    ("VA39_24", 19, 34),
    ("VA41_40", 35, 36),
    ("VA42", 37, 37),
    ("VA43", 38, 38),
    ("VA44", 39, 39),
    ("VA45", 40, 40),
    ("VA49", 41, 41),
    ("VA51", 42, 42),
    ("PA50_48", 43, 45),
    ("PA51", 46, 46),
];

fn bits(v: u64, lo: u32, hi: u32) -> u64 {
    (v >> lo) & ((1u64 << (hi - lo + 1)) - 1)
}

fn find(t: &[(&str, u32, u32)], name: &str) -> Option<(u32, u32)> {
    t.iter().find(|r| r.0 == name).map(|r| (r.1, r.2))
}

/// The two SnpDVMOp parts of a DVMOp: `(Snp.Addr as a byte address (Snp.Addr[x] at bit x + 3), FwdNID, VMIDExt)`, truncated to `addr_bits` of address.
pub fn parts(req_addr: u64, data: u64, addr_bits: u32) -> [Part; 2] {
    let mut p1 = 0u64;
    for &(name, lo, hi) in SNP1 {
        let (v, w) = match find(REQ, name) {
            Some((l, h)) => (bits(req_addr, l, h), h - l),
            None => {
                let (l, h) = find(DATA, name).unwrap_or_else(|| panic!("{name} is in neither column"));
                (bits(data, l, h), h - l)
            }
        };
        assert_eq!(w, hi - lo, "{name}");
        p1 |= v << lo;
    }
    let mut p2 = 1u64; // Snp.Addr[0] = 1 marks part 2
    // Table 8-8 stacks the alternatives of Snp.Addr[41] / [42] in part 2: VA[49] / VA[51] of a virtual-address operation, PA[46] / PA[47] of the physical one
    // (DVMOp type 0b010, Table 8-26); PA[x] is the Data bit that Table 8-8 gives PA[x] / VA[x] in the DVMOp
    let pa = bits(req_addr, 11, 13) == 2;
    for &(name, lo, hi) in SNP2 {
        let (l, h) = match name {
            "PA50_48" => find(DATA, "VA48").map(|(l, _)| (l, l + 2)).unwrap(),
            "PA51" => find(DATA, "VA51").unwrap(),
            "VA49" if pa => find(DATA, "VA46").unwrap(),
            "VA51" if pa => find(DATA, "VA47").unwrap(),
            _ => find(DATA, name).unwrap_or_else(|| panic!("{name} is not a Data field")),
        };
        assert_eq!(h - l, hi - lo, "{name}");
        p2 |= bits(data, l, h) << lo;
    }
    let mask = (1u64 << addr_bits) - 1;
    let num = bits(data, 0, 3) | (bits(req_addr, 42, 42) << 4);
    [((p1 << 3) & mask, bits(req_addr, 41, 41) as u16, bits(data, 56, 63) as u8), ((p2 << 3) & mask, num as u16, 0)]
}

/// Golden vectors `(Req.Addr, Data[63:0], parts)` produced by an independent transcription of Table 8-8 (Python, `addr_bits` = 48).
pub const GOLDEN: &[(u64, u64, [Part; 2])] = &[
    (0x0, 0x0, [(0x0, 0x0, 0x0), (0x8, 0x0, 0x0)]),
    (0x7fffffffff0, 0xff07ffffffffffff, [(0x3ffffffffff0, 0x1, 0xff), (0xfffffffffff8, 0x1f, 0x0)]),
    (0x400002150, 0x123456789ab0, [(0x20400002150, 0x0, 0x0), (0x23456789ab8, 0x0, 0x0)]),
    (0x15555555550, 0xaa05555555555555, [(0x3b5555555550, 0x0, 0xaa), (0x555555555558, 0x5, 0x0)]),
    (0x20000000000, 0x0, [(0x0, 0x1, 0x0), (0x8, 0x0, 0x0)]),
    (0x40000000000, 0x0, [(0x0, 0x0, 0x0), (0x8, 0x10, 0x0)]),
    (0x0, 0x8000000000000000, [(0x0, 0x0, 0x80), (0x8, 0x0, 0x0)]),
    (0x0, 0x100000000000, [(0x20000000000, 0x0, 0x0), (0x8, 0x0, 0x0)]),
    (0x0, 0x400000000000, [(0x80000000000, 0x0, 0x0), (0x400000000008, 0x0, 0x0)]),
    (0x0, 0x800000000000, [(0x0, 0x0, 0x0), (0x900000000008, 0x0, 0x0)]),
    (0x0, 0x1000000000000, [(0x100000000000, 0x0, 0x0), (0x8, 0x0, 0x0)]),
    (0x0, 0x2000000000000, [(0x0, 0x0, 0x0), (0x200000000008, 0x0, 0x0)]),
    (0x0, 0x4000000000000, [(0x200000000000, 0x0, 0x0), (0x8, 0x0, 0x0)]),
    (0x1000, 0x0, [(0x1000, 0x0, 0x0), (0x8, 0x0, 0x0)]),
    (0x1000, 0x100000000000, [(0x20000001000, 0x0, 0x0), (0x100000000008, 0x0, 0x0)]),
    (0x1000, 0x200000000000, [(0x40000001000, 0x0, 0x0), (0x200000000008, 0x0, 0x0)]),
    (0x1000, 0x800000000000, [(0x1000, 0x0, 0x0), (0x800000000008, 0x0, 0x0)]),
    (0x1000, 0x2000000000000, [(0x1000, 0x0, 0x0), (0x8, 0x0, 0x0)]),
    (0x1150, 0x7fffffffffc00, [(0x3e0000001150, 0x0, 0x0), (0xfffffffffc08, 0x0, 0x0)]),
    (0x1800, 0x100000000000, [(0x20000001800, 0x0, 0x0), (0x8, 0x0, 0x0)]),
    (0x1800, 0x200000000000, [(0x40000001800, 0x0, 0x0), (0x8, 0x0, 0x0)]),
];
