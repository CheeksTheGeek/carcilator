// SPDX-License-Identifier: GPL-3.0-or-later
//! The PIPE PHY model: PCIe mode, original PIPE architecture, PCLK as PHY output (Rev 7.1 sections 4.1, 8).
//!
//! The MAC side is the PIPE interface; the line side is a pcieVhost node (the link partner) that exchanges one 10-bit code group
//! per lane per symbol time. The PHY owns the symbol time base: every `N` PCLKs (Table 3-1) it takes one data-path word from the
//! transmit queue (filled by TxDataValid cycles), 8b/10b-encodes it, steps the partner once per symbol, and delivers the partner's
//! symbols decoded on the receive side. Scrambling is not here (PIPE puts it in the MAC, section 2.1): the partner's own scrambler
//! de/scrambles on its side of the code groups, the MAC's on the PIPE side.
//!
//! Implemented: reset, power states P0/P0s/P1/P2, rate/width change with PhyStatus, receiver detect, electrical idle both ways,
//! TxCompliance, RxPolarity (message bus), elastic buffer SKP add/remove (forced by a knob), TxDataValid/RxDataValid strobing,
//! message bus slave. 8b/10b rates only (2.5 and 5.0 GT/s): see the gap list in the crate README.

use crate::enc::{k, Decoder, Encoder, Rx};
use crate::mbus::{self, Dec, Msg};
use crate::partner::Make;
use crate::pipe::*;
use pcievhost::bus::{PinsIn, PinsOut};
use pcievhost::exec::Runner;
use std::collections::{HashMap, VecDeque};

/// Faults a PHY can be told to commit, for the checker's fault matrix (each is one rule's violation).
#[derive(Clone, Debug, Default)]
pub struct PhyFaults {
    /// Never complete a rate change (STA-03).
    pub no_phystatus_rate: bool,
    /// Hold the power-change PhyStatus two cycles (STA-01).
    pub phystatus_two_cycles: bool,
    /// A PhyStatus pulse at this cycle with no request behind it (STA-02).
    pub spurious_phystatus_at: Option<u64>,
    /// RxDataValid high while RxValid is low (DV-02).
    pub rxdv_without_rxvalid: bool,
    /// Report a receiver-detect result of 101 (DET-03).
    pub detect_bad_rxstatus: bool,
    /// RxValid high while RxElecIdle is high (RX-02).
    pub rxvalid_in_idle: bool,
    /// Never answer a write_committed (MB-07).
    pub no_write_ack: bool,
    /// RxStatus SKP added/removed held two cycles (RX-01).
    pub skp_status_two_cycles: bool,
    /// RxStandbyStatus never follows RxStandby (RX-03).
    pub standby_status_stuck: bool,
    /// An extra write_ack nobody asked for (MB-08).
    pub spurious_write_ack_at: Option<u64>,
    /// RxDataValid strobes at half the required rate (DV-03).
    pub rxdv_wrong_rate: bool,
}

#[derive(Clone, Debug)]
pub struct PhyCfg {
    pub lanes: usize,
    pub pclk_mhz: u32,
    /// Highest rate encoding the PHY supports (1 = 5.0 GT/s).
    pub max_rate: u8,
    /// Lanes with a receiver at the far end (bit per lane) for receiver detect.
    pub rx_present: u32,
    /// PCLKs PhyStatus stays asserted after Reset# deasserts.
    pub reset_cycles: u32,
    pub pwr_latency: u32,
    pub rate_latency: u32,
    pub detect_latency: u32,
    pub mb_ack_latency: u32,
    /// Elastic buffer test knob: on every SKP OS the PHY removes (-1) or adds (+1) one SKP symbol and reports it (0: never).
    pub skp_adjust: i8,
    /// PCLK is an input of the PHY: a rate change then runs the PclkChangeOk / PclkChangeAck handshake (section 8.4.1).
    pub pclk_input: bool,
    pub faults: PhyFaults,
}

