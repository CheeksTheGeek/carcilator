// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Line rules of the link power management timers and the U3 entry attempts (USB3 7.2.4.2.1, 7.2.4.2.3, 7.2.4.2.4, 7.2.4.2.7, Table 7-8): `U3-P13` Ux_EXIT_TIMER, `U3-P14`
//! PM_ENTRY_TIMER, `U3-P15` three failed U3 entry attempts. The state lives here and the checker calls the hooks below from its LFPS, link command, symbol and U0 entry paths
//! (kept in one file so that the checker proper changes by one-line hooks only).

use crate::checker::{Checker, UxK};
use crate::rules::Rule;

/// Ux_EXIT_TIMER (Table 7-8) in ps; the timers run 0 .. +50 % (7.5), so the port is allowed 1.5 times as long on the line.
pub const UX_EXIT_PS: u64 = 6_000_000_000;
/// PM_ENTRY_TIMER of x1 operation in ps (16 us in x2 operation, Table 7-8).
pub const PM_ENTRY_PS: u64 = 8_000_000;
/// Silence of the exit initiator between two symbols that ends the exit attempt (defined here, see `pm2_symbol`).
const EXIT_GAP_PS: u64 = 100_000_000;

#[derive(Clone, Debug, Default)]
pub(crate) struct Pm2 {
    /// A U1 / U2 exit in progress: the initiating direction and the start of its LFPS (ps).
    exit: Option<(usize, u64)>,
    /// The latest symbol the exit initiator sent since the exit LFPS (a gap longer than `EXIT_GAP_PS` is a new training attempt, not the exit).
    exit_last: Option<u64>,
    /// LAU sent and no LPMA yet: the direction of the LAU sender and the end of the LAU (ps).
    lau: Option<(usize, u64, UxK)>,
    /// LGO_U3 sent and the entry not completed (no LPMA yet), and the consecutive failed attempts before it.
    u3_open: bool,
    u3_fails: u8,
    /// A LAU that answered no LGO_Ux (reported as `U3-P1`): only the keep-alive exemption applies to it.
    stray_lau: Option<(usize, u64)>,
    /// The Disable Scrambling bit of the last TS2 of each direction (rule `U3-G10` lives in the Gen 2 receiver; the checker only tells it what to expect).
    pub(crate) scr_bit: [bool; 2],
    /// Gen 1: the scrambling mode the checker's receivers were last told (the bits of both directions OR-ed).
    pub(crate) scr_off1: bool,
}

impl Pm2 {
    /// The link is back in U0 (or restarts): exit and LAU bookkeeping end.
    pub(crate) fn u0(&mut self, fresh: bool) {
        self.exit = None;
        self.exit_last = None;
        self.lau = None;
        if fresh {
            // `scr_bit` stays: the partner's SDS of the same idle state (Polling.Idle, Hot Reset.Exit) may still be on the line when the checker sees U0 (the next TS2 rewrites it)
            self.u3_open = false;
            self.u3_fails = 0;
        }
    }
}

impl Checker {
    /// A U1 / U2 exit starts: `dir` is the initiating port (its first LFPS burst of the exit, 6.9.2).
    pub(crate) fn pm2_exit_start(&mut self, dir: usize, t_ps: u64, u3: bool) {
        self.pm2.exit = (!u3).then_some((dir, t_ps));
        self.pm2.exit_last = None;
    }

    /// An LFPS burst of `dir` starts at `t_ps`: the port that sent LAU does not answer a Ux exit before its PM_ENTRY_TIMER ran out (7.2.4.2.3, `U3-P14`).
    /// Returns the low power state both ports are in when the LPMA never appeared on the line (lost: 7.2.4.2.3 "enter the requested low power link state upon
    /// PM_ENTRY_TIMER timeout"; the requester entered it after the LAU) and the time (ps) the checker takes as the LPMA for the U1 residency rule.
    pub(crate) fn pm2_burst(&mut self, dir: usize, t_ps: u64) -> Option<(UxK, u64)> {
        let (d, t0, k) = self.pm2.lau?;
        let lim = PM_ENTRY_PS * if self.cfg.x2 { 2 } else { 1 };
        if d != dir {
            // the requester starts the exit: it is in Ux; the LAU sender still has to enter before it may answer
            return Some((k, t0));
        }
        self.pm2.lau = None;
        if t_ps < t0 + lim {
            self.flag_ps(Rule::PmEntryTimer, t_ps, format!("LFPS {} ns after the LAU of the same port, before PM_ENTRY_TIMER ({} us)", (t_ps - t0) / 1000, lim / 1_000_000));
            return None;
        }
        Some((k, t0 + lim))
    }

