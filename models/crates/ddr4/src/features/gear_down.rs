// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Control gear-down mode (JESD79-4C §4.18).
//!
//! The DRAM powers up in 1/2-rate (1N) clock mode. MR3 A3 = 1 selects 1/4-rate (2N) operation of CS_n, CKE and ODT:
//! the controller sends the gear-down MRS as a static N x tCK command qualified by a 1N CS_n pulse, then a 1N sync
//! pulse (NOP) on an even clock boundary from the MRS, `tSYNC_GEAR` (an even number of clocks, >= tMOD + 4 nCK)
//! after it (Figs 66/67). Only DES is allowed during tSYNC_GEAR. From the sync pulse on the DRAM samples CS_n, CKE
//! and ODT only on every second clock (the edges of the same parity as the sync pulse), and accepts commands that
//! need no locked DLL `tCMD_GEAR` (= tMOD) after the sync pulse, commands that need a locked DLL `tDLLK` after it.
//!
//! Entry is allowed only during initialization (gear-down MRS `tXPR_GEAR` = tXPR after CKE high) and self refresh
//! exit (`tXS_GEAR` = tXS, or tXS_ABORT with MR4 A9 = 1, only REF before it). 2N -> 1N happens by entering self
//! refresh; writing MR3 A3 from 1 to 0 "can result in loss of data and operation of the DRAM uncertain".
//! `tGEAR_setup`/`tGEAR_hold` (2 nCK; blank at DDR4-2933: 2 nCK is used) are read as the set-up and hold of the
//! static command/address bus around the CS_n pulse of the gear-down MRS and of the sync pulse (Fig 66 draws them
//! at those two pulses; the figure does not say what they are relative to).
//!
//! 1/4-rate MR requirements: CL, WR, RTP, CWL, CAL and PL even, AL = 0 or CL - 2; CAL and CA parity disabled before
//! the gear-down MRS and re-enabled no earlier than tSYNC_GEAR + tCMD_GEAR; gear-down is not supported below
//! DDR4-2666 (Tables 70/71 notes).

use crate::command::{CaFrame, Command};
use crate::feature::{CommandAction, Ctx, Feature, FrameAction};
use crate::features::tmin_or;
use crate::pins::Bits;
use crate::rules::Rule;
use crate::{Grade, mr::Al};
use std::collections::VecDeque;

