// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Mode registers MR0-MR6 (JESD79-4C §3.5 Tables 13-34). Every field is decoded from the generated
//! `mode_registers.toml` rows; the typed accessors below parse the same table meanings, so there is one source.

use crate::generated::MODE_REGISTER_ROWS;
use crate::spec::MrFieldRow;

/// Bit position of an address pin name ("A13" -> 13). `None` for BG/BA select pins.
pub fn pin_bit(name: &str) -> Option<u32> {
    name.strip_prefix('A').and_then(|n| n.parse().ok())
}

/// The table rows of MR `index`.
pub fn mr_row(index: usize) -> &'static crate::spec::MrRow {
    &MODE_REGISTER_ROWS[index]
}

/// Field `name` of MR `index` (first field whose name starts with `name`).
pub fn field(index: usize, name: &str) -> &'static MrFieldRow {
    mr_row(index)
        .fields
        .iter()
        .find(|f| f.name.starts_with(name))
        .unwrap_or_else(|| panic!("MR{index} field {name}"))
}

/// The field's code from an opcode (bits MSB first as printed), as a value.
pub fn field_value(f: &MrFieldRow, op: u32) -> u32 {
    f.bits.iter().fold(0, |acc, b| {
        (acc << 1) | pin_bit(b).map_or(0, |bit| (op >> bit) & 1)
    })
}

/// The code string ("0101") of a field value.
pub fn code_string(f: &MrFieldRow, v: u32) -> String {
    let n = f.bits.len();
    (0..n)
        .map(|i| {
            if (v >> (n - 1 - i)) & 1 == 1 {
                '1'
            } else {
                '0'
            }
        })
        .collect()
}

/// Place a field value into an opcode.
pub fn encode_field(f: &MrFieldRow, op: u32, v: u32) -> u32 {
    let n = f.bits.len();
    let mut op = op;
    for (i, b) in f.bits.iter().enumerate() {
        if let Some(bit) = pin_bit(b) {
            let x = (v >> (n - 1 - i)) & 1;
            op = (op & !(1 << bit)) | (x << bit);
        }
    }
    op
}

/// The printed meaning of a field in an opcode (None when the code is not listed in the table).
pub fn meaning(f: &MrFieldRow, op: u32) -> Option<&'static str> {
    let code = code_string(f, field_value(f, op));
    f.encoding.iter().find(|(c, _)| *c == code).map(|(_, m)| *m)
}

/// The leading integer after `prefix` in a meaning ("CL 12" -> 12, "WR=10, RTP=5" with "RTP=" -> 5).
fn num_after(m: &str, prefix: &str) -> Option<u32> {
    let i = m.find(prefix)? + prefix.len();
    let digits: String = m[i..]
        .trim_start()
        .chars()
        .take_while(|c| c.is_ascii_digit())
        .collect();
    digits.parse().ok()
}

fn reserved(m: &str) -> bool {
    let l = m.to_ascii_lowercase();
    l.starts_with("reserved") || l.starts_with("rfu") || l.contains("reserved for")
}

/// MR0 A1:A0 burst length mode.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BurstMode {
    Bl8Fixed,
    /// BC4 or BL8 on the fly via A12/BC_n.
    Otf,
    Bc4Fixed,
    Reserved,
}

/// MR3 A8:A6 fine-granularity refresh mode.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fgr {
    Fixed1x,
    Fixed2x,
    Fixed4x,
    Otf2x,
    Otf4x,
    Reserved,
}

impl Fgr {
    /// The refresh rate of a REF under this mode with BG0 sampled at the REF (on-the-fly modes, §4.9.1 Table 42).
    pub fn ref_mode(self, bg0: bool) -> u32 {
        match self {
            Fgr::Fixed2x => 2,
            Fgr::Fixed4x => 4,
            Fgr::Otf2x if bg0 => 2,
            Fgr::Otf4x if bg0 => 4,
            _ => 1,
        }
    }
}

/// Additive latency setting (MR1 A4:A3).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Al {
    Zero,
    ClMinus1,
    ClMinus2,
    Reserved,
}

/// The seven mode registers as opcodes (bit n = A n; A17 is bit 17). Power-up content is undefined (§3.4.1); the
/// model starts from 0 and tracks which registers were written.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct ModeRegisters {
    pub op: [u32; 7],
    pub written: [bool; 7],
}