    /// A symbol of `dir` at `t_ps`: the port that initiated a U1 / U2 exit is in eSS.Inactive when Ux_EXIT_TIMER (+50 %) ran out without U0 (`U3-P13`).
    pub(crate) fn pm2_symbol(&mut self, dir: usize, t_ps: u64) {
        if let Some((d, t0)) = self.pm2.exit {
            if d == dir {
                // A silence of the initiating direction after its symbols started ends the exit attempt: the port went to eSS.Inactive (the timer, 7.2.4.2.7, or a Recovery
                // timeout) and what follows is a new training attempt from Rx.Detect, not the exit going on (**defined here**: 100 us; training and Recovery sets are contiguous).
                if matches!(self.pm2.exit_last, Some(l) if t_ps > l + EXIT_GAP_PS) {
                    self.pm2.exit = None;
                    self.pm2.exit_last = None;
                    return;
                }
                self.pm2.exit_last = Some(t_ps);
            }
            if d == dir && t_ps > t0 + self.cfg.ux_exit_ps / 2 * 3 {
                self.pm2.exit = None;
                self.flag_ps(Rule::UxExitTimer, t_ps, format!("symbols {} us after the start of the U1 / U2 exit LFPS, link not in U0 (Ux_EXIT_TIMER {} us)", (t_ps - t0) / 1_000_000, self.cfg.ux_exit_ps / 1_000_000));
            }
        }
    }

    /// LGO_U3 of `dir` at `t_ps`: the fourth attempt after three consecutive failed ones is not allowed (`U3-P15`; defined here: an attempt has failed when no LPMA ended it).
    pub(crate) fn pm2_go_u3(&mut self, dir: usize, t_ps: u64) {
        if dir != 0 {
            return;
        }
        if self.pm2.u3_open {
            self.pm2.u3_fails += 1;
        }
        self.pm2.u3_open = true;
        if self.pm2.u3_fails >= 3 {
            self.pm2.u3_fails = 0;
            self.flag_ps(Rule::U3Attempts, t_ps, "LGO_U3 after three consecutive failed U3 entry attempts (the downstream port goes to eSS.Inactive)".into());
        }
    }

    /// `dir` sent LAU and its PM_ENTRY_TIMER (+50 %) has not run out at `t_ps`: it sends nothing, so no keep-alive (`U3-L9`) is due from it.
    pub(crate) fn pm2_lau_wait(&self, dir: usize, t_ps: u64) -> bool {
        let lim = PM_ENTRY_PS * if self.cfg.x2 { 2 } else { 1 } * 3 / 2;
        matches!(self.pm2.lau, Some((d, t0, _)) if d == dir && t_ps <= t0 + lim) || matches!(self.pm2.stray_lau, Some((d, t0)) if d == dir && t_ps <= t0 + lim)
    }

    /// LAU of `dir` ended at `t_ps`.
    pub(crate) fn pm2_lau(&mut self, dir: usize, t_ps: u64, k: Option<UxK>) {
        match k {
            Some(k) => self.pm2.lau = Some((dir, t_ps, k)),
            None => self.pm2.stray_lau = Some((dir, t_ps)),
        }
    }

    /// LPMA seen: the LAU sender's PM_ENTRY_TIMER stops; a U3 entry is complete.
    pub(crate) fn pm2_lpma(&mut self, u3: bool) {
        self.pm2.lau = None;
        if u3 {
            self.pm2.u3_open = false;
            self.pm2.u3_fails = 0;
        }
    }
}
