// SPDX-License-Identifier: GPL-3.0-or-later
//! A PIPE MAC for 8.0 / 16.0 / 32.0 GT/s: the spec-mode Downstream Port ([`TrainNode`], the LTSSM core of
//! `pcievhost::specphy::train`) behind the PIPE interface of the PHY model. It resets the PHY, detects the receiver, powers up, runs
//! Polling and Configuration at 2.5 GT/s in 8b/10b words (`TxData` / `TxDataK`), then speed-changes through Recovery: every rate change
//! is a PIPE rate change (TxElecIdle high, `Rate`, PhyStatus, [`TrainNode::rate_ack`]), and at 8.0 GT/s and above the lanes carry
//! 128b/130b blocks as 32-bit words with `TxStartBlock` / `TxSyncHeader` (and `RxStartBlock` / `RxSyncHeader` back). Equalization phases
//! 0..3 run as Transmitter Preset / coefficient requests in the TS1 fields. With `BlockMacCfg::mb_eq` (a PHY that "requires dynamic preset coefficient
//! updates", PIPE 7.1.16) the MAC reads the coefficients of every preset and FS / LF from the PHY with GetLocalPresetCoefficients over the message bus
//! ([`crate::mbhost`]), writes TxDeemph when its transmitter changes and evaluates the partner's settings with RxEqEval; without it the coefficients
//! of a preset are the ones of `train::preset_coef` (the shortcut of the first version, kept for the tests that do not model the bus).
//!
//! Block mode flow control (Rev 7.1 section 8.27): the MAC deasserts TxDataValid for one strobe after every 16 blocks (2 header bits per
//! block are 32 bits over 16 blocks, one word of backlog); the PHY does the same with RxDataValid. [`GapChecker`] is rule `PIPE-BLK-01`.

use crate::mbagent::MacBusFaults;
use crate::mbhost::{EqHost, HostFaults};
use crate::pipe::*;
use pcievhost::bus::PinsIn;
use pcievhost::specphy::enc8::{Decoder as Dec8, Encoder as Enc8, Rx as Dx};
use pcievhost::specphy::pipeblk::{PipeToWire, PipeWord, WireToPipe, WordChecker};
use pcievhost::specphy::trainnode::TrainNode;
use std::collections::VecDeque;

type Row = [u16; 16];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum St {
    ResetAssert,
    ResetWait,
    /// The presets and FS / LF of every rate are read from the PHY over the message bus (GetLocalPresetCoefficients).
    Fetch,
    Quiet,
    DetectActive,
    PowerUp,
    Run,
    /// A rate change: the idle words leave, the new rate is asked for, PhyStatus acknowledges it.
    RateWait(u8),
    RateAsk(u8),
}

#[derive(Clone, Debug)]
pub struct BlockMacCfg {
    pub lanes: usize,
    pub pclk_mhz: u32,
    /// Fault: never deassert TxDataValid for the block backlog (`PIPE-BLK-01`).
    pub skip_gap: bool,
    /// Fault: TxStartBlock on the second word of some blocks (`PIPE-BLK-02a`).
    pub bad_start: bool,
    /// The PHY "requires dynamic preset coefficient updates" (PIPE 7.1.16): the MAC reads its presets / FS / LF, writes TxDeemph and evaluates the
    /// partner's settings over the message bus; the coefficient tables and the evaluation of `train` are not used.
    pub mb_eq: bool,
    pub host_faults: HostFaults,
    pub bus_faults: MacBusFaults,
}

impl BlockMacCfg {
    pub fn new(lanes: usize) -> Self {
        BlockMacCfg { lanes, pclk_mhz: 1000, skip_gap: false, bad_start: false, mb_eq: false, host_faults: HostFaults::default(), bus_faults: MacBusFaults::default() }
    }
}

/// Blocks between two TxDataValid / RxDataValid gaps for a 32-bit interface (section 8.27: N = 16).
pub const GAP_BLOCKS: u32 = 16;
/// Words per block on the 32-bit data path.
pub const WORDS_PER_BLOCK: u32 = 4;

/// One lane's TX signals of a word.
#[derive(Clone, Copy, Debug, Default)]
struct LaneWord {
    data: u32,
    k: u8,
    start: bool,
    sync: u8,
    idle: bool,
}

/// `PIPE-BLK-01` (section 8.27): in block mode TxDataValid is low for one extra strobe after every 16 blocks. Fed with the TxDataValid,
/// TxElecIdle and TxStartBlock of lane 0 of every PCLK; the gap between two valid words is `n` PCLKs, and `2n` after the 16th block.
#[derive(Clone, Debug, Default)]
pub struct GapChecker {
    n: u32,
    since_valid: u32,
    words: u32,
    started: bool,
    pub violations: Vec<(u64, &'static str)>,
    clk: u64,
}

impl GapChecker {
    pub fn new(n: u32) -> Self {
        GapChecker { n, ..Default::default() }
    }

