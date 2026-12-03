// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! MRDIMM (JESD82-542 / 543 DDR5MRCD02 / 03, JESD82-552 / 553 DDR5MDB02 / 03): the part of the digital behaviour that is specified as
//! configuration limits, validated here; the rest is documented as not modelled (docs/ref/ddr5mod/README.md "MRDIMM").
//!
//! Provided: the operating-mode / fCLOCK matrix of the two MRCD generations (rank mode, mux mode 1N, mux mode 2N; the 543 high-speed
//! column), the module-type check against SPD key byte 3 (MRDIMM = 0111) and the SPD-derived rate. Not modelled, with reasons:
//! * the MRCD's own control words and CA / CS forwarding: the MRCD specs (542 / 543) are derivatives of the RCD02 / RCD03 text (the RCD model
//!   of `crate::rcd` covers that shared behaviour); the multiplexed-rank CA path (mux 2N) needs a two-rank interleaved CA model the specs
//!   describe only as timing diagrams;
//! * the MDB (552 / 553) data path: 2:1 rank multiplexing of the data bits and its strobe timing are defined as analog timing parameters
//!   (tPDM_RD / WR with PS0 / PS1 selects) without a digital state machine beyond the DB01 BCOM command set that `crate::db` implements.

use crate::rules;

rules! { MrRule;
    I1 => ("MRDIMM-I1", "DCK frequency outside the MRCD generation's range for the selected mode (rank mode 2400~3248 MHz; mux mode 1N 3800~6496 MHz (543: also 6600~8120 MHz); mux mode 2N 1900~3248 MHz (543: also 3300~4060 MHz))", "JESD82-542 / 543 Table (Input Timing requirements, fCLOCK)"),
    I2 => ("MRDIMM-I2", "mux mode 2N selected in rank mode (N/A in the table), or the 543-only high-speed column on an MRCD02", "JESD82-542 / 543 Table (fCLOCK: N/A cells)"),
    I3 => ("MRDIMM-I3", "SPD key byte 3 bits 3~0 is not MRDIMM (0111) although an MRCD / MDB is configured", "JESD400-5D 8.1.4 Table 21"),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mrcd {
    R02,
    R03,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Rank1N,
    Mux1N,
    Mux2N,
}

/// fCLOCK ranges (MHz) allowed: the standard column and, on the 543, the high-speed column.
pub fn ranges(g: Mrcd, m: Mode) -> Vec<(i64, i64)> {
    match (g, m) {
        (_, Mode::Rank1N) => vec![(2400, 3248)],
        (Mrcd::R02, Mode::Mux1N) => vec![(3800, 6496)],
        (Mrcd::R03, Mode::Mux1N) => vec![(3800, 6496), (6600, 8120)],
        (Mrcd::R02, Mode::Mux2N) => vec![(1900, 3248)],
        (Mrcd::R03, Mode::Mux2N) => vec![(1900, 3248), (3300, 4060)],
    }
}

/// The rules a configuration breaks (each once). `f_mhz` is the DCK frequency, `high_speed` selects the 543's second column, `spd_type`
/// is key byte 3.
pub fn check(g: Mrcd, m: Mode, f_mhz: i64, high_speed: bool, spd_type: u8) -> Vec<MrRule> {
    let mut v = Vec::new();
    if m == Mode::Rank1N && high_speed || g == Mrcd::R02 && high_speed {
        v.push(MrRule::I2);
    }
    if !ranges(g, m).iter().any(|&(lo, hi)| f_mhz >= lo && f_mhz <= hi) {
        v.push(MrRule::I1);
    }
    if spd_type & 0xf != 7 {
        v.push(MrRule::I3);
    }
    v
}

/// `check` on a measured DCK period (ps) instead of a rounded frequency: a frequency `f` MHz is inside `[lo, hi]` exactly when
/// `per * hi >= 1e6` and `per * lo <= 1e6`, so a period one picosecond off a range edge is outside it.
pub fn check_period(g: Mrcd, m: Mode, per_ps: i64, high_speed: bool, spd_type: u8) -> Vec<MrRule> {
    let mut v = Vec::new();
    if m == Mode::Rank1N && high_speed || g == Mrcd::R02 && high_speed {
        v.push(MrRule::I2);
    }
    if per_ps <= 0 || !ranges(g, m).iter().any(|&(lo, hi)| per_ps * hi >= 1_000_000 && per_ps * lo <= 1_000_000) {
        v.push(MrRule::I1);
    }
    if spd_type & 0xf != 7 {
        v.push(MrRule::I3);
    }
    v
}

/// The Carcilator scenarios of the configuration rules: key, rule id.
pub const KEYS: &[(&str, &str)] = &[
    ("MR-I1a", "MRDIMM-I1"),
    ("MR-I1b", "MRDIMM-I1"),
    ("MR-I1c", "MRDIMM-I1"),
    ("MR-I1d", "MRDIMM-I1"),
    ("MR-I2a", "MRDIMM-I2"),
    ("MR-I2b", "MRDIMM-I2"),
    ("MR-I3", "MRDIMM-I3"),
];

/// A scenario as testbench arguments: (generation 2 / 3, mode 0 rank / 1 mux 1N / 2 mux 2N, high-speed column, SPD key byte 3, DCK period ps).
/// The clean form sits on a range edge (the smallest legal period or the largest), the violating form one picosecond outside it.
pub fn scenario(key: &str, neg: bool) -> (u8, u8, bool, u8, i64) {
    // the smallest period inside a range ending at `hi` MHz, the largest inside one starting at `lo` MHz
    let min_per = |hi: i64| (1_000_000 + hi - 1) / hi;
    let max_per = |lo: i64| 1_000_000 / lo;
    let d = i64::from(neg);
    match key {
        // MRCD02, rank mode: the upper edge 3248 MHz
        "MR-I1a" => (2, 0, false, 7, min_per(3248) - d),
        // MRCD03, mux mode 1N, the high-speed column: the upper edge 8120 MHz
        "MR-I1b" => (3, 1, true, 7, min_per(8120) - d),
        // MRCD02, mux mode 2N: the lower edge 1900 MHz
        "MR-I1c" => (2, 2, false, 7, max_per(1900) + d),
        // MRCD03, mux mode 2N: the lower edge of the second column 3300 MHz (the gap above 3248 MHz is outside both)
        "MR-I1d" => (3, 2, true, 7, max_per(3300) + d),
        // the 543-only column selected on an MRCD02 / in rank mode
        "MR-I2a" => (2, 1, neg, 7, 200),
        "MR-I2b" => (3, 0, neg, 7, 380),
        // SPD key byte 3 low nibble: 0111 = MRDIMM
        _ => (3, 1, false, if neg { 1 } else { 7 }, 150),
    }
}

// ---------------------------------------------------------------------------------------------------------------------------------------
// DCA scrambling and DCA bus CRC (JESD82-542 / 543 3.6, 3.7)

/// One step of the DCA scrambler's Galois LFSR (x^16 + x^13 + x^10 + x^9 + x^8 + x^4 + 1, Figure 16): shift right, the bit shifted out feeds
/// back into taps 15, 12, 9, 8, 7 and 3 (mask 0x9388). Table 17 of the spec lists the first 32 outputs for the all-ones seed.
pub fn lfsr_next(s: u16) -> u16 {
    (s >> 1) ^ if s & 1 == 1 { 0x9388 } else { 0 }
}

/// The scrambler of one MRCD: one 16-bit LFSR whose bits [15:8] scramble the DCA[0..6] / DPAR inputs of sub-channel A and bits [7:0] those of
/// sub-channel B (Table 16: LFSR bit 15 = DCA0_A ... bit 9 = DCA6_A, bit 8 = DPAR_A; bit 7 = DCA0_B ... bit 1 = DCA6_B, bit 0 = DPAR_B). The
/// LFSR advances once per DCA UI; the seed registers are RW2D (bits 7:0, sub-channel B) and RW2E (bits 15:8, sub-channel A).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Scrambler {
    pub state: u16,
}

