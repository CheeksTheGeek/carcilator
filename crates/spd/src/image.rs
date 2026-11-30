// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The typed SPD image: every field of `fieldtab.rs` is a named member of exactly one section struct, so `decode` and `encode` are
//! lossless for ANY 1024 bytes (reserved bits and codes are kept as they are; rules, not the decoder, judge them).
//!
//! Sections: [`Base`] (bytes 0~191), [`Common`] (192~239), [`Annex`] (240~447, by key byte 3), [`Tail`] (448~1023).

use crate::crc;
use crate::layout::{Field, IMAGE_LEN, ModuleKind, field, get8, put8};

/// A member stored in one field-table row.
pub trait Raw: Sized {
    fn zero() -> Self;
    fn load(buf: &[u8], f: &Field) -> Self;
    fn store(&self, buf: &mut [u8], f: &Field);
}

impl Raw for u8 {
    fn zero() -> u8 {
        0
    }
    fn load(buf: &[u8], f: &Field) -> u8 {
        assert_eq!(f.first, f.last, "{}: a scalar member needs a one byte row", f.id);
        get8(buf, f)
    }
    fn store(&self, buf: &mut [u8], f: &Field) {
        put8(buf, f, *self);
    }
}

impl<const N: usize> Raw for [u8; N] {
    fn zero() -> [u8; N] {
        [0; N]
    }
    fn load(buf: &[u8], f: &Field) -> [u8; N] {
        assert!(f.hi == 7 && f.lo == 0 && f.bytes() == N, "{}: an array member needs a whole-byte row of {N} bytes", f.id);
        let mut a = [0; N];
        a.copy_from_slice(&buf[usize::from(f.first)..=usize::from(f.last)]);
        a
    }
    fn store(&self, buf: &mut [u8], f: &Field) {
        buf[usize::from(f.first)..=usize::from(f.last)].copy_from_slice(self);
    }
}

