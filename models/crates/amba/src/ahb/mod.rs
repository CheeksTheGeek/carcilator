// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! AMBA AHB-Lite / AHB5 models, written from the Arm specification (`docs/ref/ahb/`, rule catalogue `docs/ref/ahb/rules.md`).
//!
//! * [`addr`]: burst addresses, the 1KB rule, byte lanes for LE / BE8 / BE32, HPROT memory types.
//! * [`check`]: the protocol checker, one named [`check::Rule`] per rule.
//! * [`mgr`]: the Manager model (all transfer types, sizes, bursts, BUSY, waited-transfer changes, error cancel, locked and exclusive
//!   sequences, scoreboard). [`sub`]: the Subordinate (memory, wait states, ERROR, exclusive monitor).
//! * [`harness`]: Manager + Subordinate + checker wired back to back.
//! * [`ic`]: decoder / multiplexor / default Subordinate bus and a multi-Manager arbiter.
//!
//! Cycle contract (same as the AXI models): a model's registered drive for the coming cycle is `model.sig`; `model.clock(reset_n, ...)`
//! consumes the other side's values at the edge and computes the next drive; the checker is shown the manager-side view (the
//! multiplexed `HREADY` / `HRESP` / `HRDATA` / `HEXOKAY`) at the same edge. A Subordinate takes the bus `HREADY` as an input and drives
//! `HREADYOUT` (in [`AhbS::hready`]).

pub mod addr;
pub mod check;
pub mod harness;
pub mod ic;
pub mod mgr;
pub mod sub;

/// `HTRANS` encodings (C Table 3-1).
pub const IDLE: u8 = 0;
pub const BUSY: u8 = 1;
pub const NONSEQ: u8 = 2;
pub const SEQ: u8 = 3;

/// `HBURST` encodings (C Table 3-4).
pub const SINGLE: u8 = 0;
pub const INCR: u8 = 1;
pub const WRAP4: u8 = 2;
pub const INCR4: u8 = 3;
pub const WRAP8: u8 = 4;
pub const INCR8: u8 = 5;
pub const WRAP16: u8 = 6;
pub const INCR16: u8 = 7;

/// The `Endian` property (C 6.2).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Endian {
    Le,
    /// byte-invariant big-endian: identical byte lanes to little-endian
    Be8,
    /// word-invariant big-endian
    Be32,
}

/// Interface configuration (the properties of `docs/ref/ahb/signals.md`).
#[derive(Clone, Debug)]
pub struct AhbCfg {
    /// Data bus width in bytes (1..=128).
    pub data_bytes: usize,
    pub addr_bits: u32,
    /// `Extended_Memory_Types`: HPROT is 7 bits (else 4).
    pub ext_mem: bool,
    /// `Secure_Transfers`: HNONSEC present.
    pub secure: bool,
    /// `Exclusive_Transfers`: HEXCL, HMASTER, HEXOKAY present.
    pub excl: bool,
    /// `Write_Strobes`: HWSTRB present.
    pub write_strobes: bool,
    pub endian: Endian,
    pub hmaster_bits: u32,
    pub user_req_bits: u32,
    pub user_data_bits: u32,
    pub user_resp_bits: u32,
    /// Subordinate address regions `[lo, hi)` (rule LK-1 and the decoder); empty = unknown.
    pub regions: Vec<(u64, u64)>,
    /// Watchdog in cycles (0 = off), rule SYS-1.
    pub timeout: u32,
}

impl AhbCfg {
    /// An AHB-Lite interface of `data_bytes` bytes (no AHB5 properties).
    pub fn lite(data_bytes: usize) -> Self {
        AhbCfg { data_bytes, addr_bits: 32, ext_mem: false, secure: false, excl: false, write_strobes: false, endian: Endian::Le, hmaster_bits: 0, user_req_bits: 0, user_data_bits: 0, user_resp_bits: 0, regions: Vec::new(), timeout: 0 }
    }
    /// An AHB5 interface with every optional property of the models.
    pub fn ahb5(data_bytes: usize) -> Self {
        AhbCfg { ext_mem: true, secure: true, excl: true, write_strobes: true, hmaster_bits: 4, ..Self::lite(data_bytes) }
    }
    /// log2(data_bytes): the HSIZE of a full-width transfer.
    pub fn full_size(&self) -> u8 {
        self.data_bytes.trailing_zeros() as u8
    }
    pub fn strb_mask(&self) -> u128 {
        if self.data_bytes >= 128 { u128::MAX } else { (1u128 << self.data_bytes) - 1 }
    }
    pub fn hprot_bits(&self) -> u32 {
        if self.ext_mem { 7 } else { 4 }
    }
    pub fn hmaster_mask(&self) -> u32 {
        if self.hmaster_bits >= 32 { u32::MAX } else { (1u32 << self.hmaster_bits) - 1 }
    }
    /// Index of the region holding `a`.
    pub fn region_of(&self, a: u64) -> Option<usize> {
        self.regions.iter().position(|&(lo, hi)| a >= lo && a < hi)
    }
}

/// The signals the Manager drives (address phase and the data-phase write data).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AhbM {
    pub htrans: u8,
    pub haddr: u64,
    pub hwrite: bool,
    pub hsize: u8,
    pub hburst: u8,
    pub hprot: u8,
    pub hmastlock: bool,
    pub hnonsec: bool,
    pub hexcl: bool,
    pub hmaster: u32,
    pub hwdata: Vec<u8>,
    pub hwstrb: u128,
    pub hauser: u64,
    pub hwuser: u64,
}

impl AhbM {
    pub fn wbyte(&self, lane: usize) -> u8 {
        self.hwdata.get(lane).copied().unwrap_or(0)
    }
}

/// The signals the Subordinate (or, after the multiplexor, the bus) drives. `hready` is `HREADYOUT` of a Subordinate and `HREADY` of
/// the multiplexed view.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AhbS {
    pub hready: bool,
    pub hresp: bool,
    pub hrdata: Vec<u8>,
    pub hexokay: bool,
    pub hruser: u64,
    pub hbuser: u64,
}

impl Default for AhbS {
    fn default() -> Self {
        AhbS { hready: true, hresp: false, hrdata: Vec::new(), hexokay: false, hruser: 0, hbuser: 0 }
    }
}

impl AhbS {
    pub fn rbyte(&self, lane: usize) -> u8 {
        self.hrdata.get(lane).copied().unwrap_or(0)
    }
}

/// X/Z flags of the signals (four-state simulators).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct AhbXf {
    pub trans: bool,
    pub addr: bool,
    pub ready: bool,
    pub resp: bool,
    /// HBURST, HSIZE, HWRITE, HPROT, HMASTLOCK
    pub ctl: bool,
    /// HWDATA bytes of the active lanes
    pub wdata: bool,
    /// HRDATA bytes of the active lanes
    pub rdata: bool,
}
