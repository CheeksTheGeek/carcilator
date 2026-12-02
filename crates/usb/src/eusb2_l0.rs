// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! eUSB2 LS / FS signalling in L0 at the pins: the digital ping and the disconnect detect of 4.2.3 (eUSB2 1.2: 4.2.3.1 during L0,
//! 4.2.3.2 at the end of Resume / Reset, Figures 4-2 to 4-4) and the glitch filtering of 3.3.3 (Figure 3-7) with the FS / LS EOP forms of
//! 3.2.1 / 3.3.1 (Table 3-1, Figures 3-4 to 3-6), as a checker over resolved eD+ / eD- levels with picosecond times.
//!
//! FS: data on eD-, the EOP on eD+ (LS: swapped). A native EOP is three unit intervals (logic 1, 0, 1 on the EOP line: the edges E, t0, t1, t2
//! are its first rising, first falling, second rising and last falling edge); a repeater's EOP towards the host is one pulse of 1 - 2 UI. The
//! device (eUSPn) answers the EOP of a packet from the host (eDSPn) with a digital ping: a pulse on the data line that starts at or after t0,
//! at least TDPING_SU (0.75 FS UI) before t1 (where eDSPn samples it) and ends after t1 and before t2. A missing ping is a device disconnect
//! eDSPn declares before it sends another packet. A receiver ignores a pulse on the EOP line of at most TFST (14 ns, LS: TLST 210 ns): a
//! crossover glitch, and declares EOP for a longer one within 3 UI of its start, ignoring the toggles of the data line in that window.
//!
//! Defined here: the UI of the pulse widths allows the 0.25 percent data rate tolerance of USB 2.0 (7.1.11); a mapped glitch is no wider than
//! TFST so that it stays a glitch downstream; the EOP of a repeater is the single pulse, the native EOP the two-pulse form.

use crate::Ps;
use crate::Violation;
use crate::eusb2::{FS_UI_X3, LS_UI_X3};
use periph::rule_enum;

pub const T_FST: Ps = 14_000;
pub const T_LST: Ps = 210_000;
/// TDPING_SU: 0.75 FS UI (Table 7-16), 62 500 ps (0.75 * 83 333.33 ps, rounded down: the minimum is a limit of the transmitter).
pub const T_DPING_SU: Ps = 62_500;
/// The UI tolerance (ppm) of the pulse widths.
pub const UI_TOL_PPM: u128 = 2_500;

