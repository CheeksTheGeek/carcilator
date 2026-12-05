// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! SFDP database (JESD216H): builder driven by the generated field layouts, decoder, CRC-32 and structural validator (rules XSPI-F1..F14).

use crate::generated::{SFDP_FIELDS, SFDP_HEADERS};
use crate::proto::Profile;
use crate::rules::Rule;
use crate::Ps;
use std::collections::BTreeMap;

/// IEEE 802.3 CRC-32 (polynomial 04C11DB7h, reflected, init and final xor FFFFFFFFh).
pub fn crc32(data: &[u8]) -> u32 {
    let mut crc = 0xFFFF_FFFFu32;
    for &b in data {
        crc ^= b as u32;
        for _ in 0..8 {
            crc = if crc & 1 != 0 { (crc >> 1) ^ 0xEDB8_8320 } else { crc >> 1 };
        }
    }
    !crc
}

fn field(table: &str, name: &str) -> (u8, u8, u8, u32) {
    for &(t, dw, hi, lo, n, _c, d) in SFDP_FIELDS {
        if t == table && n == name {
            return (dw, hi, lo, d);
        }
    }
    panic!("no SFDP field {table}.{name}")
}

fn header_of(table: &str) -> (u8, u8, u8, u8, u8) {
    for &(t, lsb, msb, len, ma, mi, _c) in SFDP_HEADERS {
        if t == table {
            return (lsb, msb, len, ma, mi);
        }
    }
    panic!("no SFDP header {table}")
}

/// The SFDP structure under construction: DWORDs of each table by name, set field by field.
#[derive(Clone, Debug)]
pub struct Builder {
    pub tables: BTreeMap<String, Vec<u32>>,
    pub access_protocol: u8,
    pub order: Vec<String>,
}

impl Builder {
    pub fn new(profile: Profile) -> Builder {
        let mut b = Builder { tables: BTreeMap::new(), access_protocol: 0xFD, order: vec!["bfpt".into(), if profile == Profile::P1 { "xspi1".into() } else { "xspi2".into() }, "crc".into()] };
        for t in &b.order.clone() {
            let (_, _, len, _, _) = header_of(t);
            let n = if t == "xspi2" { 3 } else { len as usize };
            b.tables.insert(t.clone(), vec![0; n]);
        }
        // every field starts at its table default (fixed bits)
        for &(t, dw, hi, lo, _n, _c, d) in SFDP_FIELDS {
            if let Some(v) = b.tables.get_mut(t) {
                if (dw as usize) <= v.len() {
                    put(&mut v[dw as usize - 1], hi, lo, d);
                }
            }
        }
        if profile == Profile::P2 {
            b.access_protocol = 0xFA;
        }
        b
    }
    pub fn set(&mut self, table: &str, name: &str, value: u32) -> &mut Self {
        let (dw, hi, lo, _) = field(table, name);
        let v = self.tables.get_mut(table).unwrap_or_else(|| panic!("table {table} not in this image"));
        put(&mut v[dw as usize - 1], hi, lo, value);
        self
    }
    pub fn get(&self, table: &str, name: &str) -> u32 {
        let (dw, hi, lo, _) = field(table, name);
        get(self.tables[table][dw as usize - 1], hi, lo)
    }
    /// Lay the structure out: header (8 bytes), one 8-byte parameter header per table, then the tables in order; CRC-32 last.
    pub fn build(&self) -> Vec<u8> {
        let nph = self.order.len();
        let mut ptp = 8 + 8 * nph;
        let mut ptps = vec![];
        for t in &self.order {
            ptps.push(ptp);
            ptp += 4 * self.tables[t].len();
        }
        let mut out = vec![0u8; ptp];
        out[0..4].copy_from_slice(&0x5044_4653u32.to_le_bytes());
        out[4] = 0x0C;
        out[5] = 0x01;
        out[6] = (nph - 1) as u8;
        out[7] = self.access_protocol;
        for (i, t) in self.order.iter().enumerate() {
            let (lsb, msb, _len, ma, mi) = header_of(t);
            let n = self.tables[t].len() as u32;
            let d0 = lsb as u32 | (mi as u32) << 8 | (ma as u32) << 16 | n << 24;
            let d1 = ptps[i] as u32 | (msb as u32) << 24;
            out[8 + 8 * i..12 + 8 * i].copy_from_slice(&d0.to_le_bytes());
            out[12 + 8 * i..16 + 8 * i].copy_from_slice(&d1.to_le_bytes());
            for (j, w) in self.tables[t].iter().enumerate() {
                out[ptps[i] + 4 * j..ptps[i] + 4 * j + 4].copy_from_slice(&w.to_le_bytes());
            }
        }
        let crc_at = *ptps.last().unwrap();
        let c = crc32(&out[..crc_at]);
        out[crc_at..crc_at + 4].copy_from_slice(&c.to_le_bytes());
        out
    }
}

