// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The generator: a part description ([`Part`]) to a sealed SPD image. Timings are given in picoseconds and coded in MTB / FTB units with the
//! algorithm of "Relating the MTB and FTB" (JESD406-5D, byte 17): `mtb = ceil(ps / 125)`, `ftb = ps - mtb * 125` (a correction of -124..0 ps).

use crate::image::{Annex, Camm2Annex, Common, Base, SolderAnnex, Socamm2Annex, Spd, Tail};
use crate::layout::ModuleKind;

/// A JEP-106 manufacturer: the number of continuation codes (bank - 1) and the last non-zero byte.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Jep {
    pub continuation: u8,
    pub code: u8,
}

impl Jep {
    /// The two SPD bytes: the continuation count with odd parity in bit 7, then the code ("Bytes 512~513").
    pub fn bytes(self) -> [u8; 2] {
        let c = self.continuation & 0x7F;
        let parity = u8::from(c.count_ones().is_multiple_of(2));
        [c | (parity << 7), self.code]
    }
    /// Decode two ID bytes; None when the parity is wrong.
    pub fn decode(b: [u8; 2]) -> Option<Jep> {
        (b[0].count_ones() % 2 == 1).then_some(Jep { continuation: b[0] & 0x7F, code: b[1] })
    }
}

/// An installed device of Annex A.0 / A.8: manufacturer, device type code and revision (BCD, e.g. 0x32).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Dev {
    pub id: Jep,
    pub ty: u8,
    pub rev: u8,
}

/// An installed thermal sensor entry (Annex A.0 bytes 210~213).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Ts {
    pub id: Jep,
    pub ts0: bool,
    pub ts1: bool,
    pub ty: u8,
    pub rev: u8,
}

/// The rails a SOCAMM2 voltage regulator sources (Annex A.9). `vdd2` is the combined rail; with separate rails set `vdd2l` / `vdd2h`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Rails {
    pub vddq: bool,
    pub vdd2: bool,
    pub vdd2l: bool,
    pub vdd2h: bool,
    pub vdd1: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Vr {
    pub id: Jep,
    pub rails: Rails,
    pub rev: u8,
}

/// The module-specific part.
#[derive(Clone, Debug, PartialEq)]
pub enum AnnexPart {
    SolderDown,
    Camm2 { ck: [Option<Dev>; 2], vddq_uf: u32 },
    Socamm2 { vr: [Option<Vr>; 4] },
}

/// The manufacturing block (bytes 512~639).
#[derive(Clone, Debug, PartialEq)]
pub struct Mfg {
    pub module_mfr: Jep,
    pub location: u8,
    /// Year (0..=99) and week (0..=99), coded BCD.
    pub year: u8,
    pub week: u8,
    pub serial: u32,
    /// At most 30 characters of the Table 8 set; padded with blanks.
    pub part_number: String,
    pub module_rev: u8,
    pub dram_mfr: Jep,
    /// None codes 0xFF ("no stepping number provided").
    pub dram_step: Option<u8>,
    pub data: Vec<u8>,
}

/// The seven timings the SPD carries, in picoseconds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Timing {
    pub tck_min_ps: u32,
    pub taa_ps: u32,
    pub trcd_ps: u32,
    pub trpab_ps: u32,
    pub trppb_ps: u32,
    pub trfcab_ps: u32,
    pub trfcpb_ps: u32,
}

/// The speed grades whose tCKAVGmin and tAAmin the spec prints (byte 18 and byte 24 example tables).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Speed {
    Lpddr5_6400,
    Lpddr5x7500,
    Lpddr5x8533,
    Lpddr5x9600,
}

