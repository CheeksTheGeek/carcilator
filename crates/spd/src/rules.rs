// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Image validity rules: each a named, cited [`Rule`] with a stable ID (`docs/ref/spd/rules.md` is generated from the enum and gated
//! by `tests/catalogue.rs`). [`check`] judges 1024 bytes; [`negative`] builds, for each rule and module kind, an image that breaks
//! exactly that rule (used by the tests, the Carcilator fault runs and the mutation run).
//!
//! The source column is the JESD406-5D clause (release 1.3) or `defined here` (README.md says why). The word in front of the rule text says
//! how binding the spec's wording is: "must" / "shall" are requirements, "should" is a recommendation the spec words as one; both are rules.

use crate::crc;
use crate::part;
use crate::image::{Annex, Spd};
use crate::layout::{FIELDS, Field, IMAGE_LEN, Kind, ModuleKind};
use crate::mutation::{apply as mut_apply, skip, th};

periph::rule_enum! {
    /// One rule of the LPDDR5/5X SPD contents.
    pub enum Rule {
        SizeCodeDefined => ("SPD-S1", "Byte 0", "bits 6~4 are one of 001 (256), 010 (512), 011 (1024), 100 (2048); 000 is undefined and all others reserved"),
        SizeHoldsMap => ("SPD-S2", "defined here (Table 1: the map runs to byte 1023)", "the SPD size code is at least 1024 bytes, the size of the 16-block address map"),
        RevUndefined => ("SPD-S3", "Byte 1", "the base revision byte is not 0xFF (undefined)"),
        RevEncodingKnown => ("SPD-S4", "defined here (Section 5 step 3: encoding level)", "the base revision encoding level (byte 1 bits 7~4) is 0 or 1, the levels this standard defines"),
        Crc => ("SPD-S5", "Section 7, block 7 (bytes 510~511)", "bytes 510 (LSB) and 511 (MSB) hold the CRC-16 (polynomial 0x1021, initial 0) of bytes 0~509"),
        Block2Zero => ("SPD-S6", "Table 7 (block 2), Introduction", "block 2 (bytes 128~191) is reserved for future use and coded as 0x00"),
        Block7Zero => ("SPD-S7", "Section 7, block 7", "bytes 448~509 are reserved and must be programmed as 0"),
        BaseReservedBytes => ("SPD-S8", "Table 9", "every reserved byte of the base section (7, 8, 10, 11, 14, 15, 20~23, 25, 33~119, 126, 127) is coded as 0x00"),
        BaseReservedBits => ("SPD-S9", "Bytes 5, 9, 12, 13, 17", "every reserved bit of a defined base byte is coded as 0"),
        CommonReservedBytes => ("SPD-S10", "Table 10", "the reserved common bytes (214~228, 236~239) are coded as 0x00"),
        CommonReservedBits => ("SPD-S11", "Annex A.0 (bytes 193, 196~213, 229, 230, 233, 234)", "every reserved bit of a defined common byte is coded as 0"),
        AnnexReserved => ("SPD-S12", "Annexes A.1, A.8, A.9", "the reserved bytes and bits of the module-specific section (240~447) are coded as 0"),
        DramKey => ("SPD-K1", "Section 8.1 (Byte 2)", "key byte 2 is 0x13 (LPDDR5) or 0x15 (LPDDR5X) for the base section defined here"),
        ModuleTypeHasAnnex => ("SPD-K2", "Byte 3, Section 3 and Annexes A.1, A.8, A.9", "key byte 3 bits 3~0 select an annex this revision defines: 0x8 CAMM2, 0x9 SOCAMM2, 0xB solder down (A.2~A.7 are reserved)"),
        HybridCoding => ("SPD-K3", "Byte 3", "hybrid media (bits 6~4) is 000, 001 or 010, and bit 7 is set exactly when the media is not 000"),
        DensityCode => ("SPD-D1", "Byte 4", "the density code (bits 3~0) is 0010 .. 1011; 0000 and 0001 and 1100 .. 1111 are reserved"),
        BankGroupBits => ("SPD-D2", "Byte 4", "bank group bits (7~6) are 00, 01 or 10; 11 is reserved"),
        BankAddrBits => ("SPD-D3", "Byte 4", "bank address bits (5~4) are 00, 01 or 10; 11 is reserved"),
        RowBits => ("SPD-D4", "Byte 5", "row address bits (5~3) are 000 .. 110 (12 .. 18 rows); 111 is reserved"),
        BankColBits => ("SPD-D5", "Byte 5", "bank/bank group + column bits (2~0) are 000 or 001; all others are reserved"),
        PkgDqRatio => ("SPD-D6", "Byte 6", "total package DQs divided by die data width (bits 3~1) is 000, 001, 010, 100 or 110; 011, 101, 111 are reserved"),
        MonolithicOneDie => ("SPD-D7", "Byte 6 (NOTE 2, package type)", "a monolithic device (bit 7 = 0) is one die (bits 6~4 = 000) and codes bit 0 (signal loading index) as 0"),
        PprCode => ("SPD-D8", "Byte 9", "post package repair bits (7~6) are 00 or 01; 10 and 11 are reserved"),
        DieWidthCode => ("SPD-D9", "Byte 12", "DRAM die data width (bits 2~0) is 000 .. 011 (4, 8, 16, 32 bits); all others reserved"),
        PkgRanksCode => ("SPD-D10", "Byte 12", "package ranks per sub-channel (bits 5~3) is 000 .. 011 (1 .. 4); all others reserved"),
        RanksAgree => ("SPD-D11", "Byte 12 (\"should\" be the same value as byte 234 bits 5~3)", "the package ranks per sub-channel of byte 12 equal those of byte 234"),
        SubChWidthCode => ("SPD-D12", "Byte 13", "system sub-channel bus width (bits 2~0) is 001 (16) or 010 (32); 000 and all others reserved"),
        LoadingCodes => ("SPD-D13", "Byte 16 (matrix 1)", "when byte 6 bit 0 = 1: data loading (7~6) is 00 .. 10, command/address loading (5~3) and chip select loading (2~0) are 000 .. 011"),
        LoadingUnused => ("SPD-D14", "Byte 16, Introduction (unused entries are 0x00)", "when byte 6 bit 0 = 0 (loading not specified) byte 16 is 0x00"),
        TimebaseCoding => ("SPD-T1", "Byte 17", "the medium timebase code is 00 (125 ps) and the fine timebase code 00 (1 ps); all others reserved"),
        TimingNonZero => ("SPD-T2", "Bytes 18, 19, 24, 26, 27, 28, 29~30, 31~32", "tCKAVGmin, tCKAVGmax, tAAmin, tRCDmin, tRPabmin, tRPpbmin, tRFCabmin and tRFCpbmin are not 0 in MTB units (0 is reserved)"),
        TckMaxCoding => ("SPD-T3", "Bytes 19, 124 (\"should\", NOTE)", "tCKAVGmax is the maximum code: byte 19 = 0xFF and byte 124 = 0x7F (JESD209-5 gives 200 ns for every bin)"),
        FtbNotPositive => ("SPD-T4", "Relating the MTB and FTB (algorithm: the correction is a negative offset)", "the FTB offsets of tCKAVGmin, tAAmin, tRCDmin, tRPabmin and tRPpbmin are not positive (the MTB part is rounded up)"),
        FtbWithinMtb => ("SPD-T5", "defined here (Relating the MTB and FTB: the correction is less than one MTB)", "the FTB offsets of tCKAVGmin, tAAmin, tRCDmin, tRPabmin and tRPpbmin are at least -124 ps (less than one 125 ps MTB)"),
        AnnexRevUndefined => ("SPD-C1", "Byte 192, Byte 1", "the annex revision byte is not 0xFF (undefined)"),
        AnnexEncodingKnown => ("SPD-C2", "defined here (Byte 192: coded as byte 1)", "the annex revision encoding level (byte 192 bits 7~4) is 0 or 1"),
        HashSeq => ("SPD-C3", "Byte 193", "the serial number hashing sequence (bits 2~0) is 000 or 001; all others reserved"),
        DeviceTypeCode => ("SPD-C4", "Module Device Information, Annex A.8", "device type codes: SPD 0000 or 0001, PMIC 0000 .. 0110, thermal sensor 0000 .. 0011, CAMM2 clock driver 0000; all others reserved"),
        NotInstalledZero => ("SPD-C5", "Module Device Information, Introduction (unused entries are 0x00)", "a device that is not installed has every other byte and bit of its entry coded as 0"),
        MfrIdParity => ("SPD-C6", "Bytes 512~513 (JEP-106 coding, also 194~213, 240~255)", "the first manufacturer ID byte of an installed device (and of the module and DRAM IDs of bytes 512 and 552) has odd parity in bit 7 over bits 6~0"),
        MfrIdLastByte => ("SPD-C7", "Bytes 512~513, 552~553", "the second manufacturer ID byte is the last non-zero JEP-106 byte, so it is not 0 (installed devices, module and DRAM IDs)"),
        DeviceRevBcd => ("SPD-C8", "Module Device Information (device revision)", "the device revision of an installed device is BCD: both nibbles are 0 .. 9"),
        RawCardCode => ("SPD-C9", "Byte 232", "reference design 11110 is reserved and design revision 111 is reserved, except that 0xFF is ZZ (no reference raw card)"),
        TempRangeCode => ("SPD-C10", "Byte 233", "operating temperature range (bits 7~4) is 0000 .. 1000; all others reserved"),
        DramRowsOnCamm => ("SPD-C11", "Byte 233 (NOTE: CAMM2 and SOCAMM2 contain 1 row of DRAMs)", "a CAMM2 or SOCAMM2 module codes 01 (1 row) in byte 233 bits 1~0"),
        BusWidthCodes => ("SPD-C12", "Byte 235", "sub-channels (7~5) 000 .. 011, bus width extension (4~3) 00 .. 10, primary bus width (2~0) 000 .. 011; all others reserved"),
        CammSubchannels => ("SPD-C13", "Bytes 13, 234, 235 (LPDDR5/5X CAMM2 and SOCAMM2: eight 16-bit sub-channels)", "a CAMM2 or SOCAMM2 module codes eight sub-channels (byte 235 bits 7~5 = 011) of 16 bits (byte 235 bits 2~0 = 001, byte 13 = 001)"),
        WidthAgree => ("SPD-C14", "defined here (Byte 13: the system sub-channel bus width, Byte 235)", "for a solder-down module the sub-channel width of byte 13 equals the primary bus width per sub-channel of byte 235"),
        VddqCapacitance => ("SPD-A1", "Annex A.8 byte 262", "the nominal VDDQ capacitance code (bits 4~0) is 00000 .. 10011; all others reserved"),
        VrRailCoding => ("SPD-A2", "Annex A.9 (LPDDR5/5X Power Rail Sourcing)", "a voltage regulator that sources the combined VDD2 rail (bit 3 = 1) codes VDD2L and VDD2H (bits 2 and 1) as 00"),
        DateBcd => ("SPD-M1", "Bytes 515~516", "the module manufacturing year and week are BCD: every nibble is 0 .. 9"),
        PartNumberChars => ("SPD-M2", "Bytes 521~550, Table 8", "the module part number uses only the ASCII subset of Table 8 (blank, ( ) - . 0-9 A-Z _ a-z)"),
    }
}