impl PhyCfg {
    pub fn new(lanes: usize, pclk_mhz: u32) -> Self {
        PhyCfg {
            lanes,
            pclk_mhz,
            max_rate: 1,
            rx_present: (1 << lanes) - 1,
            reset_cycles: 8,
            pwr_latency: 4,
            rate_latency: 16,
            detect_latency: 12,
            mb_ack_latency: 3,
            skp_adjust: 0,
            pclk_input: false,
            faults: PhyFaults::default(),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Req {
    Power(u8),
    Rate(u8, u8),
    Detect,
}

struct TxWord {
    /// per lane: (byte, k) for up to 4 symbols
    sym: Vec<[(u8, bool); 4]>,
    /// TxElecIdle and TxCompliance of each lane at the word's TxDataValid.
    idle: Vec<bool>,
    compliance: Vec<bool>,
}

#[derive(Default, Clone)]
struct RxLane {
    locked: bool,
    q: VecDeque<(u8, bool, u8)>,
    idle: bool,
    adj_done: bool,
    pend_status: u8,
    /// Electrical idle was entered with symbols still queued: they are delivered (padded) over the next slots, not dropped.
    flushing: bool,
}

/// Pad a receive queue with logical idle data symbols up to a whole number of `w`-symbol words.
fn pad_to_word(q: &mut VecDeque<(u8, bool, u8)>, w: usize) {
    while q.len() % w != 0 {
        q.push_back((0, false, 0));
    }
}

/// What one lane of the PHY keeps for itself: PowerDown and receiver detect (a PowerDown change or a TxDetectRx request is served for
/// the lane that made it, and its PhyStatus pulse is that lane's), RxStandby, RxPolarity and the lane's own message bus with its
/// register file (Rev 7.1 section 10, Table 10-1: these are per-lane signals; Rate, Width, Reset# and the PCLK handshake are shared).
struct LaneCtl {
    power: u8,
    seen_power: u8,
    seen_detect: bool,
    detect_result: Option<u8>,
    /// Power and detect requests of this lane, oldest first, with their latency countdown.
    pending: VecDeque<(Req, u32)>,
    phy_status: bool,
    status_hold: u32,
    standby_status: bool,
    polarity: bool,
    mb_dec: mbus::Decoder,
    mb_tx: mbus::Sender,
    mb_wbuf: Vec<(u16, u8)>,
    mb_acks: VecDeque<(u32, Msg)>,
    regs: HashMap<u16, u8>,
}

impl LaneCtl {
    fn new() -> Self {
        LaneCtl {
            power: pd::P1,
            seen_power: pd::P1,
            seen_detect: false,
            detect_result: None,
            pending: VecDeque::new(),
            phy_status: true,
            status_hold: 0,
            standby_status: true,
            polarity: false,
            mb_dec: mbus::Decoder::default(),
            mb_tx: mbus::Sender::default(),
            mb_wbuf: Vec::new(),
            mb_acks: VecDeque::new(),
            regs: HashMap::new(),
        }
    }

    /// Reset# asserted: everything but PhyStatus (which stays high until the reset completes) returns to its reset value.
    fn reset(&mut self) {
        let ps = self.phy_status;
        *self = LaneCtl::new();
        self.phy_status = ps;
    }
}

pub struct Phy {
    pub cfg: PhyCfg,
    runner: Runner,
    last_out: PinsOut,
    cycle: u64,
    // shared state (Rate, Width, Reset#)
    rate: u8,
    width: u8,
    in_reset: bool,
    reset_left: u32,
    /// The rate / width request (shared signals: read from lane 0), with its latency countdown.
    pending_rate: VecDeque<(Req, u32)>,
    seen_rate: (u8, u8),
    phase: u32,
    tx_q: VecDeque<TxWord>,
    enc: Vec<Encoder>,
    dec: Vec<Decoder>,
    rx: Vec<RxLane>,
    ln: Vec<LaneCtl>,
    skp_hold: u32,
    // output registers
    out: Vec<PhySigs>,
    rxdv_phase: u32,
    pub underruns: u64,
    pub words_sent: u64,
    pclk_ok: bool,
    /// Symbols carried per byte position of the data-path word, summed over the lanes (data and K characters): transmitted (non-idle
    /// words from the MAC) and delivered to the MAC. A byte position above 0 that stays at zero never carried a real symbol.
    pub tx_sym: [u64; 4],
    pub tx_k: [u64; 4],
    pub rx_sym: [u64; 4],
    pub rx_k: [u64; 4],
    /// What the PHY last put on each lane's line towards the partner: the 10-bit code group and whether the transmitter was idle
    /// (the last symbol of the last word); for tests of the per-lane controls.
    pub link_tx: Vec<(u16, bool)>,
}

impl Phy {
    pub fn new(cfg: PhyCfg, partner: Make) -> Self {
        let lanes = cfg.lanes;
        let params = pcievhost::bus::Params { node: 1, link_width: lanes as u32, endpoint: 1, disable_scrambling: 0, disable_8b10b: 0 };
        let runner = Runner::new(params, partner);
        let mut last_out = PinsOut::default();
        last_out.elec_idle_out = 0xffff;
        Phy {
            runner,
            last_out,
            cycle: 0,
            rate: 0,
            width: 0,
            in_reset: true,
            reset_left: 0,
            pending_rate: VecDeque::new(),
            seen_rate: (0, 0),
            phase: 0,
            tx_q: VecDeque::new(),
            enc: (0..lanes).map(Encoder::new).collect(),
            dec: vec![Decoder::default(); lanes],
            rx: vec![RxLane { idle: true, ..Default::default() }; lanes],
            ln: (0..lanes).map(|_| LaneCtl::new()).collect(),
            skp_hold: 0,
            out: vec![PhySigs { rx_elec_idle: true, phy_status: true, rx_standby_status: true, ..Default::default() }; lanes],
            rxdv_phase: 0,
            underruns: 0,
            words_sent: 0,
            pclk_ok: false,
            tx_sym: [0; 4],
            tx_k: [0; 4],
            rx_sym: [0; 4],
            rx_k: [0; 4],
            link_tx: vec![(0, true); lanes],
            cfg,
        }
    }

    fn n(&self) -> u32 {
        n_or_1(self.cfg.pclk_mhz, self.width, self.rate)
    }

    fn reset_state(&mut self) {
        self.rate = 0;
        self.width = 0;
        self.pending_rate.clear();
        self.seen_rate = (0, 0);
        self.phase = 0;
        self.tx_q.clear();
        for e in &mut self.enc {
            e.reset();
        }
        for d in &mut self.dec {
            d.reset();
        }
        for r in &mut self.rx {
            *r = RxLane { idle: true, ..Default::default() };
        }
        for l in &mut self.ln {
            l.reset();
        }
        self.pclk_ok = false;
        self.rxdv_phase = 0;
    }

    /// PowerDown state of lane `l` (tests).
    pub fn lane_power(&self, l: usize) -> u8 {
        self.ln[l].power
    }

    /// RxPolarity of lane `l`, set through that lane's message bus (tests).
    pub fn lane_polarity(&self, l: usize) -> bool {
        self.ln[l].polarity
    }

    /// A register of lane `l`'s PIPE register file (tests).
    pub fn lane_reg(&self, l: usize, addr: u16) -> Option<u8> {
        self.ln[l].regs.get(&addr).copied()
    }

    /// One PCLK rising edge: the MAC's signals in, the PHY's signals out (registered, visible after this edge).
    pub fn tick(&mut self, mac: &[MacSigs]) -> Vec<PhySigs> {
        assert_eq!(mac.len(), self.cfg.lanes);
        self.cycle += 1;
        let lanes = self.cfg.lanes;
        // the shared signals (Reset#, Rate, Width, PCLK handshake) are read from lane 0: a MAC must drive them alike on every lane
        let m0 = mac[0];
        let mut pulse = vec![false; lanes];

        // ---- reset
        if !m0.reset_n {
            if !self.in_reset {
                self.reset_state();
            }
            self.in_reset = true;
            // Width (and the PCLK rate) strapped while Reset# is asserted is the initial configuration, not a request
            if width_bytes(m0.width).is_some() {
                self.width = m0.width;
                self.seen_rate = (m0.rate, m0.width);
            }
            self.reset_left = self.cfg.reset_cycles;
            for l in &mut self.ln {
                l.phy_status = true;
            }
        } else if self.in_reset {
            if self.reset_left > 0 {
                self.reset_left -= 1;
            }
            if self.reset_left == 0 {
                self.in_reset = false;
                for l in &mut self.ln {
                    l.phy_status = false;
                }
            }
        }

        if !self.in_reset {
            // ---- requests: PowerDown and receiver detect per lane, Rate / Width shared
            for (l, m) in mac.iter().enumerate() {
                let ln = &mut self.ln[l];
                if m.power_down != ln.seen_power {
                    ln.seen_power = m.power_down;
                    ln.pending.push_back((Req::Power(m.power_down), self.cfg.pwr_latency));
                }
                if m.tx_detect_rx && !ln.seen_detect && (ln.power == pd::P1 || ln.power == pd::P2) && m.tx_elec_idle {
                    ln.pending.push_back((Req::Detect, self.cfg.detect_latency));
                }
                if !m.tx_detect_rx {
                    ln.detect_result = None;
                }
                ln.seen_detect = m.tx_detect_rx;
            }
            if (m0.rate, m0.width) != self.seen_rate {
                self.seen_rate = (m0.rate, m0.width);
                if m0.rate <= self.cfg.max_rate && width_bytes(m0.width).is_some() {
                    self.pending_rate.push_back((Req::Rate(m0.rate, m0.width), self.cfg.rate_latency));
                }
            }

            // ---- the oldest request of each queue counts down
            let mut hold_for_ack = false;
            if let Some((Req::Rate(..), 0 | 1)) = self.pending_rate.front() {
                if self.cfg.pclk_input {
                    self.pclk_ok = true;
                    // PclkChangeAck is a per-lane signal: the change goes ahead when every lane acknowledged it
                    hold_for_ack = !mac.iter().all(|m| m.pclk_change_ack);
                }
            }
            if let (false, Some((req, left))) = (hold_for_ack, self.pending_rate.front_mut()) {
                if *left > 0 {
                    *left -= 1;
                }
                if *left == 0 {
                    let req = *req;
                    self.pending_rate.pop_front();
                    if let Req::Rate(r, w) = req {
                        self.rate = r;
                        self.width = w;
                        self.phase = 0;
                        self.tx_q.clear();
                        self.rxdv_phase = 0;
                        // the rate change completes on every lane: one PhyStatus pulse each
                        if !self.cfg.faults.no_phystatus_rate {
                            pulse.iter_mut().for_each(|p| *p = true);
                        }
                        self.pclk_ok = false;
                    }
                }
            }
            for (l, ln) in self.ln.iter_mut().enumerate() {
                if let Some((req, left)) = ln.pending.front_mut() {
                    if *left > 0 {
                        *left -= 1;
                    }
                    if *left == 0 {
                        let req = *req;
                        ln.pending.pop_front();
                        match req {
                            Req::Power(p) => {
                                ln.power = p;
                                pulse[l] = true;
                            }
                            Req::Detect => {
                                let bad = self.cfg.faults.detect_bad_rxstatus;
                                ln.detect_result = Some(if bad { 5 } else { 3 });
                                pulse[l] = true;
                            }
                            Req::Rate(..) => {}
                        }
                    }
                }
            }
        }
        let f = self.cfg.faults.clone();
        if !self.in_reset {
            for (l, ln) in self.ln.iter_mut().enumerate() {
                if pulse[l] {
                    ln.phy_status = true;
                    ln.status_hold = if f.phystatus_two_cycles { 1 } else { 0 };
                } else if ln.status_hold > 0 {
                    ln.status_hold -= 1;
                    ln.phy_status = true;
                } else if Some(self.cycle) == f.spurious_phystatus_at {
                    ln.phy_status = true;
                } else {
                    ln.phy_status = false;
                }
            }
        }

        // ---- message buses (slaves, one per lane)
        for l in 0..lanes {
            self.mbus_step(l, mac[l].m2p, &f);
        }

        // ---- transmit side: accept a word on TxDataValid (shared qualifier); TxElecIdle and TxCompliance are per lane
        if !self.in_reset && m0.tx_data_valid {
            let w = width_bytes(self.width).unwrap_or(1) as usize;
            let mut sym = Vec::new();
            for l in 0..lanes {
                let mut a = [(0u8, false); 4];
                for (i, s) in a.iter_mut().enumerate().take(w) {
                    *s = ((mac[l].tx_data >> (8 * i)) as u8, mac[l].tx_data_k >> i & 1 != 0);
                }
                sym.push(a);
            }
            if self.tx_q.len() >= 8 {
                self.tx_q.pop_front();
            }
            self.tx_q.push_back(TxWord { sym, idle: mac.iter().map(|m| m.tx_elec_idle).collect(), compliance: mac.iter().map(|m| m.tx_compliance).collect() });
        }

        // ---- the symbol time base
        let n = self.n();
        let mut rx_word: Option<Vec<(u32, u8, u8, bool)>> = None;
        if self.phase % n == 0 {
            rx_word = Some(self.slot(&m0, &f));
        }
        self.phase = self.phase.wrapping_add(1);

        // ---- standby status
        for (l, ln) in self.ln.iter_mut().enumerate() {
            if !f.standby_status_stuck {
                ln.standby_status = mac[l].rx_standby;
            }
        }

        // ---- outputs
        for l in 0..lanes {
            let rx_on = !self.in_reset && self.ln[l].power == pd::P0 && !mac[l].rx_standby;
            let o = &mut self.out[l];
            o.phy_status = self.ln[l].phy_status;
            o.pclk_change_ok = self.pclk_ok;
            o.rx_standby_status = self.ln[l].standby_status;
            o.p2m = self.ln[l].mb_tx.next();
            if let Some(w) = &rx_word {
                let (d, kk, st, valid) = w[l];
                // RxElecIdle shows in a slot that delivers no word: no RxValid during RxElecIdle (a flushed partial word goes first)
                o.rx_elec_idle = self.rx[l].idle && !valid;
                o.rx_valid = rx_on && valid;
                if o.rx_valid {
                    o.rx_data = d;
                    o.rx_data_k = kk;
                }
                o.rx_status = if o.rx_valid { st } else { 0 };
                o.rx_data_valid = if n == 1 {
                    true
                } else {
                    // strobe exactly while the word is fresh; not while RxValid is low
                    let slow = f.rxdv_wrong_rate && (self.cycle / u64::from(n)) % 2 == 1;
                    o.rx_valid && !slow || (f.rxdv_without_rxvalid && !o.rx_valid)
                };
            } else {
                o.rx_data_valid = n == 1;
                if n > 1 {
                    o.rx_data_valid = false;
                }
                o.rx_status = if f.skp_status_two_cycles && (1..=2).contains(&o.rx_status) { o.rx_status } else { 0 };
            }
            if let Some(r) = self.ln[l].detect_result {
                o.rx_status = if self.cfg.rx_present >> l & 1 != 0 { r } else { 0 };
            }
            if f.rxvalid_in_idle && l == 0 && self.cycle > 300 && self.cycle % 50 == 0 {
                o.rx_elec_idle = true;
                o.rx_valid = true;
            }
        }
        self.skp_hold = if rx_word.is_some() && self.out[0].rx_status != 0 { 1 } else { 0 };
        self.out.clone()
    }

    /// One symbol-time word: pop the transmit queue, run the partner, deliver per lane (data, k, status, valid).
    fn slot(&mut self, m0: &MacSigs, f: &PhyFaults) -> Vec<(u32, u8, u8, bool)> {
        let lanes = self.cfg.lanes;
        let w = width_bytes(self.width).unwrap_or(1) as usize;
        let word = self.tx_q.pop_front();
        if word.is_none() {
            self.underruns += 1;
        } else {
            self.words_sent += 1;
        }
        // electrical idle per lane: a lane without a word is idle
        let idle: Vec<bool> = (0..lanes).map(|l| word.as_ref().map(|x| x.idle[l]).unwrap_or(true)).collect();
        if let Some(wd) = &word {
            for l in 0..lanes {
                if idle[l] {
                    continue;
                }
                for i in 0..w {
                    self.tx_sym[i] += 1;
                    self.tx_k[i] += u64::from(wd.sym[l][i].1);
                }
            }
        }
        let mut got: Vec<Vec<(u16, bool)>> = vec![Vec::new(); lanes];
        for i in 0..w {
            let mut pins = PinsIn { not_reset: m0.reset_n, ..Default::default() };
            for l in 0..lanes {
                if !idle[l] {
                    let (b, kk) = word.as_ref().unwrap().sym[l][i];
                    if i == 0 && word.as_ref().unwrap().compliance[l] {
                        self.enc[l].set_negative();
                    }
                    pins.link_in[l] = self.enc[l].encode(b, kk);
                }
                self.link_tx[l] = (pins.link_in[l], idle[l]);
            }
            pins.elec_idle_in = (0..lanes).filter(|&l| idle[l]).fold(0u16, |a, l| a | 1 << l);
            let po = self.runner.clock(pins);
            self.last_out = po;
            for l in 0..lanes {
                let pidle = po.elec_idle_out >> l & 1 != 0;
                got[l].push((po.link_out[l], pidle));
            }
        }
        let mut res = Vec::new();
        for l in 0..lanes {
            let polarity = self.ln[l].polarity;
            for &(code, pidle) in &got[l] {
                let rl = &mut self.rx[l];
                if pidle || code == 0 && !rl.locked && pidle {
                    if !rl.idle && rl.locked {
                        // electrical idle entered in the middle of a word: the symbols already received (the end of an electrical
                        // idle ordered set) are delivered, padded with logical idle to a whole word, before RxElecIdle shows
                        pad_to_word(&mut rl.q, w);
                        rl.flushing = true;
                    } else if !rl.flushing {
                        rl.q.clear();
                    }
                    rl.idle = true;
                    rl.locked = false;
                    self.dec[l].reset();
                    continue;
                }
                rl.idle = false;
                rl.flushing = false;
                let code = if polarity { code ^ 0x3ff } else { code };
                match self.dec[l].decode(code) {
                    Rx::Sym { byte, k: kk } => {
                        if !rl.locked && kk && byte == k::COM {
                            rl.locked = true;
                        }
                        if rl.locked {
                            rl.q.push_back((byte, kk, 0));
                        }
                    }
                    Rx::DispErr { byte, k: kk } => {
                        if rl.locked {
                            rl.q.push_back((byte, kk, rxs::DISP_ERR));
                        }
                    }
                    Rx::DecodeErr => {
                        if rl.locked {
                            rl.q.push_back((0xff, false, rxs::DECODE_ERR));
                        }
                    }
                }
            }
            // elastic buffer test knob (one-symbol data path only): once per SKP ordered set
            let rl = &mut self.rx[l];
            if !(rl.q.front().is_some_and(|x| x.0 == k::COM && x.1 || x.0 == k::SKP && x.1)) {
                rl.adj_done = false;
            }
            if self.cfg.skp_adjust != 0 && w == 1 && !rl.adj_done && rl.q.len() >= 2 && rl.q[0].0 == k::COM && rl.q[0].1 && rl.q[1].0 == k::SKP && rl.q[1].1 {
                if self.cfg.skp_adjust < 0 && rl.q.len() >= 4 {
                    rl.q.remove(1);
                    rl.pend_status = rxs::SKP_REMOVED;
                    rl.adj_done = true;
                } else if self.cfg.skp_adjust > 0 {
                    rl.q.insert(1, (k::SKP, true, 0));
                    rl.pend_status = rxs::SKP_ADDED;
                    rl.adj_done = true;
                }
            }
            // deliver a word if enough symbols are queued
            let need = w + if self.cfg.skp_adjust != 0 { 3 } else { 0 };
            if rl.q.len() >= need {
                let (mut d, mut kk, mut st) = (0u32, 0u8, 0u8);
                for i in 0..w {
                    let (b, k2, s) = rl.q.pop_front().unwrap();
                    d |= u32::from(b) << (8 * i);
                    kk |= u8::from(k2) << i;
                    self.rx_sym[i] += 1;
                    self.rx_k[i] += u64::from(k2);
                    if st == 0 {
                        st = s;
                    }
                }
                if rl.pend_status != 0 && d & 0xff == u32::from(k::COM) && kk & 1 != 0 {
                    st = rl.pend_status;
                    rl.pend_status = 0;
                }
                if rl.q.is_empty() {
                    rl.flushing = false;
                }
                res.push((d, kk, st, true));
            } else {
                if rl.flushing {
                    // too few symbols left to make a word (the elastic buffer knob wants a look-ahead): nothing to deliver
                    rl.q.clear();
                    rl.flushing = false;
                }
                res.push((0, 0, 0, false));
            }
        }
        let _ = f;
        res
    }

    fn mbus_step(&mut self, l: usize, m2p: u8, f: &PhyFaults) {
        if self.in_reset {
            return;
        }
        let cycle = self.cycle;
        let lat = self.cfg.mb_ack_latency;
        let ln = &mut self.ln[l];
        // scheduled responses
        let mut due = Vec::new();
        for a in ln.mb_acks.iter_mut() {
            if a.0 > 0 {
                a.0 -= 1;
            }
        }
        while ln.mb_acks.front().is_some_and(|a| a.0 == 0) {
            due.push(ln.mb_acks.pop_front().unwrap().1);
        }
        for m in due {
            ln.mb_tx.send(m);
        }
        if Some(cycle) == f.spurious_write_ack_at {
            ln.mb_tx.send(Msg::WriteAck);
        }
        match ln.mb_dec.push(m2p) {
            Dec::Msg(Msg::WriteU { addr, data }) => ln.mb_wbuf.push((addr, data)),
            Dec::Msg(Msg::WriteC { addr, data }) => {
                ln.mb_wbuf.push((addr, data));
                let w = std::mem::take(&mut ln.mb_wbuf);
                for (a, d) in w {
                    ln.regs.insert(a, d);
                    if a == 0x3 {
                        ln.polarity = d & 2 != 0;
                    }
                }
                if !f.no_write_ack {
                    ln.mb_acks.push_back((lat, Msg::WriteAck));
                }
            }
            Dec::Msg(Msg::Read { addr }) => {
                let d = ln.regs.get(&addr).copied().unwrap_or(0);
                ln.mb_acks.push_back((lat, Msg::ReadCpl { data: d }));
            }
            _ => {}
        }
    }

    /// The pins of the partner node as of its last clock (for traces).
    pub fn partner_pins(&self) -> &PinsOut {
        &self.last_out
    }
    pub fn rate(&self) -> u8 {
        self.rate
    }
    /// PowerDown state of lane 0.
    pub fn power(&self) -> u8 {
        self.ln[0].power
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_partial_word_is_padded_with_logical_idle() {
        let mut q: VecDeque<(u8, bool, u8)> = VecDeque::new();
        q.push_back((k::IDL, true, 0));
        q.push_back((k::IDL, true, 0));
        pad_to_word(&mut q, 4);
        assert_eq!(q.len(), 4);
        assert_eq!(q.iter().filter(|x| x.0 == 0 && !x.1).count(), 2);
        pad_to_word(&mut q, 4);
        assert_eq!(q.len(), 4, "a whole word is left alone");
        let mut one = VecDeque::from(vec![(1u8, false, 0u8)]);
        pad_to_word(&mut one, 1);
        assert_eq!(one.len(), 1);
    }
}
