// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Gen 4 low power rules of the second lane (README section 13): the CL_OFF series of a Link with Re-timers (U4L-H3), the LFPS of a CLx / CL0s exit (U4L-H4, H7, H8),
//! the CL0s_EXIT Ordered Sets and their timing (U4L-H5, H6), the training of the Port that exits CL0s (U4L-H9) and the exit timeout (U4L-H10).
//!
//! Every rule works on events of the transmitter of one direction `d` (0: Port A, 1: Port B) seen at the observation point: the first lane's decoders in `checker.rs` call
//! the `lp_*` hooks. A Port whose transmitters went idle after a CL_OFF run is "off"; the first LFPS of an off Port starts an exit: with the other Port's transmitters
//! still sending blocks it is a CL0s exit, with both off a CL1 / CL2 exit.

use super::*;

/// tWarmUpCL0s: from the first LFPS cycle to the first Symbol lock on a CL0s exit (Table 4-73); the CTS allows the first CL0s_EXIT 01t within tWarmUpCL0s + tTrainingTransition
/// of the TS1 (TD 4.104 step 16).
pub const T_WARMUP_CL0S_MAX_PS: u64 = 50 * US;

#[derive(Clone, Debug, Default)]
pub(super) struct Dir4 {
    /// Time the transmitters went idle after a CL_OFF run (0: not off) and the CLx State of that run.
    pub off_t: u64,
    pub kind: u8,
    /// LFPS burst on Lane 0: rise times of the cycles, the last LFPS unit.
    pub lfps_rise: Vec<u64>,
    pub lfps_last: u64,
    pub in_burst: bool,
    /// The Port is back in CL0 (its first RS-FEC block after TS4 with Counter Fh) since this time (0: not since the last exit started).
    pub cl0_t: u64,
    pub elt_t: u64,
}

#[derive(Clone, Debug, Default)]
pub(super) struct Exit {
    pub active: bool,
    /// The Port that started the exit and the time of its first LFPS cycle.
    pub init: usize,
    pub t0: u64,
    pub cl0s: bool,
    /// Time of the first LFPS cycle of the responding Port (CLx exit).
    pub resp_lfps: u64,
    /// CL0s exit: trigger times of the phases 0 .. 3 (LFPS, TS1(2), TS2(4), TS3(5)) seen at the initiator, start and end of the block that carries the phase of the responder.
    pub trig: [u64; 4],
    pub ph_start: [u64; 4],
    pub ph_end: [u64; 4],
    pub next_phase: u8,
    /// CL0s exit: first TS2 / TS3 / TS4 of the initiator.
    pub ts_first: [u64; 4],
    pub late_flagged: [bool; 2],
    /// A line error was injected after the observation point at this time: the responder's silence is no violation.
    pub err_t: u64,
    pub miss_flagged: [bool; 4],
    /// The exit is the training of the new lane of an asymmetric transition: tTrainingAbort1 (U4L-A7) bounds it, not tTrainingError.
    pub asym: bool,
}

#[derive(Clone, Debug, Default)]
pub(super) struct Lp4 {
    pub d: [Dir4; 2],
    pub ex: Exit,
}

impl Lp4 {
    /// Direction `d` started a CL0s exit and has not reached CL0 again.
    pub fn cl0s_init(&self, d: usize) -> bool {
        self.ex.active && self.ex.cl0s && self.ex.init == d
    }
}

impl Checker {
    fn tt(&self, d: usize) -> u64 {
        // the Router that sends the response: the Host Router (DFP) has 7 us, the Device Router 1 us (Table 4-73 tTrainingTransition)
        if (d == 0) == self.cfg.a_is_dfp { T_TRAINING_TRANSITION_MAX_HOST } else { T_TRAINING_TRANSITION_MAX_DEVICE }
    }

    // ---- H1 / H3: the run of CL_OFF Ordered Sets -------------------------------------------------------------------------------------------------