    pub fn clock(&mut self, valid: bool, idle: bool) {
        self.clk += 1;
        self.since_valid += 1;
        if !valid {
            return;
        }
        let gap = self.since_valid;
        self.since_valid = 0;
        if idle {
            self.started = false;
            self.words = 0;
            return;
        }
        if self.started {
            let want = if self.words >= GAP_BLOCKS * WORDS_PER_BLOCK { 2 * self.n } else { self.n };
            if gap != want {
                self.violations.push((self.clk, "PIPE-BLK-01"));
            }
            if self.words >= GAP_BLOCKS * WORDS_PER_BLOCK {
                self.words = 0;
            }
        }
        self.started = true;
        self.words += 1;
    }

    pub fn ids(&self) -> Vec<&'static str> {
        let mut v: Vec<_> = self.violations.iter().map(|x| x.1).collect();
        v.dedup();
        v
    }
}

pub struct BlockMac {
    pub cfg: BlockMacCfg,
    pub node: TrainNode,
    st: St,
    sigs: MacSigs,
    out: Vec<LaneWord>,
    cycle: u64,
    cnt: u32,
    ps_prev: bool,
    cad: u32,
    rate: u8,
    enc: Vec<Enc8>,
    dec: Vec<Dec8>,
    rxr: VecDeque<(Row, bool)>,
    p2w: Vec<PipeToWire>,
    w2p: Vec<WireToPipe>,
    words_since_gap: u32,
    in_stream: bool,
    word_in_block: u32,
    blocks: u64,
    /// Checkers of the words on the PIPE interface (both directions) in block mode, and of the TxDataValid gaps.
    pub tx_chk: Vec<WordChecker>,
    pub rx_chk: Vec<WordChecker>,
    pub gap_chk: GapChecker,
    pub l0_cycle: Option<u64>,
    pub rate_changes: Vec<(u64, u8)>,
    pub tx_words: u64,
    pub rx_words: u64,
    pub log: Vec<String>,
    /// The message bus flows of each lane (`BlockMacCfg::mb_eq`).
    pub hosts: Vec<EqHost>,
    m2p: Vec<u8>,
    go_hosts: bool,
}

impl BlockMac {
    pub fn new(cfg: BlockMacCfg, node: TrainNode) -> Self {
        let l = cfg.lanes;
        let (mb_eq, cfg_hf, cfg_bf) = (cfg.mb_eq, cfg.host_faults.clone(), cfg.bus_faults.clone());
        let max_rate = node.core.cfg.max_rate;
        let mut node = node;
        node.gate_rate_changes();
        let mut sigs = MacSigs::default();
        sigs.width = 2;
        BlockMac {
            cfg,
            node,
            st: St::ResetAssert,
            sigs,
            out: vec![LaneWord { idle: true, ..Default::default() }; l],
            cycle: 0,
            cnt: 0,
            ps_prev: false,
            cad: 0,
            rate: 0,
            enc: (0..l).map(Enc8::new).collect(),
            dec: (0..l).map(|_| Dec8::default()).collect(),
            rxr: VecDeque::new(),
            p2w: (0..l).map(|_| PipeToWire::new()).collect(),
            w2p: (0..l).map(|_| WireToPipe::new(0xAA)).collect(),
            words_since_gap: 0,
            in_stream: false,
            word_in_block: 0,
            blocks: 0,
            tx_chk: (0..l).map(|_| WordChecker::new(0xAA)).collect(),
            rx_chk: (0..l).map(|_| WordChecker::new(0xAA)).collect(),
            gap_chk: GapChecker::new(1),
            l0_cycle: None,
            rate_changes: vec![],
            tx_words: 0,
            rx_words: 0,
            log: vec![],
            hosts: if mb_eq { (0..l).map(|i| { let mut h = EqHost::new(i, max_rate); h.faults = cfg_hf.clone(); h.bus.faults = cfg_bf.clone(); h }).collect() } else { vec![] },
            m2p: vec![0; l],
            go_hosts: false,
        }
    }

    pub fn rate(&self) -> u8 {
        self.rate
    }

    fn n(&self) -> u32 {
        n_or_1(self.cfg.pclk_mhz, 2, self.rate)
    }

    pub fn in_l0(&self) -> bool {
        self.node.is_l0() && self.st == St::Run
    }

    fn lg(&mut self, s: String) {
        self.log.push(format!("{:>7} {}", self.cycle, s));
    }

    fn goto(&mut self, st: St) {
        let s = format!("{:?} -> {:?}", self.st, st);
        self.lg(s);
        self.st = st;
        self.cnt = 0;
    }