impl Scrambler {
    pub fn from_seed_words(rw2d: u8, rw2e: u8) -> Scrambler {
        Scrambler { state: u16::from(rw2e) << 8 | u16::from(rw2d) }
    }
    /// The XOR mask of the current UI as (DCA[6:0] and DPAR of A, the same of B): bit 7 of a byte is DCA0 ... bit 1 is DCA6, bit 0 is DPAR.
    pub fn mask(&self) -> (u8, u8) {
        ((self.state >> 8) as u8, self.state as u8)
    }
    /// Scramble (or descramble: the operation is its own inverse) one UI of both sub-channels and advance the LFSR.
    pub fn apply(&mut self, a: u8, b: u8) -> (u8, u8) {
        let (ma, mb) = self.mask();
        self.state = lfsr_next(self.state);
        (a ^ ma, b ^ mb)
    }
    /// Scrambler reset by DCS (the seed is reloaded).
    pub fn reset(&mut self, rw2d: u8, rw2e: u8) {
        *self = Scrambler::from_seed_words(rw2d, rw2e);
    }
}

/// The DCA bus CRC: the ATM-8 HEC polynomial x^8 + x^2 + x + 1 over 64 bits, the first serial bit is D[63], initial value 0 (the spec's
/// combinatorial `nextCRC8_D64`). D[63:56] are padded with zero by the caller, D[55:0] carry the eight DCA UIs.
pub fn crc8_d64(d: u64) -> u8 {
    let mut c = 0u8;
    for i in (0..64).rev() {
        let fb = (c >> 7 & 1) ^ (d >> i & 1) as u8;
        c = (c << 1) ^ if fb == 1 { 0x07 } else { 0 };
    }
    c
}

