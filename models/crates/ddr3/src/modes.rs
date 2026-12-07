// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Reset and initialization (§3.3), mode register set (§3.4), ZQ calibration (§5.5), power down (§4.17) and self refresh (§4.16).

use crate::command::{CaFrame, Command};
use crate::device::{Bank, Device, INIT_ORDER, InitTrack, Rank, Refresh, lit};
use crate::features::{MprState, OdtState, WlState};
use crate::mr::ModeRegisters;
use crate::pins::{PinsIn, PinsOut};
use crate::rules::Rule;

impl Device {
    pub(crate) fn enter_reset(&mut self, t: u64) {
        if self.resets > 0 {
            self.mem.destroy();
        }
        self.rank = Rank::Reset { since_t: t };
        self.mr = ModeRegisters::default();
        self.recompute_latency();
        for b in &mut self.banks {
            *b = Bank::default();
        }
        self.slots.clear();
        self.writes.clear();
        self.driving = false;
        self.out = PinsOut::default();
        self.zqcl_done = false;
        self.dll_lock = None;
        self.refresh = Refresh::default();
        self.srx = None;
        self.pdx = None;
        self.zq = None;
        self.ref_until = 0;
        self.last_mrs = None;
        self.last_rd = None;
        self.last_wr = None;
        self.last_act = None;
        self.last_pre = None;
        self.last_ref = None;
        self.faw.clear();
        self.need_extra_ref = false;
        self.ref_after_slow_pdx = false;
        self.cpded_from = None;
        self.odt = OdtState::default();
        self.wl = WlState::default();
        self.mpr = MprState::default();
        self.init = InitTrack {
            order_pos: -1,
            ..InitTrack::default()
        };
    }

    pub(crate) fn release_reset(&mut self, t: u64, since_t: u64, p: &PinsIn) {
        let first = self.resets == 0;
        let need = if first {
            lit(
                "init.reset_power_up",
                self.cfg.options.reset_power_up_ps as i64,
            ) as u64
        } else {
            lit("init.reset_pulse", self.cfg.options.reset_pulse_ps as i64) as u64
        };
        if t - since_t < need {
            self.report(
                Rule::init_reset_pulse,
                None,
                format!("RESET# low {} ps < {need} ps", t - since_t),
            );
        }
        let cke_low_for = if p.cke.level() == Some(false) && self.pins.cke.level() == Some(false) {
            t - self.cke_pin_t
        } else {
            0
        };
        let cl = lit(
            "init.cke_low_before_reset",
            self.cfg.options.cke_low_before_reset_ps as i64,
        );
        if (cke_low_for as i64) < cl {
            self.report(
                Rule::init_cke_before_reset,
                None,
                format!("CKE low {cke_low_for} ps before RESET# high (< {cl} ps)"),
            );
        }
        self.resets += 1;
        self.rank = Rank::WaitCke { release_t: t };
        self.stable = 0;
        self.cke_prev = false;
    }

    pub(crate) fn cke_first_high(&mut self, release_t: u64, f: &CaFrame) {
        let t = self.t;
        let need = lit("init.reset_to_cke", self.cfg.options.reset_to_cke_ps as i64) as u64;
        if t - release_t < need {
            self.report(
                Rule::init_reset_to_cke,
                None,
                format!(
                    "CKE high {} ps after RESET# high (< {need} ps)",
                    t - release_t
                ),
            );
        }
        let stable_ps = if self.stable > 0 {
            t - self.stable_since
        } else {
            0
        };
        if self.stable < lit("init.clock_cycles", 5) as u64
            || stable_ps < lit("init.clock_ps", 10_000) as u64
        {
            self.report(
                Rule::init_clock,
                None,
                format!("clock stable for {} cycles / {stable_ps} ps before CKE high (need 5 tCK and 10 ns)", self.stable),
            );
        } else if !is_des_or_nop(f) {
            // JESD79-3F 3.3.1 step 3: "a NOP or Deselect command must be registered (with tIS set up time to clock) before CKE goes high"
            self.report(
                Rule::init_clock,
                None,
                "neither DES nor NOP registered at the CKE-high edge".into(),
            );
        }
        self.rank = Rank::Init;
        self.init.cke_high_cycle = self.cyc;
        self.cke_high_from = Some(self.cyc);
    }

