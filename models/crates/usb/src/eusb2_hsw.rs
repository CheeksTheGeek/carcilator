// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! eUSB2 high-speed packets as waveforms at the pins of a native link (eDSPn - eUSPn): the differential levels of the HS port pair as a timed
//! sequence of J / K / eSE0 driven / idle (eSE0 held by the pull-downs), decoded into packets and judged:
//!
//! * the SYNC of a native packet (32 UI: KJ fifteen times, KK; USB 2.0 7.1.10), the NRZI / bit stuffing / PID check nibble / CRC of the packet
//!   (decoded into bytes and parsed by [`crate::pkt::parse`]) and its EOP (a run of 8 UI: `01111111`; the EOP of a micro-SOF is 8 UI, not 40,
//!   eUSB2 1.2 4.2.3.3), EUSB-45 and EUSB-46;
//! * the analog ping of eUSPn after a micro-SOF (4.2.3.3, Figure 4-5, Table 7-16: TTURNAROUND 12 - 24 HS UI after the EOP, a K of TANALOGPING
//!   8 HS UI), a present device answers every micro-SOF, EUSB-47 and EUSB-48, and eDSPn declares a device without a ping disconnected before it
//!   sends another packet, EUSB-49;
//! * the active eSE0 drive after every packet (3.2.4: TeSE0_DR_HS 1 - 4 HS UI) and the strobe of the HS entry (TSTROBE 0.5 - 1.5 us) are judged
//!   by the existing EUSB-13 and EUSB-15 of [`crate::eusb2::EusbChecker`], which this checker feeds with what it decodes.
//!
//! Widths and delays are whole numbers of HS UI (6250 / 3 ps = 2083.33 ps) with the data rate tolerance of USB 2.0 (480 Mb/s +- 500 ppm,
//! 7.1.11): a measured width is read as `n` UI when it is within the tolerance of `n` UI, otherwise it is irregular.

use crate::eusb2::{EuCfg, EuEv, EusbChecker, HS_UI_X3, Intent, Sym, hs_down, hs_up};
use crate::pkt::{Packet, Parsed, parse};
use crate::rev::Rev;
use crate::{Ps, Violation};
use periph::rule_enum;

/// The data rate tolerance of the UI (ppm).
pub const HS_TOL_PPM: u128 = 500;
/// `n` HS UI in ps, rounded to the nearest ps.
pub fn ui(n: u64) -> Ps {
    (n * HS_UI_X3 + 1) / 3
}
/// TTURNAROUND before the analog ping: 12 - 24 HS UI (25 000 - 50 000 ps exactly); TANALOGPING 8 UI.
pub const TURNAROUND_MIN_UI: u64 = 12;
pub const TURNAROUND_MAX_UI: u64 = 24;
pub const PING_UI: u64 = 8;

rule_enum! {
    /// An eUSB2 native HS waveform rule.
    pub enum HswRule {
        SyncPattern => ("EUSB-45", "eUSB2 1.2 3.2.3 (HS signalling as USB 2.0), USB 2.0 7.1.10 (SYNC: 32 bit times, KJ x 15 then KK)", "a native HS packet starts with the full SYNC pattern of 32 UI: K J fifteen times, then K K"),
        PacketWire => ("EUSB-46", "USB 2.0 7.1.8 (NRZI), 7.1.9 (bit stuffing), 7.1.13 (EOP of 8 bit times: 01111111), 8.1 - 8.3 (PID check, CRC5, CRC16); eUSB2 1.2 4.2.3.3 (the EOP of a micro-SOF is 8 UI in native mode)", "after the SYNC the NRZI bits are stuffed after six 1s, form whole bytes with a PID whose check nibble is right and a CRC that is right, and the packet ends with an EOP of exactly 8 UI (also a micro-SOF)"),
        AnalogPing => ("EUSB-47", "eUSB2 1.2 4.2.3.3, Figure 4-5, Table 7-16 (TTURNAROUND 12 - 24 HS UI, TANALOGPING 8 HS UI)", "the analog ping of eUSPn is a K that starts 12 - 24 HS UI after the end of the EOP of a micro-SOF and lasts 8 HS UI"),
        AnalogPingPresent => ("EUSB-48", "eUSB2 1.2 4.2.3.3 (\"eUSPn shall transmit an analog ping after detecting the end of HS EOP\")", "an attached eUSPn answers every micro-SOF with an analog ping"),
        HsDisconnectDeclare => ("EUSB-49", "eUSB2 1.2 4.2.3.3 (\"eDSPn shall declare device disconnect if it has not received any analog pings from the device after the end of HS EOP of a micro-SOF packet\")", "eDSPn declares the device disconnected when the analog ping is missing, before it sends another packet"),
    }
}