    fn idle_words(&mut self) {
        self.out.iter_mut().for_each(|w| *w = LaneWord { idle: true, ..Default::default() });
    }

    /// The PHY's outputs of the previous edge in; the MAC's outputs for the next edge out (one entry per lane).
    pub fn step(&mut self, phy: &[PhySigs]) -> Vec<MacSigs> {
        self.cycle += 1;
        let ps_edge = phy[0].phy_status && !self.ps_prev;
        self.ps_prev = phy[0].phy_status;
        let n = self.n();
        let strobe = self.cad % n == 0;
        self.cad = self.cad.wrapping_add(1);
        let mut valid = true;
        match self.st {
            St::ResetAssert => {
                self.cnt += 1;
                if self.cnt > 20 {
                    self.sigs.reset_n = true;
                    self.goto(St::ResetWait);
                }
            }
            St::ResetWait => {
                if !phy[0].phy_status {
                    self.go_hosts = true;
                    self.goto(if self.hosts.is_empty() { St::Quiet } else { St::Fetch });
                }
            }
            St::Fetch => {
                if self.hosts.iter().all(|h| h.fetch_done()) {
                    self.hosts[0].install(&mut self.node);
                    self.goto(St::Quiet);
                }
            }
            St::Quiet => {
                self.cnt += 1;
                if self.cnt > 40 {
                    self.sigs.tx_detect_rx = true;
                    self.goto(St::DetectActive);
                }
            }
            St::DetectActive => {
                if ps_edge {
                    let present = phy[0].rx_status == rxs::DETECTED;
                    self.sigs.tx_detect_rx = false;
                    if present {
                        self.sigs.power_down = pd::P0;
                        self.goto(St::PowerUp);
                    } else {
                        self.goto(St::Quiet);
                    }
                }
            }
            St::PowerUp => {
                if ps_edge {
                    self.cnt = 1;
                }
                if self.cnt == 1 && strobe {
                    self.sigs.rx_standby = false;
                    self.goto(St::Run);
                }
            }
            St::Run => {
                self.intake(phy);
                if let Some(r) = self.node.rate_pending() {
                    // the node sits in electrical idle with the new rate waiting: let the idle words leave, then change the rate
                    self.idle_words();
                    self.goto(St::RateWait(r));
                    valid = strobe;
                } else {
                    valid = self.run_word(phy, strobe);
                }
            }
            St::RateWait(r) => {
                valid = strobe;
                self.cnt += 1;
                if self.cnt > 12 && strobe {
                    self.sigs.rx_standby = true;
                    self.goto(St::RateAsk(r));
                }
            }
            St::RateAsk(r) => {
                valid = strobe;
                self.sigs.rate = r;
                if ps_edge && self.cnt > 1 {
                    self.rate = r;
                    self.cad = 0;
                    self.rate_changes.push((self.cycle, r));
                    self.lg(format!("rate -> {r}"));
                    self.sigs.rx_standby = false;
                    self.node.rate_ack();
                    self.rxr.clear();
                    self.words_since_gap = 0;
                    self.in_stream = false;
                    let skp = if r >= 4 { 0x99 } else { 0xAA };
                    self.p2w.iter_mut().for_each(|p| *p = PipeToWire::new());
                    self.w2p.iter_mut().for_each(|w| *w = WireToPipe::new(skp));
                    self.tx_chk.iter_mut().for_each(|c| *c = WordChecker::new(skp));
                    self.rx_chk.iter_mut().for_each(|c| *c = WordChecker::new(skp));
                    self.enc.iter_mut().for_each(|e| e.reset());
                    self.dec.iter_mut().for_each(|d| d.reset());
                    self.gap_chk = GapChecker::new(n_or_1(self.cfg.pclk_mhz, 2, r));
                    self.goto(St::Run);
                } else {
                    self.cnt += 1;
                }
            }
        }
        if self.l0_cycle.is_none() && self.in_l0() && self.rate >= 2 {
            self.l0_cycle = Some(self.cycle);
        }
        if self.rate >= 2 && matches!(self.st, St::Run) {
            self.gap_chk.clock(valid, self.out[0].idle);
        }
        self.sigs.tx_data_valid = valid;
        let rate_now = self.rate;
        let poll = strobe && matches!(self.st, St::Run);
        for (l, h) in self.hosts.iter_mut().enumerate() {
            self.m2p[l] = if self.sigs.reset_n { h.step(phy[l].p2m, &mut self.node, rate_now, poll, self.go_hosts) } else { 0 };
        }
        let mut res = Vec::with_capacity(self.cfg.lanes);
        for l in 0..self.cfg.lanes {
            let mut s = self.sigs;
            s.m2p = self.m2p[l];
            let w = self.out[l];
            s.tx_data = w.data;
            s.tx_data_k = w.k;
            s.tx_start_block = w.start;
            s.tx_sync_header = w.sync;
            s.tx_elec_idle = w.idle;
            res.push(s);
        }
        res
    }