/// One violation: the rule and the first byte of the offending field.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Finding {
    pub rule: Rule,
    pub offset: u16,
    pub msg: String,
}

impl std::fmt::Display for Finding {
    /// `<ID> <Name> byte=<n>: <message>`
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{} {:?} byte={}: {}", self.rule.id(), self.rule, self.offset, self.msg)
    }
}

impl Rule {
    /// The rule with this catalogue ID (`SPD-S5`).
    pub fn from_id(id: &str) -> Option<Rule> {
        Rule::ALL.iter().copied().find(|r| r.id() == id)
    }
    /// Module kinds on which this rule can be broken without breaking another rule (the kinds the negative tests run on).
    pub fn neg_kinds(self) -> &'static [ModuleKind] {
        use ModuleKind::*;
        match self {
            Rule::SubChWidthCode | Rule::WidthAgree => &[SolderDown],
            Rule::DramRowsOnCamm | Rule::CammSubchannels => &[Camm2, Socamm2],
            Rule::VddqCapacitance => &[Camm2],
            Rule::VrRailCoding => &[Socamm2],
            _ => &[SolderDown, Camm2, Socamm2],
        }
    }
}

struct Ctx<'a> {
    s: &'a Spd,
    b: &'a [u8; IMAGE_LEN],
    kind: ModuleKind,
}