/// The level of the HS port pair.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HsLvl {
    /// eSE0 held by the pull-down resistors (squelched)
    Idle,
    /// eSE0 driven (TeSE0_DR_HS)
    Se0Drv,
    J,
    K,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum HsEv {
    Pin { t: Ps, lvl: HsLvl },
    /// the packet that starts at `t` is sent by the host side
    Tx { t: Ps, host: bool },
    /// a device is attached (or gone: a silent disconnect)
    Device { t: Ps, present: bool },
    /// eDSPn declares the device disconnected
    Declared { t: Ps },
    /// the single-ended pins of the port (the HS entry strobe on eD+)
    SePin { t: Ps, dp: bool, dm: bool },
    /// the next pulse on eD+ is a strobe
    Strobe { t: Ps },
}

/// `w` as a whole number of UI within the data rate tolerance, or None.
pub fn snap(w: Ps) -> Option<u64> {
    let n = (u128::from(w) * 3 + u128::from(HS_UI_X3) / 2) / u128::from(HS_UI_X3);
    if n == 0 {
        return None;
    }
    let exact = n * u128::from(HS_UI_X3);
    let w3 = u128::from(w) * 3;
    let tol = exact * HS_TOL_PPM / 1_000_000;
    (w3 + tol >= exact && w3 <= exact + tol).then_some(n as u64)
}

/// The symbols of a packet: SYNC of `sync_ui` UI (32: the full pattern), the NRZI / bit stuffed bytes (PID first), an EOP of `eop_ui` UI.
pub fn encode(bytes: &[u8], sync_ui: usize, eop_ui: usize) -> Vec<Sym> {
    let mut syms: Vec<Sym> = Vec::new();
    // SYNC: the last two are K K, before them alternating K J ending in J (so that the pattern is KJKJ... KK)
    for i in 0..sync_ui.saturating_sub(2) {
        syms.push(if i % 2 == 0 { Sym::K } else { Sym::J });
    }
    if sync_ui >= 2 {
        syms.push(Sym::K);
        syms.push(Sym::K);
    }
    let mut cur = Sym::K;
    let mut ones = 0;
    let push_bit = |bit: bool, cur: &mut Sym, syms: &mut Vec<Sym>| {
        if !bit {
            *cur = if *cur == Sym::K { Sym::J } else { Sym::K };
        }
        syms.push(*cur);
    };
    for b in bytes {
        for q in 0..8 {
            let bit = (b >> q) & 1 == 1;
            push_bit(bit, &mut cur, &mut syms);
            if bit {
                ones += 1;
                if ones == 6 {
                    push_bit(false, &mut cur, &mut syms);
                    ones = 0;
                }
            } else {
                ones = 0;
            }
        }
    }
    // EOP: a toggle and `eop_ui - 1` repeats
    if eop_ui > 0 {
        cur = if cur == Sym::K { Sym::J } else { Sym::K };
        for _ in 0..eop_ui {
            syms.push(cur);
        }
    }
    syms
}

type Run = (HsLvl, Ps, Ps);

