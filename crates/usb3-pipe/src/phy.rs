// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The PIPE USB PHY model (Gen 1, 8-bit, one symbol per PCLK): 8b/10b, LFPS envelope, receiver detect, power states P0..P3, polarity inversion, symbol lock. The line side
//! is [`LineItem`] per symbol time (idle / LFPS / 10-bit code group) plus the far end's receiver-termination state for receiver detect.
//! Choices not fixed by PIPE are marked "defined here": symbol lock = first COM after electrical idle (symbols before it are dropped with RxValid low), no elastic
//! buffer (both ends run one clock), PhyStatus is high during reset and drops `reset_cycles` after Reset# is released, fixed latencies in PCLK cycles below.

use crate::pipe::*;
use std::collections::VecDeque;
use usb3::checker::LineItem;
use usb3::code::*;
use usb3::sym::Sym;

/// Fixed latencies in PCLK cycles (1 cycle = 2 ns). All are well inside the PIPE limits (LFPS reflect 120 ns = 60 cycles, P1 -> P0 300 ns, LFPS transmit 100 ns).
#[derive(Clone, Copy, Debug)]
pub struct PhyTiming {
    pub reset_cycles: u32,
    pub power_change: u32,
    pub p3_change: u32,
    pub detect: u32,
    /// Receive pipeline depth (reflection of LFPS on RxElecIdle and of data on RxData).
    pub rx_latency: usize,
    /// Transmit pipeline depth (LFPS or data on the line after the MAC's request).
    pub tx_latency: usize,
}

impl Default for PhyTiming {
    fn default() -> Self {
        PhyTiming { reset_cycles: 8, power_change: 6, p3_change: 24, detect: 20, rx_latency: 6, tx_latency: 2 }
    }
}

/// Defects the model can be told to have (for the checker's negative tests).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum PhyFault {
    #[default]
    None,
    /// RxElecIdle reflects LFPS only after 200 cycles.
    LfpsRxLate,
    /// The LFPS transmit path starts 100 cycles late.
    LfpsTxLate,
    /// Receiver detect reports "present" whatever the far end does.
    DetectAlwaysPresent,
    /// Receiver detect never raises PhyStatus.
    DetectNoStatus,
    /// 10 GT/s: RxSyncHeader of a control block reads 0101b (neither block header).
    RxBadSyncHeader,
    /// 10 GT/s: RxStartBlock is asserted on every byte.
    RxStartEveryByte,
    /// 10 GT/s: one symbol of a data block is put on the line as a control symbol (the 2000th data symbol transmitted) (rule U3-G8 of the link checker).
    TxBlockMix,
    /// 10 GT/s: one symbol of a control block (the 55th control symbol transmitted: inside the TSEQ stream) is put on the line as a data symbol (rule U3-G8 of the link checker).
    TxBlockMixCtl,
    /// 10 GT/s: one bit of an unencoded compliance pattern (the first bit of the 5001st symbol time of the pattern run) is inverted (rule U3-Q1).
    TxPatBit,
    /// SerDes architecture: one original-PIPE RxStatus code (SKP removed) while receiving (rule P71-SDS-02).
    SerdesRxStatus,
}

pub struct Phy {
    pub t: PhyTiming,
    pub fault: PhyFault,
    reset_cnt: u32,
    pd: u8,
    pending: Option<(u8, u32)>,
    detect_left: Option<u32>,
    detect_done: bool,
    detect_code: u8,
    // tx
    txq: VecDeque<LineItem>,
    rd_tx: Rd,
    // rx
    rxq: VecDeque<PhySigs>,
    rd_rx: Rd,
    rd_free: bool,
    lock: bool,
    lfps_rx_n: u32,
    pub term_out: bool,
    // 10 GT/s block mode
    rate: u8,
    rate_pending: Option<(u8, u32)>,
    tx_ctl: bool,
    rx_pos: usize,
    rx_ctl: bool,
    rx_skp_end: Option<usize>,
    /// 10 GT/s: symbols that arrived while the PHY was not yet at 10 GT/s (symbol lock holds them, in order, until the rate change completes).
    rx2: VecDeque<Sym>,
    tx_data_syms: u64,
    tx_ctl_syms: u64,
    /// TxOnesZeros: groups sent in the current run and whether the run is ones.
    oz_n: usize,
    oz_ones: bool,
    /// The unencoded pattern generator (CP10..CP16) and the symbol times sent since the pattern mode started.
    pat: usb3::comp::PatGen,
    pat_ticks: u64,
    /// The receive pair of this lane is swapped on the board (a physical property, set by the test bench): every bit that arrives is the complement of the bit sent, until the MAC
    /// asserts RxPolarity (PIPE 8.17: the PHY inverts the received data while RxPolarity is asserted). USB3 6.4.2, 6.13.7.
    pub pair_swapped: bool,
    /// Test hook (a bit error on the line): the header bits of the next received data block are XORed with this mask before they are passed on (`RxSyncHeader`), PIPE 8.15: the PHY
    /// passes the raw header, the MAC handles the errors (USB3 6.3.2.4, 7.3.12).
    pub bh_inject: Option<u8>,
    /// Header errors injected so far.
    pub bh_injected: u32,
    /// SerDes architecture: consecutive code groups received (the recovered clock is stable after eight).
    serdes_rx_run: u32,
}