fn push(out: &mut Vec<Finding>, rule: Rule, offset: u16, msg: String) {
    out.push(Finding { rule, offset, msg });
}

/// Which rule judges a reserved row (kind R).
pub fn reserved_rule(f: &Field) -> Rule {
    let whole = f.hi == 7 && f.lo == 0;
    match f.first {
        128..=191 => Rule::Block2Zero,
        448..=509 => Rule::Block7Zero,
        0..=127 => {
            if whole {
                Rule::BaseReservedBytes
            } else {
                Rule::BaseReservedBits
            }
        }
        192..=239 => {
            if whole {
                Rule::CommonReservedBytes
            } else {
                Rule::CommonReservedBits
            }
        }
        _ => Rule::AnnexReserved,
    }
}

/// The mutation index of a reserved row (unique per row).
fn reserved_index(f: &Field) -> u32 {
    u32::from(f.first) * 8 + u32::from(f.lo)
}

fn odd_parity(b: u8) -> bool {
    b.count_ones() % 2 == 1
}

/// A device entry (Annex A.0 and the module annexes) for the device rules.
struct Slot {
    name: String,
    off: u16,
    inst: bool,
    mfr0: u8,
    mfr1: u8,
    /// (type code, highest defined code), when the entry has a type.
    ty: Option<(u8, u8)>,
    rev: u8,
    /// Every other bit of the entry, ORed: must be 0 when the device is not installed.
    other: u8,
}