pub struct HswChecker {
    v: Vec<Violation<HswRule>>,
    eu: EusbChecker,
    cur: HsLvl,
    cur_t: Ps,
    /// the runs of the burst being collected (J / K runs, then the eSE0 drive that ends it)
    burst: Vec<Run>,
    src_host: Option<bool>,
    device: bool,
    /// a micro-SOF ended at (the end of its EOP) and its ping is owed
    ping_owed: Option<Ps>,
    owed_declare: Option<Ps>,
    pub packets: u32,
    pub sofs: u32,
    pub pings: u32,
    pub declares: u32,
    pub se0_drives: u32,
    pub parsed: Vec<Packet>,
}

impl HswChecker {
    pub fn new() -> HswChecker {
        HswChecker {
            v: Vec::new(),
            eu: EusbChecker::new(EuCfg::native(Rev::LATEST)),
            cur: HsLvl::Idle,
            cur_t: 0,
            burst: Vec::new(),
            src_host: None,
            device: true,
            ping_owed: None,
            owed_declare: None,
            packets: 0,
            sofs: 0,
            pings: 0,
            declares: 0,
            se0_drives: 0,
            parsed: Vec::new(),
        }
    }

    pub fn violations(&self) -> &[Violation<HswRule>] {
        &self.v
    }

    /// The violations of the existing eUSB2 rules the waveform fed (EUSB-13, EUSB-15).
    pub fn eusb(&self) -> &EusbChecker {
        &self.eu
    }

    pub fn rules(&self) -> Vec<HswRule> {
        let mut r: Vec<HswRule> = self.v.iter().map(|x| x.rule).collect();
        r.sort();
        r.dedup();
        r
    }

    fn viol(&mut self, rule: HswRule, t: Ps, msg: String) {
        if self.v.len() < 1000 {
            self.v.push(Violation { rule, t, msg });
        }
    }

    /// An owed ping whose window is over at `t` is judged with the presence of the device as it was.
    fn settle_ping(&mut self, t: Ps) {
        if let Some(at) = self.ping_owed
            && t > at + ui(TURNAROUND_MAX_UI) + ui(PING_UI)
            && self.cur != HsLvl::K
        {
            self.missing_ping(t);
        }
    }

    pub fn ev(&mut self, e: &HsEv) {
        match *e {
            HsEv::Pin { t, lvl } => self.pin(t, lvl),
            HsEv::Tx { t, host } => {
                self.close(t);
                if host {
                    if let Some(at) = self.owed_declare.take() {
                        self.viol(HswRule::HsDisconnectDeclare, t, format!("eDSPn sent a packet without declaring the device disconnected (no analog ping after the micro-SOF that ended at {at} ps)"));
                    }
                    self.missing_ping(t);
                }
                self.src_host = Some(host);
            }
            HsEv::Device { t, present } => {
                self.close(t);
                self.settle_ping(t);
                self.device = present;
            }
            HsEv::Declared { t } => {
                self.close(t);
                self.settle_ping(t);
                self.declares += 1;
                self.missing_ping(t);
                self.owed_declare = None;
            }
            HsEv::SePin { t, dp, dm } => self.eu.ev(&EuEv::Pin { t, dp, dm }),
            HsEv::Strobe { t } => self.eu.ev(&EuEv::Intent { t, what: Intent::Strobe }),
        }
    }

    /// A ping owed after a micro-SOF that did not come: the device is gone (declare owed) or absent (a violation).
    fn missing_ping(&mut self, _t: Ps) {
        if let Some(at) = self.ping_owed.take() {
            if self.device {
                self.viol(HswRule::AnalogPingPresent, at, format!("no analog ping after the micro-SOF that ended at {at} ps"));
            } else {
                self.owed_declare = Some(at);
            }
        }
    }