    /// Commands during initialization (§3.3.1 steps 5-11). Returns true when the command is not executed further.
    pub(crate) fn init_command(&mut self, cmd: &Command) -> bool {
        match *cmd {
            Command::Des | Command::Nop | Command::CkeLow => true,
            Command::Pde | Command::Sre => {
                self.report(
                    Rule::init_cke,
                    None,
                    "CKE low before initialization completed".into(),
                );
                true
            }
            Command::Mrs { mr, .. } => {
                let m = mr & 3;
                let have = self.cyc as i64 - self.init.cke_high_cycle as i64;
                let need = self.tm.t("tXPR").nck;
                self.need(
                    Rule::tXPR,
                    Some(self.init.cke_high_cycle),
                    need,
                    None,
                    "CKE high to the first MRS",
                );
                let _ = have;
                if self.init.zqcl.is_none()
                    && let Some(pos) = INIT_ORDER.iter().position(|&x| x == m)
                {
                    let pos = pos as i32;
                    if pos < self.init.order_pos || pos > self.init.order_pos + 1 {
                        let expect = INIT_ORDER[(self.init.order_pos + 1).clamp(0, 3) as usize];
                        self.report(
                            Rule::init_mrs_order,
                            None,
                            format!("MRS to MR{m}; expected MR{expect} (order MR2, MR3, MR1, MR0)"),
                        );
                    }
                    self.init.order_pos = self.init.order_pos.max(pos);
                }
                false
            }
            Command::Zqcl => {
                if self.init.order_pos < 3 || !self.mr.all_written() {
                    self.report(
                        Rule::init_mrs_order,
                        None,
                        "ZQCL before MR2, MR3, MR1, MR0 were all written".into(),
                    );
                }
                if self.init.zqcl.is_none() {
                    self.init.zqcl = Some(self.cyc);
                }
                false
            }
            _ => {
                let zq = self.zq.filter(|&(u, _)| self.cyc < u);
                if let Some((_, rule)) = zq {
                    self.report(rule, None, format!("{} inside ZQ calibration", cmd.abbr()));
                } else {
                    self.report(
                        Rule::init_incomplete,
                        None,
                        format!("{} before initialization completed", cmd.abbr()),
                    );
                }
                true
            }
        }
    }

    // ------------------------------------------------------------------ MRS

    pub(crate) fn cmd_mrs(&mut self, mr: u32, op: u32) {
        let now = self.cyc;
        if self.rank == Rank::Active {
            self.all_banks_idle_check("MRS");
        }
        if mr & 4 != 0 {
            self.report(Rule::mr_reserved, None, "MRS with BA2 = 1 (RFU)".into());
        }
        let m = (mr & 3) as usize;
        // ODT must be low around an MRS while RTT_Nom is enabled (before or after, Figures 7, 8).
        let nom_old = self.mr.rtt_nom().unwrap_or(0) != 0;
        let (_, loff) = self.odt_lat();
        let nom_new = m == 1 && ((op >> 9) & 1 | ((op >> 6) & 1) | ((op >> 2) & 1)) != 0;
        if nom_old || nom_new {
            let need = loff + 1 + crate::mutation::rule_delta("ODT(MRS)");
            let low_ok = self.odt.high_since.is_none()
                && self.odt.low_since.is_some_and(|s| (now - s) as i64 >= need);
            if !low_ok {
                self.report(
                    Rule::odt_mrs,
                    None,
                    "ODT not low ODTLoff + 1 clocks before an MRS while RTT_Nom is enabled".into(),
                );
            }
        }
        self.odt.mrs_guard_until = Some(now + self.tm.t("tMOD").nck as u64);
        let old = self.mr.op[m];
        self.mr.set(m, op);
        self.last_mrs = Some(now);
        self.recompute_latency_after_mrs(m, old, op);
    }

