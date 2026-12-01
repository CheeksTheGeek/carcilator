// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The background management functions of the device that have no pin of their own: Auto ECS (JESD239F §7.2.6), and the option block that
//! enables / scales them (`Feat`). Each function keeps its state here; `device.rs` calls it at the commands that drive it and publishes the
//! results through Info Read.

use crate::memory::Memory;
use crate::profile::Density;

/// Optional features and test-scale knobs of the device (all DEFINED HERE where the specification leaves the choice to the vendor).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Feat {
    /// Info Read IRA 1 DQ4 = 0: the vendor logs the number of rows with an uncorrected error per ECS period (UECL).
    pub ecs_ue_count: bool,
    /// Info Read IRA 1 DQ3 = 0: the vendor logs the column address of an uncorrected error.
    pub ecs_ue_col: bool,
    /// Test scale: the ECS address counter covers only the first `ecs_scan_banks` banks (0 = all 16) and `ecs_scan_rows` rows (0 = all).
    pub ecs_scan_banks: u8,
    pub ecs_scan_rows: u32,
    /// Test scale: tECSint in ps (0 = the printed Table 112 value of the density): lets a simulation cover the ECS deadline in microseconds.
    pub ecs_interval_ps: u64,
    /// hPPR resources available per bank at power-up (IRA 25 / 26: bit n = bank n; 0 = none, the default) and tPGM in ps (0 = the 2 s of Table 150; test scale).
    pub hppr_mask: u16,
    pub hppr_tpgm_ps: u64,
    /// Refresh management (§6.13): RFM required (IRA 4 DQ6), RAAIMT / RAAMMT / RAADEC codes (Tables 95-97), ARFM supported with the codes of the levels A - C (Table 101).
    pub rfm_required: bool,
    pub raa: (u8, u8, bool),
    pub arfm: Option<[(u8, u8, bool); 3]>,
    /// IRA 3 DQ7 = 0B: Data Path Protection supported (§7.8).
    pub dpp: bool,
    /// IRA 2 DQ2 = 0B: the device reports a corrected error of the ECC engine test mode as trit 0 (Table 115); false = it reports +1 (DQ2 = 1B).
    pub ecc_eng_ce: bool,
    /// Array bit errors applied when the stored burst (bank, row, column) is first written: (bank, row, col, bit errors).
    pub inject: Vec<(u8, u32, u8, u8)>,
}

impl Default for Feat {
    fn default() -> Self {
        Feat { ecs_ue_count: false, ecs_ue_col: false, ecs_scan_banks: 0, ecs_scan_rows: 0, ecs_interval_ps: 0, hppr_mask: 0, hppr_tpgm_ps: 0, dpp: false, ecc_eng_ce: true, rfm_required: true, raa: (0, 0, false), arfm: None, inject: Vec::new() }
    }
}

impl Feat {
    /// Parse `key=value,key=value` (the `+GDDR7_FEAT=` plusarg): `ecs_ue_count=1`, `ecs_ue_col=1`, `ecs_scan=<banks>x<rows>`, `inject=b:r:c:n+b:r:c:n`.
    pub fn parse(s: &str) -> Result<Feat, String> {
        let mut f = Feat::default();
        for kv in s.split(',').filter(|x| !x.is_empty()) {
            let (k, v) = kv.split_once('=').ok_or_else(|| format!("`{kv}`: expected key=value"))?;
            let n = |x: &str| x.trim().parse::<u64>().map_err(|e| format!("{k}: {e}"));
            match k {
                "ecs_ue_count" => f.ecs_ue_count = n(v)? != 0,
                "ecs_ue_col" => f.ecs_ue_col = n(v)? != 0,
                "ecs_scan" => {
                    let (b, r) = v.split_once('x').ok_or("ecs_scan=<banks>x<rows>")?;
                    f.ecs_scan_banks = n(b)? as u8;
                    f.ecs_scan_rows = n(r)? as u32;
                }
                "dpp" => f.dpp = n(v)? != 0,
                "ecc_eng_ce" => f.ecc_eng_ce = n(v)? != 0,
                "ecs_interval" => f.ecs_interval_ps = n(v)?,
                "rfm" => {
                    let p: Vec<u64> = v.split(':').map(n).collect::<Result<_, _>>()?;
                    if p.len() != 4 || p[1] > 6 || p[2] > 3 {
                        return Err("rfm=<required>:<raaimt 0-6>:<raammt 0-3>:<raadec 0-1>".into());
                    }
                    f.rfm_required = p[0] != 0;
                    f.raa = (p[1] as u8, p[2] as u8, p[3] != 0);
                }
                "arfm" => {
                    let lv: Vec<&str> = v.split('+').collect();
                    if lv.len() != 3 {
                        return Err("arfm=<imt:mmt:dec>+<imt:mmt:dec>+<imt:mmt:dec> (levels A, B, C)".into());
                    }
                    let mut a = [(0u8, 0u8, false); 3];
                    for (i, l) in lv.iter().enumerate() {
                        let p: Vec<u64> = l.split(':').map(n).collect::<Result<_, _>>()?;
                        if p.len() != 3 || p[0] > 6 || p[1] > 3 {
                            return Err("arfm level: <raaimt 0-6>:<raammt 0-3>:<raadec 0-1>".into());
                        }
                        a[i] = (p[0] as u8, p[1] as u8, p[2] != 0);
                    }
                    f.arfm = Some(a);
                }
                "hppr" => f.hppr_mask = u16::from_str_radix(v.trim(), 16).map_err(|e| format!("hppr: {e}"))?,
                "hppr_tpgm" => f.hppr_tpgm_ps = n(v)?,
                "inject" => {
                    for e in v.split('+').filter(|x| !x.is_empty()) {
                        let p: Vec<u64> = e.split(':').map(n).collect::<Result<_, _>>()?;
                        if p.len() != 4 {
                            return Err(format!("inject entry `{e}`: bank:row:col:n"));
                        }
                        f.inject.push((p[0] as u8, p[1] as u32, p[2] as u8, p[3] as u8));
                    }
                }
                _ => return Err(format!("unknown feature option `{k}`")),
            }
        }
        Ok(f)
    }
}