macro_rules! section {
    ($(#[$m:meta])* $name:ident { $($(#[$fm:meta])* $f:ident : $t:ty = $id:literal,)* }) => {
        $(#[$m])*
        #[derive(Clone, Debug, PartialEq, Eq)]
        pub struct $name { $($(#[$fm])* pub $f: $t,)* }
        impl $name {
            /// The field-table ids of the members, in order.
            pub const IDS: &'static [&'static str] = &[$($id),*];
            pub fn zero() -> $name {
                $name { $($f: <$t as Raw>::zero(),)* }
            }
            pub fn decode(buf: &[u8]) -> $name {
                $name { $($f: <$t as Raw>::load(buf, field($id)),)* }
            }
            pub fn encode(&self, buf: &mut [u8]) {
                $(self.$f.store(buf, field($id));)*
            }
        }
    };
}

section! {
    /// Blocks 0~2 (bytes 0~191): general configuration section, Table 9, and the reserved block 2.
    Base {
        size_code: u8 = "size_code",
        beta4: u8 = "beta4",
        beta30: u8 = "beta30",
        rev_enc: u8 = "rev_enc",
        rev_add: u8 = "rev_add",
        key_dram: u8 = "key_dram",
        hybrid: u8 = "hybrid",
        hybrid_media: u8 = "hybrid_media",
        module_type: u8 = "module_type",
        bank_groups: u8 = "bank_groups",
        bank_addr: u8 = "bank_addr",
        density: u8 = "density",
        rsv5: u8 = "rsv5",
        rows: u8 = "rows",
        bank_col: u8 = "bank_col",
        nonmono: u8 = "nonmono",
        dies: u8 = "dies",
        dq_ratio: u8 = "dq_ratio",
        loading_idx: u8 = "loading_idx",
        rsv7_8: [u8; 2] = "rsv7_8",
        ppr: u8 = "ppr",
        soft_ppr: u8 = "soft_ppr",
        rsv9: u8 = "rsv9",
        rsv10_11: [u8; 2] = "rsv10_11",
        rsv12: u8 = "rsv12",
        byte_mode: u8 = "byte_mode",
        pkg_ranks: u8 = "pkg_ranks",
        die_width: u8 = "die_width",
        rsv13: u8 = "rsv13",
        subch_width: u8 = "subch_width",
        rsv14_15: [u8; 2] = "rsv14_15",
        load_dq: u8 = "load_dq",
        load_ca: u8 = "load_ca",
        load_cs: u8 = "load_cs",
        rsv17: u8 = "rsv17",
        mtb: u8 = "mtb",
        ftb: u8 = "ftb",
        tck_min_mtb: u8 = "tck_min_mtb",
        tck_max_mtb: u8 = "tck_max_mtb",
        rsv20_23: [u8; 4] = "rsv20_23",
        taa_mtb: u8 = "taa_mtb",
        rsv25: u8 = "rsv25",
        trcd_mtb: u8 = "trcd_mtb",
        trpab_mtb: u8 = "trpab_mtb",
        trppb_mtb: u8 = "trppb_mtb",
        trfcab_lsb: u8 = "trfcab_lsb",
        trfcab_msb: u8 = "trfcab_msb",
        trfcpb_lsb: u8 = "trfcpb_lsb",
        trfcpb_msb: u8 = "trfcpb_msb",
        rsv33_119: [u8; 87] = "rsv33_119",
        trppb_ftb: u8 = "trppb_ftb",
        trpab_ftb: u8 = "trpab_ftb",
        trcd_ftb: u8 = "trcd_ftb",
        taa_ftb: u8 = "taa_ftb",
        tck_max_ftb: u8 = "tck_max_ftb",
        tck_min_ftb: u8 = "tck_min_ftb",
        rsv126_127: [u8; 2] = "rsv126_127",
        block2: [u8; 64] = "block2",
    }
}

section! {
    /// Annex A.0 (bytes 192~239): the common module bytes, Table 10.
    Common {
        annex_enc: u8 = "annex_enc",
        annex_add: u8 = "annex_add",
        rsv193: u8 = "rsv193",
        hash_seq: u8 = "hash_seq",
        spd_mfr0: u8 = "spd_mfr0",
        spd_mfr1: u8 = "spd_mfr1",
        spd_inst: u8 = "spd_inst",
        spd_rsv: u8 = "spd_rsv",
        spd_type: u8 = "spd_type",
        spd_rev: u8 = "spd_rev",
        pmic0_mfr0: u8 = "pmic0_mfr0",
        pmic0_mfr1: u8 = "pmic0_mfr1",
        pmic0_inst: u8 = "pmic0_inst",
        pmic0_rsv: u8 = "pmic0_rsv",
        pmic0_type: u8 = "pmic0_type",
        pmic0_rev: u8 = "pmic0_rev",
        pmic1_mfr0: u8 = "pmic1_mfr0",
        pmic1_mfr1: u8 = "pmic1_mfr1",
        pmic1_inst: u8 = "pmic1_inst",
        pmic1_rsv: u8 = "pmic1_rsv",
        pmic1_type: u8 = "pmic1_type",
        pmic1_rev: u8 = "pmic1_rev",
        pmic2_mfr0: u8 = "pmic2_mfr0",
        pmic2_mfr1: u8 = "pmic2_mfr1",
        pmic2_inst: u8 = "pmic2_inst",
        pmic2_rsv: u8 = "pmic2_rsv",
        pmic2_type: u8 = "pmic2_type",
        pmic2_rev: u8 = "pmic2_rev",
        ts_mfr0: u8 = "ts_mfr0",
        ts_mfr1: u8 = "ts_mfr1",
        ts0: u8 = "ts0",
        ts1: u8 = "ts1",
        ts_rsv: u8 = "ts_rsv",
        ts_type: u8 = "ts_type",
        ts_rev: u8 = "ts_rev",
        rsv214_228: [u8; 15] = "rsv214_228",
        rsv229: u8 = "rsv229",
        tvs_mgmt: u8 = "tvs_mgmt",
        tvs_bulk: u8 = "tvs_bulk",
        fuse_bulk: u8 = "fuse_bulk",
        rsv230: u8 = "rsv230",
        height: u8 = "height",
        thick_back: u8 = "thick_back",
        thick_front: u8 = "thick_front",
        card_rev: u8 = "card_rev",
        card_ref: u8 = "card_ref",
        temp_range: u8 = "temp_range",
        rsv233: u8 = "rsv233",
        heat_spreader: u8 = "heat_spreader",
        dram_rows: u8 = "dram_rows",
        rsv234a: u8 = "rsv234a",
        rank_mix: u8 = "rank_mix",
        mod_ranks: u8 = "mod_ranks",
        rsv234b: u8 = "rsv234b",
        subchannels: u8 = "subchannels",
        bus_ext: u8 = "bus_ext",
        bus_width: u8 = "bus_width",
        rsv236_239: [u8; 4] = "rsv236_239",
    }
}

section! {
    /// Annex A.1, solder down (bytes 240~447): reserved.
    SolderAnnex {
        rsv: [u8; 208] = "a1_rsv",
    }
}

section! {
    /// Annex A.8, CAMM2 (bytes 240~447).
    Camm2Annex {
        ck0_mfr0: u8 = "ck0_mfr0",
        ck0_mfr1: u8 = "ck0_mfr1",
        ck0_inst: u8 = "ck0_inst",
        ck0_rsv: u8 = "ck0_rsv",
        ck0_type: u8 = "ck0_type",
        ck0_rev: u8 = "ck0_rev",
        ck1_mfr0: u8 = "ck1_mfr0",
        ck1_mfr1: u8 = "ck1_mfr1",
        ck1_inst: u8 = "ck1_inst",
        ck1_rsv: u8 = "ck1_rsv",
        ck1_type: u8 = "ck1_type",
        ck1_rev: u8 = "ck1_rev",
        rsv1: [u8; 14] = "a8_rsv1",
        rsv2: u8 = "a8_rsv2",
        vddq_cap: u8 = "vddq_cap",
        rsv3: [u8; 185] = "a8_rsv3",
    }
}

section! {
    /// Annex A.9, SOCAMM2 (bytes 240~447).
    Socamm2Annex {
        vr0_mfr0: u8 = "vr0_mfr0",
        vr0_mfr1: u8 = "vr0_mfr1",
        vr0_inst: u8 = "vr0_inst",
        vr0_rsv: u8 = "vr0_rsv",
        vr0_vddq: u8 = "vr0_vddq",
        vr0_vdd2: u8 = "vr0_vdd2",
        vr0_vdd2l: u8 = "vr0_vdd2l",
        vr0_vdd2h: u8 = "vr0_vdd2h",
        vr0_vdd1: u8 = "vr0_vdd1",
        vr0_rev: u8 = "vr0_rev",
        vr1_mfr0: u8 = "vr1_mfr0",
        vr1_mfr1: u8 = "vr1_mfr1",
        vr1_inst: u8 = "vr1_inst",
        vr1_rsv: u8 = "vr1_rsv",
        vr1_vddq: u8 = "vr1_vddq",
        vr1_vdd2: u8 = "vr1_vdd2",
        vr1_vdd2l: u8 = "vr1_vdd2l",
        vr1_vdd2h: u8 = "vr1_vdd2h",
        vr1_vdd1: u8 = "vr1_vdd1",
        vr1_rev: u8 = "vr1_rev",
        vr2_mfr0: u8 = "vr2_mfr0",
        vr2_mfr1: u8 = "vr2_mfr1",
        vr2_inst: u8 = "vr2_inst",
        vr2_rsv: u8 = "vr2_rsv",
        vr2_vddq: u8 = "vr2_vddq",
        vr2_vdd2: u8 = "vr2_vdd2",
        vr2_vdd2l: u8 = "vr2_vdd2l",
        vr2_vdd2h: u8 = "vr2_vdd2h",
        vr2_vdd1: u8 = "vr2_vdd1",
        vr2_rev: u8 = "vr2_rev",
        vr3_mfr0: u8 = "vr3_mfr0",
        vr3_mfr1: u8 = "vr3_mfr1",
        vr3_inst: u8 = "vr3_inst",
        vr3_rsv: u8 = "vr3_rsv",
        vr3_vddq: u8 = "vr3_vddq",
        vr3_vdd2: u8 = "vr3_vdd2",
        vr3_vdd2l: u8 = "vr3_vdd2l",
        vr3_vdd2h: u8 = "vr3_vdd2h",
        vr3_vdd1: u8 = "vr3_vdd1",
        vr3_rev: u8 = "vr3_rev",
        rsv: [u8; 192] = "a9_rsv",
    }
}

section! {
    /// Bytes 240~447 of a module type without an annex in this revision.
    OtherAnnex {
        raw: [u8; 208] = "annex_other",
    }
}

section! {
    /// Blocks 7~15 (bytes 448~1023): reserved, CRC, manufacturing information, end-user area.
    Tail {
        block7_rsv: [u8; 62] = "block7_rsv",
        crc_lsb: u8 = "crc_lsb",
        crc_msb: u8 = "crc_msb",
        mod_mfr0: u8 = "mod_mfr0",
        mod_mfr1: u8 = "mod_mfr1",
        mod_loc: u8 = "mod_loc",
        mod_date: [u8; 2] = "mod_date",
        mod_serial: [u8; 4] = "mod_serial",
        mod_part: [u8; 30] = "mod_part",
        mod_rev: u8 = "mod_rev",
        dram_mfr0: u8 = "dram_mfr0",
        dram_mfr1: u8 = "dram_mfr1",
        dram_step: u8 = "dram_step",
        mod_data: [u8; 85] = "mod_data",
        user: [u8; 384] = "user",
    }
}

/// Bytes 240~447, laid out by the module type.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Annex {
    Solder(SolderAnnex),
    Camm2(Camm2Annex),
    Socamm2(Socamm2Annex),
    Other(OtherAnnex),
}

impl Annex {
    pub fn kind(&self) -> ModuleKind {
        match self {
            Annex::Solder(_) => ModuleKind::SolderDown,
            Annex::Camm2(_) => ModuleKind::Camm2,
            Annex::Socamm2(_) => ModuleKind::Socamm2,
            Annex::Other(_) => ModuleKind::Other(0),
        }
    }
    pub fn decode(kind: ModuleKind, buf: &[u8]) -> Annex {
        match kind {
            ModuleKind::SolderDown => Annex::Solder(SolderAnnex::decode(buf)),
            ModuleKind::Camm2 => Annex::Camm2(Camm2Annex::decode(buf)),
            ModuleKind::Socamm2 => Annex::Socamm2(Socamm2Annex::decode(buf)),
            ModuleKind::Other(_) => Annex::Other(OtherAnnex::decode(buf)),
        }
    }
    pub fn encode(&self, buf: &mut [u8]) {
        match self {
            Annex::Solder(a) => a.encode(buf),
            Annex::Camm2(a) => a.encode(buf),
            Annex::Socamm2(a) => a.encode(buf),
            Annex::Other(a) => a.encode(buf),
        }
    }
}

/// The wrong number of bytes was handed to [`Spd::from_bytes`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LenError(pub usize);

/// A whole SPD image.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Spd {
    pub base: Base,
    pub common: Common,
    pub annex: Annex,
    pub tail: Tail,
}

impl Spd {
    /// Decode 1024 bytes (any content: nothing is judged here, see [`crate::rules::check`]).
    pub fn from_bytes(b: &[u8]) -> Result<Spd, LenError> {
        if b.len() != IMAGE_LEN {
            return Err(LenError(b.len()));
        }
        let base = Base::decode(b);
        let kind = ModuleKind::from_code(base.module_type);
        Ok(Spd { common: Common::decode(b), annex: Annex::decode(kind, b), tail: Tail::decode(b), base })
    }

    pub fn to_bytes(&self) -> [u8; IMAGE_LEN] {
        let mut b = [0u8; IMAGE_LEN];
        self.base.encode(&mut b);
        self.common.encode(&mut b);
        self.annex.encode(&mut b);
        self.tail.encode(&mut b);
        b
    }

    /// The module type from key byte 3.
    pub fn kind(&self) -> ModuleKind {
        ModuleKind::from_code(self.base.module_type)
    }

    /// The CRC the image should carry: over bytes 0~509 of the encoded image.
    pub fn computed_crc(&self) -> u16 {
        crc::image_crc(&self.to_bytes())
    }

    /// The CRC stored in bytes 510 (LSB) and 511 (MSB).
    pub fn stored_crc(&self) -> u16 {
        u16::from(self.tail.crc_msb) << 8 | u16::from(self.tail.crc_lsb)
    }

    /// Store the CRC of the current contents.
    pub fn seal(&mut self) {
        let c = self.computed_crc();
        self.tail.crc_lsb = c as u8;
        self.tail.crc_msb = (c >> 8) as u8;
    }
}

impl Base {
    /// The total size of the SPD memory in bytes from byte 0 bits 6~4 (None for an undefined or reserved code).
    pub fn size_bytes(&self) -> Option<usize> {
        match self.size_code {
            1 => Some(256),
            2 => Some(512),
            3 => Some(1024),
            4 => Some(2048),
            _ => None,
        }
    }
    /// A timing from an MTB byte and an FTB byte, in ps: `mtb * 125 + ftb * 1` (the timebases of byte 17 are 125 ps and 1 ps).
    fn mf(mtb: u8, ftb: u8) -> i32 {
        i32::from(mtb) * 125 + i32::from(ftb as i8)
    }
    pub fn tck_min_ps(&self) -> i32 {
        Base::mf(self.tck_min_mtb, self.tck_min_ftb)
    }
    pub fn tck_max_ps(&self) -> i32 {
        Base::mf(self.tck_max_mtb, self.tck_max_ftb)
    }
    pub fn taa_ps(&self) -> i32 {
        Base::mf(self.taa_mtb, self.taa_ftb)
    }
    pub fn trcd_ps(&self) -> i32 {
        Base::mf(self.trcd_mtb, self.trcd_ftb)
    }
    pub fn trpab_ps(&self) -> i32 {
        Base::mf(self.trpab_mtb, self.trpab_ftb)
    }
    pub fn trppb_ps(&self) -> i32 {
        Base::mf(self.trppb_mtb, self.trppb_ftb)
    }
    pub fn trfcab_mtb(&self) -> u16 {
        u16::from(self.trfcab_msb) << 8 | u16::from(self.trfcab_lsb)
    }
    pub fn trfcpb_mtb(&self) -> u16 {
        u16::from(self.trfcpb_msb) << 8 | u16::from(self.trfcpb_lsb)
    }
    pub fn trfcab_ps(&self) -> i64 {
        i64::from(self.trfcab_mtb()) * 125
    }
    pub fn trfcpb_ps(&self) -> i64 {
        i64::from(self.trfcpb_mtb()) * 125
    }
    /// SDRAM density per die in gigabits (byte 4 bits 3~0), None for a reserved code.
    pub fn density_gbit(&self) -> Option<u32> {
        Some(match self.density {
            2 => 1,
            3 => 2,
            4 => 4,
            5 => 8,
            6 => 16,
            7 => 32,
            8 => 12,
            9 => 24,
            10 => 3,
            11 => 6,
            _ => return None,
        })
    }
}

impl Common {
    /// Sub-channels per module (byte 235 bits 7~5).
    pub fn subchannel_count(&self) -> Option<u32> {
        Some(match self.subchannels {
            0 => 1,
            1 => 2,
            2 => 4,
            3 => 8,
            _ => return None,
        })
    }
    /// Primary bus width per sub-channel in bits (byte 235 bits 2~0).
    pub fn bus_width_bits(&self) -> Option<u32> {
        Some(match self.bus_width {
            0 => 8,
            1 => 16,
            2 => 32,
            3 => 64,
            _ => return None,
        })
    }
}

impl Spd {
    /// The DRAM capacity of a symmetric module in bytes (the formula of "Calculating LPDDR5/5X CAMM2 and SOCAMM2 Module DRAM Capacity"):
    /// sub-channels x (primary bus width / die data width) x (density / 8) x package ranks per sub-channel. None when an input is a
    /// reserved code or the module is asymmetric (the spec gives no formula for it).
    pub fn capacity_bytes(&self) -> Option<u128> {
        if self.common.rank_mix != 0 {
            return None;
        }
        let die_w = match self.base.die_width {
            0 => 4,
            1 => 8,
            2 => 16,
            3 => 32,
            _ => return None,
        };
        let ranks = u128::from(self.common.mod_ranks) + 1;
        let per_die = u128::from(self.base.density_gbit()?) * (1u128 << 30) / 8;
        Some(u128::from(self.common.subchannel_count()?) * u128::from(self.common.bus_width_bits()? / die_w) * per_die * ranks)
    }
}
