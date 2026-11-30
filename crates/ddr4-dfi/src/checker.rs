// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The DFI protocol checker: feed it every DFI cycle (what the controller drove and what the PHY drove) and it reports each
//! rule of `rules::RULES` that a cycle breaks. Rule IDs, wording and the DFI 4.0 citations: `docs/ref/dfi/rules.md`.

use crate::dfi::{Crc, CtlCycle, DfiCfg, DramCmd, PhyCycle};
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

/// A frequency change request in flight (DFI 4.0 s4.10).
#[derive(Clone, Copy, Debug)]
struct Fc {
    since: u64,
    acked: bool,
    start_low: Option<u64>,
    late_reported: bool,
}

/// One training handshake (enable, response).
#[derive(Clone, Copy, Debug, Default)]
struct Lvl {
    prev: bool,
    since: u64,
    resp_seen: bool,
    timed_out: bool,
}

impl Lvl {
    /// Update with this cycle's enable / response; reports (rose, fell_without_resp, timed_out_now).
    fn step(&mut self, n: u64, en: bool, resp: bool, max: u32) -> (bool, bool, bool) {
        let rose = en && !self.prev;
        if rose {
            self.since = n;
            self.resp_seen = false;
            self.timed_out = false;
        }
        // the response is timed before it is counted: a response in the clock after the window is a late response (DFI 4.0 s4.12.3, T19)
        let mut timed = false;
        if en && !self.resp_seen && !self.timed_out && n > self.since + max as u64 {
            self.timed_out = true;
            timed = true;
        }
        if en && resp {
            self.resp_seen = true;
        }
        let fell_no_resp = !en && self.prev && !self.resp_seen;
        self.prev = en;
        (rose, fell_no_resp, timed)
    }
}

/// The DFI protocol checker (one per DFI link).
#[derive(Clone, Debug)]
pub struct DfiChecker {
    cfg: DfiCfg,
    cycle: u64,
    init_done: bool,
    start_prev: bool,
    cplt_prev: bool,
    fc: Option<Fc>,
    freq_prev: u8,
    ratio_prev: u8,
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
    // update interface
    cu_prev: bool,
    cu_len: u32,
    cu_ack_seen: bool,
    cu_max_reported: bool,
    ack_prev: bool,
    pu_req_prev: bool,
    pu_ack_prev: bool,
    pu_since: u64,
    pu_acked: bool,
    pu_ack_at: u64,
    pu_type: u8,
    pu_conflict: bool,
    pu_late_reported: bool,
    pu_type_reported: bool,
    pu_resp_reported: bool,
    // low power
    lp_ctrl_prev: bool,
    lp_data_prev: bool,
    lp_ack_prev: bool,
    lp_since: u64,
    lp_acked: bool,
    lp_wake0: u8,
    lp_wake_max: u8,
    // training
    lv_w: Lvl,
    lv_g: Lvl,
    lv_r: Lvl,
    pattern_prev: u8,
    last_lvl_rd: Option<u64>,
    // idle tracking, alert windows, rolling read pointer
    last_cmd_clk: Option<u64>,
    last_cmd_cycle: Option<u64>,
    last_wr_en_clk: Option<u64>,
    wr_en_cycles: VecDeque<u64>,
    rd_ptr: usize,
    violations: u64,
}

fn parity_of(cmd: &crate::dfi::Cmd) -> bool {
    let ones = (cmd.address & 0x3ffff).count_ones() + cmd.act_n as u32 + (cmd.bg & 3).count_ones() + (cmd.ba & 3).count_ones() + (cmd.cid & 7).count_ones();
    ones & 1 == 1
}