    /// Direction `d`, lane `l` went idle after `cl_off_n` CL_OFF Ordered Sets: the count, the CLx State, the Index series and tTxOff.
    pub(super) fn ext_cl_off_end(&mut self, d: usize, l: usize, t: u64) {
        let (n, last, st, bad) = (self.l4[d][l].cl_off_n, self.l4[d][l].cl_off_last, self.l4[d][l].cl_off_state, self.l4[d][l].cl_off_bad);
        let runs = std::mem::take(&mut self.l4[d][l].cl_off_runs);
        let rt = self.cfg.retimers as u32;
        let want = 126 * (1 + rt);
        let sw = l != 0 && self.ext.asym.active && self.ext.asym.init == d && l == self.ext.asym.k && self.ext.asym.stage == 1;
        if sw {
            self.asym_cl_off(d, l, t, st, n, want, bad);
            if t > last + TICK_G4_PS + T_TX_OFF_MAX_G4 + self.cfg.tol {
                self.flag(Rule::Cl4TxOff, t, format!("dir {d} lane {l}: transmitter off {} ps after the last CL_OFF (max {} ps)", t - last - TICK_G4_PS, T_TX_OFF_MAX_G4));
            }
            return;
        }
        if n != want || bad {
            self.flag(Rule::Cl4OffCount, t, format!("dir {d} lane {l}: {n} CL_OFF Ordered Sets ({want} required), CLx State {st}, fields consistent: {}", !bad));
        } else if rt > 0 {
            // one run of 126 per Re-timer after the run with Index 0t, Index 1 .. N in order (4.2.1.6.2.2)
            let ok = runs.len() == (rt + 1) as usize && runs.iter().enumerate().all(|(i, &(idx, c))| idx as usize == i && c == 126);
            if !ok {
                self.flag(Rule::Cl4OffIndex, t, format!("dir {d} lane {l}: CL_OFF Index runs {runs:?}, {} Re-timers on the Link", rt));
            }
        }
        if l == 0 {
            self.cl4_state[d] = st;
        } else if self.cl4_state[d] != 0 && self.cl4_state[d] != st {
            self.flag(Rule::Cl4OffCount, t, format!("dir {d}: CLx State differs between lanes"));
        }
        if t > last + TICK_G4_PS + T_TX_OFF_MAX_G4 + self.cfg.tol {
            self.flag(Rule::Cl4TxOff, t, format!("dir {d} lane {l}: transmitter off {} ps after the last CL_OFF (max {} ps)", t - last - TICK_G4_PS, T_TX_OFF_MAX_G4));
        }
        if l == 0 && n > 0 {
            self.ext.lp.d[d] = Dir4 { off_t: t, kind: st, ..Dir4::default() };
        }
    }

    /// Event interface (the first lane's decoders call it; tests of the limits call it with exact times): direction `d`'s transmitters went idle at `t` after a CL_OFF run with
    /// the CLx State `kind`.
    pub fn lp_set_off(&mut self, d: usize, t: u64, kind: u8) {
        self.ext.lp.d[d] = Dir4 { off_t: t, kind, ..Dir4::default() };
        self.cl4_state[d] = kind;
    }

    // ---- LFPS: H4 enable, H8 warm-up, H7 stop ----------------------------------------------------------------------------------------------------

    /// A rising edge of an LFPS cycle on Lane 0 of direction `d`.
    pub fn lp_lfps_rise(&mut self, d: usize, t: u64) {
        let tol = self.cfg.tol;
        if !self.ext.lp.d[d].in_burst {
            self.ext.lp.d[d].in_burst = true;
            self.ext.lp.d[d].lfps_rise.clear();
            let off = self.ext.lp.d[d].off_t;
            if off != 0 && self.gnr[d] == Some(Gen::G4) {
                // the first LFPS of an off Port: it may enable LFPS tEnterLFPS1 (400 ns .. 500 ns) after the transmitters went off
                if t + tol < off + T_ENTER_LFPS1_MIN_G23 {
                    self.flag(Rule::Cl4LfpsEnable, t, format!("dir {d}: LFPS {} ps after the transmitters went off (min {} ps)", t - off, T_ENTER_LFPS1_MIN_G23));
                }
                if !self.ext.lp.ex.active {
                    let other_off = self.ext.lp.d[1 - d].off_t != 0;
                    self.ext.lp.ex = Exit { active: true, init: d, t0: t, cl0s: !other_off, ..Exit::default() };
                    self.ext.lp.ex.trig[0] = t;
                    self.ext.lp.d[d].cl0_t = 0;
                    self.ext.lp.d[1 - d].cl0_t = 0;
                } else if self.ext.lp.ex.init != d && !self.ext.lp.ex.cl0s && self.ext.lp.ex.resp_lfps == 0 {
                    // the responding Port of a CL1 / CL2 exit: its first LFPS within tWarmUpCL1 / tWarmUpCL2 of the first LFPS cycle it received
                    self.ext.lp.ex.resp_lfps = t;
                    let lim = if self.ext.lp.d[d].kind == 2 { T_WARMUP_CL2_MAX } else { T_WARMUP_CL1_MAX };
                    let t0r = if self.cfg.retimers > 0 { self.partner_lfps(d).1 } else { self.ext.lp.ex.t0 };
                    let dt = t.saturating_sub(t0r);
                    if dt > lim + tol {
                        self.flag(Rule::ClxWarmUp, t, format!("dir {d}: first LFPS {dt} ps after the partner's (tWarmUpCL{} {lim} ps)", self.ext.lp.d[d].kind));
                    }
                }
            }
        }
        self.ext.lp.d[d].lfps_rise.push(t);
        self.ext.lp.d[d].lfps_last = t;
    }

