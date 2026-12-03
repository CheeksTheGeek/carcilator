// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! JESD79-3-3: 3D stacked DDR3 (2H / 4H / 8H) as a composite of one planar [`Device`] per logical rank plus the logical-rank-to-logical-rank rules
//! (tRRD_dlr, tFAW_dlr, tCCD_dlr, the read / write turnaround, tRFC_dlr, one chip select per command, the chip ID range). Add-only: the planar
//! device and its rules are untouched; each logical rank is a standard DDR3 device of the logical rank density, so tRRD_slr / tFAW_slr / tRFC_slr / tXS
//! and the per-logical-rank refresh interval are the planar rules of that rank (JESD79-3-3 §4.2, §4.5, Tables 27 and 33).
//!
//! Pins: the shared pins of a planar device plus the chip selects CS0_n .. CS3_n and the chip ID CID ([`PinsIn3ds`]). The selected logical rank is
//! `index of the CS_n that is low` (+ 4 x CID for the 8-high stack); no chip select low is a deselect (*defined here*).

use crate::addenda::{AddRule, AddViolation, stack_row};
use crate::command::{CaFrame, Command, DecodeCtx, decode};
use crate::config::{Config, Density};
use crate::device::Device;
use crate::mr::BurstMode;
use crate::pins::{Bits, PinsIn, PinsOut};
use crate::rules::Violation;
use crate::timing::nck_ceil;
use std::collections::VecDeque;

/// Inputs of a stack: the planar pins (`base.cs_n` is ignored), the chip selects (bit i = CS<i>_n) and the chip ID.
#[derive(Clone, Copy, Debug)]
pub struct PinsIn3ds {
    pub base: PinsIn,
    pub cs_n: Bits,
    pub cid: Bits,
}

impl Default for PinsIn3ds {
    fn default() -> Self {
        PinsIn3ds { base: PinsIn::default(), cs_n: Bits::known(0xf), cid: Bits::known(0) }
    }
}

/// Number of CS_n inputs of a stack organization (Table 1).
pub fn cs_inputs(logical_ranks: u32) -> u32 {
    crate::addenda::organizations().iter().find(|o| o.0 == logical_ranks).map_or(0, |o| o.1)
}

#[derive(Debug)]
pub enum StackError {
    /// 2, 4 or 8 logical ranks only.
    Organization(u32),
    /// The planar configuration of the logical rank is invalid for this density.
    Density(u32),
}

#[derive(Clone, Copy)]
struct Hist {
    cyc: u64,
    lr: u32,
}

/// The 3DS device.
pub struct Stack3ds {
    lr: u32,
    subs: Vec<Device>,
    ck: Option<bool>,
    cyc: u64,
    tck: i64,
    cke_prev: bool,
    last_act: Option<Hist>,
    acts: VecDeque<u64>,
    last_rd: Option<(u64, u32)>,
    last_wr: Option<(u64, u32)>,
    last_ref: Option<(u64, u32, i64)>,
    dev_viol: Vec<(u32, Violation)>,
    add: Vec<AddViolation>,
    outs: PinsOut,
}