/// Number of ECS code words in one row (bursts per page, §2.5).
pub const COLS: u8 = 64;
/// A row with more corrected errors than this is logged (CEAL, §7.2.6).
pub const CE_LOG_MIN: u32 = 8;

/// What one ECS operation found.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EcsHit {
    None,
    Corrected,
    Uncorrected,
}

/// The Auto ECS engine (JESD239F §7.2.6): one operation = one 272b code word (one stored burst). The address counter increments the column,
/// then the row, then the bank; a full wrap is one tECS period.
#[derive(Clone, Debug)]
pub struct Ecs {
    pub ue_count_sup: bool,
    pub ue_col_sup: bool,
    banks: u8,
    rows: u32,
    density: Density,
    addr: (u8, u32, u8),
    row_ce: u32,
    row_ue: bool,
    max_ce_logged: u32,
    ue_rows: u32,
    pub ce_flag: bool,
    pub ue_flag: bool,
    pub uecnt_flag: bool,
    pub ce_log: (u8, u32),
    pub ue_log: (u8, u32, u8),
    pub ue_count: u8,
    /// Operations since the last ECS reset.
    pub ops: u64,
    /// MR22 OP11 / OP8 at the first operation after a reset: they may not change until the next ECS reset.
    pub locked: Option<(bool, bool)>,
    /// Completed tECS periods.
    pub periods: u64,
}

impl Ecs {
    pub fn new(density: Density, f: &Feat) -> Ecs {
        let rows = if f.ecs_scan_rows == 0 { 1 << density.row_bits() } else { f.ecs_scan_rows.min(1 << density.row_bits()) };
        let banks = if f.ecs_scan_banks == 0 { 16 } else { f.ecs_scan_banks.min(16) };
        let mut e = Ecs {
            ue_count_sup: f.ecs_ue_count,
            ue_col_sup: f.ecs_ue_col,
            banks,
            rows,
            density,
            addr: (0, 0, 0),
            row_ce: 0,
            row_ue: false,
            max_ce_logged: 0,
            ue_rows: 0,
            ce_flag: false,
            ue_flag: false,
            uecnt_flag: false,
            ce_log: (0, 0),
            ue_log: (0, 0, 0),
            ue_count: 0,
            ops: 0,
            locked: None,
            periods: 0,
        };
        e.reset();
        e
    }

    /// ECS reset (MR22 OP10, or the device reset): the address counter, the running UE count, the logs and the flags.
    pub fn reset(&mut self) {
        self.addr = (0, 0, 0);
        self.row_ce = 0;
        self.row_ue = false;
        self.max_ce_logged = 0;
        self.ue_rows = 0;
        self.ce_flag = false;
        self.ue_flag = false;
        self.uecnt_flag = false;
        self.ce_log = (0, 0);
        self.ue_log = (0, 0, 0);
        self.ue_count = 0;
        self.ops = 0;
        self.locked = None;
        self.periods = 0;
    }

    /// ECS flag reset (MR22 OP9, or an IRA 24 read-out).
    pub fn clear_flags(&mut self) {
        self.ce_flag = false;
        self.ue_flag = false;
        self.uecnt_flag = false;
    }

    /// The ECS FLAG of IRA 16 DQ7: the OR of the three error flags.
    pub fn any_flag(&self) -> bool {
        self.ce_flag || self.ue_flag || self.uecnt_flag
    }

    /// Backdoor: put the address counter at (bank, row, column).
    pub fn set_addr(&mut self, bank: u8, row: u32, col: u8) {
        self.addr = (bank % self.banks, row % self.rows, col % COLS);
        self.row_ce = 0;
        self.row_ue = false;
    }

    pub fn addr(&self) -> (u8, u32, u8) {
        self.addr
    }