fn slots(c: &Ctx) -> Vec<Slot> {
    let k = &c.s.common;
    let mut v = vec![Slot { name: "SPD".into(), off: 194, inst: k.spd_inst == 1, mfr0: k.spd_mfr0, mfr1: k.spd_mfr1, ty: Some((k.spd_type, 1)), rev: k.spd_rev, other: 0 }];
    let pm = [
        (198u16, k.pmic0_inst, k.pmic0_mfr0, k.pmic0_mfr1, k.pmic0_type, k.pmic0_rev),
        (202, k.pmic1_inst, k.pmic1_mfr0, k.pmic1_mfr1, k.pmic1_type, k.pmic1_rev),
        (206, k.pmic2_inst, k.pmic2_mfr0, k.pmic2_mfr1, k.pmic2_type, k.pmic2_rev),
    ];
    for (i, (off, inst, m0, m1, ty, rev)) in pm.into_iter().enumerate() {
        v.push(Slot { name: format!("PMIC {i}"), off, inst: inst == 1, mfr0: m0, mfr1: m1, ty: Some((ty, 6)), rev, other: 0 });
    }
    v.push(Slot {
        name: "thermal sensor".into(),
        off: 210,
        inst: k.ts0 | k.ts1 != 0,
        mfr0: k.ts_mfr0,
        mfr1: k.ts_mfr1,
        ty: Some((k.ts_type, 3)),
        rev: k.ts_rev,
        other: 0,
    });
    match &c.s.annex {
        Annex::Camm2(a) if c.kind == ModuleKind::Camm2 => {
            v.push(Slot { name: "clock driver 0".into(), off: 240, inst: a.ck0_inst == 1, mfr0: a.ck0_mfr0, mfr1: a.ck0_mfr1, ty: Some((a.ck0_type, 0)), rev: a.ck0_rev, other: 0 });
            v.push(Slot { name: "clock driver 1".into(), off: 244, inst: a.ck1_inst == 1, mfr0: a.ck1_mfr0, mfr1: a.ck1_mfr1, ty: Some((a.ck1_type, 0)), rev: a.ck1_rev, other: 0 });
        }
        Annex::Socamm2(a) if c.kind == ModuleKind::Socamm2 => {
            let vr = [
                (240u16, a.vr0_inst, a.vr0_mfr0, a.vr0_mfr1, a.vr0_rev, [a.vr0_vddq, a.vr0_vdd2, a.vr0_vdd2l, a.vr0_vdd2h, a.vr0_vdd1]),
                (244, a.vr1_inst, a.vr1_mfr0, a.vr1_mfr1, a.vr1_rev, [a.vr1_vddq, a.vr1_vdd2, a.vr1_vdd2l, a.vr1_vdd2h, a.vr1_vdd1]),
                (248, a.vr2_inst, a.vr2_mfr0, a.vr2_mfr1, a.vr2_rev, [a.vr2_vddq, a.vr2_vdd2, a.vr2_vdd2l, a.vr2_vdd2h, a.vr2_vdd1]),
                (252, a.vr3_inst, a.vr3_mfr0, a.vr3_mfr1, a.vr3_rev, [a.vr3_vddq, a.vr3_vdd2, a.vr3_vdd2l, a.vr3_vdd2h, a.vr3_vdd1]),
            ];
            for (i, (off, inst, m0, m1, rev, bits)) in vr.into_iter().enumerate() {
                v.push(Slot { name: format!("voltage regulator {i}"), off, inst: inst == 1, mfr0: m0, mfr1: m1, ty: None, rev, other: bits.iter().fold(0, |x, y| x | y) });
            }
        }
        _ => {}
    }
    v
}