    fn recompute_latency_after_mrs(&mut self, m: usize, old: u32, op: u32) {
        let now = self.cyc;
        self.recompute_latency();
        self.mr_legality(m, old);
        if m == 0 && self.mr.dll_reset() {
            self.dll_lock = Some(now + self.tm.t("tDLLK").nck as u64);
        }
        if m == 1 {
            let (a, b) = (old & 1, op & 1);
            if a == 1 && b == 0 {
                // DLL enable: needs a DLL reset (MR0 A8) before it is locked.
                self.dll_lock = None;
            }
            self.wl_mrs(old, op);
        }
        if m == 3 {
            let (a, b) = ((old >> 2) & 1, (op >> 2) & 1);
            if a == 1
                && b == 0
                && let Some(r) = self.mpr.last_read
            {
                self.need(
                    Rule::tMPRR,
                    Some(r),
                    self.tm.t("tMPRR").nck,
                    None,
                    "last MPR read to MPR exit",
                );
            }
            if a == 0 && b == 1 {
                self.mpr.last_read = None;
            }
        }
    }

    fn mr_legality(&mut self, m: usize, old: u32) {
        let mut errs: Vec<(Rule, String)> = Vec::new();
        let op = self.mr.op[m];
        // DLL-off mode (and any clock outside the bin's bands, only reachable through `Config::new_dll_off`): the CL/CWL cells of the speed-bin tables do not apply.
        let dll_off = (self.mr.written[1] && !self.mr.dll_enable())
            || !crate::speedbin::clock_in_bin(&self.cfg);
        match m {
            0 => {
                if op & 3 == 3 {
                    errs.push((
                        Rule::mr_reserved,
                        "MR0 A1:A0 = 11 (reserved burst length)".into(),
                    ));
                }
                if op >> 13 != 0 {
                    errs.push((Rule::mr_reserved, "MR0 A15:A13 are RFU".into()));
                }
                if self.mr.test_mode() {
                    errs.push((
                        Rule::mr_reserved,
                        "MR0 A7 = 1 (test mode) is not supported".into(),
                    ));
                }
                match self.mr.cl() {
                    None => errs.push((Rule::mr_reserved, "MR0 CL code is reserved".into())),
                    Some(cl) => {
                        if !dll_off && !crate::speedbin::legal_cls(&self.cfg).contains(&cl) {
                            errs.push((Rule::mr_cl, format!("CL {cl} is not in the supported CL settings of {} at tCK {} ps", self.cfg.bin, self.tck_ps)));
                        }
                    }
                }
                let wr = self.mr.wr() as i64;
                if wr < self.tm.t("tWR").nck {
                    errs.push((
                        Rule::mr_wr,
                        format!(
                            "programmed WR {wr} < RU(tWR / tCK) {}",
                            self.tm.t("tWR").nck
                        ),
                    ));
                }
            }
            1 => {
                if self.mr.rtt_nom().is_none() {
                    errs.push((Rule::mr_reserved, "MR1 Rtt_Nom code is reserved".into()));
                }
                if self.mr.al_code() == 3 {
                    errs.push((Rule::mr_reserved, "MR1 AL code 11 is reserved".into()));
                }
                if op & (1 << 8 | 1 << 10 | 0x3 << 13) != 0 || op >> 13 != 0 {
                    errs.push((Rule::mr_reserved, "MR1 A15:A13, A10, A8 are RFU".into()));
                }
                if self.mr.tdqs() && self.cfg.width != crate::config::Width::X8 {
                    errs.push((
                        Rule::mr_combination,
                        "TDQS enabled on a part that is not x8 (Table 5)".into(),
                    ));
                }
                if !self.mr.dll_enable() && (self.cfg.tck_ps as i64) < self.tm.t("tCK(DLL_OFF)").ps
                {
                    errs.push((
                        Rule::dll_off,
                        format!(
                            "DLL off at tCK {} ps < tCK(DLL_OFF) {} ps (§4.5)",
                            self.cfg.tck_ps,
                            self.tm.t("tCK(DLL_OFF)").ps
                        ),
                    ));
                }
                if !self.mr.dll_enable()
                    && (self.mr.rtt_nom().unwrap_or(0) != 0 || self.mr.rtt_wr().unwrap_or(0) != 0)
                {
                    errs.push((
                        Rule::dll_off,
                        "RTT_Nom / RTT_WR enabled with the DLL off".into(),
                    ));
                }
                if self.mr.write_leveling()
                    && (old >> 7) & 1 == 0
                    && !self.mr.qoff()
                    && matches!(self.mr.rtt_nom(), Some(20) | Some(30))
                {
                    errs.push((Rule::mr_combination, "write leveling with the output buffer enabled allows only RTT_Nom RZQ/2, RZQ/4, RZQ/6 (Table 9)".into()));
                }
                if self.mr.write_leveling()
                    && (old >> 7) & 1 == 0
                    && self.mr.rtt_wr().unwrap_or(0) != 0
                {
                    errs.push((
                        Rule::mr_combination,
                        "write leveling with dynamic ODT (MR2 A10:A9) on (Figure 11 note)".into(),
                    ));
                }
            }
            2 => {
                if self.mr.rtt_wr().is_none() {
                    errs.push((Rule::mr_reserved, "MR2 Rtt_WR code is reserved".into()));
                }
                if op & (1 << 8 | 0x1f << 11) != 0 || op >> 11 != 0 {
                    errs.push((Rule::mr_reserved, "MR2 A15:A11 and A8 are RFU".into()));
                }
                let cwl = self.mr.cwl();
                if !dll_off && !crate::speedbin::legal_cwls(&self.cfg).contains(&cwl) {
                    errs.push((
                        Rule::mr_cwl,
                        format!(
                            "CWL {cwl} is not supported by {} at tCK {} ps",
                            self.cfg.bin, self.tck_ps
                        ),
                    ));
                }
                if self.mr.asr() && self.mr.srt() {
                    errs.push((
                        Rule::mr_combination,
                        "MR2 ASR and SRT both 1 (Table 11)".into(),
                    ));
                }
                if !self.mr.dll_enable() && self.mr.rtt_wr().unwrap_or(0) != 0 {
                    errs.push((Rule::dll_off, "dynamic ODT with the DLL off".into()));
                }
            }
            3 => {
                if op >> 3 != 0 {
                    errs.push((Rule::mr_reserved, "MR3 A15:A3 are RFU".into()));
                }
                if self.mr.mpr() && self.mr.mpr_loc() != 0 {
                    errs.push((
                        Rule::mpr_usage,
                        "MR3 A1:A0 != 00 selects an RFU MPR location".into(),
                    ));
                }
            }
            _ => {}
        }
        for (r, d) in errs {
            self.report(r, None, d);
        }
    }