    /// The words the PHY delivered, as rows of lane pins for the node (4 symbol times each).
    fn intake(&mut self, phy: &[PhySigs]) {
        let lanes = self.cfg.lanes;
        let blockmode = self.rate >= 2;
        let word_ok = phy[0].rx_valid && (self.n() == 1 && !blockmode || phy[0].rx_data_valid);
        if !word_ok {
            return;
        }
        self.rx_words += 1;
        if blockmode {
            for l in 0..lanes {
                let w = PipeWord { data: phy[l].rx_data.to_le_bytes(), start_block: phy[l].rx_start_block, sync_header: phy[l].rx_sync_header, elec_idle: false };
                self.rx_chk[l].word(&w);
                self.p2w[l].push_word(&w);
            }
            for _ in 0..4 {
                let mut row = [0u16; 16];
                for l in 0..lanes {
                    row[l] = self.p2w[l].pop();
                }
                self.rxr.push_back((row, false));
            }
        } else {
            let mut rows = [[0u16; 16]; 4];
            for l in 0..lanes {
                for (i, r) in rows.iter_mut().enumerate() {
                    let (b, kk) = ((phy[l].rx_data >> (8 * i)) as u8, phy[l].rx_data_k >> i & 1 != 0);
                    r[l] = if phy[l].rx_status == rxs::DECODE_ERR { 0 } else { self.enc[l].encode(b, kk) };
                }
            }
            self.rxr.extend(rows.iter().map(|r| (*r, false)));
        }
    }

    /// One word of the node's transmit stream at a strobe; returns TxDataValid.
    fn run_word(&mut self, phy: &[PhySigs], strobe: bool) -> bool {
        if !strobe {
            return false;
        }
        let blockmode = self.rate >= 2;
        if blockmode && !self.cfg.skip_gap && self.in_stream && self.words_since_gap >= GAP_BLOCKS * WORDS_PER_BLOCK {
            // 8.27: one TxDataValid gap after every 16 blocks
            self.words_since_gap = 0;
            return false;
        }
        let mut rows: Vec<(Row, bool)> = Vec::with_capacity(4);
        for _ in 0..4 {
            let (rin, ei) = self.rxr.pop_front().unwrap_or(([0; 16], phy[0].rx_elec_idle));
            let po = self.node.clock(PinsIn { link_in: rin, elec_idle_in: u16::from(ei), rx_detect: 0, not_reset: true });
            rows.push((po.link_out, po.elec_idle_out & 1 != 0));
        }
        let idle = rows[0].1;
        let lanes = self.cfg.lanes;
        for l in 0..lanes {
            let mut w = LaneWord { idle, ..Default::default() };
            if !idle {
                if blockmode {
                    let d: [u8; 4] = std::array::from_fn(|i| rows[i].0[l] as u8);
                    w.data = u32::from_le_bytes(d);
                    let sync = (rows[0].0[l] >> 8) as u8 & 3;
                    w.start = sync != 0;
                    w.sync = sync;
                    if self.cfg.bad_start && self.blocks % 50 == 49 && self.word_in_block == 1 {
                        w.start = true;
                        w.sync = 2;
                    }
                } else {
                    for (i, r) in rows.iter().enumerate() {
                        match self.dec[l].decode(r.0[l]) {
                            Dx::Sym { byte, k } | Dx::DispErr { byte, k } => {
                                w.data |= u32::from(byte) << (8 * i);
                                w.k |= u8::from(k) << i;
                            }
                            Dx::DecodeErr => {}
                        }
                    }
                }
            }
            self.out[l] = w;
        }
        if idle {
            self.in_stream = false;
            self.words_since_gap = 0;
            self.word_in_block = 0;
        } else {
            self.in_stream = true;
            self.words_since_gap += 1;
            self.tx_words += 1;
            if blockmode {
                if self.out[0].start {
                    self.word_in_block = 0;
                    self.blocks += 1;
                }
                self.word_in_block += 1;
            }
        }
        if blockmode {
            for l in 0..lanes {
                let w = self.out[l];
                self.tx_chk[l].word(&PipeWord { data: w.data.to_le_bytes(), start_block: w.start, sync_header: if w.start { w.sync } else { 0 }, elec_idle: w.idle });
            }
        }
        true
    }

    /// Violations of the PIPE-side rules seen (sorted ids).
    pub fn pipe_ids(&self) -> Vec<&'static str> {
        let mut v: Vec<&'static str> = self.tx_chk.iter().chain(self.rx_chk.iter()).flat_map(|c| c.ids()).chain(self.gap_chk.ids()).collect();
        v.sort_unstable();
        v.dedup();
        v
    }
}