fn run(c: &Ctx, rule: Rule) -> Vec<Finding> {
    let mut o = Vec::new();
    let (s, base, com) = (c.s, &c.s.base, &c.s.common);
    let id = rule.id();
    // `sk(i)`: sub-condition `i` of this rule is deleted by the mutation hook (always false in a normal build)
    let sk = |i: u32| skip(id, i);
    match rule {
        Rule::SizeCodeDefined => {
            let sc = i64::from(base.size_code);
            if sc < th(id, 0, 1) || sc > th(id, 1, 4) {
                push(&mut o, rule, 0, format!("size code {:03b}", base.size_code));
            }
        }
        Rule::SizeHoldsMap => {
            // only a defined code is judged here (an undefined one is SPD-S1)
            let sc = i64::from(base.size_code);
            if base.size_bytes().is_some() && sc < th(id, 0, 3) {
                push(&mut o, rule, 0, format!("{} bytes", base.size_bytes().unwrap_or(0)));
            }
        }
        Rule::RevUndefined => {
            if i64::from(c.b[1]) == th(id, 0, 0xFF) {
                push(&mut o, rule, 1, "0xFF".into());
            }
        }
        Rule::RevEncodingKnown => {
            if c.b[1] != 0xFF && i64::from(base.rev_enc) > th(id, 0, 1) {
                push(&mut o, rule, 1, format!("encoding level {}", base.rev_enc));
            }
        }
        Rule::Crc => {
            let want = crc::crc16(&c.b[..th(id, 0, crc::CRC_SPAN as i64) as usize]);
            if s.stored_crc() != want {
                push(&mut o, rule, 510, format!("stored {:#06x}, computed {want:#06x}", s.stored_crc()));
            }
        }
        Rule::Block2Zero
        | Rule::Block7Zero
        | Rule::BaseReservedBytes
        | Rule::BaseReservedBits
        | Rule::CommonReservedBytes
        | Rule::CommonReservedBits
        | Rule::AnnexReserved => {
            for f in FIELDS.iter().filter(|f| f.kind == Kind::R && c.kind.has(f.applies) && reserved_rule(f) == rule) {
                if sk(reserved_index(f)) {
                    continue;
                }
                for i in usize::from(f.first)..=usize::from(f.last) {
                    if c.b[i] & f.mask() != 0 {
                        push(&mut o, rule, i as u16, format!("{} = {:#04x}", f.id, c.b[i] & f.mask()));
                    }
                }
            }
        }
        Rule::DramKey => {
            if !((!sk(0) && base.key_dram == 0x13) || (!sk(1) && base.key_dram == 0x15)) {
                push(&mut o, rule, 2, format!("{:#04x}", base.key_dram));
            }
        }
        Rule::ModuleTypeHasAnnex => {
            let ok = (!sk(0) && c.kind == ModuleKind::SolderDown) || (!sk(1) && c.kind == ModuleKind::Camm2) || (!sk(2) && c.kind == ModuleKind::Socamm2);
            if !ok {
                push(&mut o, rule, 3, format!("module type {:#x}", base.module_type));
            }
        }
        Rule::HybridCoding => {
            if (!sk(0) && i64::from(base.hybrid_media) > th(id, 0, 2)) || (!sk(1) && (base.hybrid == 1) != (base.hybrid_media != 0)) {
                push(&mut o, rule, 3, format!("hybrid {} media {:03b}", base.hybrid, base.hybrid_media));
            }
        }
        Rule::DensityCode => {
            if !(th(id, 1, 2)..=th(id, 0, 11)).contains(&i64::from(base.density)) {
                push(&mut o, rule, 4, format!("{:04b}", base.density));
            }
        }
        Rule::BankGroupBits => {
            if i64::from(base.bank_groups) == th(id, 0, 3) {
                push(&mut o, rule, 4, "11".into());
            }
        }
        Rule::BankAddrBits => {
            if i64::from(base.bank_addr) == th(id, 0, 3) {
                push(&mut o, rule, 4, "11".into());
            }
        }
        Rule::RowBits => {
            if i64::from(base.rows) > th(id, 0, 6) {
                push(&mut o, rule, 5, format!("{:03b}", base.rows));
            }
        }
        Rule::BankColBits => {
            if i64::from(base.bank_col) > th(id, 0, 1) {
                push(&mut o, rule, 5, format!("{:03b}", base.bank_col));
            }
        }
        Rule::PkgDqRatio => {
            let ok = [0u8, 1, 2, 4, 6].iter().enumerate().any(|(i, v)| !sk(i as u32) && base.dq_ratio == *v);
            if !ok {
                push(&mut o, rule, 6, format!("{:03b}", base.dq_ratio));
            }
        }
        Rule::MonolithicOneDie => {
            if base.nonmono == 0 && ((!sk(0) && base.dies != 0) || (!sk(1) && base.loading_idx != 0)) {
                push(&mut o, rule, 6, format!("monolithic with dies code {:03b}, loading index {}", base.dies, base.loading_idx));
            }
        }
        Rule::PprCode => {
            if i64::from(base.ppr) > th(id, 0, 1) {
                push(&mut o, rule, 9, format!("{:02b}", base.ppr));
            }
        }
        Rule::DieWidthCode => {
            if i64::from(base.die_width) > th(id, 0, 3) {
                push(&mut o, rule, 12, format!("{:03b}", base.die_width));
            }
        }
        Rule::PkgRanksCode => {
            if i64::from(base.pkg_ranks) > th(id, 0, 3) {
                push(&mut o, rule, 12, format!("{:03b}", base.pkg_ranks));
            }
        }
        Rule::RanksAgree => {
            // only a valid byte 12 code is compared (an invalid one is SPD-D10)
            if i64::from(base.pkg_ranks) <= th(id, 0, 3) && base.pkg_ranks != com.mod_ranks {
                push(&mut o, rule, 12, format!("byte 12 ranks code {} vs byte 234 {}", base.pkg_ranks, com.mod_ranks));
            }
        }
        Rule::SubChWidthCode => {
            if !((!sk(0) && base.subch_width == 1) || (!sk(1) && base.subch_width == 2)) {
                push(&mut o, rule, 13, format!("{:03b}", base.subch_width));
            }
        }
        Rule::LoadingCodes => {
            if base.loading_idx == 1
                && ((!sk(0) && i64::from(base.load_dq) > th(id, 0, 2)) || (!sk(1) && i64::from(base.load_ca) > th(id, 1, 3)) || (!sk(2) && i64::from(base.load_cs) > th(id, 2, 3)))
            {
                push(&mut o, rule, 16, format!("dq {:02b} ca {:03b} cs {:03b}", base.load_dq, base.load_ca, base.load_cs));
            }
        }
        Rule::LoadingUnused => {
            if base.loading_idx == 0 && c.b[16] != 0 {
                push(&mut o, rule, 16, format!("{:#04x}", c.b[16]));
            }
        }
        Rule::TimebaseCoding => {
            if (!sk(0) && base.mtb != 0) || (!sk(1) && base.ftb != 0) {
                push(&mut o, rule, 17, format!("mtb {:02b} ftb {:02b}", base.mtb, base.ftb));
            }
        }
        Rule::TimingNonZero => {
            let z = th(id, 0, 0);
            let list: [(&str, u16, i64); 8] = [
                ("tCKAVGmin", 18, i64::from(base.tck_min_mtb)),
                ("tCKAVGmax", 19, i64::from(base.tck_max_mtb)),
                ("tAAmin", 24, i64::from(base.taa_mtb)),
                ("tRCDmin", 26, i64::from(base.trcd_mtb)),
                ("tRPabmin", 27, i64::from(base.trpab_mtb)),
                ("tRPpbmin", 28, i64::from(base.trppb_mtb)),
                ("tRFCabmin", 29, i64::from(base.trfcab_mtb())),
                ("tRFCpbmin", 31, i64::from(base.trfcpb_mtb())),
            ];
            for (i, (n, off, v)) in list.into_iter().enumerate() {
                if !sk(i as u32) && v <= z {
                    push(&mut o, rule, off, format!("{n} is 0 MTB"));
                }
            }
        }
        Rule::TckMaxCoding => {
            if !sk(2) && base.tck_max_mtb != 0 && ((!sk(0) && base.tck_max_mtb != 0xFF) || (!sk(1) && base.tck_max_ftb != 0x7F)) {
                push(&mut o, rule, 19, format!("byte 19 {:#04x}, byte 124 {:#04x}", base.tck_max_mtb, base.tck_max_ftb));
            }
        }
        Rule::FtbNotPositive | Rule::FtbWithinMtb => {
            let list: [(&str, u16, u8); 5] = [
                ("tCKAVGmin", 125, base.tck_min_ftb),
                ("tAAmin", 123, base.taa_ftb),
                ("tRCDmin", 122, base.trcd_ftb),
                ("tRPabmin", 121, base.trpab_ftb),
                ("tRPpbmin", 120, base.trppb_ftb),
            ];
            for (i, (n, off, v)) in list.into_iter().enumerate() {
                let v = i64::from(v as i8);
                if sk(i as u32) {
                    continue;
                }
                if rule == Rule::FtbNotPositive && v > th(id, 0, 0) {
                    push(&mut o, rule, off, format!("{n} FTB {v}"));
                }
                if rule == Rule::FtbWithinMtb && v < th(id, 0, -124) {
                    push(&mut o, rule, off, format!("{n} FTB {v}"));
                }
            }
        }
        Rule::AnnexRevUndefined => {
            if i64::from(c.b[192]) == th(id, 0, 0xFF) {
                push(&mut o, rule, 192, "0xFF".into());
            }
        }
        Rule::AnnexEncodingKnown => {
            if c.b[192] != 0xFF && i64::from(com.annex_enc) > th(id, 0, 1) {
                push(&mut o, rule, 192, format!("encoding level {}", com.annex_enc));
            }
        }
        Rule::HashSeq => {
            if i64::from(com.hash_seq) > th(id, 0, 1) {
                push(&mut o, rule, 193, format!("{:03b}", com.hash_seq));
            }
        }
        Rule::DeviceTypeCode => {
            for (i, sl) in slots(c).into_iter().enumerate() {
                if let Some((t, max)) = sl.ty
                    && !sk(i as u32)
                    && i64::from(t) > th(id, i as u32, i64::from(max))
                {
                    push(&mut o, rule, sl.off + 2, format!("{} type code {t:04b}", sl.name));
                }
            }
        }
        Rule::NotInstalledZero => {
            for sl in slots(c) {
                let ty = sl.ty.map_or(0, |t| t.0);
                let data = (!sk(0) && sl.mfr0 != 0) || (!sk(1) && sl.mfr1 != 0) || (!sk(2) && ty != 0) || (!sk(3) && sl.rev != 0) || (!sk(4) && sl.other != 0);
                if !sl.inst && data {
                    push(&mut o, rule, sl.off, format!("{} is not installed but has data", sl.name));
                }
            }
        }
        Rule::MfrIdParity => {
            let mut ids: Vec<(String, u16, u8)> = slots(c).into_iter().filter(|s| s.inst).map(|s| (s.name, s.off, s.mfr0)).collect();
            ids.push(("module manufacturer".into(), 512, s.tail.mod_mfr0));
            ids.push(("DRAM manufacturer".into(), 552, s.tail.dram_mfr0));
            for (n, off, v) in ids {
                if !sk(u32::from(off)) && !odd_parity(v) {
                    push(&mut o, rule, off, format!("{n} ID byte {v:#04x} has even parity"));
                }
            }
        }
        Rule::MfrIdLastByte => {
            let mut ids: Vec<(String, u16, u8)> = slots(c).into_iter().filter(|s| s.inst).map(|s| (s.name, s.off + 1, s.mfr1)).collect();
            ids.push(("module manufacturer".into(), 513, s.tail.mod_mfr1));
            ids.push(("DRAM manufacturer".into(), 553, s.tail.dram_mfr1));
            for (n, off, v) in ids {
                if !sk(u32::from(off)) && i64::from(v) == th(id, 0, 0) {
                    push(&mut o, rule, off, format!("{n} ID second byte is 0"));
                }
            }
        }
        Rule::DeviceRevBcd => {
            for sl in slots(c).into_iter().filter(|s| s.inst) {
                if (!sk(0) && i64::from(sl.rev >> 4) > th(id, 0, 9)) || (!sk(1) && i64::from(sl.rev & 15) > th(id, 1, 9)) {
                    push(&mut o, rule, sl.off + 3, format!("{} revision {:#04x}", sl.name, sl.rev));
                }
            }
        }
        Rule::RawCardCode => {
            let whole = (com.card_rev << 5) | com.card_ref;
            let exempt = !sk(2) && whole == 0xFF;
            if !exempt && ((!sk(0) && com.card_ref == 0b11110) || (!sk(1) && com.card_rev == 7)) {
                push(&mut o, rule, 232, format!("{whole:#04x}"));
            }
        }
        Rule::TempRangeCode => {
            if i64::from(com.temp_range) > th(id, 0, 8) {
                push(&mut o, rule, 233, format!("{:04b}", com.temp_range));
            }
        }
        Rule::DramRowsOnCamm => {
            if ((!sk(0) && c.kind == ModuleKind::Camm2) || (!sk(1) && c.kind == ModuleKind::Socamm2)) && i64::from(com.dram_rows) != th(id, 0, 1) {
                push(&mut o, rule, 233, format!("rows code {:02b}", com.dram_rows));
            }
        }
        Rule::BusWidthCodes => {
            if (!sk(0) && i64::from(com.subchannels) > th(id, 0, 3)) || (!sk(1) && i64::from(com.bus_ext) > th(id, 1, 2)) || (!sk(2) && i64::from(com.bus_width) > th(id, 2, 3)) {
                push(&mut o, rule, 235, format!("{:03b} {:02b} {:03b}", com.subchannels, com.bus_ext, com.bus_width));
            }
        }
        Rule::CammSubchannels => {
            if matches!(c.kind, ModuleKind::Camm2 | ModuleKind::Socamm2)
                && ((!sk(0) && i64::from(com.subchannels) != th(id, 0, 3)) || (!sk(1) && i64::from(com.bus_width) != th(id, 1, 1)) || (!sk(2) && i64::from(base.subch_width) != th(id, 2, 1)))
            {
                push(&mut o, rule, 235, format!("sub-channels {:03b}, width {:03b}, byte 13 {:03b}", com.subchannels, com.bus_width, base.subch_width));
            }
        }
        Rule::WidthAgree => {
            if c.kind == ModuleKind::SolderDown && matches!(base.subch_width, 1 | 2) && com.bus_width <= 3 && base.subch_width != com.bus_width {
                push(&mut o, rule, 13, format!("byte 13 {:03b} vs byte 235 {:03b}", base.subch_width, com.bus_width));
            }
        }
        Rule::VddqCapacitance => {
            if let Annex::Camm2(a) = &s.annex
                && c.kind == ModuleKind::Camm2
                && i64::from(a.vddq_cap) > th(id, 0, 19)
            {
                push(&mut o, rule, 262, format!("{:05b}", a.vddq_cap));
            }
        }
        Rule::VrRailCoding => {
            if let Annex::Socamm2(a) = &s.annex
                && c.kind == ModuleKind::Socamm2
            {
                let vrs = [
                    (240u16, a.vr0_inst, a.vr0_vdd2, a.vr0_vdd2l, a.vr0_vdd2h),
                    (244, a.vr1_inst, a.vr1_vdd2, a.vr1_vdd2l, a.vr1_vdd2h),
                    (248, a.vr2_inst, a.vr2_vdd2, a.vr2_vdd2l, a.vr2_vdd2h),
                    (252, a.vr3_inst, a.vr3_vdd2, a.vr3_vdd2l, a.vr3_vdd2h),
                ];
                for (i, (off, inst, comb, l, h)) in vrs.into_iter().enumerate() {
                    let i = i as u32 * 3;
                    if !sk(i) && inst == 1 && comb == 1 && ((!sk(i + 1) && l != 0) || (!sk(i + 2) && h != 0)) {
                        push(&mut o, rule, off + 2, "combined VDD2 with VDD2L / VDD2H set".into());
                    }
                }
            }
        }
        Rule::DateBcd => {
            for (i, v) in s.tail.mod_date.iter().enumerate() {
                if (!sk(0) && i64::from(v >> 4) > th(id, 0, 9)) || (!sk(1) && i64::from(v & 15) > th(id, 1, 9)) {
                    push(&mut o, rule, 515 + i as u16, format!("{v:#04x} is not BCD"));
                }
            }
        }
        Rule::PartNumberChars => {
            for (i, v) in s.tail.mod_part.iter().enumerate().take(th(id, 0, 30) as usize) {
                let ranges: [(u8, u8); 9] = [(0x20, 0x20), (0x28, 0x28), (0x29, 0x29), (0x2D, 0x2D), (0x2E, 0x2E), (0x30, 0x39), (0x41, 0x5A), (0x5F, 0x5F), (0x61, 0x7A)];
                let ok = ranges.iter().enumerate().any(|(k, (lo, hi))| !sk(k as u32) && (*lo..=*hi).contains(v));
                if !ok {
                    push(&mut o, rule, 521 + i as u16, format!("{v:#04x} is not in Table 8"));
                }
            }
        }
    }
    o
}