    // ------------------------------------------------------------------ ZQ

    pub(crate) fn cmd_zq(&mut self, long: bool) {
        if self.rank == Rank::Active {
            self.all_banks_idle_check(if long { "ZQCL" } else { "ZQCS" });
        }
        let now = self.cyc;
        let (rule, name) = if !long {
            (Rule::tZQCS, "tZQCS")
        } else if !self.zqcl_done {
            (Rule::tZQinit, "tZQinit")
        } else {
            (Rule::tZQoper, "tZQoper")
        };
        if self.odt.high_since.is_some() || self.odt.nom_on || self.odt.wr_on {
            self.report(
                Rule::odt_low,
                None,
                "ZQ calibration with ODT on (Figure 89 note 2)".into(),
            );
        }
        if long {
            self.zqcl_done = true;
        }
        self.zq = Some((
            now + (self.tm.t(name).nck + crate::mutation::rule_delta(rule.name())).max(0) as u64,
            rule,
        ));
    }

    // ------------------------------------------------------------------ power down

    fn tl(&self, name: &str) -> i64 {
        match self.tm.param(name).map(|p| p.min) {
            Some(crate::timing::Value::Expr(f)) => self.tm.eval(f, &self.lat).nck,
            Some(crate::timing::Value::Time(t)) => t.nck,
            _ => panic!("timing row {name}"),
        }
    }