impl ModeRegisters {
    fn m(&self, mr: usize, name: &str) -> Option<&'static str> {
        meaning(field(mr, name), self.op[mr])
    }
    fn v(&self, mr: usize, name: &str) -> u32 {
        field_value(field(mr, name), self.op[mr])
    }
    fn bit(&self, mr: usize, bit: u32) -> bool {
        (self.op[mr] >> bit) & 1 == 1
    }

    // ---- MR0
    pub fn burst_mode(&self) -> BurstMode {
        match self.v(0, "Burst Length") {
            0 => BurstMode::Bl8Fixed,
            1 => BurstMode::Otf,
            2 => BurstMode::Bc4Fixed,
            _ => BurstMode::Reserved,
        }
    }
    /// Read burst type interleaved (MR0 A3).
    pub fn interleave(&self) -> bool {
        self.bit(0, 3)
    }
    /// CAS latency; None = reserved/unlisted code.
    pub fn cl(&self) -> Option<u32> {
        self.m(0, "CAS Latency")
            .filter(|m| !reserved(m))
            .and_then(|m| num_after(m, "CL"))
    }
    /// Programmed (WR, RTP); None = reserved.
    pub fn wr_rtp(&self) -> Option<(u32, u32)> {
        let m = self.m(0, "WR and RTP").filter(|m| !reserved(m))?;
        Some((num_after(m, "WR=")?, num_after(m, "RTP=")?))
    }
    pub fn dll_reset(&self) -> bool {
        self.bit(0, 8)
    }
    pub fn test_mode(&self) -> bool {
        self.bit(0, 7)
    }

    // ---- MR1
    pub fn dll_enable(&self) -> bool {
        self.bit(1, 0)
    }
    pub fn al(&self) -> Al {
        match self.v(1, "Additive Latency") {
            0 => Al::Zero,
            1 => Al::ClMinus1,
            2 => Al::ClMinus2,
            _ => Al::Reserved,
        }
    }
    /// AL in clocks given the programmed CL.
    pub fn al_nck(&self) -> Option<u32> {
        let cl = self.cl()?;
        match self.al() {
            Al::Zero => Some(0),
            Al::ClMinus1 => Some(cl - 1),
            Al::ClMinus2 => Some(cl - 2),
            Al::Reserved => None,
        }
    }
    pub fn write_leveling(&self) -> bool {
        self.bit(1, 7)
    }
    pub fn tdqs(&self) -> bool {
        self.bit(1, 11)
    }
    pub fn qoff(&self) -> bool {
        self.bit(1, 12)
    }
    /// RTT_NOM (MR1 A10:A8). The accessors read on every clock edge (RTT_NOM, RTT_WR, MPR page and format, FGR) extract their bits
    /// directly; `tests/hot_timings.rs` checks them against the table-driven decode for every opcode.
    pub fn rtt_nom(&self) -> u32 {
        (self.op[1] >> 8) & 7
    }

    // ---- MR2
    pub fn cwl(&self) -> Option<u32> {
        self.m(2, "CAS Write Latency")
            .and_then(|m| num_after(m, "CWL"))
    }
    pub fn write_crc(&self) -> bool {
        self.bit(2, 12)
    }
    pub fn rtt_wr(&self) -> u32 {
        (self.op[2] >> 9) & 7
    }

    // ---- MR3
    pub fn mpr_page(&self) -> u32 {
        self.op[3] & 3
    }
    pub fn mpr(&self) -> bool {
        self.bit(3, 2)
    }
    /// Gear-down (MR3 A3 = 1: 1/4 rate).
    pub fn geardown(&self) -> bool {
        self.bit(3, 3)
    }
    pub fn pda(&self) -> bool {
        self.bit(3, 4)
    }
    pub fn fgr(&self) -> Fgr {
        match (self.op[3] >> 6) & 7 {
            0 => Fgr::Fixed1x,
            1 => Fgr::Fixed2x,
            2 => Fgr::Fixed4x,
            5 => Fgr::Otf2x,
            6 => Fgr::Otf4x,
            _ => Fgr::Reserved,
        }
    }
    pub fn mpr_format(&self) -> u32 {
        (self.op[3] >> 11) & 3
    }

    // ---- MR4
    pub fn max_power_down(&self) -> bool {
        self.bit(4, 1)
    }
    pub fn tcr(&self) -> bool {
        self.bit(4, 3)
    }
    /// CS to CMD/ADDR latency in clocks (0 = disabled); None = reserved.
    pub fn cal(&self) -> Option<u32> {
        let m = self.m(4, "CS to CMD")?;
        if m.starts_with("Disable") {
            Some(0)
        } else if reserved(m) {
            None
        } else {
            m.split_whitespace().next()?.parse().ok()
        }
    }
    pub fn sr_abort(&self) -> bool {
        self.bit(4, 9)
    }
    pub fn read_preamble_training(&self) -> bool {
        self.bit(4, 10)
    }
    /// Read preamble in clocks (MR4 A11: 0 = 1 nCK, 1 = 2 nCK).
    pub fn read_preamble(&self) -> u32 {
        if self.bit(4, 11) { 2 } else { 1 }
    }
    /// Write preamble in clocks (MR4 A12).
    pub fn write_preamble(&self) -> u32 {
        if self.bit(4, 12) { 2 } else { 1 }
    }

    // ---- MR5
    /// C/A parity latency PL in clocks (0 = disabled); None = reserved.
    pub fn pl(&self) -> Option<u32> {
        let m = self.m(5, "C/A Parity Latency")?;
        if m.starts_with("Disable") {
            Some(0)
        } else if reserved(m) {
            None
        } else {
            num_after(m, "PL=")
        }
    }
    pub fn dm(&self) -> bool {
        self.bit(5, 10)
    }
    pub fn write_dbi(&self) -> bool {
        self.bit(5, 11)
    }
    pub fn read_dbi(&self) -> bool {
        self.bit(5, 12)
    }
    pub fn odt_buffer_off_in_pd(&self) -> bool {
        self.bit(5, 5)
    }
    pub fn rtt_park(&self) -> u32 {
        self.v(5, "RTT_PARK")
    }

    // ---- MR6
    /// Programmed tCCD_L in clocks; None = reserved.
    pub fn tccd_l(&self) -> Option<u32> {
        self.m(6, "tCCD_L")
            .filter(|m| !reserved(m))
            .and_then(|m| num_after(m, "tCCD_L min"))
    }
    pub fn vref_training(&self) -> bool {
        self.bit(6, 7)
    }
    pub fn vref_range2(&self) -> bool {
        self.bit(6, 6)
    }
    pub fn vref_value(&self) -> u32 {
        self.op[6] & 0x3f
    }

    /// Every field of MR `index` with its code and printed meaning (`None` = code not listed in the table).
    pub fn decode(&self, index: usize) -> Vec<(&'static str, String, Option<&'static str>)> {
        mr_row(index)
            .fields
            .iter()
            .filter(|f| f.bits.iter().all(|b| pin_bit(b).is_some()))
            .map(|f| {
                (
                    f.name,
                    code_string(f, field_value(f, self.op[index])),
                    meaning(f, self.op[index]),
                )
            })
            .collect()
    }

    /// Reserved (or unlisted) encodings and set RFU bits of MR `index`: (field name, code).
    pub fn reserved_fields(&self, index: usize) -> Vec<(&'static str, String)> {
        let op = self.op[index];
        let mut out = Vec::new();
        for f in mr_row(index).fields {
            if f.bits.iter().any(|b| pin_bit(b).is_none()) {
                continue;
            }
            let v = field_value(f, op);
            let code = code_string(f, v);
            if f.name == "RFU" {
                // MR6 A13/A9/A8 have no required value (UNRESOLVED in the refs): not checked.
                if index == 6 {
                    continue;
                }
                if v != 0 {
                    out.push((f.name, code));
                }
                continue;
            }
            if f.encoding.is_empty() || f.name.starts_with("VrefDQ Training Value") {
                continue;
            }
            match f.encoding.iter().find(|(c, _)| *c == code) {
                None => out.push((f.name, code)),
                Some((_, m)) if reserved(m) => out.push((f.name, code)),
                _ => {}
            }
        }
        if index == 6 && (op & 0x3f) > 50 {
            out.push(("VrefDQ Training Value", format!("{:06b}", op & 0x3f)));
        }
        out
    }
}