impl DfiChecker {
    #[allow(unused_mut)]
    pub fn new(mut cfg: DfiCfg) -> DfiChecker {
        #[cfg(feature = "mutation")]
        crate::mutation::apply(&mut cfg);
        DfiChecker {
            cfg,
            cycle: 0,
            init_done: false,
            start_prev: false,
            cplt_prev: false,
            fc: None,
            freq_prev: 0,
            ratio_prev: 0,
            wr: Stream::new("write data", "DFI-WR-1", "DFI-WR-2", "DFI-WR-3"),
            rd: Stream::new("read data", "DFI-RD-1", "DFI-RD-2", "DFI-RD-3"),
            rd_deadlines: VecDeque::new(),
            wr_ranks: VecDeque::new(),
            rd_ranks: VecDeque::new(),
            wr_burst_rank: None,
            rd_burst_rank: None,
            wr_burst_pos: 0,
            rd_burst_pos: 0,
            cu_prev: false,
            cu_len: 0,
            cu_ack_seen: false,
            cu_max_reported: false,
            ack_prev: false,
            pu_req_prev: false,
            pu_ack_prev: false,
            pu_since: 0,
            pu_acked: false,
            pu_ack_at: 0,
            pu_type: 0,
            pu_conflict: false,
            pu_late_reported: false,
            pu_type_reported: false,
            pu_resp_reported: false,
            lp_ctrl_prev: false,
            lp_data_prev: false,
            lp_ack_prev: false,
            lp_since: 0,
            lp_acked: false,
            lp_wake0: 0,
            lp_wake_max: 0,
            lv_w: Lvl::default(),
            lv_g: Lvl::default(),
            lv_r: Lvl::default(),
            pattern_prev: 0,
            last_lvl_rd: None,
            last_cmd_clk: None,
            last_cmd_cycle: None,
            last_wr_en_clk: None,
            wr_en_cycles: VecDeque::new(),
            rd_ptr: 0,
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
        let bcw = bc + u64::from(self.cfg.crc == Crc::Mc);
        let v = |rule: &'static str, phase: usize, detail: String| Violation { rule, cycle: n, phase, detail };

        if c.ctl_unknown {
            out.push(v("DFI-X-1", 0, "unknown bit on a DFI control signal".into()));
        }

        // ---- status interface: initialization, frequency change (DFI 4.0 s4.1, s4.10)
        let (start, cplt) = (c.init_start, r.init_complete);
        let init_done_prev = self.init_done;
        if start && cplt {
            self.init_done = true;
        }
        if self.start_prev && !start && !init_done_prev {
            out.push(v("DFI-INIT-2", 0, "dfi_init_start dropped before dfi_init_complete".into()));
        }
        if init_done_prev && start && !self.start_prev && self.fc.is_none() {
            self.fc = Some(Fc { since: n, acked: false, start_low: None, late_reported: false });
            self.rd_ptr = 0;
        }
        let mut fc_end = false;
        if let Some(f) = self.fc.as_mut() {
            if self.cplt_prev && !cplt {
                if n - f.since >= t.tinit_start as u64 {
                    out.push(v("DFI-INIT-5", 0, format!("dfi_init_complete fell {} clocks after the request, tinit_start {}", n - f.since, t.tinit_start)));
                }
                f.acked = true;
            }
            if !self.cplt_prev && cplt && f.acked && start {
                out.push(v("DFI-INIT-6", 0, "dfi_init_complete rose while dfi_init_start is asserted".into()));
            }
            if self.start_prev && !start {
                f.start_low = Some(n);
                if !f.acked && n - f.since < t.tinit_start as u64 {
                    out.push(v("DFI-INIT-8", 0, format!("unacknowledged request held {} < tinit_start {}", n - f.since, t.tinit_start)));
                }
            }
            if let Some(sl) = f.start_low
                && !cplt
                && n >= sl + t.tinit_complete as u64
                && !f.late_reported
            {
                f.late_reported = true;
                out.push(v("DFI-INIT-7", 0, format!("dfi_init_complete not back within tinit_complete {} after dfi_init_start fell", t.tinit_complete)));
            }
            if !start && cplt {
                fc_end = true;
            }
        } else if init_done_prev && self.cplt_prev && !cplt {
            out.push(v("DFI-INIT-4", 0, "dfi_init_complete fell without a frequency change request".into()));
        }
        if fc_end {
            self.fc = None;
        }
        if self.cfg.freq_range > 0 && start && self.start_prev && c.frequency != self.freq_prev {
            out.push(v("DFI-INIT-10", 0, "dfi_frequency changed while dfi_init_start is asserted".into()));
        }
        if self.cfg.freq_ratio_signal {
            let enc = match nph {
                1 => 0,
                2 => 1,
                _ => 2,
            };
            if start && c.freq_ratio != enc {
                out.push(v("DFI-FRQ-1", 0, format!("dfi_freq_ratio {} for a 1:{nph} link", c.freq_ratio)));
            }
            if init_done_prev && c.freq_ratio != self.ratio_prev {
                out.push(v("DFI-FRQ-2", 0, "dfi_freq_ratio changed after initialization".into()));
            }
        }

        // ---- training interface (DFI 4.0 s3.6, s4.12)
        let (wl, gt, rl) = (c.wrlvl_en, c.rdlvl_gate_en, c.rdlvl_en);
        let lvl_any = wl || gt || rl;
        if lvl_any && !cplt {
            out.push(v("DFI-TRN-1", 0, "leveling enable before dfi_init_complete".into()));
        }
        if r.wrlvl_resp != 0 && !(wl || self.lv_w.prev) {
            out.push(v("DFI-TRN-2", 0, "dfi_wrlvl_resp set while dfi_wrlvl_en is low".into()));
        }
        if r.rdlvl_resp != 0 && !(gt || rl || self.lv_g.prev || self.lv_r.prev) {
            out.push(v("DFI-TRN-3", 0, "dfi_rdlvl_resp set while no read leveling enable is high".into()));
        }
        let rd_fell = (self.lv_g.prev && !gt) || (self.lv_r.prev && !rl);
        let rd_resp = r.rdlvl_resp != 0;
        let (_, w_fell, w_to) = self.lv_w.step(n, wl, r.wrlvl_resp != 0, t.twrlvl_max);
        let (_, g_fell, g_to) = self.lv_g.step(n, gt, rd_resp, t.trdlvl_max);
        let (_, r_fell, r_to) = self.lv_r.step(n, rl, rd_resp, t.trdlvl_max);
        if w_fell || g_fell || r_fell {
            out.push(v("DFI-TRN-6", 0, "leveling enable de-asserted before the PHY responded".into()));
        }
        if w_to || g_to || r_to {
            out.push(v("DFI-TRN-7", 0, "no leveling response within the maximum wait".into()));
        }
        if c.wrlvl_strobe {
            if !wl {
                out.push(v("DFI-TRN-8", 0, "dfi_wrlvl_strobe while dfi_wrlvl_en is low".into()));
            } else if n - self.lv_w.since < t.twrlvl_en as u64 {
                out.push(v("DFI-TRN-9", 0, format!("dfi_wrlvl_strobe {} clocks after dfi_wrlvl_en, twrlvl_en {}", n - self.lv_w.since, t.twrlvl_en)));
            }
        }
        if (gt || rl) && (self.lv_g.prev || self.lv_r.prev) && c.lvl_pattern != self.pattern_prev {
            out.push(v("DFI-TRN-13", 0, "dfi_lvl_pattern changed during a read training sequence".into()));
        }
        let rd_lvl_since = match (gt, rl) {
            (true, true) => self.lv_g.since.max(self.lv_r.since),
            (true, false) => self.lv_g.since,
            _ => self.lv_r.since,
        };
        if !(gt || rl) {
            self.last_lvl_rd = None;
        }

        // ---- error interface (s3.8, T46)
        if r.err && (2..=7).contains(&r.err_info) {
            out.push(v("DFI-ERR-1", 0, format!("dfi_error_info {:#06b} is reserved", r.err_info)));
        }

        // ---- update interface (s3.4, s4.7)
        let mut update_rise = false;
        if c.ctrlupd_req && c.phyupd_ack {
            out.push(v("DFI-UPD-10", 0, "dfi_ctrlupd_req and dfi_phyupd_ack asserted together".into()));
        }
        if c.ctrlupd_req {
            if !self.cu_prev {
                self.cu_len = 0;
                self.cu_ack_seen = false;
                self.cu_max_reported = false;
                update_rise = true;
            }
            self.cu_len += 1;
            if r.ctrlupd_ack {
                if !self.cu_ack_seen {
                    self.cu_ack_seen = true;
                    if self.cu_len > t.tctrlupd_min {
                        out.push(v("DFI-UPD-7", 0, format!("dfi_ctrlupd_ack at clock {} of the request, tctrlupd_min {}", self.cu_len, t.tctrlupd_min)));
                    }
                }
                if self.cu_len >= t.tctrlupd_max && !self.cu_max_reported {
                    out.push(v("DFI-UPD-8", 0, "dfi_ctrlupd_ack still asserted when tctrlupd_max expires".into()));
                    self.cu_max_reported = true;
                }
            }
            if self.cu_len > t.tctrlupd_max && !self.cu_max_reported {
                out.push(v("DFI-UPD-6", 0, format!("dfi_ctrlupd_req asserted {} > tctrlupd_max {}", self.cu_len, t.tctrlupd_max)));
                self.cu_max_reported = true;
            }
        } else if self.cu_prev {
            if self.cu_len < t.tctrlupd_min {
                out.push(v("DFI-UPD-3", 0, format!("dfi_ctrlupd_req held {} < tctrlupd_min {}", self.cu_len, t.tctrlupd_min)));
            }
            if self.ack_prev && r.ctrlupd_ack {
                out.push(v("DFI-UPD-1", 0, "dfi_ctrlupd_req dropped while dfi_ctrlupd_ack is asserted".into()));
            }
        }
        if r.ctrlupd_ack && !c.ctrlupd_req && !self.cu_prev {
            out.push(v("DFI-UPD-2", 0, "dfi_ctrlupd_ack without dfi_ctrlupd_req".into()));
        }
        if r.phyupd_req {
            if !self.pu_req_prev {
                self.pu_since = n;
                self.pu_acked = false;
                self.pu_type = r.phyupd_type;
                self.pu_conflict = false;
                self.pu_late_reported = false;
                self.pu_type_reported = false;
                self.pu_resp_reported = false;
            } else if r.phyupd_type != self.pu_type && !self.pu_type_reported {
                self.pu_type_reported = true;
                out.push(v("DFI-UPD-13", 0, "dfi_phyupd_type changed while dfi_phyupd_req is asserted".into()));
            }
            if c.ctrlupd_req {
                self.pu_conflict = true;
            }
            let resp_late = n > self.pu_since + t.tphyupd_resp as u64;
            if !self.pu_acked && !self.pu_conflict && resp_late && !self.pu_resp_reported {
                self.pu_resp_reported = true;
                out.push(v("DFI-UPD-4", 0, format!("no dfi_phyupd_ack within tphyupd_resp {}", t.tphyupd_resp)));
            }
            if c.phyupd_ack && !self.pu_acked {
                self.pu_acked = true;
                self.pu_ack_at = n;
            }
            if self.pu_acked && n >= self.pu_ack_at + t.tphyupd_type[(self.pu_type & 3) as usize] as u64 && !self.pu_late_reported {
                self.pu_late_reported = true;
                out.push(v("DFI-UPD-12", 0, format!("dfi_phyupd_req still asserted {} clocks after the acknowledge", n - self.pu_ack_at)));
            }
        } else if self.pu_req_prev && !self.pu_acked && !self.pu_conflict {
            out.push(v("DFI-UPD-11", 0, "dfi_phyupd_req dropped before dfi_phyupd_ack".into()));
        }
        if c.phyupd_ack && !self.pu_ack_prev {
            update_rise = true;
        }
        if c.phyupd_ack && !r.phyupd_req && !self.pu_req_prev {
            out.push(v("DFI-UPD-15", 0, "dfi_phyupd_ack asserted without (or after the end of) dfi_phyupd_req".into()));
        }

        // ---- low power control interface (s3.7, s4.13)
        let (lc, ld) = (c.lp_ctrl_req, c.lp_data_req);
        let lp_any = lc || ld;
        let lp_any_prev = self.lp_ctrl_prev || self.lp_data_prev;
        if lp_any && !lp_any_prev {
            self.lp_since = n;
            self.lp_acked = false;
            self.lp_wake0 = c.lp_wakeup;
            self.lp_wake_max = c.lp_wakeup;
        }
        if self.lp_ctrl_prev && self.lp_data_prev && lc != ld {
            out.push(v("DFI-LP-8", 0, "one of two asserted low power requests de-asserted alone".into()));
        }
        if lp_any {
            if r.lp_ack && !self.lp_ack_prev {
                if n > self.lp_since + t.tlp_resp as u64 {
                    out.push(v("DFI-LP-3", 0, format!("dfi_lp_ack {} clocks after the request, tlp_resp {}", n - self.lp_since, t.tlp_resp)));
                }
                self.lp_acked = true;
            }
            if !self.lp_acked && c.lp_wakeup != self.lp_wake0 && n <= self.lp_since + t.tlp_resp as u64 {
                out.push(v("DFI-LP-6", 0, "dfi_lp_wakeup changed before the acknowledge".into()));
                self.lp_wake0 = c.lp_wakeup;
            }
            if self.lp_acked {
                if c.lp_wakeup < self.lp_wake_max {
                    out.push(v("DFI-LP-7", 0, "dfi_lp_wakeup decreased after the acknowledge".into()));
                } else {
                    self.lp_wake_max = c.lp_wakeup;
                }
            }
            if self.lp_ack_prev && !r.lp_ack {
                out.push(v("DFI-LP-10", 0, "dfi_lp_ack de-asserted while the request is asserted".into()));
            }
        } else if lp_any_prev && !self.lp_acked && n - self.lp_since < t.tlp_resp as u64 {
            out.push(v("DFI-LP-2", 0, format!("low power request withdrawn after {} < tlp_resp {} without acknowledge", n - self.lp_since, t.tlp_resp)));
        }
        if r.lp_ack && !self.lp_ack_prev && !lp_any && !lp_any_prev {
            out.push(v("DFI-LP-1", 0, "dfi_lp_ack without a low power request".into()));
        }

        // ---- command and data interfaces, per phase
        let mut any_cmd_cycle = false;
        for p in 0..nph {
            let g = n * nph as u64 + p as u64;
            let ph = &c.ph[p];
            let any_en = ph.wrdata_en || ph.rddata_en;
            let dec = ph.cmd.decode();
            let is_cmd = !matches!(dec, DramCmd::Des);
            if is_cmd {
                any_cmd_cycle = true;
                self.last_cmd_clk = Some(g);
                if self.cfg.ca_parity && ph.cmd.parity != parity_of(&ph.cmd) {
                    out.push(v("DFI-PAR-1", p, format!("dfi_parity_in {} for {dec:?}", ph.cmd.parity as u8)));
                }
            }
            if (is_cmd || any_en) && !cplt {
                out.push(v("DFI-INIT-3", p, format!("{} before dfi_init_complete", if is_cmd { format!("{dec:?}") } else { "data enable".into() })));
            }
            if is_cmd && cplt && !self.init_done {
                out.push(v("DFI-INIT-9", p, format!("{dec:?} before dfi_init_start and dfi_init_complete were asserted together")));
            }
            if is_cmd && !ph.cmd.reset_n {
                out.push(v("DFI-CMD-1", p, format!("{dec:?} while dfi_reset_n is low")));
            }
            if dec == DramCmd::Reserved {
                out.push(v("DFI-CMD-2", p, "RAS_n/CAS_n/WE_n = L/H/H".into()));
            }
            if (is_cmd || any_en) && c.phyupd_ack {
                out.push(v("DFI-UPD-5", p, "command or data enable while dfi_phyupd_ack".into()));
            }
            if (is_cmd || any_en) && r.ctrlupd_ack {
                out.push(v("DFI-UPD-9", p, "command or data enable while dfi_ctrlupd_ack".into()));
            }
            if is_cmd && lc {
                out.push(v("DFI-LP-4", p, format!("{dec:?} while dfi_lp_ctrl_req")));
            }
            if matches!(dec, DramCmd::Wr { .. } | DramCmd::Rd { .. }) && ld {
                out.push(v("DFI-LP-5", p, format!("{dec:?} while dfi_lp_data_req")));
            }
            match dec {
                DramCmd::Wr { .. } => {
                    self.wr_ranks.push_back(ph.cmd.cs);
                    self.wr.expect(g + t.tphy_wrlat as u64, bcw)
                }
                DramCmd::Rd { .. } => {
                    self.rd_ranks.push_back(ph.cmd.cs);
                    self.rd.expect(g + t.trddata_en as u64, bc);
                    if gt || rl {
                        if n - rd_lvl_since < t.trdlvl_en as u64 {
                            out.push(v("DFI-TRN-11", p, format!("READ {} clocks after the read leveling enable, trdlvl_en {}", n - rd_lvl_since, t.trdlvl_en)));
                        }
                        if let Some(l) = self.last_lvl_rd
                            && g - l < t.trdlvl_rr as u64 * nph as u64
                        {
                            out.push(v("DFI-TRN-12", p, format!("READs {} clocks apart during read leveling, trdlvl_rr {} DFI clocks", g - l, t.trdlvl_rr)));
                        }
                        self.last_lvl_rd = Some(g);
                    }
                }
                _ => {}
            }
            if ph.wrdata_en {
                self.last_wr_en_clk = Some(g);
                if self.wr_en_cycles.back() != Some(&n) {
                    self.wr_en_cycles.push_back(n);
                }
                if ph.wrdata_cs == 0 {
                    out.push(v("DFI-WR-4", p, "dfi_wrdata_cs high (no rank) during dfi_wrdata_en".into()));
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
                    self.wr_burst_pos = (self.wr_burst_pos + 1) % bcw;
                }
                self.wr.on_en(g, n, p, &mut out);
            }
            if ph.rddata_en {
                if ph.rddata_cs == 0 {
                    out.push(v("DFI-RD-6", p, "dfi_rddata_cs high (no rank) during dfi_rddata_en".into()));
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
        if any_cmd_cycle {
            self.last_cmd_cycle = Some(n);
        }

        // rolling order of the read data words (s4.9.4); the pointer resets with the events of s4.9.4.2
        if self.cfg.rolling_read && nph > 1 {
            let mask: Vec<bool> = (0..nph).map(|w| r.ph[w].rddata_valid).collect();
            let k = mask.iter().filter(|b| **b).count();
            if k > 0 {
                let run = (0..nph).take_while(|i| mask[(self.rd_ptr + i) % nph]).count();
                if run != k {
                    out.push(v("DFI-RD-7", 0, format!("valid words {mask:?} are not a run starting at word {}", self.rd_ptr)));
                    self.rd_ptr = 0;
                } else {
                    self.rd_ptr = (self.rd_ptr + k) % nph;
                }
            }
        }
        if update_rise || rd_fell {
            self.rd_ptr = 0;
        }

        // CA parity / CRC alert window (T3, T8, T16, s4.11.2)
        if (self.cfg.ca_parity || self.cfg.crc != Crc::Off) && r.ph[..nph].iter().any(|p| !p.alert_n) {
            let par_ok = self.cfg.ca_parity && self.last_cmd_cycle.is_some_and(|k| n - k <= t.tphy_paritylat as u64);
            let crc_ok = self.cfg.crc != Crc::Off
                && self.wr_en_cycles.iter().any(|k| n >= *k + t.tphy_crcmin_lat as u64 && n <= *k + t.tphy_crcmax_lat as u64);
            if !par_ok && !crc_ok {
                out.push(v("DFI-ALERT-1", 0, "dfi_alert_n asserted with no parity or CRC cause in its latency window".into()));
            }
        }
        while self.wr_en_cycles.front().is_some_and(|k| n > *k + t.tphy_crcmax_lat as u64) {
            self.wr_en_cycles.pop_front();
        }

        // the DFI bus is idle when an update window opens (s3.4, s4.7.3)
        if update_rise {
            let now = n * nph as u64;
            let busy_cmd = self.last_cmd_clk.is_some_and(|g| g + t.tctrl_delay as u64 > now);
            let busy_wr = self.last_wr_en_clk.is_some_and(|g| g + t.twrdata_delay as u64 * nph as u64 > now);
            let busy_data = !self.wr.bursts.is_empty() || !self.rd.bursts.is_empty() || !self.rd_deadlines.is_empty();
            if busy_cmd || busy_wr || busy_data {
                out.push(v("DFI-UPD-16", 0, format!("update window opened with the bus busy (command {busy_cmd}, write data {busy_wr}, data outstanding {busy_data})")));
            }
        }

        self.cu_prev = c.ctrlupd_req;
        self.ack_prev = r.ctrlupd_ack;
        self.pu_req_prev = r.phyupd_req;
        self.pu_ack_prev = c.phyupd_ack;
        self.lp_ctrl_prev = lc;
        self.lp_data_prev = ld;
        self.lp_ack_prev = r.lp_ack;
        self.start_prev = start;
        self.cplt_prev = cplt;
        self.freq_prev = c.frequency;
        self.ratio_prev = c.freq_ratio;
        self.pattern_prev = c.lvl_pattern;
        self.cycle += 1;
        self.violations += out.len() as u64;
        out
    }
}