    /// Direction `d` stopped sending LFPS (the first unit that is not LFPS after a burst on Lane 0); `t_end` is the time of that unit.
    pub fn lp_lfps_end(&mut self, d: usize, t_end: u64) {
        if !self.ext.lp.d[d].in_burst {
            return;
        }
        self.ext.lp.d[d].in_burst = false;
        if self.ext.lp.d[d].off_t == 0 || !self.ext.lp.ex.active || self.gnr[d] != Some(Gen::G4) {
            return;
        }
        let rise = self.ext.lp.d[d].lfps_rise.clone();
        let tol = self.cfg.tol;
        let cycle_end = |j: usize| if j + 1 < rise.len() { rise[j + 1] } else { t_end };
        let ex = self.ext.lp.ex.clone();
        let tc = if ex.cl0s {
            // CL0s exit: at least 16 cycles and the CL0s_EXIT with Phase 00t received (the end of the block that carries it)
            if ex.init != d || rise.len() < LFPS_MIN_CYCLES_INIT as usize {
                return;
            }
            cycle_end(LFPS_MIN_CYCLES_INIT as usize - 1).max(ex.ph_end[0])
        } else {
            // CL1 / CL2 exit: 16 cycles after the partner's first LFPS cycle (the cycles of this burst that began at or after it, counted from the one in progress)
            let (_, first_arr, _, rises_arr) = self.partner_lfps(d);
            let tp = if self.cfg.retimers > 0 {
                if ex.init == d { rises_arr.first().copied().unwrap_or(0) } else { first_arr }
            } else if ex.init == d {
                self.ext.lp.d[1 - d].lfps_rise.first().copied().unwrap_or(0)
            } else {
                ex.t0
            };
            if tp == 0 {
                return;
            }
            let k = rise.iter().take_while(|&&r| r < tp).count();
            if rise.len() < k + LFPS_MIN_CYCLES_INIT as usize {
                return;
            }
            cycle_end(k + LFPS_MIN_CYCLES_INIT as usize - 1)
        };
        let stop = if ex.asym { T_STOP_LFPS1_MAX } else { T_STOP_LFPS2_MAX };
        if t_end + tol < tc || t_end > tc + stop + tol {
            self.flag(Rule::ClxLfpsStop, t_end, format!("dir {d}: LFPS stops at {t_end} ps, the conditions to stop hold at {tc} ps (stop within {stop} ps after)"));
        }
    }

    // ---- training sequences ----------------------------------------------------------------------------------------------------------------------