impl Phy {
    pub fn new(t: PhyTiming) -> Phy {
        let mut p = Phy {
            t,
            fault: PhyFault::None,
            reset_cnt: 0,
            pd: pd::P2,
            pending: None,
            detect_left: None,
            detect_done: false,
            detect_code: 0,
            txq: VecDeque::new(),
            rd_tx: Rd::Minus,
            rxq: VecDeque::new(),
            rd_rx: Rd::Minus,
            rd_free: true,
            lock: false,
            lfps_rx_n: 0,
            term_out: false,
            rate: 0,
            rate_pending: None,
            tx_ctl: false,
            rx_pos: 0,
            rx_ctl: false,
            rx_skp_end: None,
            rx2: VecDeque::new(),
            tx_data_syms: 0,
            tx_ctl_syms: 0,
            oz_n: 0,
            oz_ones: true,
            pat: Default::default(),
            pat_ticks: 0,
            pair_swapped: false,
            bh_inject: None,
            bh_injected: 0,
            serdes_rx_run: 0,
        };
        p.reset_queues();
        p
    }

    fn reset_queues(&mut self) {
        self.txq = vec![LineItem::Idle; self.t.tx_latency].into();
        self.rxq = vec![PhySigs { rx_elec_idle: true, ..Default::default() }; self.t.rx_latency].into();
    }

    pub fn power_state(&self) -> u8 {
        self.pd
    }

    /// The signalling rate in force (0: 5 GT/s, 1: 10 GT/s).
    pub fn rate(&self) -> u8 {
        self.rate
    }


    /// One received 128b/132b symbol at 10 GT/s: block framing (16 symbols per block, a SKP ordered set ends 3 symbols after its SKPEND), RxStartBlock / RxSyncHeader / RxDataValid.
    /// `inv`: the net polarity of the receive path (pair swapped XOR RxPolarity): the delivered bits are the complement of the bits sent, header bits included; the block grid
    /// (found by the PHY from the SYNC pattern, which is polarity independent) follows the symbol as sent.
    fn rx_sym2(&mut self, s: Sym, inv: bool, r: &mut PhySigs) {
        if self.rx_pos == 0 {
            self.rx_ctl = s.k;
            self.rx_skp_end = None;
            r.rx_start_block = true;
            r.rx_sync_header = if s.k != inv { 0b1100 } else { 0b0011 };
            if !s.k {
                if let Some(m) = self.bh_inject.take() {
                    r.rx_sync_header ^= m & 15;
                    r.rx_hdr_injected = true;
                    self.bh_injected += 1;
                }
            }
            if self.fault == PhyFault::RxBadSyncHeader && s.k {
                r.rx_sync_header = 0b0101;
            }
        }
        if self.fault == PhyFault::RxStartEveryByte {
            r.rx_start_block = true;
        }
        r.rx_valid = true;
        r.rx_elec_idle = false;
        r.rx_data_valid = true;
        r.rx_data = if inv { !s.d } else { s.d };
        r.rx_inverted = inv;
        self.rx_pos += 1;
        if self.rx_ctl && self.rx_skp_end.is_none() && self.rx_pos == 1 && s.d == 0xcc {
            self.rx_skp_end = Some(usize::MAX);
        }
        let done = match self.rx_skp_end {
            Some(usize::MAX) => {
                if s.d == 0x33 {
                    self.rx_skp_end = Some(self.rx_pos + 3);
                }
                false
            }
            Some(e) => self.rx_pos >= e,
            None => self.rx_pos == 16,
        };
        if done {
            self.rx_pos = 0;
        }
    }