    /// One ECS read-modify-write cycle at the address counter (§7.2.6 steps 1-4); `overwrite` = MR22 OP8.
    pub fn op(&mut self, mem: &mut Memory, overwrite: bool, on: bool) -> EcsHit {
        if self.locked.is_none() {
            self.locked = Some((on, overwrite));
        }
        self.ops += 1;
        let (b, r, c) = self.addr;
        let mut cell = mem.get(b, r, c);
        let known = mem.has(b, r, c) && !cell.x;
        let mut hit = EcsHit::None;
        if known {
            if cell.flips == 1 {
                // correctable: corrected and written back
                cell.flips = 0;
                mem.put(b, r, c, cell);
                self.row_ce += 1;
                hit = EcsHit::Corrected;
            } else if cell.flips >= 2 {
                // uncorrectable: the code word is not written back
                hit = EcsHit::Uncorrected;
                self.row_ue = true;
                if overwrite || !self.ue_flag {
                    self.ue_log = (b, r, c);
                }
                self.ue_flag = true;
            }
        }
        self.advance(overwrite);
        hit
    }

    fn advance(&mut self, overwrite: bool) {
        let (mut b, mut r, mut c) = self.addr;
        c += 1;
        if c >= COLS {
            c = 0;
            self.end_row(b, r, overwrite);
            loop {
                r += 1;
                if r >= self.rows {
                    r = 0;
                    b += 1;
                    if b >= self.banks {
                        b = 0;
                        self.end_period();
                    }
                }
                if self.density.row_exists(r) {
                    break;
                }
            }
        }
        self.addr = (b, r, c);
    }

    /// The row has been scrubbed completely: CEAL and the UECL row count.
    fn end_row(&mut self, b: u8, r: u32, overwrite: bool) {
        let n = self.row_ce;
        // CEAL (§7.2.6): more than 8 corrected errors in the row; with `maintain` also more than the count logged before
        if n > CE_LOG_MIN && (overwrite || n > self.max_ce_logged) {
            self.ce_log = (b, r);
            self.max_ce_logged = n;
            self.ce_flag = true;
        }
        if self.row_ue && self.ue_count_sup {
            self.ue_rows = (self.ue_rows + 1).min(15);
        }
        self.row_ce = 0;
        self.row_ue = false;
    }

    fn end_period(&mut self) {
        self.periods += 1;
        if self.ue_count_sup {
            self.ue_count = self.ue_rows as u8;
            self.uecnt_flag = true;
        }
        self.ue_rows = 0;
    }
}

/// The MR31 guard keys of Table 126: (OP[11], OP[7:0]) of Seq1 .. Seq4.
pub const HPPR_KEYS: [u16; 4] = [0x800 | 0xcf, 0x800 | 0x73, 0x800 | 0xbb, 0x800 | 0x3b];

/// The hPPR entry / repair state (JESD239F §7.7).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HpprPhase {
    Idle,
    /// `k` guard keys were accepted.
    Key(u8),
    /// All four keys, waiting for the ACT with the failing address.
    Armed,
    /// ACT at `act_t` (ps): the repair runs for tPGM.
    Prog { bank: u8, row: u32, act_t: u64 },
    /// PRE at `pre_t`; `ok` = the PRE came after tPGM.
    Recog { bank: u8, row: u32, pre_t: u64, ok: bool },
    /// Exit at `exit_t`: waiting for tPGMPST, then a reset (or the next guard key).
    Post { exit_t: u64 },
}

/// Hard post package repair state. The fuses survive RESET_n (an e-fuse is permanent): the struct is carried over a device reset.
#[derive(Clone, Debug)]
pub struct Hppr {
    pub phase: HpprPhase,
    /// Resource available per bank (IRA 25 / 26).
    pub avail: u16,
    /// (bank, row) of every completed repair.
    pub repaired: Vec<(u8, u32)>,
    /// The repair of the current procedure ran to completion (tPGM and tPGM_Exit observed).
    pub pending_ok: Option<(u8, u32)>,
}

impl Hppr {
    pub fn new(f: &Feat) -> Hppr {
        Hppr { phase: HpprPhase::Idle, avail: f.hppr_mask, repaired: Vec::new(), pending_ok: None }
    }
}

/// RAAIMT, RAAMMT and RAADEC in activates (Tables 95-97) for the codes of an Info Read register.
pub fn raa_values(code: (u8, u8, bool)) -> (u32, u32, u32) {
    let imt = 16 + 4 * code.0 as u32;
    let mmt = imt * [6, 8, 10, 12][code.1 as usize & 3];
    let dec = if code.2 { imt / 2 } else { imt };
    (imt, mmt, dec)
}

/// The refresh window the DRFM rate limit counts in (DEFINED HERE: JESD239F names tREF without a value in §6.13.2), ps.
pub const TREF_WINDOW_PS: u64 = 32_000_000_000;
/// DRFMpb commands to one bank / row combination per tREF window (§6.13.2).
pub const DRFM_PER_ROW_MAX: usize = 1024;
