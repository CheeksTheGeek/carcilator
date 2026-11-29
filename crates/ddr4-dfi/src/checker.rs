// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The DFI protocol checker: feed it every DFI cycle (what the controller drove and what the PHY drove) and it reports each
//! rule of `rules::RULES` that a cycle breaks. Rule IDs and wording: `docs/ref/dfi/rules.md`.

use crate::dfi::{CtlCycle, DfiCfg, DramCmd, PhyCycle};
use crate::rules::Violation;
use std::collections::VecDeque;

#[derive(Clone, Debug)]
struct Burst {
    start: u64,
    len: u64,
    seen: u64,
    first_seen: bool,
    flagged: bool,
}

/// The expected data-enable windows of one direction (writes or reads).
#[derive(Clone, Debug)]
struct Stream {
    bursts: Vec<Burst>,
    id_timing: &'static str,
    id_none: &'static str,
    id_len: &'static str,
    name: &'static str,
}

impl Stream {
    fn new(name: &'static str, id_timing: &'static str, id_none: &'static str, id_len: &'static str) -> Stream {
        Stream {
            bursts: Vec::new(),
            id_timing,
            id_none,
            id_len,
            name,
        }
    }

    fn expect(&mut self, start: u64, len: u64) {
        self.bursts.push(Burst {
            start,
            len,
            seen: 0,
            first_seen: false,
            flagged: false,
        });
    }

    /// An enable at memory clock `g`.
    fn on_en(&mut self, g: u64, cycle: u64, phase: usize, out: &mut Vec<Violation>) {
        if let Some(b) = self.bursts.iter_mut().find(|b| g >= b.start && g < b.start + b.len) {
            b.seen += 1;
            if g == b.start {
                b.first_seen = true;
            }
            return;
        }
        let v = |rule, detail| Violation { rule, cycle, phase, detail };
        // right after a burst whose first phase was seen: too long
        if let Some(b) = self.bursts.iter_mut().find(|b| g == b.start + b.len && b.first_seen) {
            if !b.flagged {
                b.flagged = true;
                out.push(v(self.id_len, format!("{} enable still high at clock {g}, burst of {} clocks started at {}", self.name, b.len, b.start)));
            }
            return;
        }
        // an enable off its window while a burst is still expected: wrong timing
        if let Some(b) = self.bursts.iter_mut().filter(|b| !b.first_seen).min_by_key(|b| b.start.abs_diff(g)) {
            if !b.flagged {
                b.flagged = true;
                out.push(v(self.id_timing, format!("{} enable at clock {g}, expected at {}", self.name, b.start)));
            }
            return;
        }
        out.push(v(self.id_none, format!("{} enable at clock {g} with no pending command", self.name)));
    }

    /// Close the bursts whose window ended before clock `g`.
    fn finalize(&mut self, g: u64, cycle: u64, out: &mut Vec<Violation>) {
        let (id_timing, id_len, name) = (self.id_timing, self.id_len, self.name);
        self.bursts.retain(|b| {
            if g <= b.start + b.len {
                return true;
            }
            if !b.flagged {
                let (rule, detail) = if !b.first_seen {
                    (id_timing, format!("{name} enable expected at clock {} never came", b.start))
                } else {
                    (id_len, format!("{name} enable of the burst at clock {} lasted {} of {} clocks", b.start, b.seen, b.len))
                };
                if !b.first_seen || b.seen < b.len {
                    out.push(Violation { rule, cycle, phase: 0, detail });
                }
            }
            false
        });
    }
}

