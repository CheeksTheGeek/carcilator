// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! JESD79-4-1B: 3D stacked DDR4 (2H / 4H / 8H) as a composite of one planar [`Device`] per logical rank plus the logical-rank-to-logical-rank rules
//! (tRRD_dlr, tFAW_dlr, tCCD_dlr, tRFC_dlr, the chip ID range). Add-only: the planar device, its rule registry and its catalogue gates are untouched
//! (`StackRule` is a separate registry); each logical rank is a standard DDR4 device of the logical rank density, so tRRD_S/L_slr, tFAW_slr, tRFC_slr,
//! tXS and the refresh interval per logical rank are the planar rules of that rank (JESD79-4-1B §4.2, §4.4, Tables 19, 47-49).
//!
//! Pins: the planar pins of [`PinsIn`] with `c` = chip ID C[2:0]; the one `cs_n` of the stack is shared by every logical rank and the chip ID selects the
//! logical rank of a command (Table 12). MRS (one register set for the whole stack, Table 7), ZQ calibration, self refresh and power down apply to all
//! logical ranks. A rank not selected sees DES (CS_n high) with the shared CKE.
//! Data: `docs/ref/ddr4/3ds.toml`, generated into `stack_gen.rs` by `tools/ddr4/gen_3ds.py`.

use crate::command::{CaFrame, Command, DecodeCtx, decode};
use crate::config::{Config, Density};
use crate::device::Device;
use crate::pins::{Bits, PinsIn, PinsOut};
use crate::rules::Violation;
use crate::stack_gen::{ORGS, TCCD_DLR, TFAW_DLR_NCK, TRFC_DLR, TRRD_DLR_NCK};
use crate::timing::{nck_13_5, nck_ceil};
use std::collections::VecDeque;
use std::fmt;

/// Mutation offset of a literal limit (0 without the `mutation` feature).
fn lit_delta(key: &str) -> i64 {
    #[cfg(feature = "mutation")]
    {
        crate::mutation::lit_delta(key)
    }
    #[cfg(not(feature = "mutation"))]
    {
        let _ = key;
        0
    }
}

/// A rule of the 3DS addendum (the planar `Rule` registry is unchanged).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum StackRule {
    TrrdDlr,
    TfawDlr,
    TccdDlr,
    TrfcDlr,
    /// A chip ID beyond the stack height.
    CidRange,
}

impl StackRule {
    pub const ALL: &'static [StackRule] = &[StackRule::TrrdDlr, StackRule::TfawDlr, StackRule::TccdDlr, StackRule::TrfcDlr, StackRule::CidRange];
    pub fn name(self) -> &'static str {
        match self {
            StackRule::TrrdDlr => "tRRD_dlr",
            StackRule::TfawDlr => "tFAW_dlr",
            StackRule::TccdDlr => "tCCD_dlr",
            StackRule::TrfcDlr => "tRFC_dlr",
            StackRule::CidRange => "CID(range)",
        }
    }
    pub fn src(self) -> &'static str {
        match self {
            StackRule::TrrdDlr => "JESD79-4-1B §4.2, Tables 47-49 (tRRD_dlr = 4 nCK)",
            StackRule::TfawDlr => "JESD79-4-1B §4.2, Tables 47-49 (no more than four ACT to the whole 3DS in tFAW_dlr = 16 nCK)",
            StackRule::TccdDlr => "JESD79-4-1B §4.3, Tables 15-18 (tCCD_dlr = max(4 nCK, X ns) between RD/RD and WR/WR of different logical ranks)",
            StackRule::TrfcDlr => "JESD79-4-1B §4.4, Table 19 (REF to REF of different logical ranks)",
            StackRule::CidRange => "JESD79-4-1B §2.5, Table 1, Table 12 (the chip ID selects one of the logical ranks of the stack)",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StackViolation {
    pub rule: StackRule,
    pub t_ps: u64,
    pub lr: Option<u32>,
    pub detail: String,
}

impl fmt::Display for StackViolation {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "DDR4 {} violated at {} ps", self.rule.name(), self.t_ps)?;
        if let Some(l) = self.lr {
            write!(f, " (logical rank {l})")?;
        }
        write!(f, ": {} [{}]", self.detail, self.rule.src())
    }
}

#[derive(Debug)]
pub enum StackError {
    /// 2, 4 or 8 logical ranks only.
    Organization(u32),
    /// The logical rank density has no 3DS table (4, 8 or 16 Gb).
    Density(u32),
    /// The clock is slower than the slowest 3DS grade (DDR4-1600-3DS).
    Clock(u32),
}

/// Number of chip ID pins of an organization (Table 1).
pub fn chip_id_pins(logical_ranks: u32) -> Option<u32> {
    ORGS.iter().find(|o| o.0 == logical_ranks).map(|o| o.1)
}

/// tCCD_dlr in ps and nCK at a clock (Tables 15-18).
pub fn tccd_dlr(tck_ps: i64) -> (i64, i64) {
    let row = TCCD_DLR.iter().find(|r| r.1 <= tck_ps).unwrap_or(&TCCD_DLR[0]);
    (row.2, nck_13_5(row.2, tck_ps).max(4))
}