/// Judge 1024 bytes (an `Err` only for a wrong length). Findings are in rule order, then byte order.
pub fn check(bytes: &[u8]) -> Result<Vec<Finding>, crate::image::LenError> {
    let s = Spd::from_bytes(bytes)?;
    Ok(check_spd(&s))
}

/// Judge a decoded image (it is encoded first, so a field edited out of step with the key bytes is judged as the bytes read).
pub fn check_spd(s: &Spd) -> Vec<Finding> {
    let b = s.to_bytes();
    let s = Spd::from_bytes(&b).expect("1024 bytes");
    let c = Ctx { s: &s, b: &b, kind: s.kind() };
    let mut out = Vec::new();
    for &r in Rule::ALL {
        let mut v = run(&c, r);
        mut_apply(r.id(), &mut v);
        out.extend(v);
    }
    out
}

/// The set of rules a list of findings names.
pub fn rules_of(f: &[Finding]) -> Vec<Rule> {
    let mut r: Vec<Rule> = f.iter().map(|x| x.rule).collect();
    r.sort_unstable();
    r.dedup();
    r
}

/// Break exactly `rule` in the reference image of `kind` (the CRC is recomputed unless the rule is the CRC rule). None when the rule
/// cannot be broken in isolation on that kind (see [`Rule::neg_kinds`]).
pub fn negative(rule: Rule, kind: ModuleKind) -> Option<[u8; IMAGE_LEN]> {
    if !rule.neg_kinds().contains(&kind) {
        return None;
    }
    let mut s = part::reference(kind);
    corrupt(rule, &mut s);
    if rule != Rule::Crc {
        s.seal();
    }
    Some(s.to_bytes())
}

