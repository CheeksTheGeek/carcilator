// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Per pseudo channel (= DWORD) data path state: the strobe grid of every read and write burst, captured write data, the read output
//! pattern and the read DBI history (JESD238B.01 §6.3.3, §6.2, §6.4.2; design decisions HD1-HD6 in docs/design/hbm3.md).
//!
//! The strobe is a clock that toggles at one edge per UI (tCK/4). A burst owns a grid of strobe slots: slot `s` is expected at
//! `anchor + s x UI`. Preamble, data and postamble are all just toggles, so back-to-back bursts merge into one continuous grid.

use crate::command::BankAddr;
use crate::memory::Severity;

/// Data of a read UI as the device drives it.
#[derive(Clone, Copy, Debug, Default)]
pub struct OutUi {
    pub dq: u32,
    pub dqx: u32,
    pub dbi: u8,
    pub dbix: u8,
    pub ecc: u8,
    pub eccx: u8,
    pub dpar: bool,
    pub dparx: bool,
    /// SEV[1:0] of this UI (DWORD loopback reads only).
    pub sev: u8,
}

#[derive(Clone, Debug)]
pub struct Burst {
    pub write: bool,
    pub bank: BankAddr,
    pub row: u32,
    pub col: u8,
    /// Time of the command's first (rising) beat.
    pub t0: u64,
    /// Nominal time of strobe slot 0.
    pub anchor: u64,
    /// End of the strobe grid (time of the slot after the last).
    pub end: u64,
    /// Slots of one data copy (16 write, 20 read) and the parity shift (None = no parity copy).
    pub base: usize,
    pub par_shift: Option<usize>,
    // write capture
    pub dq: [u32; 8],
    pub dqx: [u32; 8],
    pub dbi: [u8; 8],
    pub dbix: [u8; 8],
    pub ecc: [u8; 8],
    pub eccx: [u8; 8],
    pub dpar: [bool; 8],
    pub dparx: [bool; 8],
    pub got: u16,
    pub pgot: u16,
    pub reported_hole: bool,
    /// Slots whose edge has been matched (bit per slot).
    pub seen: u64,
    /// Offset of the first matched strobe edge from the nominal grid (ps).
    pub off: Option<i64>,
    /// Slots already judged by `expire_slots`.
    pub checked: u64,
    /// Parity error flags of the two clock halves of the burst.
    pub perr: [bool; 2],
    // read output
    pub out: [OutUi; 8],
    pub sev: Severity,
    pub sev_on: bool,
    pub md: bool,
    pub wdbi: bool,
    pub rdbi: bool,
    /// A DWORD loopback burst (§6.8): the data go to / come from the MISR registers; SEV is an input on writes.
    pub lb: bool,
    pub sevin: [u8; 8],
}

impl Burst {
    pub fn slots(&self) -> usize {
        self.base + self.par_shift.unwrap_or(0)
    }
    pub fn data0(&self) -> usize {
        if self.write { 4 } else { 8 }
    }
    pub fn covers(&self, s: i64) -> bool {
        if s < 0 {
            return false;
        }
        let s = s as usize;
        s < self.base || self.par_shift.is_some_and(|p| s >= p && s < p + self.base)
    }
    /// Region of a slot: 0 = preamble, 1 = data (or parity data), 2 = postamble.
    pub fn region(&self, s: usize) -> u8 {
        let (pre, post) = if self.write { (4, 12) } else { (8, 16) };
        let r = |x: usize| {
            if x < pre {
                0
            } else if x < post {
                1
            } else {
                2
            }
        };
        if s < self.base { r(s) } else { r(s - self.par_shift.unwrap_or(0)) }
    }
}

#[derive(Clone, Debug)]
pub struct DataPath {
    pub bursts: Vec<Burst>,
    /// Current WDQS level of this DWORD (None = not yet seen).
    pub wdqs: Option<bool>,
    pub wdqs_div: bool,
    pub last_edge_t: Option<u64>,
    pub last_rise_t: Option<u64>,
    pub last_fall_t: Option<u64>,
    /// Time of the last edge that sampled write data or parity.
    pub last_sample_t: Option<u64>,
    /// Observed WDQS edge times (recent).
    pub obs: Vec<u64>,
    /// Last change time of any data pin of this DWORD and of each pin (32 DQ, 4 DBI, 2 ECC, DPAR).
    pub chg_any: Option<u64>,
    pub chg_pin: [Option<u64>; 39],
    // read output state
    pub o_dq: u32,
    pub o_dqx: u32,
    pub o_dbi: u8,
    pub o_dbix: u8,
    pub o_ecc: u8,
    pub o_eccx: u8,
    pub o_sev: u8,
    pub o_dpar: bool,
    pub o_dparx: bool,
    pub oe_data: bool,
    pub oe_dpar: bool,
    pub rdqs: bool,
    // read DBI history (transmitted bytes and DBI levels)
    pub prev_dq: u32,
    pub prev_dbi: u8,
    /// WDQS-to-CK phase detector value shown on DERR.
    pub derr_train: bool,
}

impl DataPath {
    pub fn new() -> DataPath {
        DataPath {
            bursts: Vec::new(),
            wdqs: None,
            wdqs_div: false,
            last_edge_t: None,
            last_rise_t: None,
            last_fall_t: None,
            last_sample_t: None,
            obs: Vec::new(),
            chg_any: None,
            chg_pin: [None; 39],
            o_dq: 0,
            o_dqx: 0,
            o_dbi: 0,
            o_dbix: 0,
            o_ecc: 0,
            o_eccx: 0,
            o_sev: 0,
            o_dpar: false,
            o_dparx: false,
            oe_data: false,
            oe_dpar: false,
            rdqs: false,
            prev_dq: 0,
            prev_dbi: 0,
            derr_train: false,
        }
    }
    pub fn dbi_reset(&mut self) {
        self.prev_dq = 0;
        self.prev_dbi = 0;
    }
    /// A read or write burst has not finished its strobe grid.
    pub fn busy(&self, now: u64) -> bool {
        self.bursts.iter().any(|b| now < b.end)
    }
    /// Table 29: the transmitted byte and DBI level for `byte` after `prev` (transmitted) with the previous DBI level.
    pub fn dbi_byte(prev: u8, prev_dbi: bool, byte: u8) -> (u8, bool) {
        let n = (prev ^ byte).count_ones();
        if n > 4 || (n == 4 && prev_dbi) { (!byte, true) } else { (byte, false) }
    }
}

impl Default for DataPath {
    fn default() -> Self {
        DataPath::new()
    }
}