    /// One PCLK: the MAC's signals and the line input (and the far end's termination) in, the PHY's signals and the line output out.
    pub fn tick(&mut self, m: &MacSigs, line_in: LineItem, far_term: bool) -> (PhySigs, LineItem) {
        let mut status = false;
        let mut rx_status_now = rxs::OK;
        if !m.reset_n {
            self.reset_cnt = 0;
            self.pd = m.power_down & 3;
            self.pending = None;
            self.detect_left = None;
            self.detect_done = false;
            self.lock = false;
            self.rd_free = true;
            self.rx2.clear();
            self.reset_queues();
            self.term_out = m.rx_termination;
            let out = PhySigs { phy_status: true, rx_elec_idle: true, ..Default::default() };
            return (out, LineItem::Idle);
        }
        if self.reset_cnt < self.t.reset_cycles {
            self.reset_cnt += 1;
            let out = PhySigs { phy_status: true, rx_elec_idle: true, ..Default::default() };
            return (out, LineItem::Idle);
        }
        self.term_out = m.rx_termination;
        // power state changes
        let target = m.power_down & 3;
        if let Some((tg, left)) = self.pending {
            if tg != target {
                self.pending = Some((target, self.t.power_change));
            } else if left <= 1 {
                self.pd = tg;
                self.pending = None;
                status = true;
            } else {
                self.pending = Some((tg, left - 1));
            }
        } else if target != self.pd {
            let lat = if target == pd::P3 || self.pd == pd::P3 { self.t.p3_change } else { self.t.power_change };
            self.pending = Some((target, lat));
        }
        // rate change (PIPE 8.2 "Changing signaling rate"): the MAC asserts TxElecIdle in P0, changes Rate, and waits for one PhyStatus pulse
        if let Some((r, left)) = self.rate_pending {
            if m.rate != r {
                self.rate_pending = Some((m.rate, 8));
            } else if left <= 1 {
                self.rate = r;
                self.rate_pending = None;
                status = true;
                self.lock = false;
                self.rx_pos = 0;
                // defined here: the receiver locks to the block grid of the stream that is already arriving; whole blocks that came in before the rate change completed are dropped (a
                // real receiver would not have seen them either), the partial block at the front keeps the grid. Without it the delay of the partner's earlier start would stay as a
                // permanent receive latency of the model.
                let keep = self.rx2.len() % 16;
                while self.rx2.len() > keep {
                    self.rx2.pop_front();
                }
            } else {
                self.rate_pending = Some((r, left - 1));
            }
        } else if m.rate != self.rate {
            self.rate_pending = Some((m.rate, 8));
        }
        // receiver detection (P2 / P3, TxElecIdle and TxDetectRx asserted)
        let detect_req = m.tx_detect_rx && m.tx_elec_idle && (self.pd == pd::P2 || self.pd == pd::P3) && self.pending.is_none();
        if detect_req {
            if !self.detect_done && self.detect_left.is_none() {
                self.detect_left = Some(self.t.detect);
            }
            if let Some(n) = self.detect_left {
                if n <= 1 {
                    self.detect_left = None;
                    self.detect_done = true;
                    let present = far_term || self.fault == PhyFault::DetectAlwaysPresent;
                    self.detect_code = if present { rxs::DETECTED } else { rxs::OK };
                    if self.fault != PhyFault::DetectNoStatus {
                        status = true;
                    }
                    rx_status_now = self.detect_code;
                } else {
                    self.detect_left = Some(n - 1);
                }
            }
            if self.detect_done && self.pd == pd::P3 && self.fault != PhyFault::DetectNoStatus {
                // in P3 PhyStatus and the result stay until TxDetectRx is dropped (8.7)
                status = true;
                rx_status_now = self.detect_code;
            }
        } else if !m.tx_detect_rx {
            self.detect_left = None;
            self.detect_done = false;
        }
        // transmit
        if !(self.pd == pd::P0 && m.tx_ones_zeros && !m.tx_elec_idle && !m.tx_detect_rx && self.rate == 1) {
            self.pat.stop();
            self.pat_ticks = 0;
        }
        let tx_item = match self.pd {
            // the transmitter is off while the signalling rate changes (PIPE 8.2): nothing goes on the line
            pd::P0 if self.rate_pending.is_some() && !m.tx_elec_idle => LineItem::Idle,
            pd::P0 if m.serdes_arch && !m.tx_elec_idle && !m.tx_detect_rx && self.rate == 0 => {
                // SerDes architecture (PIPE 4.2): the PHY only serialises; the MAC has encoded (TxOnesZeros and TxData / TxDataK are "not used in the SerDes architecture", Tables 6-19, 7-13)
                LineItem::Code(m.tx_data10 & 0x3ff)
            }
            // defined here: SerDes at 10 GT/s (USB 128b/132b on 10-bit slices, Table 3-3) is not modelled; nothing is transmitted
            pd::P0 if m.serdes_arch && !m.tx_elec_idle && !m.tx_detect_rx => LineItem::Idle,
            pd::P0 if m.tx_ones_zeros && !m.tx_elec_idle && !m.tx_detect_rx && self.rate == 1 => {
                // 10 GT/s unencoded compliance patterns CP10..CP16 (USB3 Table 6-14, "not 128b132b encoded"); PIPE 7.1 has no register for them: defined here, TxOnesZeros at 10 GT/s
                // selects the pattern whose number is on TxData[4:0] (usb3::comp)
                let n = m.tx_data & 31;
                let (mut bits, len) = self.pat.next(n);
                if self.fault == PhyFault::TxPatBit && self.pat_ticks == 5000 {
                    bits ^= 1;
                }
                self.pat_ticks += 1;
                LineItem::PatBits(n, bits, len)
            }
            pd::P0 if !m.tx_elec_idle && !m.tx_detect_rx && self.rate == 1 => {
                // 128b/132b: the byte goes on the line as a block symbol; the header type is read at TxStartBlock
                if m.tx_start_block {
                    self.tx_ctl = m.tx_sync_header & 15 == 0b1100;
                }
                if m.tx_data_valid {
                    let mut k = self.tx_ctl;
                    if !k {
                        self.tx_data_syms += 1;
                        if self.fault == PhyFault::TxBlockMix && self.tx_data_syms == 2000 {
                            k = true;
                        }
                    } else {
                        self.tx_ctl_syms += 1;
                        if self.fault == PhyFault::TxBlockMixCtl && self.tx_ctl_syms == 55 {
                            k = false;
                        }
                    }
                    LineItem::Sym2(Sym { d: m.tx_data, k })
                } else {
                    LineItem::Idle
                }
            }
            pd::P0 if m.tx_ones_zeros && !m.tx_elec_idle && !m.tx_detect_rx => {
                // TxOnesZeros (PIPE 7.1.12): alternating runs of ones and zeros, `ONES_RUN` ten-bit groups (100 bits, defined here; 50..250 allowed) each, data ignored
                if self.oz_n >= usb3::comp::ONES_RUN {
                    self.oz_n = 0;
                    self.oz_ones = !self.oz_ones;
                }
                self.oz_n += 1;
                LineItem::Code(if self.oz_ones { usb3::comp::GROUP_ONES } else { usb3::comp::GROUP_ZEROS })
            }
            pd::P0 if !m.tx_elec_idle && !m.tx_detect_rx => {
                let (g, rd) = encode(m.tx_data, m.tx_data_k, self.rd_tx).unwrap_or((0, self.rd_tx));
                self.rd_tx = rd;
                LineItem::Code(g)
            }
            pd::P0 if m.tx_elec_idle && m.tx_detect_rx => LineItem::Lfps,
            pd::P1 if !m.tx_elec_idle => LineItem::Lfps,
            _ => LineItem::Idle,
        };
        let tx_item = if tx_item == LineItem::Lfps && self.fault == PhyFault::LfpsTxLate { LineItem::Idle } else { tx_item };
        if matches!(tx_item, LineItem::Idle | LineItem::Lfps) {
            self.rd_tx = Rd::Minus;
        }
        self.txq.push_back(tx_item);
        let line_out = self.txq.pop_front().unwrap_or(LineItem::Idle);
        // receive
        let mut r = PhySigs { rx_elec_idle: true, ..Default::default() };
        // 10 GT/s: symbols that are still in the PHY's receive path when the line goes idle are delivered before RxElecIdle (the PHY's pipeline drains)
        let inv = m.rx_polarity != self.pair_swapped;
        let drain = self.rate == 1 && self.rate_pending.is_none() && !self.rx2.is_empty() && !matches!(line_in, LineItem::Sym2(_) | LineItem::Code(_));
        if drain {
            if let Some(s) = self.rx2.pop_front() {
                self.rx_sym2(s, inv, &mut r);
            }
        } else if !m.rx_eidetect_disable {
            match line_in {
                LineItem::Idle => {
                    self.rx2.clear();
                    self.lock = false;
                    self.rd_free = true;
                    self.lfps_rx_n = 0;
                    self.rx_pos = 0;
                    self.serdes_rx_run = 0;
                }
                LineItem::Lfps => {
                    self.rx2.clear();
                    self.lock = false;
                    self.rd_free = true;
                    self.lfps_rx_n += 1;
                    r.rx_elec_idle = self.fault == PhyFault::LfpsRxLate && self.lfps_rx_n <= 200;
                }
                LineItem::Sym2(s) => {
                    self.lfps_rx_n = 0;
                    // defined here: a 10 GT/s stream is not LFPS (the receiver's LFPS detector is frequency qualified), so a PHY that is not (yet) at 10 GT/s reports electrical idle
                    r.rx_elec_idle = !(self.rate == 1 && self.rate_pending.is_none());
                    self.rx2.push_back(s);
                    if self.rate == 1 && self.rate_pending.is_none() {
                        if let Some(s) = self.rx2.pop_front() {
                            self.rx_sym2(s, inv, &mut r);
                        }
                    } else {
                        self.lock = false;
                    }
                }
                // the single-lane PHY sees lane 0 of a dual-lane line only through `Phy2`
                LineItem::Code2(_) | LineItem::Lfps1 | LineItem::LfpsBoth | LineItem::Sym22(..) | LineItem::Sym22One(..) | LineItem::Pat(_) | LineItem::PatBits(..) | LineItem::PatBits22(..) => {}
                LineItem::Code(g) if m.serdes_arch => {
                    // the recovered clock is stable once a few groups have arrived; the MAC does symbol lock, polarity and decoding
                    self.lfps_rx_n = 0;
                    r.rx_elec_idle = false;
                    self.serdes_rx_run = (self.serdes_rx_run + 1).min(64);
                    r.rx_valid = self.serdes_rx_run >= 8;
                    // a swapped pair is a physical fact: the groups arrive inverted and only the MAC (RxPolarity is not a PHY function here) can undo it
                    r.rx_data10 = if self.pair_swapped { !g & 0x3ff } else { g & 0x3ff };
                    if self.fault == PhyFault::SerdesRxStatus && self.serdes_rx_run == 20 {
                        r.rx_status = rxs::SKP_REMOVED; // an original-PIPE status code on the SerDes architecture (rule P71-SDS-02)
                    }
                }
                LineItem::Code(g) => {
                    self.lfps_rx_n = 0;
                    r.rx_elec_idle = false;
                    let g = if inv { !g & 0x3ff } else { g };
                    let (mut dec, mut rd) = decode(g, self.rd_rx);
                    if self.rd_free && !matches!(dec, Dec::Ok { .. }) {
                        let other = if self.rd_rx == Rd::Minus { Rd::Plus } else { Rd::Minus };
                        let (d2, r2) = decode(g, other);
                        if matches!(d2, Dec::Ok { .. }) {
                            dec = d2;
                            rd = r2;
                        }
                    }
                    self.rd_free = false;
                    self.rd_rx = rd;
                    let (d, k, st) = match dec {
                        Dec::Ok { d, k } => (d, k, rxs::OK),
                        Dec::Disp { d, k } => (d, k, rxs::DISP_ERR),
                        Dec::Invalid => (SUB, true, rxs::DECODE_ERR),
                    };
                    if !self.lock && k && d == COM {
                        self.lock = true;
                    }
                    if self.lock {
                        r.rx_valid = true;
                        r.rx_data = d;
                        r.rx_data_k = k;
                        r.rx_status = st;
                        r.rx_inverted = inv;
                    }
                }
            }
        }
        self.rxq.push_back(r);
        let mut out = self.rxq.pop_front().unwrap_or_default();
        out.phy_status = status;
        if status && rx_status_now != rxs::OK {
            out.rx_status = rx_status_now;
        }
        (out, line_out)
    }
}