fn corrupt(rule: Rule, s: &mut Spd) {
    let (b, c) = (&mut s.base, &mut s.common);
    match rule {
        Rule::SizeCodeDefined => b.size_code = 5,
        Rule::SizeHoldsMap => b.size_code = 1,
        Rule::RevUndefined => {
            b.rev_enc = 0xF;
            b.rev_add = 0xF;
        }
        Rule::RevEncodingKnown => b.rev_enc = 2,
        Rule::Crc => s.tail.crc_lsb ^= 1,
        Rule::Block2Zero => b.block2[10] = 1,
        Rule::Block7Zero => s.tail.block7_rsv[0] = 1,
        Rule::BaseReservedBytes => b.rsv25 = 1,
        Rule::BaseReservedBits => b.rsv5 = 1,
        Rule::CommonReservedBytes => c.rsv236_239[0] = 1,
        Rule::CommonReservedBits => c.rsv233 = 1,
        Rule::AnnexReserved => match &mut s.annex {
            Annex::Solder(a) => a.rsv[0] = 1,
            Annex::Camm2(a) => a.rsv3[0] = 1,
            Annex::Socamm2(a) => a.rsv[0] = 1,
            Annex::Other(a) => a.raw[0] = 1,
        },
        Rule::DramKey => b.key_dram = 0x12,
        Rule::ModuleTypeHasAnnex => b.module_type = 1,
        Rule::HybridCoding => {
            b.hybrid = 1;
            b.hybrid_media = 0;
        }
        Rule::DensityCode => b.density = 0,
        Rule::BankGroupBits => b.bank_groups = 3,
        Rule::BankAddrBits => b.bank_addr = 3,
        Rule::RowBits => b.rows = 7,
        Rule::BankColBits => b.bank_col = 2,
        Rule::PkgDqRatio => b.dq_ratio = 3,
        Rule::MonolithicOneDie => {
            b.nonmono = 0;
            b.dies = 1;
            b.loading_idx = 0;
            b.load_dq = 0;
            b.load_ca = 0;
            b.load_cs = 0;
        }
        Rule::PprCode => b.ppr = 2,
        Rule::DieWidthCode => b.die_width = 4,
        Rule::PkgRanksCode => b.pkg_ranks = 4,
        Rule::RanksAgree => b.pkg_ranks = (c.mod_ranks + 1) & 3,
        Rule::SubChWidthCode => b.subch_width = 3,
        Rule::LoadingCodes => {
            b.nonmono = 1;
            b.dies = 1;
            b.loading_idx = 1;
            b.load_dq = 3;
        }
        Rule::LoadingUnused => {
            b.loading_idx = 0;
            b.nonmono = 0;
            b.dies = 0;
            b.load_dq = 1;
        }
        Rule::TimebaseCoding => b.mtb = 1,
        Rule::TimingNonZero => b.taa_mtb = 0,
        Rule::TckMaxCoding => b.tck_max_mtb = 0xFE,
        Rule::FtbNotPositive => b.trcd_ftb = 1,
        Rule::FtbWithinMtb => b.trcd_ftb = 0x83,
        Rule::AnnexRevUndefined => {
            c.annex_enc = 0xF;
            c.annex_add = 0xF;
        }
        Rule::AnnexEncodingKnown => c.annex_enc = 2,
        Rule::HashSeq => c.hash_seq = 2,
        Rule::DeviceTypeCode => c.spd_type = 2,
        Rule::NotInstalledZero => c.pmic2_rev = 0x10,
        Rule::MfrIdParity => s.tail.mod_mfr0 ^= 0x80,
        Rule::MfrIdLastByte => s.tail.mod_mfr1 = 0,
        Rule::DeviceRevBcd => c.spd_rev = 0x1A,
        Rule::RawCardCode => c.card_ref = 0b11110,
        Rule::TempRangeCode => c.temp_range = 9,
        Rule::DramRowsOnCamm => c.dram_rows = 2,
        Rule::BusWidthCodes => c.bus_ext = 3,
        Rule::CammSubchannels => c.subchannels = 2,
        Rule::WidthAgree => c.bus_width = 2,
        Rule::VddqCapacitance => {
            if let Annex::Camm2(a) = &mut s.annex {
                a.vddq_cap = 20;
            }
        }
        Rule::VrRailCoding => {
            if let Annex::Socamm2(a) = &mut s.annex {
                a.vr0_inst = 1;
                a.vr0_vdd2 = 1;
                a.vr0_vdd2l = 1;
            }
        }
        Rule::DateBcd => s.tail.mod_date[0] = 0x1A,
        Rule::PartNumberChars => s.tail.mod_part[0] = b'!',
    }
}