/// The DFI protocol checker (one per DFI link).
#[derive(Clone, Debug)]
pub struct DfiChecker {
    cfg: DfiCfg,
    cycle: u64,
    started: bool,
    start_prev: bool,
    cplt_prev: bool,
    wr: Stream,
    rd: Stream,
    rd_deadlines: VecDeque<(u64, bool)>,
    /// Rank masks of the WRITE / READ commands whose data enables are still to come, and of the burst in progress.
    wr_ranks: VecDeque<u8>,
    rd_ranks: VecDeque<u8>,
    wr_burst_rank: Option<u8>,
    rd_burst_rank: Option<u8>,
    wr_burst_pos: u64,
    rd_burst_pos: u64,
    ctrlupd_prev: bool,
    ctrlupd_len: u32,
    ctrlupd_acked: bool,
    ack_prev: bool,
    phyupd_since: Option<u64>,
    phyupd_acked: bool,
    lp_prev: bool,
    lp_since: Option<u64>,
    lp_acked: bool,
    lp_ack_prev: bool,
    wrlvl_prev: bool,
    rdlvl_prev: bool,
    violations: u64,
}

impl DfiChecker {
    pub fn new(cfg: DfiCfg) -> DfiChecker {
        DfiChecker {
            cfg,
            cycle: 0,
            started: false,
            start_prev: false,
            cplt_prev: false,
            wr: Stream::new("write data", "DFI-WR-1", "DFI-WR-2", "DFI-WR-3"),
            rd: Stream::new("read data", "DFI-RD-1", "DFI-RD-2", "DFI-RD-3"),
            rd_deadlines: VecDeque::new(),
            wr_ranks: VecDeque::new(),
            rd_ranks: VecDeque::new(),
            wr_burst_rank: None,
            rd_burst_rank: None,
            wr_burst_pos: 0,
            rd_burst_pos: 0,
            ctrlupd_prev: false,
            ctrlupd_len: 0,
            ctrlupd_acked: false,
            ack_prev: false,
            phyupd_since: None,
            phyupd_acked: false,
            lp_prev: false,
            lp_since: None,
            lp_acked: false,
            lp_ack_prev: false,
            wrlvl_prev: false,
            rdlvl_prev: false,
            violations: 0,
        }
    }

    pub fn total_violations(&self) -> u64 {
        self.violations
    }