    /// A Training Sequence of direction `d` started at `t0` and completed at `t_done` (first lane).
    pub fn lp_ts(&mut self, d: usize, t0: u64, t_done: u64, kind: TsKind, value: u8) {
        if !self.ext.lp.ex.active || self.gnr[d] != Some(Gen::G4) {
            return;
        }
        let tol = self.cfg.tol;
        let mut ex = self.ext.lp.ex.clone();
        let mut out: Vec<String> = Vec::new();
        if ex.cl0s && ex.init == d {
            // the initiator of a CL0s exit: TS1 with 2h, TS2 with 4h after CL0s_EXIT 01t, TS3 with 5h after 02t, TS4 after 10t, each within tTrainingTransition (4.2.1.6.5.1.2)
            let (stage, want_val) = match kind {
                TsKind::Ts1 => (0usize, 2u8),
                TsKind::Ts2 => (1, 4),
                TsKind::Ts3 => (2, 5),
                TsKind::Ts4 => (3, 0),
            };
            let first_ts4 = kind == TsKind::Ts4 && ex.ts_first[3] == 0;
            if (kind != TsKind::Ts4 && value != want_val) || (first_ts4 && value != 0) {
                out.push(format!("dir {d}: {kind:?} with {} {value} in a CL0s exit (expected {want_val})", if kind == TsKind::Ts4 { "Counter" } else { "Indication" }));
            }
            if stage == 0 {
                if value == 2 && ex.trig[1] == 0 {
                    ex.trig[1] = t_done;
                }
            } else {
                if ex.ts_first[stage] == 0 {
                    ex.ts_first[stage] = t0;
                    let p = stage; // the phase that starts this stage: TS2 on 01t, TS3 on 02t, TS4 on 10t
                    let pe = ex.ph_end[p];
                    let lim = self.tt(1 - d);
                    if pe == 0 || t0 < ex.ph_start[p] {
                        out.push(format!("dir {d}: {kind:?} before the CL0s_EXIT Ordered Set with Phase {p} arrived"));
                    } else if t0 > pe + lim + tol {
                        out.push(format!("dir {d}: first {kind:?} {} ps after the CL0s_EXIT with Phase {p} (tTrainingTransition {lim} ps)", t0 - pe));
                    }
                }
                // the next phase of the responder is triggered by this Training Sequence once complete (TS2: 4h, TS3: 5h)
                if kind == TsKind::Ts2 && value == 4 && ex.trig[2] == 0 {
                    ex.trig[2] = t_done;
                }
                if kind == TsKind::Ts3 && value == 5 && ex.trig[3] == 0 {
                    ex.trig[3] = t_done;
                }
            }
        }
        self.ext.lp.ex = ex;
        for m in out {
            self.flag(Rule::Cl0sTxTrain, t0, m);
        }
    }

    // ---- blocks: CL0s_EXIT phases, De-skew Block ----------------------------------------------------------------------------------------------------

    /// A merged RS-FEC block of direction `d` that started at `t_start` and completed at `t_end`; `lead` is the run of identical Ordered Sets at its start.
    pub fn lp_block(&mut self, d: usize, t_start: u64, t_end: u64, lead: Option<(Ctl, usize)>, first_block: bool) {
        let tol = self.cfg.tol;
        if first_block {
            // the first RS-FEC block after TS4(Fh): the Port is in CL0 again
            self.ext.lp.d[d].cl0_t = t_end;
            self.ext.lp.d[d].off_t = 0;
            self.lp_exit_progress();
            return;
        }
        let Some((Ctl::Cl0sExit(p), n)) = lead else { return };
        let ex = self.ext.lp.ex.clone();
        if !ex.active || !ex.cl0s || ex.init == d {
            self.flag(Rule::Cl0sExitOs, t_start, format!("dir {d}: CL0s_EXIT Ordered Sets outside a CL0s exit of the other Port"));
            return;
        }
        if n != 24 {
            self.flag(Rule::Cl0sExitOs, t_start, format!("dir {d}: {n} CL0s_EXIT Ordered Sets at the start of the block (24 required)"));
        }
        if p != ex.next_phase {
            self.flag(Rule::Cl0sExitOs, t_start, format!("dir {d}: CL0s_EXIT with Phase {p}, Phase {} is next", ex.next_phase));
        } else {
            let trig = self.trig_of(&ex, p as usize);
            let lim = self.tt(d) + if p == 1 { T_WARMUP_CL0S_MAX_PS } else { 0 };
            if trig == 0 || t_start < trig {
                self.flag(Rule::Cl0sExitOs, t_start, format!("dir {d}: CL0s_EXIT with Phase {p} before the event it answers"));
            } else if t_start > trig + lim + tol {
                self.flag(Rule::Cl0sExitTime, t_start, format!("dir {d}: first CL0s_EXIT with Phase {p} {} ps after the event it answers (limit {lim} ps)", t_start - trig));
            }
        }
        let ex = &mut self.ext.lp.ex;
        if p == ex.next_phase {
            ex.ph_start[p as usize] = t_start;
            ex.ph_end[p as usize] = t_end;
            ex.next_phase += 1;
        }
    }

