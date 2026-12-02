// SPDX-License-Identifier: GPL-3.0-or-later
//! The PIPE protocol checker: every rule of `docs/ref/pipe/rules.md` marked `checked`, named by its stable ID and cited to Rev 7.1.
//! One [`Checker`] watches one lane (every lane has its own message bus); the one rule that compares lanes with each other (PIPE-LNK-01)
//! is the [`LinkChecker`]'s. Feed a [`Checker`], every PCLK, the MAC's signals of the cycle and
//! the PHY's signals visible in the same cycle (the PHY's registered outputs of the previous edge).

use crate::mbus::{self, Dec, Msg};
use crate::pipe::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    Mac,
    Phy,
    Both,
}

pub struct RuleInfo {
    pub id: &'static str,
    pub side: Side,
    pub cite: &'static str,
    pub text: &'static str,
}

macro_rules! rules {
    ($(($id:expr, $side:ident, $cite:expr, $text:expr)),* $(,)?) => {
        pub const RULES: &[RuleInfo] = &[$(RuleInfo { id: $id, side: Side::$side, cite: $cite, text: $text }),*];
    };
}

rules![
    ("PIPE-RST-01", Mac, "Rev 7.1 8.2 p.116", "reset values: TxDetectRx=0, TxElecIdle=1, TxCompliance=0, P1, 2.5 GT/s"),
    ("PIPE-RST-02", Mac, "8.2 p.116, Table 6-8", "no operation after Reset# deasserts until PhyStatus deasserts"),
    ("PIPE-STA-01", Phy, "8.3.1 p.116, 8.4.1 p.126, 8.7 p.130", "PhyStatus completion is a single-PCLK pulse"),
    ("PIPE-STA-02", Phy, "Table 6-8 p.64", "PhyStatus only as the completion of a request"),
    ("PIPE-STA-03", Phy, "Table 6-8 p.64, 8.22 Table 8-4", "every request completes within the advertised latency"),
    ("PIPE-PWR-01", Mac, "8.3.1 p.118", "legal PowerDown transitions"),
    ("PIPE-PWR-02", Mac, "8.3.1 p.117", "no new request while one waits for PhyStatus"),
    ("PIPE-PWR-03", Mac, "8.23 Table 8-5 p.153", "TxElecIdle asserted in P0s/P1"),
    ("PIPE-PWR-04", Mac, "8.23 p.152", "TxCompliance only in P0"),
    ("PIPE-RATE-01", Mac, "8.4.1 p.126", "rate/width change only in P0/P1 with TxElecIdle=1 (and RxStandby=1 in P0)"),
    ("PIPE-RATE-02", Mac, "Table 6-5 sheets 9, 11", "defined Rate/Width encodings the PHY supports"),
    ("PIPE-RATE-03", Mac, "8.4.1 p.126", "TxElecIdle/RxStandby held until the rate change's PhyStatus"),
    ("PIPE-DET-01", Mac, "8.7 p.130, Table 8-5 p.153", "receiver detect only in P1/P2 with TxElecIdle=1"),
    ("PIPE-DET-02", Mac, "8.7 p.130", "TxDetectRx held until PhyStatus"),
    ("PIPE-DET-03", Phy, "8.7 Fig 8-19 p.131", "receiver detect result RxStatus 011 or 000"),
    ("PIPE-POL-01", Mac, "Base 4.2.6.2.2 (1.0), 4.2.6.2.1 (2.0 to 5.0), 4.2.7.2.1 (6.0)", "Polling.Active (TS1 with PAD Link and Lane numbers at 2.5 GT/s) is left (the first TS2 is sent) within the Base timeout of the checked revision: 24 ms from Base 2.0, none at 1.0"),
    ("PIPE-DET-04", Mac, "Base 4.2.7.1.1 (6.0), 4.2.6.1.1 (1.0 to 5.0)", "Detect.Quiet is left (TxDetectRx asserted) within the revision's timeout: 12 ms, 64 ms at Base 1.0"),
    ("PIPE-EI-01", Mac, "Table 6-5 sheet 2 p.50, 8.19 p.143", "TxDataValid=1 when TxElecIdle changes"),
    ("PIPE-DV-01", Mac, "Table 3-1 p.28, 8.27 p.156", "TxDataValid cadence 1 in N"),
    ("PIPE-DV-02", Phy, "Table 6-20 p.73", "no RxDataValid while RxValid=0"),
    ("PIPE-DV-03", Phy, "Table 3-1 p.28, Table 6-20 p.73", "RxDataValid cadence 1 in N"),
    ("PIPE-RX-01", Phy, "8.14 p.135", "RxStatus SKP add/remove are single-cycle"),
    ("PIPE-RX-02", Phy, "Table 6-8 p.64", "no RxValid during RxElecIdle"),
    ("PIPE-RX-03", Phy, "Table 6-6 p.63", "RxStandbyStatus follows RxStandby"),
    ("PIPE-MB-01", Both, "6.1.4.1 Table 6-10, 6.1.4.2 pp.66-68", "idle zero, defined commands"),
    ("PIPE-MB-02", Both, "8.29.1 p.158", "no write before the write_ack of a write_committed"),
    ("PIPE-MB-03", Both, "8.29.1 p.158", "reads and writes are not mixed"),
    ("PIPE-MB-04", Both, "8.29.1 p.158", "one read outstanding per direction"),
    ("PIPE-MB-05", Both, "6.1.4.1 p.67", "at most 4 write_uncommitted before a write_committed"),
    ("PIPE-MB-06", Both, "8.29.1 p.158", "bus idle during reset and until PhyStatus deasserts"),
    ("PIPE-MB-07", Phy, "8.29.1 p.158, Table 6-10", "write_ack / read completion within the bound"),
    ("PIPE-MB-08", Both, "Table 6-10 p.67", "write_ack / read completion only in answer to a request"),
    ("PIPE-EB-02", Phy, "8.14 p.135", "RxStatus SKP added / removed rides on the word that carries COM of the SKP ordered set"),
    ("PIPE-EB-03", Phy, "8.15.1, 8.15.3 pp.137-139", "decode error (100) and underflow (110) words carry an EDB symbol"),
    ("PIPE-EB-04", Phy, "8.15 p.137", "RxStatus 001, 010, 100..111 only with RxValid"),
    ("PIPE-LPB-01", Phy, "8.16 p.140", "in loopback the PHY keeps presenting received data (RxValid follows an active line)"),
    ("PIPE-LPB-02", Mac, "8.16 p.141, 8.23 Table 8-5 p.153", "loopback is left by deasserting TxDetectRx/Loopback with or before asserting TxElecIdle"),
    ("PIPE-BCN-01", Mac, "8.8 p.131", "the MAC asserts TxElecIdle (ends the beacon) before leaving P2"),
    ("PIPE-BCN-02", Phy, "8.11 p.133, 8.3.1 p.117", "in P2 a deasserted RxElecIdle is a beacon, not data: RxValid stays low"),
    ("PIPE-ASY-01", Phy, "8.3.1 p.117, Table 6-7 AsyncPowerChangeAck p.63", "PhyStatus of a change between states without PCLK stays up until AsyncPowerChangeAck and falls within 4 PCLK of it"),
    ("PIPE-ASY-02", Mac, "8.3.1 p.117, Table 6-7 AsyncPowerChangeAck p.63", "AsyncPowerChangeAck follows PhyStatus of such a change (within the bound) and drops once PhyStatus is low"),
    ("PIPE-LNK-01", Mac, "Rev 7.1 10 Table 10-1, p.188", "Rate, Width, PCLK Rate, TxDataValid and TxDetectRx/Loopback are driven alike on every lane"),
];

/// The data rate (0.1 GT/s) of a Rate encoding: 2.5, 5.0, 8.0, 16.0, 32.0, 64.0 GT/s (0 for an undefined encoding).
pub fn rate_x10(rate: u8) -> u32 {
    match rate {
        0 => 25,
        1 => 50,
        2 => 80,
        3 => 160,
        4 => 320,
        5 => 640,
        _ => 0,
    }
}

pub fn rule_index(id: &str) -> usize {
    RULES.iter().position(|r| r.id == id).unwrap_or_else(|| panic!("unknown PIPE rule {id}"))
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Violation {
    pub rule: &'static str,
    pub cycle: u64,
    pub lane: usize,
    pub msg: String,
}

impl std::fmt::Display for Violation {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let r = &RULES[rule_index(self.rule)];
        write!(f, "PIPE VIOLATION {} lane {} cycle {}: {} [{}; {}]", self.rule, self.lane, self.cycle, self.msg, r.text, r.cite)
    }
}