/// Split the line of a dual-lane link into the two lanes' items (PIPE 7.1 section 10 is per lane: every lane has its own PHY slice).
pub fn split_lanes(li: LineItem) -> [LineItem; 2] {
    match li {
        LineItem::Code2([a, b]) => [LineItem::Code(a), LineItem::Code(b)],
        LineItem::Sym22(a, b) => [LineItem::Sym2(a), LineItem::Sym2(b)],
        LineItem::Sym22One(0, s) => [LineItem::Sym2(s), LineItem::Idle],
        LineItem::Sym22One(_, s) => [LineItem::Idle, LineItem::Sym2(s)],
        LineItem::Lfps1 => [LineItem::Idle, LineItem::Lfps],
        LineItem::LfpsBoth => [LineItem::Lfps, LineItem::Lfps],
        LineItem::PatBits22([(n0, b0, l0), (n1, b1, l1)]) => [LineItem::PatBits(n0, b0, l0), LineItem::PatBits(n1, b1, l1)],
        other => [other, LineItem::Idle],
    }
}

/// The inverse of [`split_lanes`]: the line item both lanes make together (LFPS on lane 1 is a defect, rule `U3-W4`).
pub fn merge_lanes(a: LineItem, b: LineItem) -> LineItem {
    match (a, b) {
        (LineItem::Code(a), LineItem::Code(b)) => LineItem::Code2([a, b]),
        (LineItem::Sym2(a), LineItem::Sym2(b)) => LineItem::Sym22(a, b),
        (LineItem::Sym2(a), LineItem::Idle) => LineItem::Sym22One(0, a),
        (LineItem::Idle, LineItem::Sym2(b)) => LineItem::Sym22One(1, b),
        (LineItem::Lfps, LineItem::Lfps) => LineItem::LfpsBoth,
        (LineItem::Idle, LineItem::Lfps) => LineItem::Lfps1,
        (LineItem::PatBits(n0, b0, l0), LineItem::PatBits(n1, b1, l1)) => LineItem::PatBits22([(n0, b0, l0), (n1, b1, l1)]),
        (a, _) => a,
    }
}