/// tRFC_dlr in ns for a logical rank density and the refresh rate of the REF (1, 2 or 4) (Table 19).
pub fn trfc_dlr_ns(density_gb: u32, optional16: bool, rate: u32) -> Option<i64> {
    let i = match rate {
        1 => 0,
        2 => 1,
        4 => 2,
        _ => return None,
    };
    TRFC_DLR.iter().find(|r| r.0 == density_gb && (density_gb != 16 || r.1 == optional16)).map(|r| r.2[i])
}

pub struct Stack3ds {
    lr: u32,
    subs: Vec<Device>,
    ck: Option<bool>,
    cyc: u64,
    tck: i64,
    cke_prev: bool,
    last_act: Option<(u64, u32)>,
    acts: VecDeque<u64>,
    last_rd: Option<(u64, u32)>,
    last_wr: Option<(u64, u32)>,
    last_ref: Option<(u64, u32)>,
    dev_viol: Vec<(u32, Violation)>,
    add: Vec<StackViolation>,
    outs: PinsOut,
}

impl Stack3ds {
    /// `cfg` describes one logical rank (its density is the logical rank density: 4, 8 or 16 Gb); `logical_ranks` = 2, 4 or 8.
    pub fn new(cfg: Config, logical_ranks: u32) -> Result<Stack3ds, StackError> {
        if chip_id_pins(logical_ranks).is_none() {
            return Err(StackError::Organization(logical_ranks));
        }
        if !matches!(cfg.density, Density::Gb4 | Density::Gb8 | Density::Gb16) {
            return Err(StackError::Density(cfg.density.gb()));
        }
        if cfg.tck_ps as i64 > TCCD_DLR[0].1 {
            return Err(StackError::Clock(cfg.tck_ps));
        }
        let tck = cfg.tck_ps as i64;
        let subs = (0..logical_ranks).map(|_| Device::new(cfg.clone())).collect();
        Ok(Stack3ds {
            lr: logical_ranks,
            subs,
            ck: None,
            cyc: 0,
            tck,
            cke_prev: false,
            last_act: None,
            acts: VecDeque::new(),
            last_rd: None,
            last_wr: None,
            last_ref: None,
            dev_viol: Vec::new(),
            add: Vec::new(),
            outs: PinsOut::default(),
        })
    }

    pub fn logical_ranks(&self) -> u32 {
        self.lr
    }
    pub fn rank(&self, lr: u32) -> &Device {
        &self.subs[lr as usize]
    }
    pub fn rank_mut(&mut self, lr: u32) -> &mut Device {
        &mut self.subs[lr as usize]
    }
    /// Violations of the planar rules, with the logical rank that reported them.
    pub fn violations(&self) -> &[(u32, Violation)] {
        &self.dev_viol
    }
    pub fn take_violations(&mut self) -> Vec<(u32, Violation)> {
        std::mem::take(&mut self.dev_viol)
    }
    pub fn stack_violations(&self) -> &[StackViolation] {
        &self.add
    }
    pub fn take_stack_violations(&mut self) -> Vec<StackViolation> {
        std::mem::take(&mut self.add)
    }
    pub fn outputs(&self) -> PinsOut {
        self.outs
    }

    fn report(&mut self, t: u64, rule: StackRule, lr: Option<u32>, detail: String) {
        self.add.push(StackViolation { rule, t_ps: t, lr, detail });
    }

    /// Evaluate at time `t_ps` (call on every input change, like [`Device::eval`]).
    pub fn eval(&mut self, t_ps: u64, p: &PinsIn) -> PinsOut {
        let cs_low = p.cs_n.level() == Some(false);
        let cid = p.c.val & 7;
        let cid_known = p.c.unk & 7 == 0;
        let ck_now = match (p.ck_t.level(), p.ck_c.level()) {
            (Some(a), Some(b)) if a != b => Some(a),
            _ => self.ck,
        };
        let rise = self.ck == Some(false) && ck_now == Some(true);
        self.ck = ck_now;
        if rise {
            self.cyc += 1;
            self.sample(t_ps, p);
        }
        let mut merged = PinsOut::default();
        for i in 0..self.lr {
            let mut b = *p;
            // a command reaches every logical rank when it is an MRS-class broadcast, otherwise only the selected one
            let this = cs_low && cid_known && cid as u32 == i;
            let bcast = cs_low && self.is_broadcast(p);
            b.cs_n = Bits::known(!(this || bcast) as u32);
            b.c = Bits::known(0);
            let o = self.subs[i as usize].eval(t_ps, &b);
            for v in self.subs[i as usize].take_violations() {
                self.dev_viol.push((i, v));
            }
            if o.dq_oe != 0 && merged.dq_oe == 0 {
                merged.dq = o.dq;
                merged.dq_oe = o.dq_oe;
            }
            if o.dqs_oe != 0 && merged.dqs_oe == 0 {
                merged.dqs_t = o.dqs_t;
                merged.dqs_c = o.dqs_c;
                merged.dqs_oe = o.dqs_oe;
            }
            if o.alert_oe && !merged.alert_oe {
                merged.alert_n = o.alert_n;
                merged.alert_oe = true;
            }
            for l in 0..2 {
                merged.rtt_dq[l] = merged.rtt_dq[l].max(o.rtt_dq[l]);
                merged.rtt_dqs[l] = merged.rtt_dqs[l].max(o.rtt_dqs[l]);
            }
        }
        self.outs = merged;
        merged
    }