impl Stack3ds {
    /// `cfg` describes one logical rank (its density is the logical rank density, 2 / 4 / 8 Gb in JESD79-3-3); `logical_ranks` = 2, 4 or 8.
    pub fn new(cfg: Config, logical_ranks: u32) -> Result<Stack3ds, StackError> {
        if cs_inputs(logical_ranks) == 0 {
            return Err(StackError::Organization(logical_ranks));
        }
        if !matches!(cfg.density, Density::Gb2 | Density::Gb4 | Density::Gb8) {
            return Err(StackError::Density(cfg.density.mb()));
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
    /// Violations of the stack rules (`AddRule::TrrdDlr` ..).
    pub fn stack_violations(&self) -> &[AddViolation] {
        &self.add
    }
    pub fn take_stack_violations(&mut self) -> Vec<AddViolation> {
        std::mem::take(&mut self.add)
    }
    pub fn outputs(&self) -> PinsOut {
        self.outs
    }

    fn selection(&self, p: &PinsIn3ds) -> Result<Vec<u32>, ()> {
        let ncs = cs_inputs(self.lr);
        let Some(cs) = p.cs_n.all(4) else { return Err(()) };
        let cid = p.cid.all(1).unwrap_or(0);
        let mut v = Vec::new();
        for i in 0..4u32 {
            if (cs >> i) & 1 == 0 {
                v.push(i + if self.lr == 8 { 4 * cid } else { 0 });
            }
        }
        let _ = ncs;
        Ok(v)
    }

    fn report(&mut self, t: u64, rule: AddRule, lr: Option<u32>, detail: String) {
        self.add.push(AddViolation { rule, t_ps: t, lr, detail });
    }

    /// Evaluate at time `t_ps` (call on every input change, like [`Device::eval`]).
    pub fn eval(&mut self, t_ps: u64, p: &PinsIn3ds) -> PinsOut {
        let sel = self.selection(p);
        let sel_list: Vec<u32> = sel.clone().unwrap_or_default();
        // the chip selects of the stack beyond its organization must be high; a selected rank beyond the stack height is a chip ID error
        let ncs = cs_inputs(self.lr);
        let cs_bits = p.cs_n.all(4).unwrap_or(0xf);
        let extra_low = (0..4u32).any(|i| i >= ncs && (cs_bits >> i) & 1 == 0);
        let range_bad = sel_list.iter().any(|&l| l >= self.lr) || extra_low;
        // clock edge bookkeeping for the cross-rank rules
        let ck_now = match (p.base.ck_t.level(), p.base.ck_c.level()) {
            (Some(a), Some(b)) if a != b => Some(a),
            _ => self.ck,
        };
        let rise = self.ck == Some(false) && ck_now == Some(true);
        self.ck = ck_now;
        if rise {
            self.cyc += 1;
            self.sample(t_ps, p, &sel_list, range_bad);
        }
        let mut merged = PinsOut::default();
        for i in 0..self.lr {
            let mut b = p.base;
            let selected = sel_list.contains(&i) && !range_bad;
            b.cs_n = Bits::known(!selected as u32);
            let o = self.subs[i as usize].eval(t_ps, &b);
            let vs = self.subs[i as usize].take_violations();
            for v in vs {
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
            for l in 0..2 {
                merged.rtt_dq[l] = merged.rtt_dq[l].max(o.rtt_dq[l]);
                merged.rtt_dqs[l] = merged.rtt_dqs[l].max(o.rtt_dqs[l]);
            }
        }
        self.outs = merged;
        merged
    }

    /// The command registered at this CK rising edge and the logical-rank rules.
    fn sample(&mut self, t: u64, p: &PinsIn3ds, sel: &[u32], range_bad: bool) {
        let cke = p.base.cke.level() == Some(true);
        let cke_prev = self.cke_prev;
        self.cke_prev = cke;
        if sel.is_empty() {
            return;
        }
        if range_bad {
            self.report(t, AddRule::CidRange, sel.first().copied(), format!("chip select / CID select logical rank(s) {sel:?} of a {}-high stack", self.lr));
            return;
        }
        let mut b = p.base;
        b.cs_n = Bits::known(0);
        let mode = self.subs[0].mode_registers().burst_mode();
        let cmd = decode(&CaFrame::sample(t, self.cyc, &b), DecodeCtx { cke_prev, otf: mode == BurstMode::Otf });
        let lr = sel[0];
        if sel.len() > 1 && !matches!(cmd, Command::Mrs { .. } | Command::Zqcl) {
            self.report(t, AddRule::CsMulti, Some(lr), format!("{} chip selects low for {}", sel.len(), cmd.abbr()));
            return;
        }
        let cyc = self.cyc;
        let tck = self.tck;
        let dens_gb = self.subs[0].config().density.mb() / 1024;
        match cmd {
            Command::Act { .. } => {
                let trrd = stack_row("tRRD_dlr", 0).map_or(4, |r| r.value) + crate::mutation::lit_delta("3ds.tRRD_dlr");
                if let Some(h) = self.last_act
                    && h.lr != lr
                    && (cyc as i64) < h.cyc as i64 + trrd
                {
                    self.report(t, AddRule::TrrdDlr, Some(lr), format!("ACT {} nCK after the ACT of logical rank {} (need {trrd})", cyc - h.cyc, h.lr));
                }
                let tfaw = stack_row("tFAW_dlr", 0).map_or(16, |r| r.value) + crate::mutation::lit_delta("3ds.tFAW_dlr");
                if self.acts.len() >= 4 {
                    let first = self.acts[self.acts.len() - 4];
                    if (cyc as i64) < first as i64 + tfaw {
                        self.report(t, AddRule::TfawDlr, Some(lr), format!("fifth ACT of the stack {} nCK after the first of four (need {tfaw})", cyc - first));
                    }
                }
                self.acts.push_back(cyc);
                if self.acts.len() > 8 {
                    self.acts.pop_front();
                }
                self.last_act = Some(Hist { cyc, lr });
            }
            Command::Rd { burst, .. } | Command::Wr { burst, .. } => {
                let is_rd = matches!(cmd, Command::Rd { .. });
                let bl = match burst {
                    crate::command::BurstSel::Bc4 => 4,
                    crate::command::BurstSel::Bl8 => 8,
                    crate::command::BurstSel::Fixed => {
                        if mode == BurstMode::Fixed4 { 4 } else { 8 }
                    }
                };
                let lat = *self.subs[0].latency();
                let tccd = self.subs[0].timings().t("tCCD").nck + crate::mutation::lit_delta("3ds.tCCD_dlr");
                let twtr = self.subs[0].timings().t("tWTR").nck;
                if is_rd {
                    if let Some((c, l)) = self.last_rd
                        && l != lr
                        && (cyc as i64) < c as i64 + tccd
                    {
                        self.report(t, AddRule::TccdDlr, Some(lr), format!("RD {} nCK after the RD of logical rank {l} (need {tccd})", cyc - c));
                    }
                    if let Some((c, l)) = self.last_wr
                        && l != lr
                    {
                        let need = lat.cwl + bl as i64 / 2 + twtr + crate::mutation::lit_delta("3ds.tTURN_dlr");
                        if (cyc as i64) < c as i64 + need {
                            self.report(t, AddRule::TturnDlr, Some(lr), format!("RD {} nCK after the WR of logical rank {l} (need CWL + BL/2 + tWTR = {need})", cyc - c));
                        }
                    }
                    self.last_rd = Some((cyc, lr));
                } else {
                    if let Some((c, l)) = self.last_wr
                        && l != lr
                        && (cyc as i64) < c as i64 + tccd
                    {
                        self.report(t, AddRule::TccdDlr, Some(lr), format!("WR {} nCK after the WR of logical rank {l} (need {tccd})", cyc - c));
                    }
                    if let Some((c, l)) = self.last_rd
                        && l != lr
                    {
                        let need = lat.rl() + bl as i64 / 2 + 2 - lat.wl() + crate::mutation::lit_delta("3ds.tTURN_dlr");
                        if (cyc as i64) < c as i64 + need {
                            self.report(t, AddRule::TturnDlr, Some(lr), format!("WR {} nCK after the RD of logical rank {l} (need RL + BL/2 + 2 - WL = {need})", cyc - c));
                        }
                    }
                    self.last_wr = Some((cyc, lr));
                }
            }
            Command::Ref => {
                let dlr_ps = stack_row("tRFC_dlr", dens_gb).map_or(0, |r| r.value) * 1000 + crate::mutation::lit_delta("3ds.tRFC_dlr") * tck;
                let nck = nck_ceil(dlr_ps, tck);
                if let Some((c, l, _)) = self.last_ref
                    && l != lr
                    && (cyc as i64) < c as i64 + nck
                {
                    self.report(t, AddRule::TrfcDlr, Some(lr), format!("REF {} nCK after the REF of logical rank {l} (need {nck} = tRFC_dlr {} ns)", cyc - c, dlr_ps / 1000));
                }
                self.last_ref = Some((cyc, lr, dlr_ps));
            }
            _ => {}
        }
    }
}
