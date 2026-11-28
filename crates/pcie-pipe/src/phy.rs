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
    idle: bool,
    compliance: bool,
}

#[derive(Default, Clone)]
struct RxLane {
    locked: bool,
    q: VecDeque<(u8, bool, u8)>,
    idle: bool,
    adj_done: bool,
    pend_status: u8,
}

pub struct Phy {
    pub cfg: PhyCfg,
    runner: Runner,
    last_out: PinsOut,
    cycle: u64,
    // state
    power: u8,
    rate: u8,
    width: u8,
    in_reset: bool,
    reset_left: u32,
    pending: VecDeque<(Req, u32)>,
    seen_power: u8,
    seen_rate: (u8, u8),
    seen_detect: bool,
    phase: u32,
    tx_q: VecDeque<TxWord>,
    enc: Vec<Encoder>,
    dec: Vec<Decoder>,
    rx: Vec<RxLane>,
    polarity: bool,
    phy_status: bool,
    status_hold: u32,
    detect_result: Option<u8>,
    standby_status: bool,
    standby_hist: u8,
    skp_hold: u32,
    // message bus
    mb_dec: mbus::Decoder,
    mb_tx: mbus::Sender,
    mb_wbuf: Vec<(u16, u8)>,
    mb_acks: VecDeque<(u32, Msg)>,
    regs: HashMap<u16, u8>,
    // output registers
    out: Vec<PhySigs>,
    rxdv_phase: u32,
    pub underruns: u64,
    pub words_sent: u64,
    pclk_ok: bool,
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
            power: pd::P1,
            rate: 0,
            width: 0,
            in_reset: true,
            reset_left: 0,
            pending: VecDeque::new(),
            seen_power: pd::P1,
            seen_rate: (0, 0),
            seen_detect: false,
            phase: 0,
            tx_q: VecDeque::new(),
            enc: (0..lanes).map(Encoder::new).collect(),
            dec: vec![Decoder::default(); lanes],
            rx: vec![RxLane { idle: true, ..Default::default() }; lanes],
            polarity: false,
            phy_status: true,
            status_hold: 0,
            detect_result: None,
            standby_status: true,
            standby_hist: 0,
            skp_hold: 0,
            mb_dec: mbus::Decoder::default(),
            mb_tx: mbus::Sender::default(),
            mb_wbuf: Vec::new(),
            mb_acks: VecDeque::new(),
            regs: HashMap::new(),
            out: vec![PhySigs { rx_elec_idle: true, phy_status: true, rx_standby_status: true, ..Default::default() }; lanes],
            rxdv_phase: 0,
            underruns: 0,
            words_sent: 0,
            pclk_ok: false,
            cfg,
        }
    }

    fn n(&self) -> u32 {
        n_or_1(self.cfg.pclk_mhz, self.width, self.rate)
    }

    fn reset_state(&mut self) {
        self.power = pd::P1;
        self.rate = 0;
        self.width = 0;
        self.pending.clear();
        self.seen_power = pd::P1;
        self.seen_rate = (0, 0);
        self.seen_detect = false;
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
        self.polarity = false;
        self.pclk_ok = false;
        self.detect_result = None;
        self.mb_dec.reset();
        self.mb_tx.reset();
        self.mb_wbuf.clear();
        self.mb_acks.clear();
        self.regs.clear();
        self.rxdv_phase = 0;
    }

    /// One PCLK rising edge: the MAC's signals in, the PHY's signals out (registered, visible after this edge).
    pub fn tick(&mut self, mac: &[MacSigs]) -> Vec<PhySigs> {
        assert_eq!(mac.len(), self.cfg.lanes);
        self.cycle += 1;
        let m0 = mac[0];
        let mut pulse = false;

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
            self.phy_status = true;
        } else if self.in_reset {
            if self.reset_left > 0 {
                self.reset_left -= 1;
            }
            if self.reset_left == 0 {
                self.in_reset = false;
                self.phy_status = false;
            }
        }

        if !self.in_reset {
            // ---- requests
            if m0.power_down != self.seen_power {
                self.seen_power = m0.power_down;
                self.pending.push_back((Req::Power(m0.power_down), self.cfg.pwr_latency));
            }
            if (m0.rate, m0.width) != self.seen_rate {
                self.seen_rate = (m0.rate, m0.width);
                if m0.rate <= self.cfg.max_rate && width_bytes(m0.width).is_some() {
                    self.pending.push_back((Req::Rate(m0.rate, m0.width), self.cfg.rate_latency));
                }
            }
            if m0.tx_detect_rx && !self.seen_detect && (self.power == pd::P1 || self.power == pd::P2) && m0.tx_elec_idle {
                self.pending.push_back((Req::Detect, self.cfg.detect_latency));
            }
            if !m0.tx_detect_rx {
                self.detect_result = None;
            }
            self.seen_detect = m0.tx_detect_rx;

            // ---- the oldest request counts down
            let mut hold_for_ack = false;
            if let Some((Req::Rate(..), 0 | 1)) = self.pending.front() {
                if self.cfg.pclk_input {
                    self.pclk_ok = true;
                    hold_for_ack = !m0.pclk_change_ack;
                }
            }
            if let (false, Some((req, left))) = (hold_for_ack, self.pending.front_mut()) {
                if *left > 0 {
                    *left -= 1;
                }
                if *left == 0 {
                    let req = *req;
                    self.pending.pop_front();
                    match req {
                        Req::Power(p) => {
                            self.power = p;
                            pulse = true;
                        }
                        Req::Rate(r, w) => {
                            self.rate = r;
                            self.width = w;
                            self.phase = 0;
                            self.tx_q.clear();
                            self.rxdv_phase = 0;
                            pulse = !self.cfg.faults.no_phystatus_rate;
                            self.pclk_ok = false;
                        }
                        Req::Detect => {
                            let bad = self.cfg.faults.detect_bad_rxstatus;
                            self.detect_result = Some(if bad { 5 } else { 3 });
                            pulse = true;
                        }
                    }
                }
            }
        }
        let f = self.cfg.faults.clone();
        if !self.in_reset {
            if pulse {
                self.phy_status = true;
                self.status_hold = if f.phystatus_two_cycles { 1 } else { 0 };
            } else if self.status_hold > 0 {
                self.status_hold -= 1;
                self.phy_status = true;
            } else if Some(self.cycle) == f.spurious_phystatus_at {
                self.phy_status = true;
            } else {
                self.phy_status = false;
            }
        }

        // ---- message bus (slave)
        self.mbus_step(m0.m2p, &f);

        // ---- transmit side: accept a word on TxDataValid
        if !self.in_reset && m0.tx_data_valid {
            let w = width_bytes(self.width).unwrap_or(1) as usize;
            let mut sym = Vec::new();
            for l in 0..self.cfg.lanes {
                let mut a = [(0u8, false); 4];
                for (i, s) in a.iter_mut().enumerate().take(w) {
                    *s = ((mac[l].tx_data >> (8 * i)) as u8, mac[l].tx_data_k >> i & 1 != 0);
                }
                sym.push(a);
            }
            if self.tx_q.len() >= 8 {
                self.tx_q.pop_front();
            }
            self.tx_q.push_back(TxWord { sym, idle: m0.tx_elec_idle, compliance: m0.tx_compliance });
        }

        // ---- the symbol time base
        let n = self.n();
        let mut rx_word: Option<Vec<(u32, u8, u8, bool)>> = None;
        if self.phase % n == 0 {
            rx_word = Some(self.slot(&m0, &f));
        }
        self.phase = self.phase.wrapping_add(1);

        // ---- standby status
        self.standby_hist = (self.standby_hist << 1) | u8::from(m0.rx_standby);
        if !f.standby_status_stuck {
            self.standby_status = m0.rx_standby;
        }

        // ---- outputs
        let rx_on = !self.in_reset && self.power == pd::P0 && !m0.rx_standby;
        for l in 0..self.cfg.lanes {
            let o = &mut self.out[l];
            o.phy_status = self.phy_status;
            o.pclk_change_ok = self.pclk_ok;
            o.rx_standby_status = self.standby_status;
            o.p2m = if l == 0 { self.mb_tx.next() } else { 0 };
            if let Some(w) = &rx_word {
                let (d, kk, st, valid) = w[l];
                o.rx_elec_idle = self.rx[l].idle;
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
            if let Some(r) = self.detect_result {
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
        let idle = word.as_ref().map(|x| x.idle).unwrap_or(true);
        let mut got: Vec<Vec<(u16, bool)>> = vec![Vec::new(); lanes];
        for i in 0..w {
            let mut pins = PinsIn { not_reset: m0.reset_n, ..Default::default() };
            for l in 0..lanes {
                if !idle {
                    let (b, kk) = word.as_ref().unwrap().sym[l][i];
                    if l == 0 && i == 0 && word.as_ref().unwrap().compliance {
                        self.enc[l].set_negative();
                    }
                    pins.link_in[l] = self.enc[l].encode(b, kk);
                }
            }
            pins.elec_idle_in = if idle { ((1u32 << lanes) - 1) as u16 } else { 0 };
            let po = self.runner.clock(pins);
            self.last_out = po;
            for l in 0..lanes {
                let pidle = po.elec_idle_out >> l & 1 != 0;
                got[l].push((po.link_out[l], pidle));
            }
        }
        let mut res = Vec::new();
        for l in 0..lanes {
            for &(code, pidle) in &got[l] {
                let rl = &mut self.rx[l];
                if pidle || code == 0 && !rl.locked && pidle {
                    rl.idle = true;
                    rl.locked = false;
                    rl.q.clear();
                    self.dec[l].reset();
                    continue;
                }
                rl.idle = false;
                let code = if self.polarity { code ^ 0x3ff } else { code };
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
                    if st == 0 {
                        st = s;
                    }
                }
                if rl.pend_status != 0 && d & 0xff == u32::from(k::COM) && kk & 1 != 0 {
                    st = rl.pend_status;
                    rl.pend_status = 0;
                }
                res.push((d, kk, st, true));
            } else {
                res.push((0, 0, 0, false));
            }
        }
        let _ = f;
        res
    }

    fn mbus_step(&mut self, m2p: u8, f: &PhyFaults) {
        if self.in_reset {
            return;
        }
        // scheduled responses
        let mut due = Vec::new();
        for a in self.mb_acks.iter_mut() {
            if a.0 > 0 {
                a.0 -= 1;
            }
        }
        while self.mb_acks.front().is_some_and(|a| a.0 == 0) {
            due.push(self.mb_acks.pop_front().unwrap().1);
        }
        for m in due {
            self.mb_tx.send(m);
        }
        if Some(self.cycle) == f.spurious_write_ack_at {
            self.mb_tx.send(Msg::WriteAck);
        }
        match self.mb_dec.push(m2p) {
            Dec::Msg(Msg::WriteU { addr, data }) => self.mb_wbuf.push((addr, data)),
            Dec::Msg(Msg::WriteC { addr, data }) => {
                self.mb_wbuf.push((addr, data));
                let w = std::mem::take(&mut self.mb_wbuf);
                for (a, d) in w {
                    self.regs.insert(a, d);
                    if a == 0x3 {
                        self.polarity = d & 2 != 0;
                    }
                }
                if !f.no_write_ack {
                    self.mb_acks.push_back((self.cfg.mb_ack_latency, Msg::WriteAck));
                }
            }
            Dec::Msg(Msg::Read { addr }) => {
                let d = self.regs.get(&addr).copied().unwrap_or(0);
                self.mb_acks.push_back((self.cfg.mb_ack_latency, Msg::ReadCpl { data: d }));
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
    pub fn power(&self) -> u8 {
        self.power
    }
}