/// The 8-bit per-pin Galois LFSR of the DCA DFE training in rank mode (542 4.4.1.1, Figure 71: x^8 + x^6 + x^5 + x^4 + 1): the same
/// convention as `lfsr_next` (shift right, the bit shifted out feeds taps 7, 5, 4 and 3, mask 0xB8). Its period is 255.
pub fn lfsr8_next(s: u8) -> u8 {
    (s >> 1) ^ if s & 1 == 1 { 0xB8 } else { 0 }
}

/// CS Configuration modes of the MRCD in mux mode (542 / 543 Table 7).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CsMode {
    A,
    B,
    C,
    D,
}

/// Table 7: the CS mode from RW09[2] (DCS1 / QCS1 disable), PG70RW60[3] and the DRAM width (mode B is x4, mode D is x8 with two ranks per
/// pseudo-channel); `None` for the combination the table does not list (RW09[2] = 1 with PG70RW60[3] = 0, or mode C with x4).
pub fn cs_mode(rw09_2: bool, pg70rw60_3: bool, x8: bool) -> Option<CsMode> {
    match (rw09_2, pg70rw60_3, x8) {
        (false, false, _) => Some(CsMode::A),
        (false, true, false) => Some(CsMode::B),
        (false, true, true) => Some(CsMode::D),
        (true, true, true) => Some(CsMode::C),
        _ => None,
    }
}

/// Table 7: ranks per pseudo-channel of a CS mode.
pub fn ranks_per_pseudo_channel(m: CsMode) -> u8 {
    match m {
        CsMode::A | CsMode::C => 1,
        CsMode::B | CsMode::D => 2,
    }
}

/// Table 8 (rank mode): the CS output and the rank for the input CA13 of the first UI and the input CS (`dcs` 0 = DCS0_n, 1 = DCS1_n):
/// (sub-channel output 0 = QACS / 1 = QBCS, CS index, rank number).
pub fn rank_mode_qcs(ca13: bool, dcs: usize) -> (u8, u8, u8) {
    let d = (dcs & 1) as u8;
    (u8::from(ca13), d, 2 * u8::from(ca13) + d)
}

/// The data buffer control bus commands of the MDB (552 / 553 Table 17).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MdbCmd {
    Wr,
    Rd,
    Mrw,
    Mrr,
    Sre,
    Rfu,
    Mpc,
    Nop,
    Des,
}

/// Table 17: the command and its total length in BCK cycles (`None` for the reserved encoding) from BCS_n (`bcs_high` = deselect) and the
/// BCOM[2:0] encodings of the first and the second cycle (the second matters for MRW / MRR / SRE / RFU only).
pub fn mdb_bcom_decode(bcs_high: bool, first: u8, second: u8) -> (MdbCmd, Option<u8>) {
    if bcs_high {
        return (MdbCmd::Des, Some(1));
    }
    match first & 7 {
        0 | 2 => (MdbCmd::Wr, Some(2)),
        1 | 3 => (MdbCmd::Rd, Some(2)),
        4 => {
            if second & 4 == 0 { (MdbCmd::Mrw, Some(8)) } else { (MdbCmd::Mrr, Some(5)) }
        }
        5 => {
            if second & 4 == 0 { (MdbCmd::Sre, Some(2)) } else { (MdbCmd::Rfu, None) }
        }
        6 => (MdbCmd::Mpc, Some(4)),
        _ => (MdbCmd::Nop, Some(1)),
    }
}