impl Speed {
    pub fn lpddr5x(self) -> bool {
        self != Speed::Lpddr5_6400
    }
    /// tCKAVGmin in ps (byte 18 examples: 1.25 ns, 1.067 ns, 0.937 ns, 0.833 ns).
    pub fn tck_ps(self) -> u32 {
        match self {
            Speed::Lpddr5_6400 => 1250,
            Speed::Lpddr5x7500 => 1067,
            Speed::Lpddr5x8533 => 937,
            Speed::Lpddr5x9600 => 833,
        }
    }
    /// tAAmin in ps (byte 24 examples, standard device and byte mode).
    pub fn taa_ps(self, byte_mode: bool) -> u32 {
        match (self, byte_mode) {
            (Speed::Lpddr5_6400, false) => 21250,
            (Speed::Lpddr5_6400, true) => 22500,
            (Speed::Lpddr5x7500, false) => 21340,
            (Speed::Lpddr5x7500, true) => 23474,
            (Speed::Lpddr5x8533, false) => 21551,
            (Speed::Lpddr5x8533, true) => 23425,
            (Speed::Lpddr5x9600, false) => 20825,
            (Speed::Lpddr5x9600, true) => 23324,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum GenError {
    /// A parameter has no code.
    Invalid(&'static str, String),
    /// A timing needs more (or less) than the coded range.
    Range(&'static str, u32),
    /// No preset exists for this combination (the spec prints examples for 8, 12, 16, 24 and 32 Gb only).
    NoPreset(String),
}

impl std::fmt::Display for GenError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            GenError::Invalid(w, v) => write!(f, "invalid {w}: {v}"),
            GenError::Range(w, v) => write!(f, "{w} = {v} ps is outside the coded range"),
            GenError::NoPreset(w) => write!(f, "no preset: {w}"),
        }
    }
}

impl std::error::Error for GenError {}

impl Timing {
    /// The timings of a speed grade for one density: tCK / tAA from the byte 18 / 24 tables, tRCD 18 ns (byte 26 example), tRPab 21 ns, tRPpb 18 ns
    /// (bytes 27 / 28), tRFCab / tRFCpb from the byte 29 / 31 examples (8, 12, 16, 24, 32 Gb). Other densities: [`GenError::NoPreset`].
    pub fn preset(speed: Speed, density_gbit: u32, byte_mode: bool) -> Result<Timing, GenError> {
        let (trfcab_ps, trfcpb_ps) = match density_gbit {
            8 => (210_000, 120_000),
            12 | 16 => (280_000, 140_000),
            24 | 32 => (380_000, 190_000),
            d => return Err(GenError::NoPreset(format!("tRFC for {d} Gb is not printed in the spec"))),
        };
        Ok(Timing { tck_min_ps: speed.tck_ps(), taa_ps: speed.taa_ps(byte_mode), trcd_ps: 18_000, trpab_ps: 21_000, trppb_ps: 18_000, trfcab_ps, trfcpb_ps })
    }
}

/// Code a time as (MTB units, FTB offset): the MTB part rounded up, the FTB part the (non-positive) correction.
pub fn mtb_ftb(what: &'static str, ps: u32) -> Result<(u8, i8), GenError> {
    let mtb = ps.div_ceil(125);
    if mtb == 0 || mtb > 255 {
        return Err(GenError::Range(what, ps));
    }
    let ftb = i64::from(ps) - i64::from(mtb) * 125;
    debug_assert!((-124..=0).contains(&ftb));
    Ok((mtb as u8, ftb as i8))
}

/// tRFC has no FTB byte: round up to the next MTB ("defined here", README).
pub fn mtb16(what: &'static str, ps: u32) -> Result<u16, GenError> {
    let mtb = ps.div_ceil(125);
    if mtb == 0 || mtb > 65535 {
        return Err(GenError::Range(what, ps));
    }
    Ok(mtb as u16)
}

/// A module described by its parts.
#[derive(Clone, Debug, PartialEq)]
pub struct Part {
    pub lpddr5x: bool,
    pub density_gbit: u32,
    /// 0, 2 or 4 bank groups; 4, 8 or 16 banks.
    pub bank_groups: u8,
    pub banks: u8,
    /// 12 ..= 18.
    pub row_bits: u8,
    /// byte 5 bits 2~0: 0 = 3 bank address bits, 6 columns; 1 = 4 bank/bank group bits, 6 columns.
    pub bank_col: u8,
    /// Die per package (1, 2, 3, 4, 5, 6, 8, 16); 1 is a monolithic device.
    pub dies: u8,
    /// Total package DQs divided by the die data width: 1, 2, 4, 8 or 16.
    pub pkg_dq_div: u8,
    /// Signal loading (data/strobe/mask, command/address/clock, chip select) in loads; only for a non-monolithic device.
    pub loading: Option<[u8; 3]>,
    pub ppr: bool,
    pub soft_ppr: bool,
    /// 4, 8, 16 or 32.
    pub die_width: u8,
    pub byte_mode: bool,
    /// Package ranks per sub-channel, 1 ..= 4.
    pub ranks: u8,
    /// System sub-channel width (byte 13): 16 or 32.
    pub subch_width: u8,
    pub subchannels: u8,
    /// Primary bus width per sub-channel (byte 235): 8, 16, 32 or 64.
    pub primary_width: u8,
    /// Bus width extension per sub-channel: 0, 4 or 8.
    pub bus_ext: u8,
    pub rank_mix_asym: bool,
    pub timing: Timing,
    /// Revision bytes (encoding, additions).
    pub base_rev: (u8, u8),
    pub annex_rev: (u8, u8),
    pub spd: Dev,
    pub pmic: [Option<Dev>; 3],
    pub ts: Option<Ts>,
    pub hash_seq: u8,
    pub tvs_mgmt: bool,
    pub tvs_bulk: bool,
    pub fuse_bulk: bool,
    pub height_mm: f32,
    pub thick_back_mm: f32,
    pub thick_front_mm: f32,
    /// (design revision 0..=6, reference design 0..=29), or None for ZZ.
    pub raw_card: Option<(u8, u8)>,
    pub temp_range: u8,
    pub heat_spreader: bool,
    pub dram_rows: u8,
    pub annex: AnnexPart,
    pub mfg: Mfg,
}

fn pick<T: Copy + PartialEq + std::fmt::Debug>(what: &'static str, table: &[(T, u8)], v: T) -> Result<u8, GenError> {
    table.iter().find(|(x, _)| *x == v).map(|(_, c)| *c).ok_or_else(|| GenError::Invalid(what, format!("{v:?}")))
}

fn bcd(v: u8) -> u8 {
    ((v / 10) << 4) | (v % 10)
}

impl Part {
    pub fn kind(&self) -> ModuleKind {
        match self.annex {
            AnnexPart::SolderDown => ModuleKind::SolderDown,
            AnnexPart::Camm2 { .. } => ModuleKind::Camm2,
            AnnexPart::Socamm2 { .. } => ModuleKind::Socamm2,
        }
    }

    /// Build the sealed image.
    pub fn build(&self) -> Result<Spd, GenError> {
        let mut base = Base::zero();
        let mut com = Common::zero();
        base.size_code = 3;
        base.rev_enc = self.base_rev.0;
        base.rev_add = self.base_rev.1;
        base.key_dram = if self.lpddr5x { 0x15 } else { 0x13 };
        base.module_type = self.kind().code();
        base.bank_groups = pick("bank groups", &[(0u8, 0), (2, 1), (4, 2)], self.bank_groups)?;
        base.bank_addr = pick("banks", &[(4u8, 0), (8, 1), (16, 2)], self.banks)?;
        base.density = pick("density (Gb)", &[(1u32, 2), (2, 3), (4, 4), (8, 5), (16, 6), (32, 7), (12, 8), (24, 9), (3, 10), (6, 11)], self.density_gbit)?;
        if !(12..=18).contains(&self.row_bits) {
            return Err(GenError::Invalid("row bits", self.row_bits.to_string()));
        }
        base.rows = self.row_bits - 12;
        if self.bank_col > 1 {
            return Err(GenError::Invalid("bank/column code", self.bank_col.to_string()));
        }
        base.bank_col = self.bank_col;
        base.nonmono = u8::from(self.dies != 1);
        base.dies = pick("die per package", &[(1u8, 0), (2, 1), (3, 2), (4, 3), (5, 4), (6, 5), (16, 6), (8, 7)], self.dies)?;
        base.dq_ratio = pick("package DQs / die width", &[(1u8, 0), (16, 1), (2, 2), (4, 4), (8, 6)], self.pkg_dq_div)?;
        match (self.loading, self.dies) {
            (Some(_), 1) => return Err(GenError::Invalid("signal loading", "a monolithic device codes loading index 0 (byte 6 NOTE 2)".into())),
            (Some([dq, ca, cs]), _) => {
                base.loading_idx = 1;
                base.load_dq = pick("data loading", &[(1u8, 0), (2, 1), (4, 2)], dq)?;
                base.load_ca = pick("command/address loading", &[(1u8, 0), (2, 1), (4, 2), (8, 3)], ca)?;
                base.load_cs = pick("chip select loading", &[(1u8, 0), (2, 1), (4, 2), (8, 3)], cs)?;
            }
            (None, _) => {}
        }
        base.ppr = u8::from(self.ppr);
        base.soft_ppr = u8::from(self.soft_ppr);
        base.die_width = pick("die width", &[(4u8, 0), (8, 1), (16, 2), (32, 3)], self.die_width)?;
        base.byte_mode = u8::from(self.byte_mode);
        if !(1..=4).contains(&self.ranks) {
            return Err(GenError::Invalid("package ranks", self.ranks.to_string()));
        }
        base.pkg_ranks = self.ranks - 1;
        com.mod_ranks = self.ranks - 1;
        base.subch_width = pick("sub-channel width", &[(16u8, 1), (32, 2)], self.subch_width)?;
        base.mtb = 0;
        base.ftb = 0;
        let t = &self.timing;
        (base.tck_min_mtb, base.tck_min_ftb) = split(mtb_ftb("tCKAVGmin", t.tck_min_ps)?);
        // tCKAVGmax is 200 ns for every bin (JESD209-5): the maximum code (bytes 19, 124)
        base.tck_max_mtb = 0xFF;
        base.tck_max_ftb = 0x7F;
        (base.taa_mtb, base.taa_ftb) = split(mtb_ftb("tAAmin", t.taa_ps)?);
        (base.trcd_mtb, base.trcd_ftb) = split(mtb_ftb("tRCDmin", t.trcd_ps)?);
        (base.trpab_mtb, base.trpab_ftb) = split(mtb_ftb("tRPabmin", t.trpab_ps)?);
        (base.trppb_mtb, base.trppb_ftb) = split(mtb_ftb("tRPpbmin", t.trppb_ps)?);
        let ab = mtb16("tRFCabmin", t.trfcab_ps)?;
        base.trfcab_lsb = ab as u8;
        base.trfcab_msb = (ab >> 8) as u8;
        let pb = mtb16("tRFCpbmin", t.trfcpb_ps)?;
        base.trfcpb_lsb = pb as u8;
        base.trfcpb_msb = (pb >> 8) as u8;

        com.annex_enc = self.annex_rev.0;
        com.annex_add = self.annex_rev.1;
        com.hash_seq = self.hash_seq;
        let id = |j: Jep| j.bytes();
        [com.spd_mfr0, com.spd_mfr1] = id(self.spd.id);
        com.spd_inst = 1;
        com.spd_type = self.spd.ty;
        com.spd_rev = self.spd.rev;
        let pm = |d: &Option<Dev>| d.map_or((0, 0, 0, 0, 0), |d| (d.id.bytes()[0], d.id.bytes()[1], 1, d.ty, d.rev));
        (com.pmic0_mfr0, com.pmic0_mfr1, com.pmic0_inst, com.pmic0_type, com.pmic0_rev) = pm(&self.pmic[0]);
        (com.pmic1_mfr0, com.pmic1_mfr1, com.pmic1_inst, com.pmic1_type, com.pmic1_rev) = pm(&self.pmic[1]);
        (com.pmic2_mfr0, com.pmic2_mfr1, com.pmic2_inst, com.pmic2_type, com.pmic2_rev) = pm(&self.pmic[2]);
        if let Some(ts) = self.ts {
            [com.ts_mfr0, com.ts_mfr1] = id(ts.id);
            com.ts0 = u8::from(ts.ts0);
            com.ts1 = u8::from(ts.ts1);
            com.ts_type = ts.ty;
            com.ts_rev = ts.rev;
        }
        com.tvs_mgmt = u8::from(self.tvs_mgmt);
        com.tvs_bulk = u8::from(self.tvs_bulk);
        com.fuse_bulk = u8::from(self.fuse_bulk);
        com.height = height_code(self.height_mm);
        com.thick_back = thickness_code(self.thick_back_mm);
        com.thick_front = thickness_code(self.thick_front_mm);
        match self.raw_card {
            Some((rev, design)) if rev <= 6 && design <= 29 => {
                com.card_rev = rev;
                com.card_ref = design;
            }
            Some(v) => return Err(GenError::Invalid("raw card", format!("{v:?}"))),
            None => {
                com.card_rev = 7;
                com.card_ref = 31;
            }
        }
        com.temp_range = self.temp_range;
        com.heat_spreader = u8::from(self.heat_spreader);
        com.dram_rows = self.dram_rows;
        com.rank_mix = u8::from(self.rank_mix_asym);
        com.subchannels = pick("sub-channels", &[(1u8, 0), (2, 1), (4, 2), (8, 3)], self.subchannels)?;
        com.bus_ext = pick("bus width extension", &[(0u8, 0), (4, 1), (8, 2)], self.bus_ext)?;
        com.bus_width = pick("primary bus width", &[(8u8, 0), (16, 1), (32, 2), (64, 3)], self.primary_width)?;

        let annex = match &self.annex {
            AnnexPart::SolderDown => Annex::Solder(SolderAnnex::zero()),
            AnnexPart::Camm2 { ck, vddq_uf } => {
                let mut a = Camm2Annex::zero();
                let d = |d: &Option<Dev>| d.map_or((0, 0, 0, 0, 0), |d| (d.id.bytes()[0], d.id.bytes()[1], 1, d.ty, d.rev));
                (a.ck0_mfr0, a.ck0_mfr1, a.ck0_inst, a.ck0_type, a.ck0_rev) = d(&ck[0]);
                (a.ck1_mfr0, a.ck1_mfr1, a.ck1_inst, a.ck1_type, a.ck1_rev) = d(&ck[1]);
                a.vddq_cap = vddq_code(*vddq_uf)?;
                Annex::Camm2(a)
            }
            AnnexPart::Socamm2 { vr } => {
                let mut a = Socamm2Annex::zero();
                let v = |v: &Option<Vr>| {
                    v.map_or([0u8; 10], |v| {
                        let r = v.rails;
                        let b = v.id.bytes();
                        [b[0], b[1], 1, u8::from(r.vddq), u8::from(r.vdd2), u8::from(r.vdd2l), u8::from(r.vdd2h), u8::from(r.vdd1), v.rev, 0]
                    })
                };
                let x = [v(&vr[0]), v(&vr[1]), v(&vr[2]), v(&vr[3])];
                (a.vr0_mfr0, a.vr0_mfr1, a.vr0_inst, a.vr0_vddq, a.vr0_vdd2, a.vr0_vdd2l, a.vr0_vdd2h, a.vr0_vdd1, a.vr0_rev) = (x[0][0], x[0][1], x[0][2], x[0][3], x[0][4], x[0][5], x[0][6], x[0][7], x[0][8]);
                (a.vr1_mfr0, a.vr1_mfr1, a.vr1_inst, a.vr1_vddq, a.vr1_vdd2, a.vr1_vdd2l, a.vr1_vdd2h, a.vr1_vdd1, a.vr1_rev) = (x[1][0], x[1][1], x[1][2], x[1][3], x[1][4], x[1][5], x[1][6], x[1][7], x[1][8]);
                (a.vr2_mfr0, a.vr2_mfr1, a.vr2_inst, a.vr2_vddq, a.vr2_vdd2, a.vr2_vdd2l, a.vr2_vdd2h, a.vr2_vdd1, a.vr2_rev) = (x[2][0], x[2][1], x[2][2], x[2][3], x[2][4], x[2][5], x[2][6], x[2][7], x[2][8]);
                (a.vr3_mfr0, a.vr3_mfr1, a.vr3_inst, a.vr3_vddq, a.vr3_vdd2, a.vr3_vdd2l, a.vr3_vdd2h, a.vr3_vdd1, a.vr3_rev) = (x[3][0], x[3][1], x[3][2], x[3][3], x[3][4], x[3][5], x[3][6], x[3][7], x[3][8]);
                Annex::Socamm2(a)
            }
        };

        let m = &self.mfg;
        let mut tail = Tail::zero();
        [tail.mod_mfr0, tail.mod_mfr1] = m.module_mfr.bytes();
        tail.mod_loc = m.location;
        tail.mod_date = [bcd(m.year), bcd(m.week)];
        tail.mod_serial = m.serial.to_be_bytes();
        if m.part_number.len() > 30 || !m.part_number.is_ascii() {
            return Err(GenError::Invalid("part number", m.part_number.clone()));
        }
        tail.mod_part = [0x20; 30];
        tail.mod_part[..m.part_number.len()].copy_from_slice(m.part_number.as_bytes());
        tail.mod_rev = m.module_rev;
        [tail.dram_mfr0, tail.dram_mfr1] = m.dram_mfr.bytes();
        tail.dram_step = m.dram_step.unwrap_or(0xFF);
        if m.data.len() > tail.mod_data.len() {
            return Err(GenError::Invalid("manufacturer data", format!("{} bytes", m.data.len())));
        }
        tail.mod_data[..m.data.len()].copy_from_slice(&m.data);

        let mut s = Spd { base, common: com, annex, tail };
        s.seal();
        Ok(s)
    }
}

fn split((m, f): (u8, i8)) -> (u8, u8) {
    (m, f as u8)
}

/// Byte 230: height code, `ceil(h) - 15` clamped to 0 ..= 31 (00000 = up to 15 mm, 10011 = 33 < h <= 34, 11111 = above 45).
pub fn height_code(mm: f32) -> u8 {
    ((mm.ceil() as i32) - 15).clamp(0, 31) as u8
}

/// Byte 231 nibble: thickness code, `ceil(t) - 1` clamped to 0 ..= 15 (0000 = up to 1 mm, 1111 = above 15 mm).
pub fn thickness_code(mm: f32) -> u8 {
    ((mm.ceil() as i32) - 1).clamp(0, 15) as u8
}

/// Byte 262: nominal VDDQ capacitance. 0 = not specified, 1 = less than 50 uF (50 itself: defined here), then 25 uF steps up to 500 uF.
pub fn vddq_code(uf: u32) -> Result<u8, GenError> {
    match uf {
        0 => Ok(0),
        1..=50 => Ok(1),
        51..=500 => Ok(1 + (uf - 50).div_ceil(25) as u8),
        _ => Err(GenError::Invalid("VDDQ capacitance", format!("{uf} uF"))),
    }
}

fn jep_samsung() -> Jep {
    Jep { continuation: 0, code: 0xCE }
}
fn jep_hynix() -> Jep {
    Jep { continuation: 0, code: 0xAD }
}

fn mfg(part: &str) -> Mfg {
    Mfg { module_mfr: jep_hynix(), location: 0x01, year: 26, week: 11, serial: 0x1234_5678, part_number: part.into(), module_rev: 0x01, dram_mfr: jep_samsung(), dram_step: Some(b'A'), data: vec![] }
}

fn common_part(timing: Timing, lpddr5x: bool, annex: AnnexPart, annex_rev: (u8, u8), part: &str) -> Part {
    Part {
        lpddr5x,
        density_gbit: 16,
        bank_groups: 4,
        banks: 16,
        row_bits: 16,
        bank_col: 1,
        dies: 1,
        pkg_dq_div: 1,
        loading: None,
        ppr: true,
        soft_ppr: true,
        die_width: 16,
        byte_mode: false,
        ranks: 1,
        subch_width: 16,
        subchannels: 8,
        primary_width: 16,
        bus_ext: 0,
        rank_mix_asym: false,
        timing,
        base_rev: (1, 2),
        annex_rev,
        spd: Dev { id: jep_hynix(), ty: 0, rev: 0x10 },
        pmic: [None, None, None],
        ts: None,
        hash_seq: 0,
        tvs_mgmt: false,
        tvs_bulk: false,
        fuse_bulk: false,
        height_mm: 34.0,
        thick_back_mm: 2.0,
        thick_front_mm: 4.0,
        raw_card: Some((0, 0)),
        temp_range: 3,
        heat_spreader: false,
        dram_rows: 1,
        annex,
        mfg: mfg(part),
    }
}

impl Part {
    /// The 16 GB dual-channel 1Rx16 CAMM2 of Figure 1 (LPDDR5X-8533, 16 Gb dies, 8 sub-channels of 16 bits).
    pub fn camm2_16gb() -> Part {
        let t = Timing::preset(Speed::Lpddr5x8533, 16, false).expect("preset");
        let ck = Dev { id: jep_hynix(), ty: 0, rev: 0x10 };
        let mut p = common_part(t, true, AnnexPart::Camm2 { ck: [Some(ck), Some(ck)], vddq_uf: 200 }, (1, 2), "CAMM2-16G-1RX16-8533");
        p.pmic[0] = Some(Dev { id: jep_hynix(), ty: 1, rev: 0x11 });
        p.ts = Some(Ts { id: jep_hynix(), ts0: true, ts1: false, ty: 0, rev: 0x10 });
        p
    }

    /// A SOCAMM2 (LPDDR5X-9600, 16 Gb x16, 8 sub-channels of 16 bits) with two voltage regulators.
    pub fn socamm2_16gb() -> Part {
        let t = Timing::preset(Speed::Lpddr5x9600, 16, false).expect("preset");
        let vr0 = Vr { id: jep_hynix(), rails: Rails { vddq: true, vdd2: true, vdd2l: false, vdd2h: false, vdd1: false }, rev: 0x10 };
        let vr1 = Vr { id: jep_hynix(), rails: Rails { vddq: false, vdd2: false, vdd2l: true, vdd2h: true, vdd1: true }, rev: 0x10 };
        let mut p = common_part(t, true, AnnexPart::Socamm2 { vr: [Some(vr0), Some(vr1), None, None] }, (1, 0), "SOCAMM2-16G-1RX16-9600");
        p.height_mm = 14.0;
        p.thick_back_mm = 1.0;
        p.thick_front_mm = 3.0;
        p
    }

    /// A solder-down LPDDR5-6400 module: 8 Gb x16 dies, 2 ranks, 4 die per package ("315b, 2 Rank, x16, 4 Die" of byte 6), 2 sub-channels of 16 bits.
    pub fn solder_down_8gb() -> Part {
        let t = Timing::preset(Speed::Lpddr5_6400, 8, false).expect("preset");
        let mut p = common_part(t, false, AnnexPart::SolderDown, (1, 1), "LPDDR5-SOLDER-8G");
        p.density_gbit = 8;
        p.banks = 16;
        p.row_bits = 15;
        p.dies = 4;
        p.pkg_dq_div = 2;
        p.loading = Some([2, 2, 1]);
        p.ranks = 2;
        p.subchannels = 2;
        p.dram_rows = 0;
        p.height_mm = 0.0;
        p.thick_back_mm = 0.0;
        p.thick_front_mm = 0.0;
        p
    }
}

/// The clean reference image of a module kind (used by the negative tests); any other kind is the CAMM2 reference with another key byte 3.
pub fn reference(kind: ModuleKind) -> Spd {
    match kind {
        ModuleKind::SolderDown => Part::solder_down_8gb().build().expect("reference"),
        ModuleKind::Camm2 => Part::camm2_16gb().build().expect("reference"),
        ModuleKind::Socamm2 => Part::socamm2_16gb().build().expect("reference"),
        ModuleKind::Other(c) => {
            let mut b = Part::camm2_16gb().build().expect("reference").to_bytes();
            b[3] = (b[3] & 0xF0) | (c & 15);
            let mut s = Spd::from_bytes(&b).expect("1024 bytes");
            s.seal();
            s
        }
    }
}