    fn pin(&mut self, t: Ps, lvl: HsLvl) {
        if lvl == self.cur {
            return;
        }
        let run = (self.cur, self.cur_t, t);
        let prev = self.cur;
        self.cur = lvl;
        self.cur_t = t;
        match (prev, lvl) {
            (HsLvl::J | HsLvl::K, HsLvl::J | HsLvl::K) => self.burst.push(run),
            (HsLvl::J | HsLvl::K, _) => {
                // the data of the burst ends here
                self.burst.push(run);
                self.process_burst();
            }
            (HsLvl::Se0Drv, _) => {
                // the eSE0 drive ended: its width is TeSE0_DR_HS
                let w = run.2 - run.1;
                // a width of n UI is the ps value inside the limits of EUSB-13 (1 UI rounded up, 4 UI down)
                let end = snap(w).map_or(run.2, |n| run.1 + if (1..=4).contains(&n) { ui(n).clamp(hs_up(1), hs_down(4)) } else { ui(n) });
                self.eu.ev(&EuEv::Se0Drive { t: run.1, on: true, hs: true });
                self.eu.ev(&EuEv::Se0Drive { t: end, on: false, hs: true });
                self.se0_drives += 1;
            }
            _ => {}
        }
    }

    /// Anything that settles at `t` (a burst still open is closed by the idle that follows it: nothing to do here).
    fn close(&mut self, _t: Ps) {}

    fn process_burst(&mut self) {
        let runs = std::mem::take(&mut self.burst);
        let (Some(first), Some(last)) = (runs.first(), runs.last()) else { return };
        let (t_start, t_end) = (first.1, last.2);
        // whole UI runs
        let mut syms: Vec<Sym> = Vec::new();
        let mut irregular = None;
        for r in &runs {
            match snap(r.2 - r.1) {
                Some(n) => syms.extend(std::iter::repeat_n(if r.0 == HsLvl::J { Sym::J } else { Sym::K }, n as usize)),
                None => {
                    irregular.get_or_insert((r.1, r.2 - r.1));
                }
            }
        }
        if let Some((t, w)) = irregular {
            self.viol(HswRule::PacketWire, t, format!("a symbol of {w} ps is no whole number of HS UI (2083.33 ps +- 500 ppm)"));
            self.ping_owed = None;
            return;
        }
        // an analog ping: a lone K run after a micro-SOF whose answer is owed
        if let Some(e_end) = self.ping_owed
            && syms.iter().all(|s| *s == Sym::K)
        {
            self.ping_owed = None;
            self.pings += 1;
            let lo = e_end + ui(TURNAROUND_MIN_UI);
            let hi = e_end + ui(TURNAROUND_MAX_UI);
            if t_start < lo || t_start > hi {
                self.viol(HswRule::AnalogPing, t_start, format!("analog ping starts {} ps after the EOP ({} - {} ps)", t_start - e_end, ui(TURNAROUND_MIN_UI), ui(TURNAROUND_MAX_UI)));
            }
            if syms.len() as u64 != PING_UI {
                self.viol(HswRule::AnalogPing, t_start, format!("analog ping of {} UI ({PING_UI} UI)", syms.len()));
            }
            return;
        }
        // a packet from the host while a ping was owed: the ping is missing
        if self.src_host == Some(true) {
            self.missing_ping(t_start);
            if let Some(at) = self.owed_declare.take() {
                self.viol(HswRule::HsDisconnectDeclare, t_start, format!("eDSPn sent a packet without declaring the device disconnected (no analog ping after the micro-SOF that ended at {at} ps)"));
            }
        }
        self.packet(t_start, t_end, &syms);
    }