fn mask(hi: u8, lo: u8) -> u32 {
    if hi - lo == 31 { u32::MAX } else { ((1u32 << (hi - lo + 1)) - 1) << lo }
}
fn put(w: &mut u32, hi: u8, lo: u8, v: u32) {
    *w = (*w & !mask(hi, lo)) | ((v << lo) & mask(hi, lo));
}
fn get(w: u32, hi: u8, lo: u8) -> u32 {
    (w & mask(hi, lo)) >> lo
}

/// A parsed SFDP image: tables found through the parameter headers.
#[derive(Clone, Debug)]
pub struct Sfdp {
    pub bytes: Vec<u8>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Hdr {
    pub id: u16,
    pub len: u8,
    pub major: u8,
    pub minor: u8,
    pub ptp: u32,
}

impl Sfdp {
    pub fn new(bytes: Vec<u8>) -> Sfdp {
        Sfdp { bytes }
    }
    fn dw(&self, a: usize) -> Option<u32> {
        let s = self.bytes.get(a..a + 4)?;
        Some(u32::from_le_bytes([s[0], s[1], s[2], s[3]]))
    }
    pub fn nph(&self) -> usize {
        self.bytes.get(6).map(|&n| n as usize + 1).unwrap_or(0)
    }
    pub fn access_protocol(&self) -> u8 {
        self.bytes.get(7).copied().unwrap_or(0)
    }
    pub fn headers(&self) -> Vec<Hdr> {
        (0..self.nph())
            .filter_map(|i| {
                let a = self.dw(8 + 8 * i)?;
                let b = self.dw(12 + 8 * i)?;
                Some(Hdr { id: ((b >> 24) as u16) << 8 | (a & 0xFF) as u16, len: (a >> 24) as u8, major: (a >> 16) as u8, minor: (a >> 8) as u8, ptp: b & 0xFF_FFFF })
            })
            .collect()
    }
    fn find(&self, id: u16) -> Option<Hdr> {
        self.headers().into_iter().find(|h| h.id == id)
    }
    fn table_id(table: &str) -> u16 {
        let (lsb, msb, _, _, _) = header_of(table);
        (msb as u16) << 8 | lsb as u16
    }
    /// Value of a named field of a table, if the table is present and long enough.
    pub fn field(&self, table: &str, name: &str) -> Option<u32> {
        let (dw, hi, lo, _) = field(table, name);
        let h = self.find(Self::table_id(table))?;
        if dw as usize > h.len as usize {
            return None;
        }
        Some(get(self.dw(h.ptp as usize + 4 * (dw as usize - 1))?, hi, lo))
    }
    pub fn has(&self, table: &str) -> bool {
        self.find(Self::table_id(table)).is_some()
    }
    fn f(&self, t: &str, n: &str) -> u32 {
        self.field(t, n).unwrap_or(0)
    }
    /// Memory density in bytes.
    pub fn density_bytes(&self) -> u64 {
        let d = self.f("bfpt", "density");
        if d & 0x8000_0000 != 0 { 1u64 << ((d & 0x7FFF_FFFF).saturating_sub(3)) } else { (d as u64 + 1) / 8 }
    }
    pub fn page_size(&self) -> u32 {
        1 << self.f("bfpt", "page_size_log2")
    }
    /// Erase type n (1..=4): (size in bytes, instruction), None when absent.
    pub fn erase_type(&self, n: u8) -> Option<(u64, u8)> {
        let s = self.f("bfpt", &format!("erase{n}_size"));
        if s == 0 {
            None
        } else {
            Some((1u64 << s, self.f("bfpt", &format!("erase{n}_instr")) as u8))
        }
    }
    /// Typical erase time of type n in ps (JESD216H 6.4.13: (count + 1) x unit, units 1 ms, 16 ms, 128 ms, 1 s).
    pub fn erase_typ(&self, n: u8) -> Ps {
        let u = [1u64, 16, 128, 1000][self.f("bfpt", &format!("erase{n}_time_units")) as usize];
        (self.f("bfpt", &format!("erase{n}_time_count")) as u64 + 1) * u * crate::MS
    }
    /// Maximum erase time = 2 * (count + 1) * typical (6.4.13).
    pub fn erase_max(&self, n: u8) -> Ps {
        2 * (self.f("bfpt", "erase_max_mult") as u64 + 1) * self.erase_typ(n)
    }
    /// Chip erase typical time in ps (6.4.14: units 16 ms, 256 ms, 4 s, 64 s).
    pub fn chip_erase_typ(&self) -> Ps {
        let u = [16u64, 256, 4000, 64000][self.f("bfpt", "chip_erase_units") as usize];
        (self.f("bfpt", "chip_erase_count") as u64 + 1) * u * crate::MS
    }
    /// Page program typical time in ps (6.4.14: units 8 us or 64 us).
    pub fn page_prog_typ(&self) -> Ps {
        let u = [8u64, 64][self.f("bfpt", "page_prog_units") as usize];
        (self.f("bfpt", "page_prog_count") as u64 + 1) * u * crate::US
    }
    pub fn prog_max_mult(&self) -> u64 {
        2 * (self.f("bfpt", "prog_max_mult") as u64 + 1)
    }
    /// Exit deep power down delay in ps (6.4.17: units 128 ns, 1 us, 8 us, 64 us).
    pub fn dpd_exit_delay(&self) -> Ps {
        let u = [128u64, 1000, 8000, 64000][self.f("bfpt", "dpd_delay_units") as usize];
        (self.f("bfpt", "dpd_delay_count") as u64 + 1) * u * 1000
    }
}

/// Default image of a device: sizes, opcodes and times of `Config`.
#[derive(Clone, Debug)]
pub struct Config {
    pub profile: Profile,
    pub size_log2: u32,
    pub page_log2: u32,
}

/// Build the SFDP of the model device (the values are "defined here"; the field layout is JESD216H).
pub fn default_image(c: &Config) -> Vec<u8> {
    let mut b = Builder::new(c.profile);
    let bits = 8u64 << c.size_log2;
    b.set("bfpt", "density", if bits > 1 << 31 { 0x8000_0000 | (c.size_log2 + 3) } else { (bits - 1) as u32 });
    b.set("bfpt", "addr_bytes", 1).set("bfpt", "dtr", 1).set("bfpt", "erase4k_instr", 0x20).set("bfpt", "erase4k_support", 1).set("bfpt", "write_granularity", 1);
    b.set("bfpt", "erase1_size", 12).set("bfpt", "erase1_instr", 0x20).set("bfpt", "erase2_size", 15).set("bfpt", "erase2_instr", 0x52);
    b.set("bfpt", "erase3_size", 16).set("bfpt", "erase3_instr", 0xD8);
    // typical erase times: 4 KB 1 ms, 32 KB 4 ms (count 3 x 1 ms units), 64 KB 16 ms; maximum multiplier count 2 -> 6x ... (2 * (2 + 1))
    b.set("bfpt", "erase_max_mult", 2);
    b.set("bfpt", "erase1_time_units", 0).set("bfpt", "erase1_time_count", 0);
    b.set("bfpt", "erase2_time_units", 0).set("bfpt", "erase2_time_count", 3);
    b.set("bfpt", "erase3_time_units", 1).set("bfpt", "erase3_time_count", 0);
    // chip erase 64 ms (count 3 x 16 ms), page program 64 us (count 7 x 8 us), byte program 8 us / 1 us
    b.set("bfpt", "chip_erase_units", 0).set("bfpt", "chip_erase_count", 3);
    b.set("bfpt", "page_prog_units", 0).set("bfpt", "page_prog_count", 7).set("bfpt", "page_size_log2", c.page_log2).set("bfpt", "prog_max_mult", 4);
    b.set("bfpt", "byte_first_units", 0).set("bfpt", "byte_first_count", 7).set("bfpt", "byte_add_units", 0).set("bfpt", "byte_add_count", 0);
    // deep power down: B9 / AB, 20 us exit delay (count 1 x 8 us units = 16 us -> use count 2: 24 us)
    b.set("bfpt", "dpd_unsupported", 0).set("bfpt", "dpd_enter_instr", 0xB9).set("bfpt", "dpd_exit_instr", 0xAB);
    b.set("bfpt", "dpd_delay_units", 2).set("bfpt", "dpd_delay_count", 2).set("bfpt", "busy_poll_methods", 0b000010);
    b.set("bfpt", "soft_reset_methods", 0b010000 | 0b001000);
    b.set("bfpt", "cmd_ext", 1).set("bfpt", "inband_reset", 0).set("bfpt", "driver_strength", 1);
    b.set("bfpt", "octal_enable_req", 0).set("bfpt", "mode_8s_enable", 0b00100).set("bfpt", "mode_8s_disable", 1);
    if c.profile == Profile::P1 {
        let t = "xspi1";
        b.set(t, "sfdp_dummy_20", 0).set(t, "rdsr_mod4", 1).set(t, "rdsr_lat8", 1).set(t, "rdvreg_lat8", 1).set(t, "wrsr_mod4", 0);
        b.set(t, "read_fast_instr", 0xEE).set(t, "read_fast_wrapped_instr", 0x0C);
        b.set(t, "rdvreg_instr", 0x85).set(t, "rdnvreg_instr", 0).set(t, "wrvreg_instr", 0x81).set(t, "wrnvreg_instr", 0);
        for n in ["read_sfdp_8d", "read_fast_wrapped", "setup_read_wrap", "erase4k", "erase32k", "erase_chip", "read_flag_status", "read_vreg", "write_status_cfg", "clear_flag_status", "write_vreg", "dpd_enter", "dpd_exit", "soft_reset", "reset_enable", "reset_enter_default", "enter_default"] {
            b.set(t, &format!("sup_{n}"), 1);
        }
        b.set(t, "dummy_200", 20).set(t, "pattern_200", 20).set(t, "dummy_166", 16).set(t, "pattern_166", 16);
        b.set(t, "dummy_133", 12).set(t, "pattern_133", 12).set(t, "dummy_100", 8).set(t, "pattern_100", 8);
        b.set(t, "dummy_8d_por", 16);
    } else {
        let t = "xspi2";
        for n in ["xspi_support", "read_reg_wrapped", "read_reg_linear", "read_mem_wrapped", "read_mem_linear", "write_reg_wrapped", "write_reg_linear", "write_mem_linear", "write_mem_wrapped", "wren1", "wren2", "sren", "sr_read", "sr_clear", "word_program", "sector_erase", "chip_erase", "enter_spi"] {
            b.set(t, &format!("sup_{n}"), 1);
        }
        b.set(t, "dummy_200", 20).set(t, "pattern_200", 20).set(t, "dummy_166", 16).set(t, "pattern_166", 16);
        b.set(t, "dummy_133", 12).set(t, "pattern_133", 12).set(t, "dummy_100", 8).set(t, "pattern_100", 8);
    }
    b.build()
}

/// Validate an SFDP image against the structural rules; returns (rule, message) pairs.
pub fn validate(bytes: &[u8]) -> Vec<(Rule, String)> {
    let s = Sfdp::new(bytes.to_vec());
    let mut v = vec![];
    if s.dw(0) != Some(0x5044_4653) {
        v.push((Rule::SfdpSignature, format!("signature {:?}", s.dw(0))));
        return v;
    }
    if bytes.get(5) != Some(&1) {
        v.push((Rule::SfdpMajor, format!("major revision {:?}", bytes.get(5))));
    }
    let ap = s.access_protocol();
    if !matches!(ap, 0xFF | 0xFA | 0xFC | 0xFD | 0xFE | 0xF0..=0xF7) {
        v.push((Rule::SfdpAccess, format!("access protocol {ap:02X}h")));
    }
    let hs = s.headers();
    match hs.first() {
        Some(h) if h.id == 0xFF00 => {}
        h => v.push((Rule::SfdpFirst, format!("first header {h:?}"))),
    }
    let mut spans: Vec<(u32, u32, u16)> = vec![];
    for h in &hs {
        let lsb = (h.id & 0xFF) as u8;
        let msb = (h.id >> 8) as u8;
        let bad_id = (lsb == 0 && msb != 0xFF) || (msb >= 0x80 && lsb != 0 && lsb.count_ones() % 2 == 1);
        if bad_id {
            v.push((Rule::SfdpParamId, format!("parameter id {:04X}h", h.id)));
        }
        if h.ptp % 4 != 0 {
            v.push((Rule::SfdpPtpAlign, format!("table {:04X}h at {:#x}", h.id, h.ptp)));
        }
        let end = h.ptp + 4 * h.len as u32;
        if end as usize > bytes.len() || h.ptp < 8 + 8 * hs.len() as u32 {
            v.push((Rule::SfdpBounds, format!("table {:04X}h {:#x}..{:#x} outside the structure", h.id, h.ptp, end)));
        }
        for &(p, e, id) in &spans {
            if h.ptp < e && p < end && h.ptp != p {
                v.push((Rule::SfdpBounds, format!("table {:04X}h overlaps {:04X}h", h.id, id)));
            }
        }
        spans.push((h.ptp, end, h.id));
        let ok_len = match h.id {
            0xFF00 => (9..=23).contains(&h.len),
            0xFF05 => h.len == 6,
            0xFF06 => h.len == 3,
            0xFF11 => h.len == 1,
            _ => true,
        };
        if !ok_len {
            v.push((Rule::SfdpLength, format!("table {:04X}h length {}", h.id, h.len)));
        }
    }
    if s.has("bfpt") {
        let d1 = s.f("bfpt", "unused_hi");
        let d2 = s.f("bfpt", "unused_lo");
        if d1 != 0x1FF || d2 != 7 {
            v.push((Rule::SfdpUnused, format!("unused bits {d1:#x} {d2:#x}")));
        }
        for n in 1..=4u8 {
            let size = s.f("bfpt", &format!("erase{n}_size"));
            let ins = s.f("bfpt", &format!("erase{n}_instr"));
            if (size == 0) != (ins == 0) && !(size == 0 && ins == 0xFF) {
                v.push((Rule::SfdpErase, format!("erase type {n}: size {size} instruction {ins:#x}")));
            }
        }
        let i4 = s.f("bfpt", "erase4k_instr");
        if i4 != 0xFF && !(1..=4u8).any(|n| s.erase_type(n) == Some((4096, i4 as u8))) {
            v.push((Rule::SfdpErase, format!("4 KB erase instruction {i4:#x} is not an erase type")));
        }
        let d = s.f("bfpt", "density");
        if d & 0x8000_0000 != 0 && (d & 0x7FFF_FFFF) < 32 {
            v.push((Rule::SfdpDensity, format!("density N = {}", d & 0x7FFF_FFFF)));
        }
    }
    for t in ["xspi1", "xspi2"] {
        if !s.has(t) {
            continue;
        }
        for &(tt, dw, hi, lo, n, _c, _d) in SFDP_FIELDS {
            if tt == t && n.starts_with("reserved") && s.field(t, n).map(|x| x != 0).unwrap_or(false) {
                v.push((Rule::SfdpReserved, format!("{t} DWORD {dw} bits {hi}:{lo} = nonzero")));
            }
        }
    }
    if s.has("xspi1") {
        // a supported optional command has its code in the table (only the commands whose code lives in the table)
        for (sup, code) in [("sup_read_fast_wrapped", "read_fast_wrapped_instr"), ("sup_read_vreg", "rdvreg_instr"), ("sup_write_vreg", "wrvreg_instr"), ("sup_read_nvreg", "rdnvreg_instr"), ("sup_write_nvreg", "wrnvreg_instr")] {
            if s.f("xspi1", sup) == 1 && s.f("xspi1", code) == 0 {
                v.push((Rule::SfdpSupport, format!("{sup} set but {code} = 00h")));
            }
        }
    }
    match hs.last() {
        Some(h) if h.id == 0xFF11 && h.ptp as usize + 4 == bytes.len() => {
            let want = crc32(&bytes[..h.ptp as usize]);
            if s.dw(h.ptp as usize) != Some(want) {
                v.push((Rule::SfdpCrc, format!("CRC-32 {:08X} expected {:08X}", s.dw(h.ptp as usize).unwrap_or(0), want)));
            }
        }
        _ => v.push((Rule::SfdpCrc, "the last parameter header is not a CRC-32 table at the end of the structure".into())),
    }
    v
}