    /// MRS and ZQ calibration address one register set / one ZQ pin for the whole stack (Table 7, §4.5).
    fn is_broadcast(&self, p: &PinsIn) -> bool {
        let mut b = *p;
        b.cs_n = Bits::known(0);
        let cmd = decode(&CaFrame::sample(0, self.cyc, &b), DecodeCtx { cke_prev: self.cke_prev, otf: false, in_self_refresh: false });
        matches!(cmd, Command::Mrs { .. } | Command::Zqcl | Command::Zqcs)
    }

    fn sample(&mut self, t: u64, p: &PinsIn) {
        let cke = p.cke.level() == Some(true);
        let cke_prev = self.cke_prev;
        self.cke_prev = cke;
        if p.cs_n.level() != Some(false) {
            return;
        }
        let mode = self.subs[0].mode_registers().burst_mode();
        let ctx = DecodeCtx { cke_prev, otf: mode == crate::mr::BurstMode::Otf, in_self_refresh: false };
        let cmd = decode(&CaFrame::sample(t, self.cyc, p), ctx);
        if matches!(cmd, Command::Mrs { .. } | Command::Zqcl | Command::Zqcs | Command::Des | Command::Nop) {
            return;
        }
        if p.c.unk & 7 != 0 {
            return;
        }
        let lr = (p.c.val & 7) as u32;
        let pins = chip_id_pins(self.lr).unwrap_or(0);
        if lr >= self.lr || (lr >> pins) != 0 {
            self.report(t, StackRule::CidRange, Some(lr), format!("chip ID {lr} for {} on a {}-high stack", cmd.abbr(), self.lr));
            return;
        }
        let cyc = self.cyc;
        let tck = self.tck;
        let dens = self.subs[0].config().density.gb();
        match cmd {
            Command::Act { .. } => {
                let trrd = TRRD_DLR_NCK + lit_delta("3ds.tRRD_dlr");
                if let Some((c, l)) = self.last_act
                    && l != lr
                    && (cyc as i64) < c as i64 + trrd
                {
                    self.report(t, StackRule::TrrdDlr, Some(lr), format!("ACT {} nCK after the ACT of logical rank {l} (need {trrd})", cyc - c));
                }
                let tfaw = TFAW_DLR_NCK + lit_delta("3ds.tFAW_dlr");
                if self.acts.len() >= 4 {
                    let first = self.acts[self.acts.len() - 4];
                    if (cyc as i64) < first as i64 + tfaw {
                        self.report(t, StackRule::TfawDlr, Some(lr), format!("fifth ACT of the stack {} nCK after the first of four (need {tfaw})", cyc - first));
                    }
                }
                self.acts.push_back(cyc);
                if self.acts.len() > 8 {
                    self.acts.pop_front();
                }
                self.last_act = Some((cyc, lr));
            }
            Command::Rd { .. } | Command::Wr { .. } => {
                let is_rd = matches!(cmd, Command::Rd { .. });
                let (_, nck) = tccd_dlr(tck);
                let nck = nck + lit_delta("3ds.tCCD_dlr");
                let prev = if is_rd { self.last_rd } else { self.last_wr };
                if let Some((c, l)) = prev
                    && l != lr
                    && (cyc as i64) < c as i64 + nck
                {
                    self.report(t, StackRule::TccdDlr, Some(lr), format!("{} {} nCK after the {} of logical rank {l} (need {nck})", cmd.abbr(), cyc - c, if is_rd { "RD" } else { "WR" }));
                }
                if is_rd {
                    self.last_rd = Some((cyc, lr));
                } else {
                    self.last_wr = Some((cyc, lr));
                }
            }
            Command::Ref { bg0 } => {
                let rate = self.subs[0].mode_registers().fgr().ref_mode(bg0);
                let opt = self.subs[0].config().options.trfc_option != crate::spec::RfcOption::Default;
                let ns = trfc_dlr_ns(dens, opt, rate).unwrap_or(0);
                let nck = nck_ceil(ns * 1000, tck) + lit_delta("3ds.tRFC_dlr");
                if let Some((c, l)) = self.last_ref
                    && l != lr
                    && (cyc as i64) < c as i64 + nck
                {
                    self.report(t, StackRule::TrfcDlr, Some(lr), format!("REF {} nCK after the REF of logical rank {l} (need {nck} = tRFC_dlr {ns} ns, {rate}X)", cyc - c));
                }
                self.last_ref = Some((cyc, lr));
            }
            _ => {}
        }
    }
}