    fn packet(&mut self, t_start: Ps, t_end: Ps, syms: &[Sym]) {
        self.packets += 1;
        // SYNC
        let mut sync_ok = syms.len() >= 32;
        if sync_ok {
            for (i, s) in syms[..32].iter().enumerate() {
                let want = if i < 30 { if i % 2 == 0 { Sym::K } else { Sym::J } } else { Sym::K };
                if *s != want {
                    sync_ok = false;
                }
            }
        }
        if !sync_ok {
            // the SYNC of a shorter packet: report and decode from the last K K of the leading pattern if there is one
            self.viol(HswRule::SyncPattern, t_start, format!("SYNC of {} leading symbols is not KJ x 15, KK (32 UI)", syms.iter().take_while(|s| **s != Sym::Se0).count().min(32)));
        }
        // the end of the SYNC: the first K K after the alternating run
        let mut k = 0;
        while k + 1 < syms.len() && !(syms[k] == Sym::K && syms[k + 1] == Sym::K) {
            k += 1;
        }
        if k + 1 >= syms.len() {
            self.viol(HswRule::PacketWire, t_start, "no end of SYNC (K K) in the burst".to_string());
            return;
        }
        let first_data = k + 2;
        // the EOP: the trailing run
        let last = *syms.last().unwrap_or(&Sym::J);
        let mut run = 0;
        for s in syms.iter().rev() {
            if *s == last {
                run += 1;
            } else {
                break;
            }
        }
        if run != 8 {
            self.viol(HswRule::PacketWire, t_end, format!("EOP of {run} UI (8 UI)"));
        }
        if first_data > syms.len().saturating_sub(run) {
            self.viol(HswRule::PacketWire, t_start, "a packet without data between the SYNC and the EOP".to_string());
            return;
        }
        let data = &syms[first_data - 1..syms.len() - run];
        // NRZI: a bit is 1 when the symbol repeats; the symbol before the first data symbol is the last K of the SYNC
        let mut bits: Vec<bool> = Vec::new();
        for w in data.windows(2) {
            bits.push(w[0] == w[1]);
        }
        // un-stuff
        let mut out: Vec<bool> = Vec::new();
        let mut ones = 0;
        let mut i = 0;
        let mut stuff_error = false;
        while i < bits.len() {
            let b = bits[i];
            out.push(b);
            if b {
                ones += 1;
                if ones == 6 {
                    if i + 1 < bits.len() {
                        if bits[i + 1] {
                            stuff_error = true;
                            break;
                        }
                        i += 1;
                    }
                    ones = 0;
                }
            } else {
                ones = 0;
            }
            i += 1;
        }
        if stuff_error {
            self.viol(HswRule::PacketWire, t_start, "a seventh 1 where a stuffed 0 belongs".to_string());
            return;
        }
        if !out.len().is_multiple_of(8) || out.is_empty() {
            self.viol(HswRule::PacketWire, t_start, format!("{} data bits after the SYNC: no whole bytes", out.len()));
            return;
        }
        let bytes: Vec<u8> = out.chunks(8).map(|c| c.iter().enumerate().fold(0u8, |a, (q, b)| a | (u8::from(*b) << q))).collect();
        match parse(&bytes) {
            Parsed::Ok(p) => {
                if let Packet::Sof { .. } = p {
                    self.sofs += 1;
                    if self.src_host == Some(true) {
                        self.ping_owed = Some(t_end);
                    }
                }
                self.parsed.push(p);
            }
            other => self.viol(HswRule::PacketWire, t_start, format!("the packet {bytes:02x?} is bad: {other:?}")),
        }
    }

    /// The end of the run: an open ping is judged.
    pub fn finish(&mut self, t: Ps) {
        if self.cur == HsLvl::J || self.cur == HsLvl::K {
            self.pin(t, HsLvl::Idle);
        }
        self.missing_ping(t);
        if let Some(at) = self.owed_declare.take() {
            self.viol(HswRule::HsDisconnectDeclare, t, format!("the device was never declared disconnected (no analog ping after the micro-SOF that ended at {at} ps)"));
        }
        self.eu.finish(t);
    }
}

impl Default for HswChecker {
    fn default() -> HswChecker {
        HswChecker::new()
    }
}