    fn pden_checks(&mut self) {
        let (act, pre, rf, mrs) = (self.last_act, self.last_pre, self.last_ref, self.last_mrs);
        let n = self.tl("tACTPDEN");
        self.need(Rule::tACTPDEN, act, n, None, "ACT to PDE");
        let n = self.tl("tPRPDEN");
        self.need(Rule::tPRPDEN, pre, n, None, "PRE to PDE");
        let n = self.tl("tREFPDEN");
        self.need(Rule::tREFPDEN, rf, n, None, "REF to PDE");
        let n = self.tl("tMRSPDEN");
        self.need(Rule::tMRSPDEN, mrs, n, None, "MRS to PDE");
        if let Some(r) = self.last_rd {
            let n = self.tl("tRDPDEN");
            self.need(Rule::tRDPDEN, Some(r.cycle), n, None, "RD to PDE");
        }
        if let Some(w) = self.last_wr {
            let (rule, name) = match (w.ap, w.bc4_fixed) {
                (false, false) => (Rule::tWRPDEN, "tWRPDEN"),
                (true, false) => (Rule::tWRAPDEN, "tWRAPDEN"),
                (false, true) => (Rule::tWRPBC4DEN, "tWRPBC4DEN"),
                (true, true) => (Rule::tWRAPBC4DEN, "tWRAPBC4DEN"),
            };
            let n = self.tl(name);
            self.need(
                rule,
                Some(w.cycle),
                n,
                None,
                &format!("{} to PDE", if w.ap { "WRA" } else { "WR" }),
            );
        }
        if let Some((until, rule)) = self.zq
            && self.cyc < until
        {
            self.report(rule, None, "CKE low during ZQ calibration".into());
        }
        if self.dll_lock.is_some_and(|l| self.cyc < l) {
            self.report(Rule::tDLLK, None, "CKE low while the DLL is locking".into());
        }
        if self.mr.mpr() {
            self.report(Rule::mpr_usage, None, "power down in MPR mode".into());
        }
        if self.mr.write_leveling() {
            self.report(
                Rule::wl_usage,
                None,
                "power down in write leveling mode".into(),
            );
        }
    }

    pub(crate) fn cmd_pde(&mut self) {
        self.cke_high_check_prev();
        if let Some(s) = self.srx {
            let need = self.tm.t("tXSDLL").nck;
            self.need(
                Rule::tXSDLL,
                Some(s),
                need,
                None,
                "PDE after SRX: CKE must stay high for tXSDLL",
            );
        }
        if self.ref_after_slow_pdx
            && let Some((p, true)) = self.pdx
        {
            let need = self.tm.t("tXPDLL").nck;
            self.need(
                Rule::tXPDLL,
                Some(p),
                need,
                None,
                "PDE after REF following a slow-exit PDX (Case 2)",
            );
        }
        self.ref_after_slow_pdx = false;
        self.pden_checks();
        let active = self.banks.iter().any(|b| b.row.is_some());
        let slow = !active && !self.mr.ppd_fast();
        self.rank = Rank::PowerDown {
            entry_cycle: self.cyc,
            entry_t: self.t,
            active,
            slow,
            max_reported: false,
        };
        self.cpded_from = Some(self.cyc);
    }

    fn cke_high_check_prev(&mut self) {
        let need = self.tm.t("tCKE").nck + crate::mutation::rule_delta("tCKE");
        if let Some(from) = self.cke_high_from {
            let have = self.cyc as i64 - from as i64;
            if have < need {
                self.report(
                    Rule::tCKE,
                    None,
                    format!("CKE high for {have} nCK < tCKE {need} nCK"),
                );
            }
        }
    }