/// The two-lane PHY (Gen 1x2): two single-lane PHY slices, one per lane (PIPE 7.1 Table 10-1: `TxData`, `TxDataK`, `RxData`, `RxDataK`, `TxElecIdle`, `RxElecIdle`, `RxValid`,
/// `RxStatus`, `PowerDown`, `PhyStatus`, `RxPolarity`, `RxTermination` per lane; `Rate`, `Reset#` and `TxDataValid` shared, lane 1 follows the lane 0 pins). **Defined here**: `TxDetectRx/Loopback`
/// is per lane as well (Table 10-1 allows per lane or shared), because with a shared pin the lane 1 transmitter would send LFPS whenever lane 0 does (P0, `TxElecIdle` and
/// `TxDetectRx/Loopback` both high is LFPS); the MAC drives the two lanes' pins identically except for that. The MAC does the lane-to-lane de-skew (Table 10-1).
pub struct Phy2 {
    pub lane: [Phy; 2],
}

impl Phy2 {
    pub fn new(t: PhyTiming) -> Phy2 {
        Phy2 { lane: [Phy::new(t), Phy::new(t)] }
    }

    /// One PCLK of both lanes: `m[l]` is lane `l`'s pins (`rate`, `reset_n` and `tx_data_valid` of lane 1 are taken from lane 0), `line_in` the two lanes' receive item.
    pub fn tick(&mut self, m: &[MacSigs; 2], line_in: LineItem, far_term: bool) -> ([PhySigs; 2], LineItem) {
        let li = split_lanes(line_in);
        // 128b/132b: TxStartBlock and TxSyncHeader are per lane as well (defined here: the two lanes' blocks are the same type at the same time, but a lane-to-lane skew or a block header
        // defect of one lane needs its own pins); `Rate`, `Reset#` and `TxDataValid` are shared
        let m1 = MacSigs { rate: m[0].rate, reset_n: m[0].reset_n, tx_data_valid: m[0].tx_data_valid, ..m[1] };
        let (p0, o0) = self.lane[0].tick(&m[0], li[0], far_term);
        let (p1, o1) = self.lane[1].tick(&m1, li[1], far_term);
        ([p0, p1], merge_lanes(o0, o1))
    }

    /// The far end's termination as lane 0 (the Configuration Lane) reports it.
    pub fn term_out(&self) -> bool {
        self.lane[0].term_out
    }

    pub fn rate(&self) -> u8 {
        self.lane[0].rate()
    }
}