#[derive(Clone, Debug)]
pub struct CheckCfg {
    pub pclk_mhz: u32,
    /// Highest Rate encoding the PHY supports.
    pub max_rate: u8,
    /// PIPE-STA-03: PCLKs a request may take.
    pub status_bound: u64,
    /// PIPE-MB-07: PCLKs a write_ack / read completion may take.
    pub mb_bound: u64,
    pub lane: usize,
    /// The PHY has PCLK-less PHY-specific power states with the AsyncPowerChangeAck handshake (PhyCfg::async_power).
    pub async_power: bool,
    /// The PHY requires dynamic preset coefficient updates (PIPE 7.1.16): after Reset# it writes LocalFS / LF before PhyStatus deasserts and the MAC
    /// acknowledges (8.29.1: the one exception to the idle bus), and it writes them again before the PhyStatus pulse of a rate change (8.29.2).
    pub dynamic_presets: bool,
    /// The Base Specification revision whose limits apply (default 6.0): the Rate encodings it defines (PIPE-RATE-02) and the Detect.Quiet
    /// timeout (PIPE-DET-04: 12 ms, 64 ms at 1.0). PIPE rules themselves do not change with the revision (`pcie-rev`: kind pipe).
    pub rev: pcievhost::specrev::SpecRev,
}

impl CheckCfg {
    pub fn new(pclk_mhz: u32, max_rate: u8, lane: usize) -> Self {
        CheckCfg { pclk_mhz, max_rate, status_bound: 1024, mb_bound: 256, lane, async_power: false, dynamic_presets: false, rev: pcievhost::specrev::SpecRev::V6_0 }
    }