    /// Check one DFI cycle: `c` is what the controller drove, `r` what the PHY drove during it.
    pub fn check(&mut self, c: &CtlCycle, r: &PhyCycle) -> Vec<Violation> {
        let mut out = Vec::new();
        let n = self.cycle;
        let nph = self.cfg.nph;
        let t = self.cfg.timing;
        let bc = self.cfg.burst_clocks() as u64;
        let v = |rule: &'static str, phase: usize, detail: String| Violation { rule, cycle: n, phase, detail };

        if c.ctl_unknown {
            out.push(v("DFI-X-1", 0, "unknown bit on a DFI control signal".into()));
        }
        // status interface
        if r.init_complete && !self.started && !c.init_start {
            out.push(v("DFI-INIT-1", 0, "dfi_init_complete without dfi_init_start".into()));
        }
        if c.init_start {
            self.started = true;
        }
        if self.start_prev && !c.init_start && !self.cplt_prev && !r.init_complete {
            out.push(v("DFI-INIT-2", 0, "dfi_init_start dropped before dfi_init_complete".into()));
        }
        if self.cplt_prev && !r.init_complete && c.init_start {
            out.push(v("DFI-INIT-4", 0, "dfi_init_complete dropped while dfi_init_start is asserted".into()));
        }

        let lvl = [c.wrlvl_en, c.rdlvl_en, c.rdlvl_gate_en];
        let lvl_n = lvl.iter().filter(|b| **b).count();
        if lvl_n > 0 && !r.init_complete {
            out.push(v("DFI-TRN-1", 0, "leveling enable before dfi_init_complete".into()));
        }
        if lvl_n > 1 {
            out.push(v("DFI-TRN-5", 0, format!("{lvl_n} leveling enables asserted")));
        }
        if r.wrlvl_resp != 0 && !(c.wrlvl_en || self.wrlvl_prev) {
            out.push(v("DFI-TRN-2", 0, "dfi_wrlvl_resp set while dfi_wrlvl_en is low".into()));
        }
        if r.rdlvl_resp != 0 && !(c.rdlvl_en || c.rdlvl_gate_en || self.rdlvl_prev) {
            out.push(v("DFI-TRN-3", 0, "dfi_rdlvl_resp set while no read leveling enable is high".into()));
        }

        // update interface
        if c.ctrlupd_req {
            if !self.ctrlupd_prev {
                self.ctrlupd_len = 0;
                self.ctrlupd_acked = false;
            }
            self.ctrlupd_len += 1;
            if r.ctrlupd_ack {
                self.ctrlupd_acked = true;
            }
        } else if self.ctrlupd_prev {
            if !self.ctrlupd_acked {
                out.push(v("DFI-UPD-1", 0, "dfi_ctrlupd_req dropped before dfi_ctrlupd_ack".into()));
            } else if self.ctrlupd_len < t.tctrlupd_min {
                out.push(v("DFI-UPD-3", 0, format!("dfi_ctrlupd_req held {} < tctrlupd_min {}", self.ctrlupd_len, t.tctrlupd_min)));
            }
        }
        if r.ctrlupd_ack && !c.ctrlupd_req && !self.ctrlupd_prev {
            out.push(v("DFI-UPD-2", 0, "dfi_ctrlupd_ack without dfi_ctrlupd_req".into()));
        }
        if r.phyupd_req {
            let since = *self.phyupd_since.get_or_insert(n);
            if c.phyupd_ack {
                self.phyupd_acked = true;
            }
            if !self.phyupd_acked && n > since + t.tphyupd_resp as u64 {
                out.push(v("DFI-UPD-4", 0, format!("no dfi_phyupd_ack within tphyupd_resp {}", t.tphyupd_resp)));
                self.phyupd_acked = true; // report once
            }
        } else {
            self.phyupd_since = None;
            self.phyupd_acked = false;
        }

        // low power
        if c.lp_ctrl_req {
            let since = *self.lp_since.get_or_insert(n);
            if r.lp_ack {
                self.lp_acked = true;
            }
            if !self.lp_acked && n > since + t.tlp_resp as u64 {
                out.push(v("DFI-LP-3", 0, format!("no dfi_lp_ack within tlp_resp {}", t.tlp_resp)));
                self.lp_acked = true;
            }
        } else {
            if self.lp_prev && !self.lp_acked {
                out.push(v("DFI-LP-2", 0, "dfi_lp_ctrl_req dropped before dfi_lp_ack".into()));
            }
            self.lp_since = None;
            self.lp_acked = false;
        }
        if r.lp_ack && !c.lp_ctrl_req && !self.lp_prev {
            out.push(v("DFI-LP-1", 0, "dfi_lp_ack without dfi_lp_ctrl_req".into()));
        }

        // per phase
        for p in 0..nph {
            let g = n * nph as u64 + p as u64;
            let ph = &c.ph[p];
            let any_en = ph.wrdata_en || ph.rddata_en;
            let dec = ph.cmd.decode();
            let is_cmd = !matches!(dec, DramCmd::Des);
            if is_cmd && !r.init_complete {
                out.push(v("DFI-INIT-3", p, format!("{dec:?} before dfi_init_complete")));
            }
            if is_cmd && !ph.cmd.reset_n {
                out.push(v("DFI-CMD-1", p, format!("{dec:?} while dfi_reset_n is low")));
            }
            if dec == DramCmd::Reserved {
                out.push(v("DFI-CMD-2", p, "RAS_n/CAS_n/WE_n = L/H/H".into()));
            }
            if is_cmd && ph.dram_clk_disable {
                out.push(v("DFI-CMD-3", p, format!("{dec:?} while dfi_dram_clk_disable")));
            }
            if (is_cmd || any_en) && c.phyupd_ack {
                out.push(v("DFI-UPD-5", p, "command or data enable while dfi_phyupd_ack".into()));
            }
            if (is_cmd || any_en) && r.lp_ack {
                out.push(v("DFI-LP-4", p, "command or data enable while dfi_lp_ack".into()));
            }
            if any_en && lvl_n > 0 {
                out.push(v("DFI-TRN-4", p, "data enable while a leveling enable is asserted".into()));
            }
            match dec {
                DramCmd::Wr { .. } => {
                    self.wr_ranks.push_back(ph.cmd.cs);
                    self.wr.expect(g + t.tphy_wrlat as u64 + t.tphy_wrdata as u64, bc)
                }
                DramCmd::Rd { .. } => {
                    self.rd_ranks.push_back(ph.cmd.cs);
                    self.rd.expect(g + t.trddata_en as u64, bc)
                }
                _ => {}
            }
            if ph.wrdata_en {
                if ph.wrdata_cs == 0 {
                    out.push(v("DFI-WR-4", p, "dfi_wrdata_cs_n high during dfi_wrdata_en".into()));
                }
                if self.cfg.ranks > 1 {
                    if self.wr_burst_pos == 0 {
                        self.wr_burst_rank = self.wr_ranks.pop_front();
                    }
                    if let Some(want) = self.wr_burst_rank
                        && ph.wrdata_cs != 0
                        && ph.wrdata_cs != want
                    {
                        out.push(v("DFI-WR-5", p, format!("dfi_wrdata_cs selects ranks {:#x}, the WRITE selected {:#x}", ph.wrdata_cs, want)));
                    }
                    self.wr_burst_pos = (self.wr_burst_pos + 1) % bc;
                }
                self.wr.on_en(g, n, p, &mut out);
            }
            if ph.rddata_en {
                if ph.rddata_cs == 0 {
                    out.push(v("DFI-RD-6", p, "dfi_rddata_cs_n high during dfi_rddata_en".into()));
                }
                if self.cfg.ranks > 1 {
                    if self.rd_burst_pos == 0 {
                        self.rd_burst_rank = self.rd_ranks.pop_front();
                    }
                    if let Some(want) = self.rd_burst_rank
                        && ph.rddata_cs != 0
                        && ph.rddata_cs != want
                    {
                        out.push(v("DFI-RD-6", p, format!("dfi_rddata_cs selects ranks {:#x}, the READ selected {:#x}", ph.rddata_cs, want)));
                    }
                    self.rd_burst_pos = (self.rd_burst_pos + 1) % bc;
                }
                self.rd.on_en(g, n, p, &mut out);
                self.rd_deadlines.push_back((g + t.tphy_rdlat as u64, false));
            }
            if r.ph[p].rddata_valid {
                match self.rd_deadlines.pop_front() {
                    None => out.push(v("DFI-RD-5", p, "dfi_rddata_valid without dfi_rddata_en".into())),
                    Some((d, reported)) if g > d && !reported => {
                        out.push(v("DFI-RD-4", p, format!("dfi_rddata_valid at clock {g}, due by {d}")))
                    }
                    Some(_) => {}
                }
            }
            for e in self.rd_deadlines.iter_mut() {
                if g > e.0 && !e.1 {
                    e.1 = true;
                    out.push(v("DFI-RD-4", p, format!("dfi_rddata_valid missing, due by clock {}", e.0)));
                }
            }
            self.wr.finalize(g, n, &mut out);
            self.rd.finalize(g, n, &mut out);
        }

        self.ctrlupd_prev = c.ctrlupd_req;
        self.ack_prev = r.ctrlupd_ack;
        self.lp_prev = c.lp_ctrl_req;
        self.lp_ack_prev = r.lp_ack;
        self.start_prev = c.init_start;
        self.cplt_prev = r.init_complete;
        self.wrlvl_prev = c.wrlvl_en;
        self.rdlvl_prev = c.rdlvl_en || c.rdlvl_gate_en;
        self.cycle += 1;
        self.violations += out.len() as u64;
        out
    }
}