    /// The event the CL0s_EXIT of Phase `p` answers: Phase 00t answers the first LFPS cycle that arrived at the responder (with Re-timers the Re-timer's forwarded LFPS, not the initiator's
    /// own), the others the Training Sequences the initiator completed.
    fn trig_of(&self, ex: &Exit, p: usize) -> u64 {
        if p == 0 && self.cfg.retimers > 0 && ex.asym {
            // the new lane of an asymmetric transition: the first LFPS burst on Lane 1 / 2 that arrived at the responder after the initiator began
            self.ext.arr[1 - ex.init].xb.iter().copied().find(|&b| b >= ex.t0).unwrap_or(0)
        } else if p == 0 && self.cfg.retimers > 0 {
            let a = self.partner_lfps(1 - ex.init).1;
            if a >= ex.t0 { a } else { 0 }
        } else if (1..=3).contains(&p) && self.cfg.retimers > 0 && ex.asym {
            // the new lane of an asymmetric transition: the Training Sequence on Lane 1 / 2
            let x = &self.ext.arr[1 - ex.init].xts;
            x.iter().map(|l| l[p - 1]).filter(|&v| v >= ex.t0 && v != 0).min().unwrap_or(0)
        } else if (1..=3).contains(&p) && self.cfg.retimers > 0 {
            let a = self.ext.arr[1 - ex.init].ts_t[p - 1];
            if a >= ex.t0 { a } else { 0 }
        } else {
            ex.trig[p]
        }
    }

    /// Does the exit end? A CL0s exit ends when its initiator is back in CL0; a CL1 / CL2 exit when both Ports are.
    fn lp_exit_progress(&mut self) {
        let ex = self.ext.lp.ex.clone();
        if !ex.active {
            return;
        }
        let done = if ex.cl0s { self.ext.lp.d[ex.init].cl0_t != 0 } else { self.ext.lp.d[0].cl0_t != 0 && self.ext.lp.d[1].cl0_t != 0 };
        if done {
            self.ext.lp.ex = Exit::default();
            self.ext.lp.d[0].off_t = 0;
            self.ext.lp.d[1].off_t = 0;
        }
    }

    // ---- exit timeout: H10 ------------------------------------------------------------------------------------------------------------------------

    /// An ELT_Recovery of direction `d` ended at `t`.
    pub fn lp_elt(&mut self, d: usize, t: u64) {
        let ex = self.ext.lp.ex.clone();
        if !ex.active || !self.cfg.recovery_enabled {
            return;
        }
        let part = if ex.cl0s { ex.init == d } else { true };
        if ex.asym {
            return;
        }
        if part && self.ext.lp.d[d].cl0_t == 0 && t + self.cfg.tol < ex.t0 + T_TRAINING_ERROR_MIN {
            self.flag(Rule::ExitTimeout, t, format!("dir {d}: Link Recovery {} ps after the exit started (tTrainingError min {} ps)", t - ex.t0, T_TRAINING_ERROR_MIN));
        }
        self.ext.lp.d[d].elt_t = t;
    }

    pub fn lp_tick(&mut self, t: u64) {
        let ex = self.ext.lp.ex.clone();
        if !ex.active {
            return;
        }
        let tol = self.cfg.tol;
        if ex.cl0s {
            // the responder owes the CL0s_EXIT of the next phase within its limit of the event it answers
            let p = ex.next_phase as usize;
            let rd = 1 - ex.init;
            let trig = if p < 4 { self.trig_of(&ex, p) } else { 0 };
            if p < 4 && trig != 0 && !ex.miss_flagged[p] && ex.err_t == 0 {
                let lim = self.tt(rd) + if p == 1 { T_WARMUP_CL0S_MAX_PS } else { 0 };
                if t > trig + lim + tol {
                    self.ext.lp.ex.miss_flagged[p] = true;
                    self.flag(Rule::Cl0sExitTime, t, format!("dir {rd}: no CL0s_EXIT with Phase {p} {} ps after the event it answers (limit {lim} ps)", t - trig));
                }
            }
        }
        for d in 0..2 {
            let part = if ex.cl0s { ex.init == d } else { true };
            if ex.asym || !part || ex.late_flagged[d] || self.ext.lp.d[d].cl0_t != 0 || self.ext.lp.d[d].elt_t != 0 {
                continue;
            }
            let lim = if self.cfg.recovery_enabled { T_TRAINING_ERROR_MAX } else { self.cfg.scaled(T_TRAINING_ABORT2_MIN) * 3 / 2 };
            if t > ex.t0 + lim + tol {
                self.ext.lp.ex.late_flagged[d] = true;
                self.flag(Rule::ExitTimeout, t, format!("dir {d}: not in CL0 {} ps after the exit started and no Link Recovery / Disconnect (limit {lim} ps)", t - ex.t0));
            }
        }
    }
}