    pub fn with_spec_rev(mut self, rev: pcievhost::specrev::SpecRev) -> Self {
        self.rev = rev;
        self
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Pend {
    Power,
    Rate,
    Detect,
}

/// Message-bus monitor of one direction (`init` = the side that sends this direction's bytes).
#[derive(Default, Clone)]
struct Mon {
    dec: mbus::Decoder,
    wc_out: Option<u64>,
    rd_out: Option<u64>,
    uncommitted: u32,
}

pub struct Checker {
    cfg: CheckCfg,
    pub violations: Vec<Violation>,
    cycle: u64,
    latched: Vec<bool>,
    prev_m: Option<MacSigs>,
    prev_p: PhySigs,
    in_reset: bool,
    await_reset: Option<u64>,
    pend: Option<(Pend, u64)>,
    ps_run: u32,
    last_valid: Option<u64>,
    last_rxdv: Option<u64>,
    rx_valid_run: u32,
    standby_run: u32,
    prev_status: u8,
    prev_word: (u32, u8),
    lb_run: u32,
    rxv_low_run: u32,
    pend_async: bool,
    async_open: Option<u64>,
    ack_seen: Option<u64>,
    ack_idle: u32,
    m2p: Mon,
    p2m: Mon,
    /// Detect.Quiet entered at this PCLK (after Reset#, or after a receiver detect that found nothing), not yet left by TxDetectRx.
    quiet_since: Option<u64>,
    /// Polling.Active entered at this PCLK (the first TS1 with PAD Link and Lane numbers at 2.5 GT/s in P0), not yet left by a TS2.
    pol_since: Option<u64>,
    /// Polling.Active was left (a TS2 or a TS1 with Link / Lane numbers followed): not entered again until the lanes go idle, change power state or rate.
    pol_done: bool,
    /// Symbols since the last COM of the transmitted stream (8b/10b), with the first bytes of the Ordered Set: the Polling.Active parser.
    ts_pos: u32,
    ts_hdr: [u8; 3],
    /// Count of PhyStatus pulses seen and requests made, for statistics.
    pub completions: u64,
}

impl Checker {
    /// The Polling.Active observer (PIPE-POL-01): parse the transmitted 8b/10b symbols for TS1 / TS2 with PAD Link and Lane numbers.
    fn poll_active(&mut self, m: &MacSigs) {
        const COM: u8 = 0xBC;
        const PAD: u8 = 0xF7;
        if m.tx_elec_idle || m.power_down != pd::P0 || m.rate != 0 || m.tx_compliance {
            self.pol_since = None;
            self.pol_done = false;
            self.ts_pos = u32::MAX;
            return;
        }
        if m.tx_data_valid {
            let n = 1usize << m.width.min(2);
            for i in 0..n {
                let b = (m.tx_data >> (8 * i)) as u8;
                let k = m.tx_data_k >> i & 1 != 0;
                if k && b == COM {
                    self.ts_pos = 0;
                    continue;
                }
                if self.ts_pos == u32::MAX {
                    continue;
                }
                self.ts_pos += 1;
                match self.ts_pos {
                    1 | 2 => self.ts_hdr[self.ts_pos as usize - 1] = if k { b } else { 0 },
                    6 => {
                        // symbol 6 is the first identifier symbol: D10.2 (4Ah) TS1, D5.2 (45h) TS2
                        let pad = self.ts_hdr[0] == PAD && self.ts_hdr[1] == PAD;
                        if pad && !k && b == 0x4A {
                            if self.pol_since.is_none() && !self.pol_done {
                                self.pol_since = Some(self.cycle);
                            }
                        } else if !k && (b == 0x4A || b == 0x45) {
                            // a TS2, or a TS1 with Link / Lane numbers: the Link has moved on (Polling.Configuration, Configuration, ...): the Upstream
                            // Port's PAD TS1 of Configuration.Linkwidth.Start is not Polling.Active
                            self.pol_since = None;
                            self.pol_done = true;
                        }
                    }
                    16.. => self.ts_pos = u32::MAX,
                    _ => {}
                }
            }
        }
        if let (Some(t0), Some(limit_ms)) = (self.pol_since, self.cfg.rev.polling_active_ms()) {
            let dwell_ns = (self.cycle - t0) * 1000 / u64::from(self.cfg.pclk_mhz.max(1));
            if dwell_ns > limit_ms * 1_000_000 {
                self.pol_since = None;
                self.event("PIPE-POL-01", format!("Polling.Active lasted {} us, the limit of Base {} is {} ms", dwell_ns / 1000, self.cfg.rev.label(), limit_ms));
            }
        }
    }

    pub fn new(cfg: CheckCfg) -> Self {
        Checker {
            cfg,
            violations: Vec::new(),
            cycle: 0,
            latched: vec![false; RULES.len()],
            prev_m: None,
            prev_p: PhySigs::default(),
            in_reset: true,
            await_reset: None,
            pend: None,
            ps_run: 0,
            last_valid: None,
            last_rxdv: None,
            rx_valid_run: 0,
            standby_run: 0,
            prev_status: 0,
            prev_word: (0, 0),
            lb_run: 0,
            rxv_low_run: 0,
            pend_async: false,
            async_open: None,
            ack_seen: None,
            ack_idle: 0,
            m2p: Mon::default(),
            p2m: Mon::default(),
            quiet_since: None,
            pol_since: None,
            pol_done: false,
            ts_pos: u32::MAX,
            ts_hdr: [0; 3],
            completions: 0,
        }
    }

    /// Report `rule` when `cond` becomes true (once per episode).
    fn check(&mut self, rule: &'static str, cond: bool, msg: impl FnOnce() -> String) {
        let i = rule_index(rule);
        if cond && !self.latched[i] {
            self.latched[i] = true;
            self.violations.push(Violation { rule, cycle: self.cycle, lane: self.cfg.lane, msg: msg() });
        } else if !cond {
            self.latched[i] = false;
        }
    }

    /// Report `rule` unconditionally (an event, not a level).
    fn event(&mut self, rule: &'static str, msg: String) {
        self.violations.push(Violation { rule, cycle: self.cycle, lane: self.cfg.lane, msg });
    }

    fn n(&self, m: &MacSigs) -> Option<u32> {
        strobe_n(self.cfg.pclk_mhz, m.width, m.rate)
    }

    /// One PCLK. `m`: the MAC's signals this cycle; `p`: the PHY's signals visible this cycle.
    pub fn step(&mut self, m: &MacSigs, p: &PhySigs) {
        self.cycle += 1;
        let pm = self.prev_m.unwrap_or(*m);
        let mut pend_done = false;

        // ---- reset
        if !m.reset_n {
            self.in_reset = true;
            self.await_reset = None;
            self.pend = None;
            self.last_valid = None;
            self.last_rxdv = None;
            self.m2p = Mon::default();
            self.p2m = Mon::default();
            let bad = m.tx_detect_rx || !m.tx_elec_idle || m.tx_compliance || m.power_down != pd::P1 || m.rate != 0;
            self.check("PIPE-RST-01", bad, || {
                format!(
                    "during Reset#: TxDetectRx={} TxElecIdle={} TxCompliance={} PowerDown={} Rate={}",
                    m.tx_detect_rx as u8, m.tx_elec_idle as u8, m.tx_compliance as u8, m.power_down, m.rate
                )
            });
        } else {
            self.check("PIPE-RST-01", false, String::new);
            if self.in_reset {
                self.in_reset = false;
                self.await_reset = Some(self.cycle);
            }
        }

        // ---- the wait for PhyStatus after reset
        let was_waiting = self.await_reset.is_some();
        if let Some(t0) = self.await_reset {
            let operating = m.tx_detect_rx || !m.tx_elec_idle || m.power_down != pd::P1 || m.rate != 0;
            self.check("PIPE-RST-02", operating && p.phy_status, || "operation requested while PhyStatus is still asserted after Reset#".into());
            if !p.phy_status {
                self.await_reset = None;
            } else if self.cycle - t0 > self.cfg.status_bound {
                self.event("PIPE-STA-03", format!("PhyStatus still asserted {} PCLK after Reset# deasserted", self.cycle - t0));
                self.await_reset = None;
            }
        }
        let quiet_phase = self.in_reset || self.await_reset.is_some();
        if self.in_reset {
            self.quiet_since = None;
        } else if was_waiting && self.await_reset.is_none() {
            self.quiet_since = Some(self.cycle);
        }

        // ---- PhyStatus pulse shape
        if p.phy_status {
            self.ps_run += 1;
        } else {
            self.ps_run = 0;
        }
        self.check(
            "PIPE-STA-01",
            self.ps_run >= 2 && !quiet_phase && !self.in_reset_edge() && self.async_open.is_none(),
            || "PhyStatus held for more than one PCLK".into(),
        );

        // ---- requests
        if !quiet_phase {
            let pwr_changed = m.power_down != pm.power_down;
            let rate_changed = (m.rate, m.width) != (pm.rate, pm.width);
            let det_rise = m.tx_detect_rx && !pm.tx_detect_rx;
            if pwr_changed {
                if self.pend.is_some() {
                    self.event("PIPE-PWR-02", format!("PowerDown {} -> {} while a request waits for PhyStatus", pm.power_down, m.power_down));
                }
                let (o, n) = (pm.power_down, m.power_down);
                let pclkless = |x: u8| x == pd::P2 || x > 3;
                self.pend_async = self.cfg.async_power && pclkless(o) && pclkless(n);
                if o == pd::P2 && !m.tx_elec_idle {
                    self.event("PIPE-BCN-01", "PowerDown left P2 while TxElecIdle is deasserted (a beacon is still being transmitted)".into());
                }
                let legal = (o == pd::P0 && matches!(n, pd::P0S | pd::P1 | pd::P2)) || (n == pd::P0 && matches!(o, pd::P0S | pd::P1 | pd::P2)) || o > 3 || n > 3;
                if !legal {
                    self.event("PIPE-PWR-01", format!("illegal PowerDown transition {o} -> {n}"));
                }
                self.pend = Some((Pend::Power, self.cycle));
            }
            if rate_changed {
                let defined = rate_width_defined(m.rate, m.width) && m.rate <= self.cfg.max_rate && (self.cfg.rev == pcievhost::specrev::SpecRev::V6_0 || self.cfg.rev.rate_defined(rate_x10(m.rate)));
                if !defined {
                    self.event("PIPE-RATE-02", format!("Rate {} / Width {} not supported", m.rate, m.width));
                }
                if self.pend.is_some() && !pwr_changed {
                    self.event("PIPE-PWR-02", "Rate/Width changed while a request waits for PhyStatus".into());
                }
                let okp = pm.power_down == pd::P0 || pm.power_down == pd::P1;
                let ok_state = okp && m.tx_elec_idle && (pm.power_down != pd::P0 || m.rx_standby);
                if !ok_state {
                    self.event(
                        "PIPE-RATE-01",
                        format!("rate change in power state {} with TxElecIdle={} RxStandby={}", pm.power_down, m.tx_elec_idle as u8, m.rx_standby as u8),
                    );
                }
                self.pend = Some((Pend::Rate, self.cycle));
                self.last_valid = None;
            }
            if det_rise {
                let legal_detect = (m.power_down == pd::P1 || m.power_down == pd::P2) && m.tx_elec_idle;
                let loopback = m.power_down == pd::P0 && !m.tx_elec_idle;
                // P2 with TxElecIdle deasserted is a beacon: TxDetectRx/Loopback is a don't care there (Table 8-5)
                let beacon = m.power_down == pd::P2 && !m.tx_elec_idle;
                if !legal_detect && !loopback && !beacon {
                    self.event("PIPE-DET-01", format!("TxDetectRx in power state {} with TxElecIdle={}", m.power_down, m.tx_elec_idle as u8));
                }
                if legal_detect {
                    self.quiet_since = None;
                    if self.pend.is_some() {
                        self.event("PIPE-PWR-02", "TxDetectRx asserted while a request waits for PhyStatus".into());
                    }
                    self.pend = Some((Pend::Detect, self.cycle));
                }
            }
            // held-until-PhyStatus rules
            if let Some((kind, _)) = self.pend {
                if kind == Pend::Detect && !m.tx_detect_rx && pm.tx_detect_rx && !p.phy_status {
                    self.event("PIPE-DET-02", "TxDetectRx dropped before PhyStatus".into());
                }
                if kind == Pend::Rate && ((pm.tx_elec_idle && !m.tx_elec_idle) || (pm.rx_standby && !m.rx_standby)) && !p.phy_status {
                    self.event("PIPE-RATE-03", "TxElecIdle/RxStandby deasserted before the rate change's PhyStatus".into());
                }
            }
        }

        // ---- completions
        if p.phy_status && !self.prev_p.phy_status && !quiet_phase {
            self.completions += 1;
            match self.pend.take() {
                None => self.event("PIPE-STA-02", "PhyStatus pulse with no request outstanding".into()),
                Some((kind, _)) => {
                    pend_done = true;
                    if kind == Pend::Power && std::mem::take(&mut self.pend_async) {
                        self.async_open = Some(self.cycle);
                        self.ack_seen = None;
                    }
                    if kind == Pend::Detect {
                        let ok = p.rx_status == rxs::OK || p.rx_status == rxs::DETECTED;
                        self.check("PIPE-DET-03", !ok, || format!("receiver detect completed with RxStatus {:03b}", p.rx_status));
                        // nothing detected: back to Detect.Quiet; a receiver: on to Polling
                        self.quiet_since = if p.rx_status == rxs::OK { Some(self.cycle) } else { None };
                    }
                    self.last_valid = None;
                    self.last_rxdv = None;
                }
            }
        }
        if let Some((kind, t0)) = self.pend {
            if self.cycle - t0 > self.cfg.status_bound {
                self.event("PIPE-STA-03", format!("{kind:?} request not completed after {} PCLK", self.cycle - t0));
                self.pend = None;
            }
        }
        let _ = pend_done;

        // ---- Detect.Quiet is left within its timeout (Base 4.2.6.1.1: "Next state is Detect.Active after a 12 ms timeout"; 64 ms in 1.0)
        if !quiet_phase && m.power_down == pd::P0 {
            self.quiet_since = None;
        }
        if let Some(t0) = self.quiet_since {
            let dwell_ns = (self.cycle - t0) * 1000 / u64::from(self.cfg.pclk_mhz.max(1));
            if dwell_ns > self.cfg.rev.detect_quiet_ms() * 1_000_000 {
                self.quiet_since = None;
                self.event("PIPE-DET-04", format!("Detect.Quiet lasted {} us, the limit of Base {} is {} ms", dwell_ns / 1000, self.cfg.rev.label(), self.cfg.rev.detect_quiet_ms()));
            }
        }

        // ---- Polling.Active is left within its timeout (Base 4.2.6.2.2: "Otherwise, after a 24 ms timeout the next state is ..." from 2.0; 1.0 has none).
        // Polling.Active is the stretch of TS1 with PAD Link and Lane numbers (symbols 1 and 2 of the Ordered Set are K23.7) at 2.5 GT/s in P0 that
        // ends with the first TS2 of that kind (Polling.Configuration), electrical idle, another power state or another rate.
        self.poll_active(m);

        // ---- power state / electrical idle legality (level rules)
        if !self.in_reset {
            self.check(
                "PIPE-PWR-03",
                !m.tx_elec_idle && (m.power_down == pd::P0S || m.power_down == pd::P1),
                || format!("TxElecIdle=0 in power state {}", m.power_down),
            );
            self.check("PIPE-PWR-04", m.tx_compliance && m.power_down != pd::P0, || format!("TxCompliance in power state {}", m.power_down));
            self.check("PIPE-EI-01", m.tx_elec_idle != pm.tx_elec_idle && !m.tx_data_valid, || "TxElecIdle changed while TxDataValid=0".into());
        }

        // ---- loopback, beacon, asynchronous power change
        if !quiet_phase {
            let lb = m.power_down == pd::P0 && m.tx_detect_rx && !m.tx_elec_idle && !m.rx_standby && self.pend.is_none();
            self.lb_run = if lb { self.lb_run + 1 } else { 0 };
            self.rxv_low_run = if !p.rx_valid && !p.rx_elec_idle { self.rxv_low_run + 1 } else { 0 };
            self.check("PIPE-LPB-01", self.lb_run > 64 && self.rxv_low_run >= 16, || "RxValid low for 16 PCLK in loopback while the line is active".into());
            self.check(
                "PIPE-LPB-02",
                m.power_down == pd::P0 && pm.tx_detect_rx && m.tx_detect_rx && m.tx_elec_idle && !pm.tx_elec_idle,
                || "TxElecIdle asserted while TxDetectRx/Loopback is still asserted in P0".into(),
            );
            self.check(
                "PIPE-BCN-02",
                (m.power_down == pd::P2 || m.power_down > 3) && pm.power_down == m.power_down && self.pend.is_none() && p.rx_valid,
                || "RxValid asserted in P2".into(),
            );
            if let Some(t0) = self.async_open {
                if m.async_power_change_ack && self.ack_seen.is_none() {
                    self.ack_seen = Some(self.cycle);
                }
                match self.ack_seen {
                    Some(t) if self.cycle - t > 4 && p.phy_status => {
                        self.event("PIPE-ASY-01", format!("PhyStatus still asserted {} PCLK after AsyncPowerChangeAck", self.cycle - t));
                        self.async_open = None;
                    }
                    None if !p.phy_status => {
                        self.event("PIPE-ASY-01", "PhyStatus fell before the MAC's AsyncPowerChangeAck".into());
                        self.async_open = None;
                    }
                    _ if !p.phy_status => self.async_open = None,
                    None if self.cycle - t0 > self.cfg.status_bound => {
                        self.event("PIPE-ASY-02", format!("no AsyncPowerChangeAck {} PCLK after PhyStatus", self.cycle - t0));
                        self.async_open = None;
                    }
                    _ => {}
                }
            }
            if m.async_power_change_ack && !(p.phy_status && self.async_open.is_some()) {
                self.ack_idle += 1;
            } else if !m.async_power_change_ack {
                self.ack_idle = 0;
            }
            self.check("PIPE-ASY-02", self.ack_idle > 2, || "AsyncPowerChangeAck asserted without PhyStatus of an asynchronous power change".into());
        }

        // ---- TxDataValid cadence
        let in_rate_change = matches!(self.pend, Some((Pend::Rate, _)));
        // at 8.0 GT/s and above the cadence has the block gap of section 8.27 (one strobe low after every 16 blocks): `PIPE-BLK-01`
        // (`blockmac::GapChecker`) checks it there
        if !quiet_phase && !in_rate_change && m.rate < 2 {
            if let Some(n) = self.n(m) {
                if n == 1 {
                    self.check("PIPE-DV-01", !m.tx_data_valid, || "TxDataValid low in a mode that needs it constantly high".into());
                } else if m.tx_data_valid {
                    if let Some(l) = self.last_valid {
                        let gap = self.cycle - l;
                        self.check("PIPE-DV-01", gap != u64::from(n), || format!("TxDataValid spaced {gap} PCLK, expected {n}"));
                    }
                    self.last_valid = Some(self.cycle);
                } else if let Some(l) = self.last_valid {
                    let gap = self.cycle - l;
                    if gap > u64::from(n) {
                        self.event("PIPE-DV-01", format!("TxDataValid missing for {gap} PCLK, expected every {n}"));
                        self.last_valid = Some(self.cycle - 1);
                    }
                }
            }
        }

        // ---- receive side
        if !quiet_phase {
            if p.rx_valid {
                self.rx_valid_run += 1;
            } else {
                self.rx_valid_run = 0;
                self.last_rxdv = None;
            }
            self.check("PIPE-RX-02", p.rx_valid && p.rx_elec_idle, || "RxValid asserted during RxElecIdle".into());
            if let (false, Some(n)) = (in_rate_change, self.n(m)) {
                self.check("PIPE-DV-02", n > 1 && p.rx_data_valid && !p.rx_valid, || "RxDataValid asserted while RxValid=0".into());
                if n == 1 {
                    let active = m.power_down == pd::P0 && !m.rx_standby && self.pend.is_none();
                    self.check("PIPE-DV-03", active && self.cycle > 4 && !p.rx_data_valid && self.settled(m), || "RxDataValid not constantly high".into());
                } else if p.rx_data_valid && p.rx_valid {
                    if let Some(l) = self.last_rxdv {
                        let gap = self.cycle - l;
                        self.check("PIPE-DV-03", gap != u64::from(n), || format!("RxDataValid spaced {gap} PCLK, expected {n}"));
                    }
                    self.last_rxdv = Some(self.cycle);
                }
            }
            self.check(
                "PIPE-RX-01",
                // a held value is the same status with the same word still on RxData (at N = 1 every PCLK is a new word, and two ordered
                // sets back to back are two statuses: the check cannot tell identical consecutive words from a held one and passes them)
                (p.rx_status == rxs::SKP_ADDED || p.rx_status == rxs::SKP_REMOVED) && self.prev_status == p.rx_status && self.prev_word == (p.rx_data, p.rx_data_k),
                || format!("RxStatus {} held for more than one PCLK", p.rx_status),
            );
            let wb = width_bytes(m.width).unwrap_or(1) as usize;
            let has = |b: u8| (0..wb).any(|i| (p.rx_data >> (8 * i)) as u8 == b && p.rx_data_k >> i & 1 != 0);
            let skp_status = p.rx_status == rxs::SKP_ADDED || p.rx_status == rxs::SKP_REMOVED;
            self.check("PIPE-EB-02", skp_status && p.rx_valid && !has(crate::enc::k::COM), || "SKP added / removed status on a word without COM".into());
            self.check(
                "PIPE-EB-03",
                (p.rx_status == rxs::DECODE_ERR || p.rx_status == rxs::EB_UNDERFLOW) && p.rx_valid && !has(crate::enc::k::EDB),
                || format!("RxStatus {:03b} without an EDB in the data", p.rx_status),
            );
            self.check(
                "PIPE-EB-04",
                !p.rx_valid && !p.phy_status && !m.tx_detect_rx && !matches!(p.rx_status, rxs::OK | rxs::DETECTED),
                || format!("RxStatus {:03b} while RxValid is low", p.rx_status),
            );
            self.prev_status = p.rx_status;
            self.prev_word = (p.rx_data, p.rx_data_k);
            if m.rx_standby == pm.rx_standby {
                self.standby_run += 1;
            } else {
                self.standby_run = 0;
            }
            self.check(
                "PIPE-RX-03",
                self.standby_run >= 8 && p.rx_standby_status != m.rx_standby && (m.power_down == pd::P0 || m.power_down == pd::P0S),
                || "RxStandbyStatus does not follow RxStandby".into(),
            );
        }

        // ---- message bus (every lane has its own, Table 10-1)
        self.mbus(m, p, quiet_phase);

        self.prev_m = Some(*m);
        self.prev_p = *p;
    }

    fn in_reset_edge(&self) -> bool {
        false
    }

    /// The receive path has had time to settle after the last request (RxDataValid is defined once a word has been delivered).
    fn settled(&self, _m: &MacSigs) -> bool {
        self.rx_valid_run > 4
    }

    fn mbus(&mut self, m: &MacSigs, p: &PhySigs, quiet: bool) {
        let cyc = self.cycle;
        // bus activity during reset / until PhyStatus deasserts
        let exempt = quiet && !self.in_reset && self.cfg.dynamic_presets;
        self.check("PIPE-MB-06", quiet && !exempt && (m.m2p != 0 || p.p2m != 0), || "message bus active during reset / before PhyStatus deasserted".into());
        if quiet && !exempt {
            self.m2p = Mon::default();
            self.p2m = Mon::default();
            return;
        }
        for dir in 0..2 {
            let (b, init_is_mac) = if dir == 0 { (m.m2p, true) } else { (p.p2m, false) };
            let mon = if dir == 0 { &mut self.m2p } else { &mut self.p2m };
            let in_frame = mon.dec.in_frame();
            let d = mon.dec.push(b);
            let mut evs: Vec<(&'static str, String)> = Vec::new();
            if !in_frame && b != 0 && b >> 4 == 0 {
                evs.push(("PIPE-MB-01", format!("NOP command with non-zero byte {b:#04x}")));
            }
            match d {
                Dec::Reserved(c) => evs.push(("PIPE-MB-01", format!("reserved command {c:#x}"))),
                Dec::Msg(Msg::WriteU { .. }) => {
                    if mon.wc_out.is_some() {
                        evs.push(("PIPE-MB-02", "write issued before the write_ack".into()));
                    }
                    if mon.rd_out.is_some() {
                        evs.push(("PIPE-MB-03", "write issued with a read outstanding".into()));
                    }
                    mon.uncommitted += 1;
                    if mon.uncommitted > 4 {
                        evs.push(("PIPE-MB-05", format!("{} write_uncommitted without a write_committed", mon.uncommitted)));
                    }
                }
                Dec::Msg(Msg::WriteC { .. }) => {
                    if mon.wc_out.is_some() {
                        evs.push(("PIPE-MB-02", "write issued before the write_ack".into()));
                    }
                    if mon.rd_out.is_some() {
                        evs.push(("PIPE-MB-03", "write issued with a read outstanding".into()));
                    }
                    mon.uncommitted = 0;
                    mon.wc_out = Some(cyc);
                }
                Dec::Msg(Msg::Read { .. }) => {
                    if mon.rd_out.is_some() {
                        evs.push(("PIPE-MB-04", "second read while one is outstanding".into()));
                    }
                    if mon.wc_out.is_some() || mon.uncommitted > 0 {
                        evs.push(("PIPE-MB-03", "read issued with a write outstanding".into()));
                    }
                    mon.rd_out = Some(cyc);
                }
                Dec::Msg(Msg::WriteAck) | Dec::Msg(Msg::ReadCpl { .. }) | Dec::None => {}
            }
            let _ = init_is_mac;
            if exempt {
                // 8.29.1 / 9.8: only the PHY's LocalFS / LF writes and the MAC's write_ack of them may appear before PhyStatus deasserts
                let fs_lf = |a: u16| (2..=5u8).filter_map(crate::mbreg::fs_lf_addr).any(|(f, l)| f == a || l == a);
                let ok = match (dir, d) {
                    (_, Dec::None) => true,
                    (1, Dec::Msg(Msg::WriteU { addr, .. })) | (1, Dec::Msg(Msg::WriteC { addr, .. })) => fs_lf(addr),
                    (0, Dec::Msg(Msg::WriteAck)) => true,
                    _ => false,
                };
                if !ok {
                    evs.push(("PIPE-MB-06", "message bus traffic other than LocalFS / LF and their write_ack before PhyStatus deasserted".into()));
                }
            }
            // responses travel in the opposite direction
            let resp = d;
            for (r, mm) in evs {
                self.event(r, mm);
            }
            let other = if dir == 0 { &mut self.p2m } else { &mut self.m2p };
            match resp {
                Dec::Msg(Msg::WriteAck) => {
                    if other.wc_out.take().is_none() {
                        self.event("PIPE-MB-08", "write_ack without an outstanding write_committed".into());
                    }
                }
                Dec::Msg(Msg::ReadCpl { .. }) => {
                    if other.rd_out.take().is_none() {
                        self.event("PIPE-MB-08", "read completion without an outstanding read".into());
                    }
                }
                _ => {}
            }
        }
        // the PHY must answer MAC requests within the bound
        let bound = self.cfg.mb_bound;
        let late = [self.m2p.wc_out, self.m2p.rd_out].iter().flatten().any(|&t| cyc - t > bound);
        if late {
            self.event("PIPE-MB-07", format!("no write_ack / read completion within {bound} PCLK"));
            self.m2p.wc_out = None;
            self.m2p.rd_out = None;
        }
    }
}


/// The checks across lanes (Rev 7.1 section 10, Table 10-1 and the paragraph after it, p.188: "A MAC must use all 'Per-Lane Signals
/// or Shared Signals' that are inputs to the PHY consistently on all lanes in the link"). Those signals are Rate, Width, PCLK Rate,
/// TxDataValid and TxDetectRx/Loopback (Reset# is one wire in the shells). Lane 0 is the reference; a lane that differs is reported,
/// once per episode and signal, on its own lane number.
#[derive(Default)]
pub struct LinkChecker {
    pub violations: Vec<Violation>,
    cycle: u64,
    latched: Vec<[bool; 5]>,
}

impl LinkChecker {
    pub fn new() -> Self {
        Self::default()
    }

    /// One PCLK: the MAC's signals of every lane of the cycle.
    pub fn step(&mut self, m: &[MacSigs]) {
        self.cycle += 1;
        if self.latched.len() < m.len() {
            self.latched.resize(m.len(), [false; 5]);
        }
        let Some(r) = m.first() else { return };
        for (l, x) in m.iter().enumerate().skip(1) {
            let diffs: [(&str, bool, u32, u32); 5] = [
                ("Rate", x.rate != r.rate, u32::from(x.rate), u32::from(r.rate)),
                ("Width", x.width != r.width, u32::from(x.width), u32::from(r.width)),
                ("PCLK Rate", x.pclk_rate != r.pclk_rate, u32::from(x.pclk_rate), u32::from(r.pclk_rate)),
                ("TxDataValid", x.tx_data_valid != r.tx_data_valid, u32::from(x.tx_data_valid), u32::from(r.tx_data_valid)),
                ("TxDetectRx/Loopback", x.tx_detect_rx != r.tx_detect_rx, u32::from(x.tx_detect_rx), u32::from(r.tx_detect_rx)),
            ];
            for (i, (name, d, v, v0)) in diffs.into_iter().enumerate() {
                if d && !self.latched[l][i] {
                    self.violations.push(Violation {
                        rule: "PIPE-LNK-01",
                        cycle: self.cycle,
                        lane: l,
                        msg: format!("{name} is {v} on lane {l} and {v0} on lane 0"),
                    });
                }
                self.latched[l][i] = d;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A trace builder: drives the checker with a MAC and a PHY the test steers by hand.
    struct Tb {
        c: Checker,
        m: MacSigs,
        p: PhySigs,
        auto_valid: bool,
        cyc: u64,
    }

    impl Tb {
        fn new() -> Self {
            let mut m = MacSigs::default();
            m.reset_n = false;
            Tb { c: Checker::new(CheckCfg::new(500, 1, 0)), m, p: PhySigs { phy_status: true, rx_elec_idle: true, rx_standby_status: true, ..Default::default() }, auto_valid: true, cyc: 0 }
        }
        fn tick(&mut self) {
            self.cyc += 1;
            if self.auto_valid {
                let n = n_or_1(500, self.m.width, self.m.rate) as u64;
                self.m.tx_data_valid = self.cyc % n == 0;
            }
            self.c.step(&self.m, &self.p);
        }
        fn ticks(&mut self, n: u32) {
            for _ in 0..n {
                self.tick();
            }
        }
        /// Reset, release, PhyStatus deasserts: parked in P1 at 2.5 GT/s, TxElecIdle=1.
        fn boot(&mut self) {
            self.ticks(4);
            self.m.reset_n = true;
            self.tick();
            self.ticks(2);
            self.p.phy_status = false;
            self.ticks(3);
        }
        fn pulse(&mut self) {
            self.p.phy_status = true;
            self.tick();
            self.p.phy_status = false;
            self.tick();
        }
        fn power(&mut self, to: u8) {
            self.m.power_down = to;
            self.tick();
            self.pulse();
            self.ticks(2);
        }
        fn to_p0(&mut self) {
            self.power(pd::P0);
            self.align(true);
            self.m.rx_standby = false;
            self.m.tx_elec_idle = false;
            self.ticks(2);
        }
        fn to_p0_idle(&mut self) {
            self.power(pd::P0);
            self.ticks(2);
        }
        /// Tick until the next cycle is one with (strobe = true) / without TxDataValid at N=2.
        fn align(&mut self, strobe: bool) {
            while ((self.cyc + 1) % 2 == 0) != strobe {
                self.tick();
            }
        }
        fn rules(&self) -> Vec<&'static str> {
            let mut v: Vec<&'static str> = self.c.violations.iter().map(|x| x.rule).collect();
            v.dedup();
            v
        }
    }

    #[test]
    fn a_legal_session_is_clean() {
        let mut t = Tb::new();
        t.boot();
        // detect
        t.m.tx_detect_rx = true;
        t.tick();
        t.p.rx_status = rxs::DETECTED;
        t.pulse();
        t.m.tx_detect_rx = false;
        t.p.rx_status = 0;
        t.ticks(2);
        t.to_p0();
        // rate change 2.5 -> 5.0: idle + standby, rate, wait PhyStatus, resume
        t.align(true);
        t.m.tx_elec_idle = true;
        t.m.rx_standby = true;
        t.ticks(2);
        t.m.rate = 1;
        t.tick();
        t.ticks(5);
        t.pulse();
        t.ticks(2);
        t.align(true);
        t.m.tx_elec_idle = false;
        t.m.rx_standby = false;
        t.ticks(6);
        assert!(t.c.violations.is_empty(), "{:?}", t.c.violations);
        assert!(t.c.completions >= 3);
    }

    fn expect(rule: &str, f: impl FnOnce(&mut Tb)) {
        let mut t = Tb::new();
        f(&mut t);
        let got = t.rules();
        assert_eq!(got, vec![rule_name(rule)], "rule {rule}: {:?}", t.c.violations);
    }

    fn rule_name(r: &str) -> &'static str {
        RULES[rule_index(r)].id
    }

    /// Every rule has a case here (the catalogue gate checks that the list covers RULES).
    pub const CASES: &[&str] = &[
        "PIPE-RST-01", "PIPE-RST-02", "PIPE-STA-01", "PIPE-STA-02", "PIPE-STA-03", "PIPE-PWR-01", "PIPE-PWR-02", "PIPE-PWR-03",
        "PIPE-PWR-04", "PIPE-RATE-01", "PIPE-RATE-02", "PIPE-RATE-03", "PIPE-DET-01", "PIPE-DET-02", "PIPE-DET-03", "PIPE-DET-04", "PIPE-POL-01", "PIPE-EI-01",
        "PIPE-DV-01", "PIPE-DV-02", "PIPE-DV-03", "PIPE-RX-01", "PIPE-RX-02", "PIPE-RX-03", "PIPE-MB-01", "PIPE-MB-02",
        "PIPE-MB-03", "PIPE-MB-04", "PIPE-MB-05", "PIPE-MB-06", "PIPE-MB-07", "PIPE-MB-08", "PIPE-LNK-01",
        "PIPE-EB-02", "PIPE-EB-03", "PIPE-EB-04", "PIPE-LPB-01", "PIPE-LPB-02", "PIPE-BCN-01", "PIPE-BCN-02", "PIPE-ASY-01", "PIPE-ASY-02",
    ];

    #[test]
    fn negative_rst_01() {
        expect("PIPE-RST-01", |t| {
            t.m.power_down = pd::P0;
            t.ticks(3);
        });
    }
    #[test]
    fn negative_rst_02() {
        expect("PIPE-RST-02", |t| {
            t.ticks(4);
            t.m.reset_n = true;
            t.tick();
            t.m.power_down = pd::P0; // PhyStatus still high
            t.tick();
        });
    }
    #[test]
    fn negative_sta_01() {
        expect("PIPE-STA-01", |t| {
            t.boot();
            t.m.power_down = pd::P0;
            t.tick();
            t.p.phy_status = true;
            t.ticks(3);
        });
    }
    #[test]
    fn negative_sta_02() {
        expect("PIPE-STA-02", |t| {
            t.boot();
            t.pulse();
        });
    }
    #[test]
    fn negative_sta_03() {
        expect("PIPE-STA-03", |t| {
            t.boot();
            t.m.power_down = pd::P0;
            t.ticks(1100);
        });
    }
    #[test]
    fn negative_pwr_01() {
        expect("PIPE-PWR-01", |t| {
            t.boot();
            t.power(pd::P2);
        });
    }
    #[test]
    fn negative_pwr_02() {
        expect("PIPE-PWR-02", |t| {
            t.boot();
            t.m.power_down = pd::P0;
            t.tick();
            t.m.power_down = pd::P0S; // a second request before PhyStatus
            t.tick();
            t.pulse();
        });
    }
    #[test]
    fn negative_pwr_03() {
        expect("PIPE-PWR-03", |t| {
            t.boot();
            t.align(true);
            t.m.tx_elec_idle = false; // in P1, on a TxDataValid cycle
            t.tick();
        });
    }
    #[test]
    fn negative_pwr_04() {
        expect("PIPE-PWR-04", |t| {
            t.boot();
            t.m.tx_compliance = true;
            t.tick();
        });
    }
    #[test]
    fn negative_rate_01() {
        expect("PIPE-RATE-01", |t| {
            t.boot();
            t.to_p0(); // TxElecIdle=0
            t.m.rate = 1;
            t.tick();
            t.pulse();
        });
    }
    #[test]
    fn negative_rate_02() {
        expect("PIPE-RATE-02", |t| {
            t.boot();
            t.m.rate = 9;
            t.tick();
            t.pulse();
        });
    }
    #[test]
    fn negative_rate_03() {
        expect("PIPE-RATE-03", |t| {
            t.boot();
            t.to_p0_idle();
            t.m.rx_standby = true;
            t.m.rate = 1;
            t.tick();
            t.m.tx_elec_idle = false;
            t.auto_valid = false;
            t.m.tx_data_valid = true;
            t.tick();
            t.pulse();
        });
    }
    /// PIPE-DET-04 (Detect.Quiet is left within the revision's timeout) at a PCLK of 1 MHz (1 cycle = 1 us): the MAC leaves PhyStatus after reset
    /// and then waits `ms` before asserting TxDetectRx. 30 ms is legal at Base 1.0 (64 ms) and a violation from 2.0 (12 ms); 5 ms is legal at
    /// every revision, 100 ms a violation at every revision.
    fn quiet_run(rev: pcievhost::specrev::SpecRev, ms: u32) -> Vec<&'static str> {
        let mut t = Tb::new();
        t.c = Checker::new(CheckCfg::new(1, 1, 0).with_spec_rev(rev));
        t.boot();
        t.ticks(ms * 1000);
        t.m.tx_detect_rx = true;
        t.tick();
        t.rules()
    }

    #[test]
    fn negative_det_04() {
        use pcievhost::specrev::SpecRev;
        for rev in SpecRev::ALL {
            assert!(quiet_run(rev, 5).is_empty(), "5 ms at {}", rev.label());
            assert_eq!(quiet_run(rev, 100), vec!["PIPE-DET-04"], "100 ms at {}", rev.label());
            let want = if rev == SpecRev::V1_0 { vec![] } else { vec!["PIPE-DET-04"] };
            assert_eq!(quiet_run(rev, 30), want, "30 ms at {}", rev.label());
        }
    }

    /// PIPE-POL-01 (Polling.Active is left within the revision's timeout) at a PCLK of 1 MHz (1 cycle = 1 us), 8-bit data: after the boot and a receiver detect the MAC leaves
    /// electrical idle in P0 and sends TS1 (COM, PAD, PAD, N_FTS, rate, control, ten D10.2) for `ms`, then a TS2. 30 ms is legal at Base 1.0 (no timeout)
    /// and a violation from 2.0 (24 ms); 5 ms is legal at every revision; 100 ms is legal at 1.0 and a violation from 2.0.
    fn polling_run(rev: pcievhost::specrev::SpecRev, ms: u32, then_ts2: bool) -> Vec<&'static str> {
        let mut t = Tb::new();
        t.c = Checker::new(CheckCfg::new(1, 1, 0).with_spec_rev(rev));
        t.boot();
        t.m.tx_detect_rx = true;
        t.tick();
        t.p.rx_status = rxs::DETECTED;
        t.pulse();
        t.m.tx_detect_rx = false;
        t.p.rx_status = 0;
        t.ticks(2);
        t.to_p0();
        t.align(true);
        t.m.tx_elec_idle = false;
        t.m.rx_standby = false;
        t.align(true);
        t.ticks(6);
        // one symbol per PCLK (8-bit interface): COM, PAD, PAD, N_FTS, rate, control, ten identifier symbols
        let ts = |id: u8| -> Vec<(u8, bool)> {
            let mut v = vec![(0xBC, true), (0xF7, true), (0xF7, true), (0x40, false), (0x02, false), (0x00, false)];
            v.extend([(id, false); 10]);
            v
        };
        t.p.rx_standby_status = false;
        let n = n_or_1(500, t.m.width, t.m.rate) as u64;
        // a symbol rides on every PCLK in which TxDataValid is high (one in `n`)
        let mut feed = |t: &mut Tb, ticks: u64, id: u8| {
            let mut sym = ts(id).into_iter().cycle();
            for _ in 0..ticks {
                if (t.cyc + 1) % n == 0 {
                    let (b, k) = sym.next().unwrap();
                    t.m.tx_data = u32::from(b);
                    t.m.tx_data_k = u8::from(k);
                }
                t.tick();
            }
        };
        feed(&mut t, u64::from(ms) * 1000, 0x4A);
        if then_ts2 {
            feed(&mut t, 16 * n, 0x45);
        }
        t.rules()
    }

    /// Polling.Active, Polling.Configuration (TS2), then an Upstream Port's PAD TS1 of Configuration.Linkwidth.Start, a numbered TS1, and a long L0: no
    /// report at any revision (the stretch of PAD TS1 after the first TS2 is not Polling.Active).
    #[test]
    fn pol_01_is_not_armed_again_in_configuration() {
        use pcievhost::specrev::SpecRev;
        for rev in SpecRev::ALL {
            let mut t = Tb::new();
            t.c = Checker::new(CheckCfg::new(1, 1, 0).with_spec_rev(rev));
            t.boot();
            t.m.tx_detect_rx = true;
            t.tick();
            t.p.rx_status = rxs::DETECTED;
            t.pulse();
            t.m.tx_detect_rx = false;
            t.p.rx_status = 0;
            t.ticks(2);
            t.to_p0();
            t.align(true);
            t.m.tx_elec_idle = false;
            t.m.rx_standby = false;
            t.align(true);
            t.p.rx_standby_status = false;
            t.ticks(6);
            let n = n_or_1(500, t.m.width, t.m.rate) as u64;
            let mut feed = |t: &mut Tb, ticks: u64, link: u8, id: u8| {
                let k = link == 0xF7;
                let mut sym = [(0xBCu8, true), (link, k), (link, k), (0x40, false), (0x02, false), (0x00, false)].into_iter().chain([(id, false); 10]).cycle();
                for _ in 0..ticks {
                    if (t.cyc + 1) % n == 0 {
                        let (b, kk) = sym.next().unwrap();
                        t.m.tx_data = u32::from(b);
                        t.m.tx_data_k = u8::from(kk);
                    }
                    t.tick();
                }
            };
            feed(&mut t, 5_000, 0xF7, 0x4A); // Polling.Active: 5 ms of PAD TS1
            feed(&mut t, 16 * n * 4, 0xF7, 0x45); // Polling.Configuration: PAD TS2
            feed(&mut t, 20_000, 0xF7, 0x4A); // Configuration.Linkwidth.Start of an Upstream Port: PAD TS1 again (20 ms)
            feed(&mut t, 20_000, 0x01, 0x4A); // Configuration.Linkwidth.Accept: numbered TS1
            feed(&mut t, 60_000, 0xF7, 0x4A); // another 60 ms of PAD TS1 after the Link moved on
            assert_eq!(t.rules(), Vec::<&str>::new(), "at {}", rev.label());
        }
    }

    #[test]
    fn negative_pol_01() {
        use pcievhost::specrev::SpecRev;
        for rev in SpecRev::ALL {
            assert_eq!(polling_run(rev, 5, true), Vec::<&str>::new(), "5 ms at {}", rev.label());
            let want = if rev == SpecRev::V1_0 { vec![] } else { vec!["PIPE-POL-01"] };
            assert_eq!(polling_run(rev, 30, true), want, "30 ms at {}", rev.label());
            assert_eq!(polling_run(rev, 100, false), want, "100 ms without a TS2 at {}", rev.label());
        }
    }

    /// PIPE-RATE-02 at each Base revision: a Rate encoding the revision does not define is flagged (5.0 GT/s from 2.0, 8.0 from 3.0, 16.0 from 4.0,
    /// 32.0 from 5.0, 64.0 from 6.0); at the default revision every encoding the PHY supports passes.
    #[test]
    fn rate_02_follows_the_revision() {
        use pcievhost::specrev::SpecRev;
        for rev in SpecRev::ALL {
            for rate in 0u8..=5 {
                let mut t = Tb::new();
                t.c = Checker::new(CheckCfg::new(500, 5, 0).with_spec_rev(rev));
                t.boot();
                t.m.rate = rate;
                t.tick();
                t.pulse();
                let flagged = t.rules().contains(&"PIPE-RATE-02");
                assert_eq!(flagged, !rev.rate_defined(rate_x10(rate)), "Rate {rate} at spec_rev {}", rev.label());
            }
        }
    }

    #[test]
    fn negative_det_01() {
        expect("PIPE-DET-01", |t| {
            t.boot();
            t.m.tx_detect_rx = true;
            t.m.power_down = pd::P1;
            t.to_p0_idle();
            t.m.tx_detect_rx = false;
            t.tick();
            t.m.tx_detect_rx = true; // P0 with TxElecIdle=1: illegal combination
            t.tick();
        });
    }
    #[test]
    fn negative_det_02() {
        expect("PIPE-DET-02", |t| {
            t.boot();
            t.m.tx_detect_rx = true;
            t.ticks(2);
            t.m.tx_detect_rx = false;
            t.tick();
            t.pulse();
        });
    }
    #[test]
    fn negative_det_03() {
        expect("PIPE-DET-03", |t| {
            t.boot();
            t.m.tx_detect_rx = true;
            t.tick();
            t.p.rx_status = 5;
            t.pulse();
        });
    }
    #[test]
    fn negative_ei_01() {
        expect("PIPE-EI-01", |t| {
            t.boot();
            t.to_p0_idle();
            t.m.rx_standby = false;
            t.align(false);
            t.m.tx_elec_idle = false; // toggles in a cycle without TxDataValid
            t.tick();
        });
    }
    #[test]
    fn negative_dv_01() {
        expect("PIPE-DV-01", |t| {
            t.boot();
            t.auto_valid = false;
            t.ticks(6);
            t.m.tx_data_valid = true; // n=2 expected; strobe on every cycle after a long gap
            t.tick();
            t.tick();
        });
    }
    #[test]
    fn negative_dv_02() {
        expect("PIPE-DV-02", |t| {
            t.boot();
            t.p.rx_data_valid = true; // 2.5 GT/s, 500 MHz, 8 bit: N=2, RxValid low
            t.tick();
        });
    }
    #[test]
    fn negative_dv_03() {
        expect("PIPE-DV-03", |t| {
            t.boot();
            t.p.rx_valid = true;
            t.p.rx_elec_idle = false;
            for i in 0..12 {
                t.p.rx_data_valid = i % 3 == 0; // spaced 3, expected 2
                t.tick();
            }
        });
    }
    #[test]
    fn negative_rx_01() {
        expect("PIPE-RX-01", |t| {
            t.boot();
            t.p.rx_valid = true;
            t.p.rx_elec_idle = false;
            t.p.rx_data = 0xbc; // COM
            t.p.rx_data_k = 1;
            t.p.rx_status = rxs::SKP_REMOVED;
            t.ticks(3);
        });
    }
    #[test]
    fn negative_rx_02() {
        expect("PIPE-RX-02", |t| {
            t.boot();
            t.p.rx_elec_idle = true;
            t.p.rx_valid = true;
            t.tick();
        });
    }
    #[test]
    fn negative_rx_03() {
        expect("PIPE-RX-03", |t| {
            t.boot();
            t.to_p0_idle();
            t.m.rx_standby = true;
            t.p.rx_standby_status = false;
            t.ticks(12);
        });
    }

    fn mb_send(t: &mut Tb, to_phy: bool, m: Msg) {
        for b in m.bytes() {
            if to_phy {
                t.m.m2p = b;
            } else {
                t.p.p2m = b;
            }
            t.tick();
        }
        t.m.m2p = 0;
        t.p.p2m = 0;
        t.tick();
    }

    #[test]
    fn negative_mb_01() {
        expect("PIPE-MB-01", |t| {
            t.boot();
            t.m.m2p = 0xf0; // reserved command
            t.tick();
        });
    }
    #[test]
    fn negative_mb_02() {
        expect("PIPE-MB-02", |t| {
            t.boot();
            mb_send(t, true, Msg::WriteC { addr: 3, data: 2 });
            mb_send(t, true, Msg::WriteC { addr: 3, data: 0 });
            mb_send(t, false, Msg::WriteAck);
        });
    }
    #[test]
    fn negative_mb_03() {
        expect("PIPE-MB-03", |t| {
            t.boot();
            mb_send(t, true, Msg::WriteU { addr: 3, data: 2 });
            mb_send(t, true, Msg::Read { addr: 3 });
            mb_send(t, false, Msg::ReadCpl { data: 0 });
        });
    }
    #[test]
    fn negative_mb_04() {
        expect("PIPE-MB-04", |t| {
            t.boot();
            mb_send(t, true, Msg::Read { addr: 3 });
            mb_send(t, true, Msg::Read { addr: 4 });
            mb_send(t, false, Msg::ReadCpl { data: 0 });
        });
    }
    #[test]
    fn negative_mb_05() {
        expect("PIPE-MB-05", |t| {
            t.boot();
            for i in 0..5 {
                mb_send(t, true, Msg::WriteU { addr: 0x400 + i, data: 1 });
            }
            mb_send(t, true, Msg::WriteC { addr: 0x404, data: 1 });
            mb_send(t, false, Msg::WriteAck);
        });
    }
    #[test]
    fn negative_mb_06() {
        expect("PIPE-MB-06", |t| {
            t.ticks(2);
            t.m.m2p = 0x30; // a read while Reset# is asserted
            t.tick();
        });
    }
    #[test]
    fn negative_mb_06_with_dynamic_presets_allows_only_fs_lf() {
        // the exemption: LocalFS / LF writes of the PHY and the MAC's write_ack are legal before PhyStatus deasserts ...
        let mut t = Tb::new();
        t.c = Checker::new(CheckCfg { dynamic_presets: true, ..CheckCfg::new(500, 1, 0) });
        t.ticks(4);
        t.m.reset_n = true;
        t.tick();
        mb_send(&mut t, false, Msg::WriteU { addr: crate::mbreg::mac::LOCAL_FS, data: 24 });
        mb_send(&mut t, false, Msg::WriteC { addr: crate::mbreg::mac::LOCAL_LF, data: 8 });
        mb_send(&mut t, true, Msg::WriteAck);
        assert!(t.rules().is_empty(), "{:?}", t.c.violations);
        // ... anything else is not
        mb_send(&mut t, false, Msg::WriteC { addr: crate::mbreg::mac::TX_ST0, data: 1 });
        assert_eq!(t.rules(), vec!["PIPE-MB-06"]);
        // and a MAC request is not
        let mut t = Tb::new();
        t.c = Checker::new(CheckCfg { dynamic_presets: true, ..CheckCfg::new(500, 1, 0) });
        t.ticks(4);
        t.m.reset_n = true;
        t.tick();
        mb_send(&mut t, true, Msg::Read { addr: 3 });
        assert_eq!(t.rules(), vec!["PIPE-MB-06"]);
    }
    #[test]
    fn negative_mb_07() {
        expect("PIPE-MB-07", |t| {
            t.boot();
            mb_send(t, true, Msg::WriteC { addr: 3, data: 2 });
            t.ticks(300);
        });
    }
    #[test]
    fn negative_mb_08() {
        expect("PIPE-MB-08", |t| {
            t.boot();
            mb_send(t, false, Msg::WriteAck);
        });
    }

    fn rx_word(t: &mut Tb, d: u32, kk: u8, status: u8) {
        t.p.rx_valid = true;
        t.p.rx_elec_idle = false;
        t.p.rx_data = d;
        t.p.rx_data_k = kk;
        t.p.rx_status = status;
        t.tick();
        t.p.rx_status = 0;
    }

    #[test]
    fn negative_eb_02() {
        expect("PIPE-EB-02", |t| {
            t.boot();
            rx_word(t, 0x00, 0, rxs::SKP_ADDED); // a data word, no COM
        });
        // positive: the same status on the word with COM is fine
        let mut t = Tb::new();
        t.boot();
        rx_word(&mut t, 0xbc, 1, rxs::SKP_REMOVED);
        t.p.rx_valid = false;
        t.tick();
        assert!(t.c.violations.is_empty(), "{:?}", t.c.violations);
    }
    #[test]
    fn negative_eb_03() {
        expect("PIPE-EB-03", |t| {
            t.boot();
            rx_word(t, 0xff, 0, rxs::DECODE_ERR); // 0xff is not the EDB K symbol
        });
        let mut t = Tb::new();
        t.boot();
        rx_word(&mut t, 0xfe, 1, rxs::DECODE_ERR);
        rx_word(&mut t, 0xfe, 1, rxs::EB_UNDERFLOW);
        assert!(t.c.violations.is_empty(), "{:?}", t.c.violations);
    }
    #[test]
    fn negative_eb_04() {
        expect("PIPE-EB-04", |t| {
            t.boot();
            t.p.rx_valid = false;
            t.p.rx_status = rxs::DISP_ERR;
            t.tick();
        });
    }
    #[test]
    fn negative_lpb_01() {
        expect("PIPE-LPB-01", |t| {
            t.boot();
            t.to_p0();
            t.p.rx_standby_status = false;
            t.m.tx_detect_rx = true; // loopback: P0, TxDetectRx/Loopback with TxElecIdle low
            t.p.rx_elec_idle = false;
            t.p.rx_valid = false; // the PHY stopped presenting received data
            t.ticks(120);
        });
        // positive: RxValid follows the line
        let mut t = Tb::new();
        t.boot();
        t.to_p0();
        t.p.rx_standby_status = false;
        t.m.tx_detect_rx = true;
        t.p.rx_elec_idle = false;
        t.p.rx_valid = true;
        t.ticks(120);
        assert!(t.c.violations.is_empty(), "{:?}", t.c.violations);
    }
    #[test]
    fn negative_lpb_02() {
        expect("PIPE-LPB-02", |t| {
            t.boot();
            t.to_p0();
            t.m.tx_detect_rx = true;
            t.ticks(3);
            t.align(true);
            t.m.tx_elec_idle = true; // idle while loopback is still asserted
            t.tick();
        });
    }
    #[test]
    fn negative_bcn_01() {
        expect("PIPE-BCN-01", |t| {
            t.boot();
            t.power(pd::P0);
            t.power(pd::P2);
            t.align(true);
            t.m.tx_elec_idle = false; // beacon
            t.tick();
            t.ticks(4);
            // a beacon is legal in P2, and TxDetectRx is a don't care there
            t.m.tx_detect_rx = true;
            t.tick();
            t.m.tx_detect_rx = false;
            t.tick();
            t.m.power_down = pd::P0; // leaving P2 with the beacon still on
            t.tick();
            t.pulse();
        });
    }
    #[test]
    fn negative_bcn_02() {
        expect("PIPE-BCN-02", |t| {
            t.boot();
            t.power(pd::P0);
            t.power(pd::P2);
            t.ticks(4);
            t.p.rx_elec_idle = false; // a beacon: RxElecIdle deasserted ...
            t.tick();
            t.p.rx_valid = true; // ... must not come with RxValid
            t.tick();
        });
    }

    fn async_tb() -> Tb {
        let mut t = Tb::new();
        t.c = Checker::new(CheckCfg { async_power: true, ..CheckCfg::new(500, 1, 0) });
        t.boot();
        t.power(pd::P0);
        t.power(pd::P2);
        t
    }

    #[test]
    fn async_handshake_legal_flow_is_clean() {
        let mut t = async_tb();
        t.m.power_down = 4; // P2 -> L1.1 (defined here), both without PCLK
        t.tick();
        t.p.phy_status = true;
        t.ticks(5); // PhyStatus stays up until the acknowledge
        t.m.async_power_change_ack = true;
        t.tick();
        t.p.phy_status = false;
        t.tick();
        t.m.async_power_change_ack = false;
        t.ticks(4);
        assert!(t.c.violations.is_empty(), "{:?}", t.c.violations);
        assert!(t.c.completions >= 3);
    }
    #[test]
    fn negative_asy_01() {
        let mut t = async_tb();
        t.m.power_down = 4;
        t.tick();
        t.p.phy_status = true;
        t.ticks(3);
        t.m.async_power_change_ack = true;
        t.ticks(10); // the PHY keeps PhyStatus up after the acknowledge
        assert_eq!(t.rules()[0], "PIPE-ASY-01", "{:?}", t.c.violations);
        // and a PHY that drops PhyStatus before the MAC acknowledged
        let mut t = async_tb();
        t.m.power_down = 4;
        t.tick();
        t.p.phy_status = true;
        t.tick();
        t.p.phy_status = false;
        t.tick();
        assert_eq!(t.rules()[0], "PIPE-ASY-01", "{:?}", t.c.violations);
    }
    #[test]
    fn negative_asy_02() {
        let mut t = async_tb();
        t.m.async_power_change_ack = true; // an acknowledge nobody asked for
        t.ticks(5);
        assert_eq!(t.rules(), vec!["PIPE-ASY-02"], "{:?}", t.c.violations);
        // and a MAC that never acknowledges
        let mut t = async_tb();
        t.m.power_down = 4;
        t.tick();
        t.p.phy_status = true;
        t.ticks(1100);
        assert!(t.rules().contains(&"PIPE-ASY-02"), "{:?}", t.c.violations);
    }

    #[test]
    fn negative_lnk_01() {
        // a x4 MAC that drives Rate, Width, PCLK Rate, TxDataValid and TxDetectRx differently on lane 2 only: every difference is
        // reported, on lane 2, once; identical lanes stay silent
        let mut lc = LinkChecker::new();
        let base = vec![MacSigs::default(); 4];
        for _ in 0..3 {
            lc.step(&base);
        }
        assert!(lc.violations.is_empty());
        let mut bad = base.clone();
        bad[2].rate = 1;
        bad[2].width = 1;
        bad[2].pclk_rate = 3;
        bad[2].tx_data_valid = false;
        bad[2].tx_detect_rx = true;
        for _ in 0..3 {
            lc.step(&bad);
        }
        assert_eq!(lc.violations.len(), 5, "{:?}", lc.violations);
        assert!(lc.violations.iter().all(|v| v.rule == "PIPE-LNK-01" && v.lane == 2));
        // the difference ends and comes back: a new episode is reported again
        lc.step(&base);
        lc.step(&bad);
        assert_eq!(lc.violations.len(), 10);
    }

    /// The catalogue gate: `docs/ref/pipe/rules.md` and the code agree, every rule has a citation and a negative test.
    #[test]
    fn catalogue() {
        let md = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/../../docs/ref/pipe/rules.md")).expect("rules.md");
        let mut checked = Vec::new();
        let mut reg_checked = Vec::new();
        let mut extracted = 0;
        for line in md.lines() {
            let cells: Vec<&str> = line.split('|').map(str::trim).collect();
            if cells.len() >= 7 && cells[1].starts_with("PIPE-") {
                assert!(!cells[4].is_empty(), "{}: no citation", cells[1]);
                match cells[5] {
                    "checked" => checked.push(cells[1].to_string()),
                    // the register-level rules of `regrules.rs` (their own catalogue gate lives there)
                    "checked-reg" => reg_checked.push(cells[1].to_string()),
                    "extracted" => extracted += 1,
                    // word-level rules of `specphy::pipeblk` (their negative tests live there)
                    "derived" => {}
                    s => panic!("{}: status {s}", cells[1]),
                }
            }
        }
        assert!(extracted > 0);
        let mut code: Vec<String> = RULES.iter().map(|r| r.id.to_string()).collect();
        code.sort();
        checked.sort();
        assert_eq!(checked, code, "rules.md `checked` rows and RULES differ");
        let mut reg_code: Vec<String> = crate::regrules::REG_RULES.iter().map(|r| r.id.to_string()).collect();
        reg_code.sort();
        reg_checked.sort();
        assert_eq!(reg_checked, reg_code, "rules.md `checked-reg` rows and REG_RULES differ");
        for r in RULES {
            assert!(!r.cite.is_empty(), "{}", r.id);
            assert!(CASES.contains(&r.id), "{}: no negative test registered", r.id);
        }
        assert_eq!(CASES.len(), RULES.len());
        // the negative tests exist by name
        let src = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/src/rules.rs")).unwrap();
        for r in RULES {
            let f = format!("fn negative_{}()", r.id.trim_start_matches("PIPE-").to_lowercase().replace('-', "_"));
            assert!(src.contains(&f), "{}: no test function {f}", r.id);
        }
    }
}