/// Operating mode of the control pins.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    /// 1/2 rate (1N): every edge samples CS_n/CKE/ODT.
    OneN,
    /// The gear-down MRS was registered at `mrs`; only DES until the sync pulse.
    WaitSync { mrs: u64 },
    /// 2N: edges with `(cycle - sync)` even sample the control pins.
    TwoN { sync: u64 },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Snap {
    cycle: u64,
    act_n: Bits,
    a: Bits,
    bg: Bits,
    ba: Bits,
    c: Bits,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Flow {
    Init,
    Srx,
}

#[derive(Clone, Debug)]
pub struct GearDown {
    mode: Mode,
    /// Check the static command/address bus around the MRS and sync pulses (tGEAR_setup / tGEAR_hold).
    pub check_static_ca: bool,
    last_cke: Option<bool>,
    last_odt: Option<bool>,
    ever_high: bool,
    /// Where the current entry window started: (CKE-high edge, flow). The window closes on the first command that
    /// is not MRS, REF, ZQ or DES.
    window: Option<(u64, Flow)>,
    hist: VecDeque<Snap>,
    pending: Vec<u64>,
    /// DLL-requiring commands wait until this cycle (sync pulse + tDLLK, after a self refresh exit).
    dll_ready: Option<u64>,
    srx_flow_sync: bool,
    /// Self refresh entry at cycle `c`: the 1/4-rate command (CS_n low for two clocks) still finishes, the DRAM
    /// is back in 1N from cycle `c + 2` on.
    one_n_at: Option<u64>,
}

impl Default for GearDown {
    fn default() -> Self {
        GearDown {
            mode: Mode::OneN,
            check_static_ca: true,
            last_cke: None,
            last_odt: None,
            ever_high: false,
            window: None,
            hist: VecDeque::new(),
            pending: Vec::new(),
            dll_ready: None,
            srx_flow_sync: false,
            one_n_at: None,
        }
    }
}

impl GearDown {
    pub fn mode(&self) -> Mode {
        self.mode
    }

    fn setup_hold(ctx: &Ctx) -> (u64, u64) {
        let s = tmin_or(ctx.timings, "tGEAR_setup", 2).nck.max(0) as u64;
        let h = tmin_or(ctx.timings, "tGEAR_hold", 2).nck.max(0) as u64;
        (s, h)
    }

    /// Evaluate the static-bus checks whose hold window ended at `cycle`.
    fn static_checks(&mut self, ctx: &mut Ctx, cycle: u64) {
        let (setup, hold) = Self::setup_hold(ctx);
        let mut still = Vec::new();
        for s in std::mem::take(&mut self.pending) {
            if cycle < s + hold {
                still.push(s);
                continue;
            }
            let Some(at) = self.hist.iter().find(|x| x.cycle == s).copied() else {
                continue;
            };
            let same = |x: &Snap| {
                x.act_n == at.act_n
                    && x.a == at.a
                    && x.bg == at.bg
                    && x.ba == at.ba
                    && x.c == at.c
            };
            if let Some(bad) = self
                .hist
                .iter()
                .find(|x| x.cycle + setup >= s && x.cycle < s && !same(x))
            {
                ctx.report(
                    Rule::tGEAR_setup,
                    None,
                    None,
                    format!(
                        "command/address bus changed {} nCK before the gear-down CS_n pulse at cycle {s} (tGEAR_setup {setup} nCK)",
                        s - bad.cycle
                    ),
                );
            }
            if let Some(bad) = self
                .hist
                .iter()
                .find(|x| x.cycle > s && x.cycle <= s + hold && !same(x))
            {
                ctx.report(
                    Rule::tGEAR_hold,
                    None,
                    None,
                    format!(
                        "command/address bus changed {} nCK after the gear-down CS_n pulse at cycle {s} (tGEAR_hold {hold} nCK)",
                        bad.cycle - s
                    ),
                );
            }
        }
        self.pending = still;
    }

    /// The MR settings 1/4-rate operation needs (§4.18): returns the offending settings.
    fn odd_settings(ctx: &Ctx) -> Vec<String> {
        let mut v = Vec::new();
        let mr = ctx.mr;
        // Registers not written yet (initialization writes MR3 first) have no setting to check.
        let w = mr.written;
        let cl = if w[0] { mr.cl() } else { None };
        if let Some(cl) = cl
            && cl % 2 != 0
        {
            v.push(format!("CL {cl} is odd"));
        }
        if let Some((wr, rtp)) = mr.wr_rtp().filter(|_| w[0]) {
            if wr % 2 != 0 {
                v.push(format!("WR {wr} is odd"));
            }
            if rtp % 2 != 0 {
                v.push(format!("RTP {rtp} is odd"));
            }
        }
        if w[1] && mr.al() == Al::ClMinus1 {
            v.push("AL = CL-1 (only 0 or CL-2 are allowed)".into());
        }
        if let Some(cwl) = mr.cwl().filter(|_| w[2])
            && cwl % 2 != 0
        {
            v.push(format!("CWL {cwl} is odd"));
        }
        if let Some(cal) = mr.cal().filter(|_| w[4])
            && cal % 2 != 0
        {
            v.push(format!("CAL {cal} is odd"));
        }
        if let Some(pl) = mr.pl().filter(|_| w[5])
            && pl % 2 != 0
        {
            v.push(format!("CA parity latency {pl} is odd"));
        }
        v
    }
}

fn is_nop(f: &CaFrame) -> bool {
    f.cs_n.level() == Some(false)
        && f.act_n.level() == Some(true)
        && f.a.get(16) == Some(true)
        && f.a.get(15) == Some(true)
        && f.a.get(14) == Some(true)
}

impl Feature for GearDown {
    fn name(&self) -> &'static str {
        "gear_down"
    }
    crate::features::feature_any!();

    fn on_frame(&mut self, ctx: &mut Ctx, frame: &mut CaFrame) -> FrameAction {
        let c = frame.cycle;
        self.hist.push_back(Snap {
            cycle: c,
            act_n: frame.act_n,
            a: frame.a,
            bg: frame.bg,
            ba: frame.ba,
            c: frame.c,
        });
        while self.hist.len() > 8 {
            self.hist.pop_front();
        }
        if self.check_static_ca {
            self.static_checks(ctx, c);
        }
        if let Some(at) = self.one_n_at
            && c >= at
        {
            self.one_n_at = None;
            self.mode = Mode::OneN;
        }
        // First CKE high after reset opens the initialization window.
        let cke = frame.cke.level();
        if cke == Some(true) && !self.ever_high && self.last_cke != Some(true) {
            self.ever_high = true;
            self.window = Some((c, Flow::Init));
        }
        match self.mode {
            Mode::OneN => {
                self.last_cke = cke.or(self.last_cke);
                self.last_odt = frame.odt.level().or(self.last_odt);
            }
            Mode::WaitSync { mrs } => {
                self.last_cke = cke.or(self.last_cke);
                // Only DES is allowed until the sync pulse; the sync pulse is a NOP.
                if frame.cs_n.level() == Some(false) {
                    let d = c - mrs;
                    let tsync = tmin_or(ctx.timings, "tSYNC_GEAR", 0);
                    if is_nop(frame) {
                        if (d as i64) < tsync.nck {
                            ctx.report(
                                Rule::tSYNC_GEAR,
                                Some("NOP"),
                                None,
                                format!("sync pulse {d} nCK after the gear-down MRS < tSYNC_GEAR {} nCK", tsync.nck),
                            );
                        }
                        if !d.is_multiple_of(2) {
                            ctx.report(
                                Rule::tSYNC_GEAR,
                                Some("NOP"),
                                None,
                                format!("sync pulse {d} nCK after the gear-down MRS is not on an even clock boundary"),
                            );
                        }
                        self.mode = Mode::TwoN { sync: c };
                        self.pending.push(c);
                        if self.srx_flow_sync {
                            self.dll_ready = Some(c + ctx.timings.t("tDLLK").nck as u64);
                        }
                    } else {
                        ctx.report(
                            Rule::tSYNC_GEAR,
                            None,
                            None,
                            format!("a command {d} nCK after the gear-down MRS: only DES is allowed before the sync pulse"),
                        );
                    }
                    // The sync pulse and anything else is not a command for the core.
                    frame.cs_n = Bits::bit(true);
                }
            }
            Mode::TwoN { sync } => {
                if !(c - sync).is_multiple_of(2) {
                    // Odd phase: CS_n, CKE and ODT are not sampled.
                    frame.cs_n = Bits::bit(true);
                    if let Some(k) = self.last_cke {
                        frame.cke = Bits::bit(k);
                    }
                    if let Some(o) = self.last_odt {
                        frame.odt = Bits::bit(o);
                    }
                } else {
                    self.last_cke = cke.or(self.last_cke);
                    self.last_odt = frame.odt.level().or(self.last_odt);
                }
            }
        }
        FrameAction::Decode
    }

    fn on_command(&mut self, ctx: &mut Ctx, cmd: &Command) -> CommandAction {
        let c = ctx.cycle;
        match cmd {
            Command::Sre => {
                // Self refresh resets the DRAM to 1N (§4.18), after the second clock of the 1/4-rate SRE command.
                if let Mode::TwoN { .. } = self.mode {
                    self.one_n_at = Some(c + 2);
                } else {
                    self.mode = Mode::OneN;
                }
                self.window = None;
                self.dll_ready = None;
                self.srx_flow_sync = false;
                self.last_cke = Some(false);
            }
            Command::Srx { .. } => {
                self.window = Some((c, Flow::Srx));
                self.srx_flow_sync = false;
            }
            Command::Act { .. }
            | Command::Pre { .. }
            | Command::Prea
            | Command::Rd { .. }
            | Command::Wr { .. } => {
                self.window = None;
            }
            _ => {}
        }
        if let Mode::TwoN { sync } = self.mode
            && !cmd.is_des()
            && !matches!(cmd, Command::Nop) // NOP is not a command for a spacing rule
            && !matches!(cmd, Command::Pde | Command::Pdx | Command::Srx { .. })
        {
            let need = tmin_or(ctx.timings, "tCMD_GEAR", ctx.timings.t("tMOD").nck).nck;
            let have = (c - sync) as i64;
            if have < need {
                ctx.report(
                    Rule::tCMD_GEAR,
                    Some(cmd.abbr()),
                    cmd.bank(),
                    format!("{} {have} nCK after the sync pulse < tCMD_GEAR {need} nCK", cmd.abbr()),
                );
            }
            if matches!(cmd, Command::Rd { .. })
                && let Some(ready) = self.dll_ready
                && c < ready
            {
                ctx.report(
                    Rule::tDLLK,
                    Some(cmd.abbr()),
                    cmd.bank(),
                    format!(
                        "read {} nCK before tDLLK after the gear-down sync pulse (§4.18)",
                        ready - c
                    ),
                );
            }
        }
        CommandAction::Core
    }

    fn on_mrs(&mut self, ctx: &mut Ctx, mr: u32, old: u32, new: u32) {
        let c = ctx.cycle;
        let was = (old >> 3) & 1 == 1;
        let now = (new >> 3) & 1 == 1;
        if mr == 3 && now && matches!(self.mode, Mode::OneN) {
            // The gear-down MRS (the register bit may still hold 1 from before a self refresh reset the DRAM to 1N).
            let g = ctx.cfg.bin_grade();
            if g < Grade::G2666 {
                ctx.report(
                    Rule::geardown_mr,
                    Some("MRS"),
                    None,
                    format!("gear-down is not supported below DDR4-2666 ({})", ctx.cfg.bin.name),
                );
            }
            match self.window {
                None => ctx.report(
                    Rule::geardown_mr,
                    Some("MRS"),
                    None,
                    "gear-down is allowed only during initialization and self refresh exit (§4.18)".into(),
                ),
                Some((from, flow)) => {
                    let have = (c - from) as i64;
                    match flow {
                        Flow::Init => {
                            let need =
                                tmin_or(ctx.timings, "tXPR_GEAR", ctx.timings.t("tXPR").nck).nck;
                            if have < need {
                                ctx.report(
                                    Rule::tXPR_GEAR,
                                    Some("MRS"),
                                    None,
                                    format!("gear-down MRS {have} nCK after CKE high < tXPR_GEAR {need} nCK"),
                                );
                            }
                        }
                        Flow::Srx => {
                            let (rule, need) = if ctx.mr.sr_abort() {
                                (Rule::tXS_GEAR, ctx.timings.t("tXS_ABORT(min)").nck)
                            } else {
                                (
                                    Rule::tXS_GEAR,
                                    tmin_or(ctx.timings, "tXS_GEAR", ctx.timings.t("tXS").nck).nck,
                                )
                            };
                            if have < need {
                                ctx.report(
                                    rule,
                                    Some("MRS"),
                                    None,
                                    format!(
                                        "gear-down MRS {have} nCK after SRX < {} {need} nCK",
                                        if ctx.mr.sr_abort() { "tXS_ABORT" } else { "tXS_GEAR (tXS)" }
                                    ),
                                );
                            }
                            self.srx_flow_sync = true;
                        }
                    }
                }
            }
            if ctx.mr.cal().unwrap_or(0) != 0 {
                ctx.report(
                    Rule::geardown_mr,
                    Some("MRS"),
                    None,
                    "CS to CMD/ADDR latency (CAL) must be disabled before the gear-down MRS (§4.18)".into(),
                );
            }
            if ctx.mr.pl().unwrap_or(0) != 0 {
                ctx.report(
                    Rule::geardown_mr,
                    Some("MRS"),
                    None,
                    "CA parity must be disabled before the gear-down MRS (§4.18)".into(),
                );
            }
            for why in Self::odd_settings(ctx) {
                ctx.report(
                    Rule::geardown_mr,
                    Some("MRS"),
                    None,
                    format!("1/4-rate operation needs even settings: {why} (§4.18)"),
                );
            }
            self.mode = Mode::WaitSync { mrs: c };
            self.pending.push(c);
            return;
        }
        if mr == 3 && was && !now && !matches!(self.mode, Mode::OneN) {
            ctx.report(
                Rule::geardown_mr,
                Some("MRS"),
                None,
                "MR3 A3 written 1 -> 0 outside self refresh: data may be lost and operation is uncertain (§4.18)".into(),
            );
            self.mode = Mode::OneN;
            return;
        }
        // Other MRS while 1/4-rate operation is selected.
        let geared = !matches!(self.mode, Mode::OneN);
        if geared {
            if matches!(mr, 0 | 1 | 2 | 4 | 5) {
                for why in Self::odd_settings(ctx) {
                    ctx.report(
                        Rule::geardown_mr,
                        Some("MRS"),
                        None,
                        format!("1/4-rate operation needs even settings: {why} (§4.18)"),
                    );
                }
            }
            // CAL / CA parity may be re-enabled only after tSYNC_GEAR and tCMD_GEAR.
            let early = match self.mode {
                Mode::WaitSync { .. } => true,
                Mode::TwoN { sync } => {
                    let need = tmin_or(ctx.timings, "tCMD_GEAR", ctx.timings.t("tMOD").nck).nck;
                    ((c - sync) as i64) < need
                }
                Mode::OneN => false,
            };
            if early
                && ((mr == 4 && ctx.mr.cal().unwrap_or(0) != 0 && (old ^ new) & (7 << 6) != 0)
                    || (mr == 5 && ctx.mr.pl().unwrap_or(0) != 0 && (old ^ new) & 7 != 0))
            {
                ctx.report(
                    Rule::geardown_mr,
                    Some("MRS"),
                    None,
                    "CAL / CA parity enabled before tSYNC_GEAR and tCMD_GEAR are satisfied (§4.18)".into(),
                );
            }
        }
    }

    fn on_reset(&mut self) {
        self.mode = Mode::OneN;
        self.last_cke = None;
        self.last_odt = None;
        self.ever_high = false;
        self.window = None;
        self.hist.clear();
        self.pending.clear();
        self.dll_ready = None;
        self.srx_flow_sync = false;
        self.one_n_at = None;
    }
}