    pub(crate) fn cmd_sre(&mut self) {
        self.cke_high_check_prev();
        self.all_banks_idle_check("SRE");
        if self.need_extra_ref {
            self.report(
                Rule::srx_extra_ref,
                None,
                "SRE after SRX without the extra REF".into(),
            );
        }
        if self.odt.high_since.is_some() || self.odt.nom_on || self.odt.wr_on {
            self.report(
                Rule::odt_low,
                None,
                "self refresh entry with ODT on (§4.16)".into(),
            );
        }
        if self.mr.mpr() {
            self.report(Rule::mpr_usage, None, "self refresh in MPR mode".into());
        }
        // PASR (§3.4.4.1): banks outside the selected array lose their contents.
        let keep = crate::mr::pasr_retained_banks(self.mr.pasr());
        for b in (0..8u32).filter(|b| !keep.contains(b)) {
            self.mem.poison_bank(b);
        }
        // Table 10/11: above 85 C the self-refresh rate needs SRT or ASR.
        if self.cfg.options.hot && !self.mr.srt() && !self.mr.asr() {
            self.report(
                Rule::mr_combination,
                None,
                "self refresh above 85 C without SRT or ASR (Tables 10, 11)".into(),
            );
        }
        self.rank = Rank::SelfRefresh {
            entry_cycle: self.cyc,
            entry_t: self.t,
        };
        self.refresh.accrue = false;
        self.cpded_from = Some(self.cyc);
        self.srx = None;
    }

    pub(crate) fn cmd_pdx(&mut self) {
        if let Rank::PowerDown {
            entry_cycle, slow, ..
        } = self.rank
        {
            let need = self.tm.t("tPD").nck + crate::mutation::rule_delta("tPD");
            let have = self.cyc as i64 - entry_cycle as i64;
            if have < need {
                self.report(
                    Rule::tPD,
                    None,
                    format!("CKE low for {have} nCK < tPD(min) {need} nCK"),
                );
            }
            self.rank = Rank::Active;
            self.pdx = Some((self.cyc, slow));
            self.cke_high_from = Some(self.cyc);
            self.cpded_from = None;
        }
    }

    pub(crate) fn cmd_srx(&mut self, _nop: bool) {
        if let Rank::SelfRefresh { entry_t, .. } = self.rank {
            let need =
                (self.tm.t("tCKESR").nck + crate::mutation::rule_delta("tCKESR")) * self.tck();
            let have = self.t - entry_t;
            if (have as i64) < need {
                self.report(
                    Rule::tCKESR,
                    None,
                    format!("self refresh for {have} ps < tCKESR {need} ps"),
                );
            }
            let sx = self.tm.t("tCKSRX").nck + crate::mutation::rule_delta("tCKSRX");
            if (self.stable as i64) < sx {
                self.report(
                    Rule::tCKSRX,
                    None,
                    format!(
                        "clock stable {} nCK before SRX < tCKSRX {sx} nCK",
                        self.stable
                    ),
                );
            }
            self.rank = Rank::Active;
            self.srx = Some(self.cyc);
            self.need_extra_ref = true;
            self.refresh.accrue = true;
            self.refresh.last_t = self.t;
            self.cke_high_from = Some(self.cyc);
            self.cpded_from = None;
            self.odt.low_since = None;
            if self.mr.dll_enable() {
                self.dll_lock = Some(self.cyc + self.tm.t("tXSDLL").nck as u64);
            }
        }
    }
}


/// DES (CS# high) or NOP (CS# low with RAS#, CAS#, WE# high): the two encodings JESD79-3F 3.3.1 step 3 allows at the edge where CKE is first registered high.
fn is_des_or_nop(f: &CaFrame) -> bool {
    f.cs_n.level() == Some(true) || (f.cs_n.level() == Some(false) && f.ras_n.level() == Some(true) && f.cas_n.level() == Some(true) && f.we_n.level() == Some(true))
}