rule_enum! {
    /// An eUSB2 LS / FS L0 rule.
    pub enum L0Rule {
        PingStart => ("EUSB-38", "eUSB2 1.2 4.2.3.1, 4.2.3.2, 3.3.6.1, Figure 4-2, Table 7-16 (TDPING_SU 0.75 FS UI)", "the digital ping of eUSPn starts at or after the first falling edge of the EOP and early enough for eDSPn to sample it 0.75 FS UI before the second rising edge"),
        PingEnd => ("EUSB-39", "eUSB2 1.2 4.2.3.1, 4.2.3.2, Figure 4-2", "the digital ping ends after the second rising edge of the EOP and before its last falling edge"),
        PingPresent => ("EUSB-40", "eUSB2 1.2 4.2.3.1, 4.2.3.2 (\"eUSPn shall transmit a digital ping within the window of EOP\"), Figure 4-3 (no ping needed after its own packet)", "an attached eUSPn answers the EOP of every packet and of every Resume / Reset from eDSPn with a digital ping, and does not need one after its own packet"),
        DisconnectDeclare => ("EUSB-41", "eUSB2 1.2 4.2.3.1 (\"eDSPn shall declare device disconnect upon detecting missing of the digital ping\"), Figure 4-3", "eDSPn declares the device disconnected when the ping is missing, before it sends another packet"),
        EopPulse => ("EUSB-42", "eUSB2 1.2 3.2.1, 3.3.1, 3.3.3, Table 3-1, Figures 3-4 to 3-7", "every pulse on the EOP line of an eUSB2 port in L0 is a crossover glitch of at most TFST (TLST) or a unit interval of the EOP form (1 - 2 UI; the EOResume of an FS link has LS EOP timing, 3.3.6.1); nothing in between and nothing longer"),
        EopFilter => ("EUSB-43", "eUSB2 1.2 3.3.3 (\"timing the SE0 duration for more than TFST or TLST\", glitch filtering as per USB 2.0 on eD+ (FS) / eD- (LS))", "a receiver does not declare an EOP for a pulse of at most TFST (14 ns FS, 210 ns LS) on the EOP line and does not declare it before the pulse has lasted longer"),
        EopDeclare => ("EUSB-44", "eUSB2 1.2 3.3.3 (\"shall declare the EOP reception ... within 3 UIs upon detecting the start of the EOP\", \"ignore any toggling at eD- (FS) within the EOP window\")", "a receiver declares an EOP within 3 UI of the start of a pulse longer than TFST and reports no data bit from the toggling of the data line inside that EOP window"),
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum L0Ev {
    /// the resolved eD+ / eD- levels from `t`
    Pin { t: Ps, dp: bool, dm: bool },
    /// the packet that starts at `t` is sent by the host side (eDSPn / eDSPr), otherwise by the device side
    Tx { t: Ps, host: bool },
    /// a device is attached from `t` (`present`) or gone (a silent disconnect)
    Device { t: Ps, present: bool },
    /// eDSPn declares the device disconnected
    Declared { t: Ps },
    /// the receiver declares an EOP
    EopDeclared { t: Ps },
    /// the receiver reports a data bit (a toggle of the data line)
    RxBit { t: Ps },
}

#[derive(Clone, Copy, Debug)]
pub struct L0Cfg {
    /// LS: data on eD+, EOP on eD-
    pub ls: bool,
    /// native mode: the digital ping is owed (a repeater has no ping)
    pub native: bool,
    /// the pulse widths are judged (every pulse on the EOP line)
    pub judge_pulses: bool,
    /// a receiver under test reports its EOP declarations and data bits (EUSB-43 and EUSB-44)
    pub receiver: bool,
}

impl L0Cfg {
    pub fn fs_native() -> L0Cfg {
        L0Cfg { ls: false, native: true, judge_pulses: true, receiver: false }
    }
}

fn ui_x3(ls: bool) -> u64 {
    if ls { LS_UI_X3 } else { FS_UI_X3 }
}

/// `w` within `lo` .. `hi` UI with the data rate tolerance (integer arithmetic on thirds of a ps and parts per million).
fn in_ui_tol(w: Ps, lo: u64, hi: u64, ls: bool) -> bool {
    let u = u128::from(ui_x3(ls));
    // w * 3 * 1e6 >= lo * u * (1e6 - tol)  and  w * 3 * 1e6 <= hi * u * (1e6 + tol)
    let w3 = u128::from(w) * 3 * 1_000_000;
    w3 >= u128::from(lo) * u * (1_000_000 - UI_TOL_PPM) && w3 <= u128::from(hi) * u * (1_000_000 + UI_TOL_PPM)
}

#[derive(Clone, Copy, Debug, Default)]
struct Grp {
    e: Ps,
    t0: Option<Ps>,
    t1: Option<Ps>,
    t2: Option<Ps>,
    /// the packet it ends is from the host and a ping is owed
    owed: bool,
    /// ping pulse seen: start, end (None while high)
    ping: Option<(Ps, Option<Ps>)>,
}

pub struct L0Checker {
    cfg: L0Cfg,
    v: Vec<Violation<L0Rule>>,
    pin: (bool, bool),
    tx_host: Option<bool>,
    device: bool,
    grp: Option<Grp>,
    /// the EOP-line pulse in progress (start) and the last one that ended (start, end)
    pulse: Option<Ps>,
    last_pulse: Option<(Ps, Ps)>,
    declared_for: Option<Ps>,
    /// a pulse that was longer than the glitch width and has not been declared yet (its start)
    owed_eop: Option<Ps>,
    /// a missing ping is not yet declared (the time of the EOP)
    owed_declare: Option<Ps>,
    rx_bits: Vec<Ps>,
    rx_window: Option<(Ps, Ps)>,
    pub eops: u32,
    pub pings: u32,
    pub declares: u32,
    pub glitches: u32,
    pub eop_declared: u32,
}

impl L0Checker {
    pub fn new(cfg: L0Cfg) -> L0Checker {
        L0Checker {
            cfg,
            v: Vec::new(),
            pin: (false, false),
            tx_host: None,
            device: true,
            grp: None,
            pulse: None,
            last_pulse: None,
            declared_for: None,
            owed_eop: None,
            owed_declare: None,
            rx_bits: Vec::new(),
            rx_window: None,
            eops: 0,
            pings: 0,
            declares: 0,
            glitches: 0,
            eop_declared: 0,
        }
    }

    pub fn violations(&self) -> &[Violation<L0Rule>] {
        &self.v
    }

    pub fn rules(&self) -> Vec<L0Rule> {
        let mut r: Vec<L0Rule> = self.v.iter().map(|x| x.rule).collect();
        r.sort();
        r.dedup();
        r
    }

    fn viol(&mut self, rule: L0Rule, t: Ps, msg: String) {
        if self.v.len() < 1000 {
            self.v.push(Violation { rule, t, msg });
        }
    }

    fn lines(&self, p: (bool, bool)) -> (bool, bool) {
        // (EOP line, data line)
        if self.cfg.ls { (p.1, p.0) } else { p }
    }

    fn ui(&self, n: u64) -> Ps {
        (n * ui_x3(self.cfg.ls)).div_ceil(3)
    }

    fn glitch_max(&self) -> Ps {
        if self.cfg.ls { T_LST } else { T_FST }
    }

    pub fn ev(&mut self, e: &L0Ev) {
        match *e {
            L0Ev::Tx { t, host } => {
                self.settle(t);
                self.close_group(t);
                if host && let Some(at) = self.owed_declare.take() {
                    self.viol(L0Rule::DisconnectDeclare, t, format!("eDSPn sent a packet without declaring the device disconnected (no ping after the EOP at {at} ps)"));
                }
                self.tx_host = Some(host);
            }
            L0Ev::Device { t, present } => {
                self.settle(t);
                self.device = present;
            }
            L0Ev::Declared { t } => {
                self.settle(t);
                self.close_group(t);
                self.declares += 1;
                self.owed_declare = None;
            }
            L0Ev::Pin { t, dp, dm } => self.pin_ev(t, dp, dm),
            L0Ev::EopDeclared { t } => {
                self.settle(t);
                self.eop_declared += 1;
                let (s, ended) = match (self.pulse, self.last_pulse) {
                    (Some(s), _) => (Some(s), None),
                    (None, Some((s, e))) => (Some(s), Some(e)),
                    _ => (None, None),
                };
                match s {
                    None => self.viol(L0Rule::EopFilter, t, "EOP declared with no pulse on the EOP line".to_string()),
                    Some(s) => {
                        let glitch = ended.is_some_and(|e| e - s <= self.glitch_max());
                        if t - s <= self.glitch_max() || glitch {
                            self.viol(L0Rule::EopFilter, t, format!("EOP declared {} ps into a pulse on the EOP line that lasts at most {} ps", t - s, self.glitch_max()));
                        } else if t - s > self.ui(3) {
                            self.viol(L0Rule::EopDeclare, t, format!("EOP declared {} ps after the start of the pulse (3 UI = {} ps)", t - s, self.ui(3)));
                        }
                        self.declared_for = Some(s);
                        if self.owed_eop == Some(s) {
                            self.owed_eop = None;
                        }
                    }
                }
            }
            L0Ev::RxBit { t } => {
                self.settle(t);
                self.rx_bits.push(t);
                if let Some(s) = self.pulse
                    && t > s + self.glitch_max()
                {
                    self.viol(L0Rule::EopDeclare, t, format!("a data bit reported {} ps into an EOP pulse (longer than the glitch width)", t - s));
                } else if let Some((s, e)) = self.rx_window
                    && t >= s
                    && t <= e
                {
                    self.viol(L0Rule::EopDeclare, t, format!("a data bit reported inside the EOP window that started at {s} ps"));
                }
            }
        }
    }

    fn pin_ev(&mut self, t: Ps, dp: bool, dm: bool) {
        self.settle(t);
        let (eop, data) = self.lines((dp, dm));
        let (peop, pdata) = self.lines(self.pin);
        self.pin = (dp, dm);
        if eop && !peop {
            self.pulse = Some(t);
            // the phases of a native EOP are one UI (the EOResume of an FS link: one LS UI)
            let lim = if self.cfg.native { (2 * LS_UI_X3).div_ceil(3) + (2 * LS_UI_X3).div_ceil(3) / 100 } else { self.ui(2) + self.ui(2) / 100 };
            let second = self.grp.as_ref().is_some_and(|g| g.t0.is_some() && g.t1.is_none() && t.saturating_sub(g.t0.unwrap_or(t)) <= lim);
            if second {
                if let Some(g) = self.grp.as_mut() {
                    g.t1 = Some(t);
                }
            } else {
                let owed = self.cfg.native && self.tx_host == Some(true);
                self.finish_group(t);
                self.grp = Some(Grp { e: t, t0: None, t1: None, t2: None, owed, ping: None });
            }
        } else if !eop && peop {
            if let Some(s) = self.pulse.take() {
                let w = t - s;
                self.last_pulse = Some((s, t));
                if self.cfg.judge_pulses && w > self.glitch_max() && !in_ui_tol(w, 1, 2, self.cfg.ls) && !(!self.cfg.ls && in_ui_tol(w, 1, 2, true)) {
                    self.viol(L0Rule::EopPulse, s, format!("pulse of {w} ps on the EOP line (at most {} ps or 1 - 2 UI)", self.glitch_max()));
                }
                if w <= self.glitch_max() {
                    self.glitches += 1;
                } else {
                    self.eops += 1;
                    let win = s + self.ui(3);
                    let early: Vec<Ps> = self.rx_bits.iter().copied().filter(|b| *b >= s && *b <= win).collect();
                    for b in early {
                        self.viol(L0Rule::EopDeclare, b, format!("a data bit reported inside the EOP window that started at {s} ps"));
                    }
                    self.rx_window = Some((s, win));
                    if self.cfg.receiver && self.declared_for != Some(s) {
                        self.owed_eop = Some(s);
                    }
                }
            }
            if let Some(g) = &mut self.grp {
                if g.t0.is_none() {
                    g.t0 = Some(t);
                } else if g.t1.is_some() && g.t2.is_none() {
                    g.t2 = Some(t);
                }
            }
        }
        if data && !pdata {
            let win = self.ui(2);
            if let Some(g) = &mut self.grp
                && g.ping.is_none()
                && t >= g.e
                && g.t2.is_none_or(|t2| t <= t2 + win)
            {
                g.ping = Some((t, None));
            }
        } else if !data
            && pdata
            && let Some(g) = &mut self.grp
            && let Some((s, None)) = g.ping
        {
            g.ping = Some((s, Some(t)));
        }
        if self.rx_bits.len() > 4096 {
            self.rx_bits.drain(..2048);
        }
    }

    /// Judge what the time `t` settles: a group whose window is over, an EOP declaration that did not come.
    fn settle(&mut self, t: Ps) {
        if let Some(s) = self.owed_eop
            && t > s + self.ui(3)
        {
            self.owed_eop = None;
            self.viol(L0Rule::EopDeclare, s + self.ui(3), format!("no EOP declared within 3 UI of the pulse that started at {s} ps"));
        }
        if let Some(g) = self.grp
            && let Some(t2) = g.t2
            && t > t2 + self.ui(4)
        {
            self.finish_group(t);
        }
    }

    /// A group whose last falling edge is behind us is final (a ping after it is judged as the end of the group's window).
    fn close_group(&mut self, t: Ps) {
        if self.grp.is_some_and(|g| g.t2.is_some_and(|t2| t > t2)) {
            self.finish_group(t);
        }
    }

    fn finish_group(&mut self, now: Ps) {
        let Some(g) = self.grp.take() else { return };
        // a group that never reached its last falling edge is a single-pulse (repeater) EOP: no ping judged
        let (Some(t0), Some(t1), Some(t2)) = (g.t0, g.t1, g.t2) else { return };
        if !g.owed {
            return;
        }
        match g.ping {
            None => {
                if self.device {
                    self.viol(L0Rule::PingPresent, t2, format!("no digital ping within the EOP that started at {} ps", g.e));
                } else {
                    self.owed_declare = Some(g.e);
                }
            }
            Some((s, e)) => {
                self.pings += 1;
                if s < t0 {
                    self.viol(L0Rule::PingStart, s, format!("digital ping starts {} ps before the first falling edge of the EOP", t0 - s));
                } else if s + T_DPING_SU > t1 {
                    self.viol(L0Rule::PingStart, s, format!("digital ping starts {} ps before the second rising edge (TDPING_SU {} ps)", t1 - s, T_DPING_SU));
                }
                match e {
                    Some(e) if e > t1 && e <= t2 => {}
                    Some(e) => self.viol(L0Rule::PingEnd, e, format!("digital ping ends at {e} ps, the EOP's second rising edge is at {t1} ps and its last falling edge at {t2} ps")),
                    None => self.viol(L0Rule::PingEnd, now, format!("digital ping still high after the last falling edge of the EOP ({t2} ps)")),
                }
            }
        }
    }

    /// The end of the run: open windows are judged.
    pub fn finish(&mut self, t: Ps) {
        self.settle(t.saturating_add(self.ui(8)));
        self.finish_group(t);
        if let Some(at) = self.owed_declare.take() {
            self.viol(L0Rule::DisconnectDeclare, t, format!("the device was never declared disconnected (no ping after the EOP at {at} ps)"));
        }
    }
}
