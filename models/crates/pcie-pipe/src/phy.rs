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
//! message bus slave. 8.0, 16.0 and 32.0 GT/s run in block mode (128b/130b, `TxStartBlock` / `TxSyncHeader` / `RxStartBlock` /
//! `RxSyncHeader`, 32-bit data path, [`Phy::slot_block`]) against a spec-mode partner ([`Phy::with_node`]).

use crate::enc::{k, Decoder, Encoder, Rx};
use crate::mbus::{self, Dec, Msg};
use crate::partner::Make;
use crate::phyeq::{EqFaults, LaneEq, MbEqCfg};
use crate::pipe::*;
use pcievhost::bus::{PinsIn, PinsOut};
use pcievhost::exec::Runner;
use pcievhost::specphy::checker::{Checker128, Violation};
use pcievhost::specphy::checker8::Checker8;
use pcievhost::specphy::os::Rate;
use pcievhost::specphy::pipeblk::{PipeToWire, PipeWord, WireToPipe, WordChecker};
use pcievhost::specphy::trainnode::TrainNode;
use std::collections::{HashMap, VecDeque};

/// The link partner behind the PHY: the pcieVhost engine (8b/10b rates) or a spec-mode training node (all coding of the spec layer).
pub enum Partner {
    Engine(Box<Runner>),
    Spec(Box<TrainNode>),
}

impl Partner {
    fn clock(&mut self, pins: PinsIn) -> PinsOut {
        match self {
            Partner::Engine(r) => r.clock(pins),
            Partner::Spec(n) => n.clock(pins),
        }
    }
}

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
    /// The SKP added / removed status is reported on a word that carries no COM (EB-02).
    pub skp_status_off_com: bool,
    /// A decode error is reported (RxStatus 100) without the EDB symbol in the data (EB-03).
    pub decode_err_no_edb: bool,
    /// An error status (RxStatus 100..111) with RxValid low (EB-04).
    pub error_status_without_rxvalid: bool,
    /// RxValid drops while the line is active in loopback (LPB-01).
    pub loopback_drops_rxvalid: bool,
    /// RxValid asserted in P2 (BCN-02).
    pub rxvalid_in_p2: bool,
    /// PhyStatus of an asynchronous power change stays high long after AsyncPowerChangeAck (ASY-01).
    pub async_ack_ignored: bool,
    /// The lane the lane-specific faults above hit (`None`: every lane; `rxvalid_in_idle` then hits lane 0).
    pub lane: Option<usize>,
}

impl PhyFaults {
    /// Does a fault apply to lane `l`?
    pub fn hit(&self, l: usize) -> bool {
        self.lane.is_none_or(|x| x == l)
    }
}

/// The receive elastic buffer's clock-offset model (section 8.14, half-full model). `ppm` is the recovered (partner) symbol clock minus
/// the local one: the partner is stepped one symbol more (+) or less (-) than the local symbol time whenever the accumulated offset
/// reaches one symbol, at a SKP ordered set of the MAC's own transmit stream (where the PHY can stretch or shrink the stream towards the
/// partner by one SKP without disturbing it, standing in for the partner's own elastic buffer, which the pcieVhost does not have).
#[derive(Clone, Debug)]
pub struct EbCfg {
    pub ppm: i32,
    /// Fill (in symbols, after the word delivery of a slot) the buffer is kept at, and where delivery starts (nominal + one word).
    pub nominal: usize,
    /// Capacity in symbols: a symbol arriving into a full buffer is dropped (RxStatus 101).
    pub depth: usize,
    /// A SKP is removed when the fill is this many symbols above nominal, added when this many below.
    pub thresh: i32,
}

impl Default for EbCfg {
    fn default() -> Self {
        EbCfg { ppm: 0, nominal: 6, depth: 18, thresh: 2 }
    }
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
    /// Receiver-side lane-to-lane skew of the line, in symbol times per lane (missing entries: 0): lane l's symbols reach the
    /// receiver this many symbols after lane 0's (the MAC de-skews on COM, section 10).
    pub lane_skew: Vec<u32>,
    /// Lanes whose differential pair is swapped on the line (bit per lane): the receiver sees inverted code groups until the MAC writes
    /// RxPolarity (section 8.17).
    pub rx_invert: u32,
    /// Clock-offset model of the receive elastic buffer (`ppm` 0 and `skp_adjust` 0: no elastic buffer, symbols pass straight through).
    pub eb: EbCfg,
    /// PCLK cycles (half-open) in which a beacon is on the receive line (a stimulus: section 8.11 only says RxElecIdle deasserts in P2).
    pub beacon_rx: Option<(u64, u64)>,
    /// A stimulus: the n-th SKP symbol the lane receives is a bad code group (RxStatus 100 with an EDB in its place).
    pub line_error_skp: Option<(usize, u64)>,
    /// The PHY has PHY-specific PCLK-less power states (defined here: PowerDown 4 = L1.1, 5 = L1.2; section 8.3.1 leaves 4..15 to the
    /// PHY) and the AsyncPowerChangeAck handshake for transitions between two states without PCLK (P2 or those).
    pub async_power: bool,
    pub faults: PhyFaults,
    /// The PHY "requires dynamic preset coefficient updates" (7.1.16): LocalFS / LF, GetLocalPresetCoefficients, RxEqEval feedback and Rx margining run over
    /// the message bus ([`crate::phyeq`]); the PHY is then an initiator on the bus and the MAC must acknowledge its writes.
    pub mb_eq: Option<MbEqCfg>,
    pub eq_faults: EqFaults,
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
            lane_skew: Vec::new(),
            rx_invert: 0,
            eb: EbCfg::default(),
            beacon_rx: None,
            line_error_skp: None,
            async_power: false,
            faults: PhyFaults::default(),
            mb_eq: None,
            eq_faults: EqFaults::default(),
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
    /// Lane in loopback (P0, TxDetectRx/Loopback=1, TxElecIdle=0) at the word's TxDataValid.
    loopback: Vec<bool>,
    /// Block mode: TxStartBlock and TxSyncHeader of each lane at the word's TxDataValid.
    start: Vec<bool>,
    sync: Vec<u8>,
}

#[derive(Default, Clone)]
struct RxLane {
    locked: bool,
    /// Elastic buffer: (byte, k, RxStatus carried by this symbol).
    q: VecDeque<(u8, bool, u8)>,
    idle: bool,
    /// Electrical idle was entered with symbols still queued: they are delivered (padded) over the next slots, not dropped.
    flushing: bool,
    /// Delivery has started (the buffer reached its nominal fill).
    primed: bool,
    /// Position in a SKP ordered set at the write side: 0 none, 1 after COM, 2 inside the SKPs (one add / remove per ordered set).
    os: u8,
    /// A symbol was dropped on overflow: the next symbol in the stream carries RxStatus 101.
    ovf_pending: bool,
    /// The line stage: code groups in flight to give the lane its skew.
    delay: VecDeque<(u16, bool)>,
    /// SKP symbols received since lock (for the `line_error_skp` stimulus).
    skp_seen: u64,
}

impl RxLane {
    fn new(skew: u32) -> Self {
        RxLane { idle: true, delay: std::iter::repeat_n((0, true), skew as usize).collect(), ..Default::default() }
    }
}

/// Pad a receive queue with logical idle data symbols up to a whole number of `w`-symbol words.
fn pad_to_word(q: &mut VecDeque<(u8, bool, u8)>, w: usize) {
    while q.len() % w != 0 {
        q.push_back((0, false, 0));
    }
}

/// Which of the RxStatus values of a word is reported (section 8.15: decode error, overflow, underflow, disparity, and an error wins
/// over SKP added / removed on the same cycle).
pub fn status_rank(st: u8) -> u8 {
    match st {
        rxs::DECODE_ERR => 0,
        rxs::EB_OVERFLOW => 1,
        rxs::EB_UNDERFLOW => 2,
        rxs::DISP_ERR => 3,
        rxs::SKP_ADDED | rxs::SKP_REMOVED => 4,
        _ => 5,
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
    /// PhyStatus of an asynchronous power change is held until the MAC's AsyncPowerChangeAck.
    async_hold: bool,
    /// After the acknowledge, PhyStatus is still held this many PCLK (the `async_ack_ignored` fault).
    async_extra: u32,
    eq: LaneEq,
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
            async_hold: false,
            async_extra: 0,
            eq: LaneEq::default(),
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
    runner: Partner,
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
    /// Block mode: the receiver of lane `l` has seen a block start since RxStandby deasserted (it delivers nothing before: block alignment, 4.2.2.1.1).
    rx_align: Vec<bool>,
    /// Clock-offset accumulator of the elastic buffer model, in ppm x symbols.
    drift_acc: i64,
    /// The previous symbol the PHY fed the partner on lane 0 was a SKP (a SKP may only be dropped after another one).
    prev_skp: bool,
    /// Loopback state per lane: was the lane looping at the previous word, symbols of the electrical idle ordered set still to loop.
    lb_prev: Vec<bool>,
    /// The lane was in loopback (not just finishing the ordered set) at the previous word.
    lb_was: Vec<bool>,
    lb_tail: Vec<u32>,
    lb_rd: Vec<i32>,
    /// Loopback statistics: symbols the PHY sent while looping (each is the code group the partner sent one symbol time earlier).
    pub loop_sent: u64,
    /// Looped-back symbols sent after the MAC left loopback with TxElecIdle asserted (at least 3 bytes of the electrical idle ordered
    /// set, section 8.16).
    pub loop_tail_sent: u64,
    /// Elastic buffer statistics (all lanes): SKPs added / removed, overflows, underflows, symbols dropped / inserted, drift steps of the
    /// clock-offset model (+1 partner step more, -1 less).
    pub eb_added: u64,
    pub eb_removed: u64,
    pub eb_overflow: u64,
    pub eb_underflow: u64,
    pub drift_more: u64,
    /// Byte position of COM in the words that carried an SKP added / removed status (the SKP ordered set sits inside the word).
    pub eb_com_pos: [u64; 4],
    pub drift_less: u64,
    /// Cycles lane l spent with a beacon being transmitted (P2 and TxElecIdle=0, section 8.8).
    pub beacon_tx_cycles: Vec<u64>,
    /// Cycles lane l reported a beacon (P2 with RxElecIdle deasserted, section 8.11).
    pub beacon_rx_cycles: Vec<u64>,
    // ---- block mode (8.0 / 16.0 / 32.0 GT/s)
    p2w: Vec<PipeToWire>,
    w2p: Vec<WireToPipe>,
    rxq: Vec<VecDeque<PipeWord>>,
    /// RxStartBlock / RxSyncHeader of the word delivered by the last slot, per lane.
    rx_blk: Vec<(bool, u8)>,
    /// Blocks delivered since the last RxDataValid gap (the PHY deasserts RxDataValid for one clock every N blocks, section 8.27).
    rx_blocks: u32,
    rx_gap: bool,
    /// The slot just run was a gap (RxDataValid low).
    rx_dv_low: bool,
    /// The last word the MAC sent was part of a stream (a TxDataValid gap then stalls the line instead of idling it).
    blk_active: bool,
    /// Words / blocks seen, for the tests.
    pub blk_words_tx: u64,
    pub blk_words_rx: u64,
    /// Checkers of what the MAC sends in block mode: the lane checker of the spec layer on the line pins the PHY serialises, and the
    /// PIPE word checker on the TxStartBlock / TxSyncHeader words ([`Phy::enable_mac_check`]).
    mac_chk: Option<MacChk>,
}

struct MacChk {
    gap: crate::blockmac::GapChecker,
    gap_rate: u8,
    line: Option<(u8, Checker128)>,
    /// The 8b/10b lane checker (`Checker8`, 2.5 / 5.0 GT/s) on the same pins.
    line8: Option<(u8, Checker8)>,
    words: Vec<WordChecker>,
    word_rate: u8,
    viol: Vec<Violation>,
    word_ids: Vec<&'static str>,
}

impl Phy {
    pub fn new(cfg: PhyCfg, partner: Make) -> Self {
        let params = pcievhost::bus::Params { node: 1, link_width: cfg.lanes as u32, endpoint: 1, disable_scrambling: 0, disable_8b10b: 0 };
        let runner = Partner::Engine(Box::new(Runner::new(params, partner)));
        Phy::build(cfg, runner)
    }

    /// A PHY whose line side is a spec-mode training node (it trains from Detect, equalizes and changes rate on its own).
    pub fn with_node(cfg: PhyCfg, node: TrainNode) -> Self {
        Phy::build(cfg, Partner::Spec(Box::new(node)))
    }

    /// Watch what the MAC sends at 8.0 GT/s and above: the lane checker (`PHY-*`) on the PHY's line pins and the PIPE word rules
    /// (`PIPE-BLK-02a..d`) on its TxStartBlock / TxSyncHeader words.
    pub fn enable_mac_check(&mut self) {
        self.mac_chk = Some(MacChk { gap: crate::blockmac::GapChecker::new(1), gap_rate: 255, line: None, line8: None, words: vec![], word_rate: 255, viol: vec![], word_ids: vec![] });
    }

    /// Rule ids the checkers on the MAC's block-mode transmit side reported (sorted, unique) and the violations behind the lane ones.
    pub fn mac_check_ids(&self) -> (Vec<&'static str>, Vec<Violation>) {
        let Some(c) = &self.mac_chk else { return (vec![], vec![]) };
        let mut v: Vec<Violation> = c.viol.clone();
        if let Some((_, k)) = &c.line {
            v.extend(k.violations.iter().cloned());
        }
        if let Some((_, k)) = &c.line8 {
            v.extend(k.violations.iter().cloned());
        }
        let mut ids: Vec<&'static str> = v.iter().map(|x| x.id).chain(c.word_ids.iter().copied()).chain(c.words.iter().flat_map(|w| w.ids())).chain(c.gap.ids()).collect();
        ids.sort_unstable();
        ids.dedup();
        (ids, v)
    }

    /// The spec-mode partner, when there is one.
    pub fn node(&self) -> Option<&TrainNode> {
        match &self.runner {
            Partner::Spec(n) => Some(n),
            Partner::Engine(_) => None,
        }
    }

    fn build(cfg: PhyCfg, runner: Partner) -> Self {
        let lanes = cfg.lanes;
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
            rx: (0..lanes).map(|l| RxLane::new(cfg.lane_skew.get(l).copied().unwrap_or(0))).collect(),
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
            rx_align: vec![false; lanes],
            drift_acc: 0,
            prev_skp: false,
            lb_prev: vec![false; lanes],
            lb_was: vec![false; lanes],
            lb_tail: vec![0; lanes],
            lb_rd: vec![-1; lanes],
            loop_sent: 0,
            loop_tail_sent: 0,
            eb_added: 0,
            eb_removed: 0,
            eb_overflow: 0,
            eb_underflow: 0,
            drift_more: 0,
            eb_com_pos: [0; 4],
            drift_less: 0,
            beacon_tx_cycles: vec![0; lanes],
            beacon_rx_cycles: vec![0; lanes],
            p2w: (0..lanes).map(|_| PipeToWire::new()).collect(),
            w2p: (0..lanes).map(|_| WireToPipe::new(0xAA)).collect(),
            rxq: vec![VecDeque::new(); lanes],
            rx_blk: vec![(false, 0); lanes],
            rx_blocks: 0,
            rx_gap: false,
            rx_dv_low: false,
            blk_active: false,
            blk_words_tx: 0,
            blk_words_rx: 0,
            mac_chk: None,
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
        for (l, r) in self.rx.iter_mut().enumerate() {
            *r = RxLane::new(self.cfg.lane_skew.get(l).copied().unwrap_or(0));
        }
        self.drift_acc = 0;
        self.prev_skp = false;
        self.lb_prev.iter_mut().for_each(|x| *x = false);
        self.lb_was.iter_mut().for_each(|x| *x = false);
        self.lb_tail.iter_mut().for_each(|x| *x = 0);
        for l in &mut self.ln {
            l.reset();
        }
        self.pclk_ok = false;
        self.rxdv_phase = 0;
        self.block_reset();
    }

    fn block_reset(&mut self) {
        let skp = if self.rate >= 4 { 0x99 } else { 0xAA };
        self.p2w.iter_mut().for_each(|p| *p = PipeToWire::new());
        self.w2p.iter_mut().for_each(|w| *w = WireToPipe::new(skp));
        self.rxq.iter_mut().for_each(|q| q.clear());
        self.rx_blocks = 0;
        self.rx_gap = false;
        self.rx_dv_low = false;
        self.blk_active = false;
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

    /// Lane `l`'s message bus engine (statistics, the TxDeemph the PHY applied, margining state).
    pub fn eq_lane(&self, l: usize) -> &LaneEq {
        &self.ln[l].eq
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
                    if let Some(c) = &self.cfg.mb_eq {
                        l.eq.on_reset_release(c, &self.cfg.eq_faults);
                    }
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
                        self.block_reset();
                        // the rate change completes on every lane: one PhyStatus pulse each
                        if !self.cfg.faults.no_phystatus_rate {
                            pulse.iter_mut().for_each(|p| *p = true);
                        } else {
                            // the lane the fault names (all of them when it names none) never gets the completion
                            let f = &self.cfg.faults;
                            pulse.iter_mut().enumerate().for_each(|(l, p)| *p = !f.hit(l));
                        }
                        self.pclk_ok = false;
                        // the new rate's LocalFS / LF go out before the completion (8.29.2): the pulse waits for their write_ack
                        if let Some(c) = &self.cfg.mb_eq {
                            for (l, ln) in self.ln.iter_mut().enumerate() {
                                if ln.eq.on_rate_change(c, &self.cfg.eq_faults, r) {
                                    pulse[l] = false;
                                }
                            }
                        }
                    }
                }
            }
            for (l, ln) in self.ln.iter_mut().enumerate() {
                if ln.eq.defer_pulse && ln.eq.quiet() {
                    ln.eq.defer_pulse = false;
                    pulse[l] = true;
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
                                let old = ln.power;
                                ln.power = p;
                                pulse[l] = true;
                                // a change between two states without PCLK is acknowledged by the MAC (section 8.3.1)
                                let pclkless = |x: u8| x == pd::P2 || x >= 4;
                                if self.cfg.async_power && pclkless(old) && pclkless(p) {
                                    ln.async_hold = true;
                                }
                            }
                            Req::Detect => {
                                let bad = self.cfg.faults.detect_bad_rxstatus && self.cfg.faults.hit(l);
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
                    ln.status_hold = if f.phystatus_two_cycles && f.hit(l) { 1 } else { 0 };
                } else if ln.async_hold {
                    // PhyStatus stays asserted until the MAC's AsyncPowerChangeAck, and falls once it is seen
                    if mac[l].async_power_change_ack {
                        ln.async_hold = false;
                        ln.async_extra = if f.async_ack_ignored && f.hit(l) { 8 } else { 0 };
                    }
                    ln.phy_status = !mac[l].async_power_change_ack || ln.async_extra > 0;
                } else if ln.async_extra > 0 {
                    ln.async_extra -= 1;
                    ln.phy_status = true;
                } else if ln.status_hold > 0 {
                    ln.status_hold -= 1;
                    ln.phy_status = true;
                } else if Some(self.cycle) == f.spurious_phystatus_at && f.hit(l) {
                    ln.phy_status = true;
                } else if ln.eq.hold_ps {
                    // 9.8: PhyStatus deasserts out of reset only after the write_ack of LocalFS / LF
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
            let loopback = (0..lanes).map(|l| mac[l].tx_detect_rx && !mac[l].tx_elec_idle && self.ln[l].power == pd::P0).collect();
            self.tx_q.push_back(TxWord {
                sym,
                idle: mac.iter().map(|m| m.tx_elec_idle).collect(),
                compliance: mac.iter().map(|m| m.tx_compliance).collect(),
                loopback,
                start: mac.iter().map(|m| m.tx_start_block).collect(),
                sync: mac.iter().map(|m| m.tx_sync_header).collect(),
            });
        }

        if self.rate >= 2 && !self.in_reset {
            let n = self.n();
            let r = self.rate;
            if let Some(c) = self.mac_chk.as_mut() {
                if c.gap_rate != r {
                    c.gap_rate = r;
                    c.gap = crate::blockmac::GapChecker::new(n);
                }
                c.gap.clock(m0.tx_data_valid, mac[0].tx_elec_idle);
            }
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
            if !(f.standby_status_stuck && f.hit(l)) {
                ln.standby_status = mac[l].rx_standby;
            }
        }

        // ---- outputs
        for l in 0..lanes {
            let rx_on = !self.in_reset && self.ln[l].power == pd::P0 && !mac[l].rx_standby;
            let hit = f.hit(l);
            let o = &mut self.out[l];
            o.phy_status = self.ln[l].phy_status;
            o.pclk_change_ok = self.pclk_ok;
            o.rx_standby_status = self.ln[l].standby_status;
            o.p2m = self.ln[l].mb_tx.next();
            if let Some(w) = &rx_word {
                let (d, kk, st, mut valid) = w[l];
                if self.rate >= 2 {
                    if !rx_on {
                        self.rx_align[l] = false;
                    } else if valid && !self.rx_align[l] {
                        if self.rx_blk[l].0 {
                            self.rx_align[l] = true;
                        } else {
                            valid = false;
                        }
                    }
                }
                // RxElecIdle shows in a slot that delivers no word: no RxValid during RxElecIdle (a flushed partial word goes first)
                o.rx_elec_idle = self.rx[l].idle && !valid;
                o.rx_valid = rx_on && valid;
                if f.loopback_drops_rxvalid && hit && self.lb_prev[l] {
                    o.rx_valid = false;
                }
                if o.rx_valid {
                    o.rx_data = d;
                    o.rx_data_k = kk;
                }
                o.rx_status = if o.rx_valid { st } else { 0 };
                if f.skp_status_off_com && hit && o.rx_valid && st == 0 && self.cycle > 300 && self.cycle % 211 == 0 {
                    let wb = width_bytes(self.width).unwrap_or(1) as usize;
                    let has_com = (0..wb).any(|i| (d >> (8 * i)) as u8 == k::COM && kk >> i & 1 != 0);
                    if !has_com {
                        o.rx_status = rxs::SKP_ADDED;
                    }
                }
                if self.rate >= 2 {
                    o.rx_start_block = o.rx_valid && self.rx_blk[l].0;
                    o.rx_sync_header = if o.rx_start_block { self.rx_blk[l].1 } else { 0 };
                }
                o.rx_data_valid = if self.rate >= 2 {
                    o.rx_valid && !self.rx_dv_low
                } else if n == 1 {
                    true
                } else {
                    // strobe exactly while the word is fresh; not while RxValid is low
                    let slow = f.rxdv_wrong_rate && hit && (self.cycle / u64::from(n)) % 2 == 1;
                    o.rx_valid && !slow || (f.rxdv_without_rxvalid && hit && !o.rx_valid)
                };
            } else {
                o.rx_data_valid = n == 1;
                if n > 1 {
                    o.rx_data_valid = false;
                }
                if self.rate >= 2 {
                    o.rx_start_block = false;
                    o.rx_data_valid = false;
                }
                o.rx_status = if f.skp_status_two_cycles && hit && (1..=2).contains(&o.rx_status) { o.rx_status } else { 0 };
            }
            if f.error_status_without_rxvalid && hit && self.cycle > 300 && self.cycle % 97 == 0 {
                o.rx_valid = false;
                o.rx_status = rxs::DISP_ERR;
            }
            if let Some(r) = self.ln[l].detect_result {
                o.rx_status = if self.cfg.rx_present >> l & 1 != 0 { r } else { 0 };
            }
            if f.rxvalid_in_idle && l == f.lane.unwrap_or(0) && self.cycle > 300 && self.cycle % 50 == 0 {
                o.rx_elec_idle = true;
                o.rx_valid = true;
            }
            // P2 and the PCLK-less PHY-specific states: no receive data path; RxElecIdle deasserted means a beacon (section 8.11)
            let p = self.ln[l].power;
            if p == pd::P2 || p >= 4 {
                let beacon = self.cfg.beacon_rx.is_some_and(|(a, b)| (a..b).contains(&self.cycle));
                o.rx_elec_idle = !beacon;
                o.rx_valid = f.rxvalid_in_p2 && hit && self.cycle > 300;
                if beacon {
                    self.beacon_rx_cycles[l] += 1;
                }
                if p == pd::P2 && !mac[l].tx_elec_idle {
                    self.beacon_tx_cycles[l] += 1;
                }
            }
        }
        self.skp_hold = if rx_word.is_some() && self.out[0].rx_status != 0 { 1 } else { 0 };
        self.out.clone()
    }

    /// One symbol-time word: pop the transmit queue, run the partner, deliver per lane (data, k, status, valid).
    fn slot(&mut self, m0: &MacSigs, f: &PhyFaults) -> Vec<(u32, u8, u8, bool)> {
        if self.rate >= 2 {
            return self.slot_block(m0);
        }
        let lanes = self.cfg.lanes;
        let w = width_bytes(self.width).unwrap_or(1) as usize;
        let word = self.tx_q.pop_front();
        if word.is_none() {
            self.underruns += 1;
        } else {
            self.words_sent += 1;
        }
        // loopback: a lane in loopback (or finishing the electrical idle ordered set of one) sends what it receives, not the MAC's word
        let lb_now: Vec<bool> = (0..lanes).map(|l| word.as_ref().is_some_and(|x| x.loopback[l])).collect();
        for l in 0..lanes {
            if lb_now[l] {
                self.lb_tail[l] = 0;
            } else if self.lb_was[l] && word.as_ref().is_some_and(|x| x.idle[l]) {
                // the MAC left loopback by asserting TxElecIdle: at least three bytes of the electrical idle ordered set go out first
                self.lb_tail[l] = 3;
            } else if self.lb_prev[l] {
                // left loopback into normal transmission: the running disparity continues from the looped code groups
                self.enc[l].set_rd(self.lb_rd[l]);
            }
        }
        // electrical idle per lane: a lane without a word is idle
        let idle: Vec<bool> = (0..lanes).map(|l| word.as_ref().map(|x| x.idle[l]).unwrap_or(true)).collect();
        if let Some(wd) = &word {
            for l in 0..lanes {
                if idle[l] || lb_now[l] {
                    continue;
                }
                for i in 0..w {
                    self.tx_sym[i] += 1;
                    self.tx_k[i] += u64::from(wd.sym[l][i].1);
                }
            }
        }
        // clock offset of the elastic buffer model (section 8.14): at a SKP in the transmit stream the partner is stepped one symbol
        // more or less than the local symbol time once the accumulated offset reaches a symbol
        let mut order: Vec<usize> = (0..w).collect();
        if self.cfg.eb.ppm != 0 {
            self.drift_acc += i64::from(self.cfg.eb.ppm) * w as i64;
            if let Some(wd) = &word {
                if (0..lanes).all(|l| !idle[l] && !lb_now[l]) {
                    let skp = |i: usize| (0..lanes).all(|l| wd.sym[l][i] == (k::SKP, true));
                    let ok_dup = (0..w).find(|&i| skp(i));
                    let ok_drop = (0..w).find(|&i| skp(i) && (if i == 0 { self.prev_skp } else { skp(i - 1) }));
                    if self.drift_acc >= 1_000_000 {
                        if let Some(i) = ok_dup {
                            order.insert(i, i);
                            self.drift_acc -= 1_000_000;
                            self.drift_more += 1;
                        }
                    } else if self.drift_acc <= -1_000_000 {
                        if let Some(i) = ok_drop {
                            order.remove(i);
                            self.drift_acc += 1_000_000;
                            self.drift_less += 1;
                        }
                    }
                }
            }
        }
        if let Some(wd) = &word {
            self.prev_skp = wd.sym[0][w - 1] == (k::SKP, true);
        }
        let n_arr = order.len();
        let mut got: Vec<Vec<(u16, bool)>> = vec![Vec::new(); lanes];
        for &i in &order {
            let mut pins = PinsIn { not_reset: m0.reset_n, ..Default::default() };
            let mut eidle = 0u16;
            for l in 0..lanes {
                let looping = lb_now[l] || self.lb_tail[l] > 0;
                if looping {
                    // the code group the partner sent one symbol time ago, and its idle state
                    let code = self.last_out.link_out[l];
                    let pidle = self.last_out.elec_idle_out >> l & 1 != 0;
                    pins.link_in[l] = code;
                    if pidle {
                        eidle |= 1 << l;
                    } else {
                        let ones = (code & 0x3ff).count_ones();
                        if ones == 6 {
                            self.lb_rd[l] = 1;
                        } else if ones == 4 {
                            self.lb_rd[l] = -1;
                        }
                    }
                    self.loop_sent += 1;
                    if !lb_now[l] {
                        self.loop_tail_sent += 1;
                        self.lb_tail[l] -= 1;
                    }
                    self.link_tx[l] = (code, pidle);
                    continue;
                }
                if idle[l] {
                    eidle |= 1 << l;
                } else {
                    let (b, kk) = word.as_ref().unwrap().sym[l][i];
                    if i == 0 && word.as_ref().unwrap().compliance[l] {
                        self.enc[l].set_negative();
                    }
                    pins.link_in[l] = self.enc[l].encode(b, kk);
                }
                self.link_tx[l] = (pins.link_in[l], idle[l]);
            }
            pins.elec_idle_in = eidle;
            // the 8b/10b lane checker (2.5 / 5.0 GT/s: `PHY-RT-04` and the Loopback / Compliance entry rules) on what the MAC sends
            if self.rate < 2 {
                if let Some(c) = self.mac_chk.as_mut() {
                    if eidle & 1 != 0 {
                        if let Some((_, k)) = c.line8.as_mut() {
                            k.idle();
                        }
                    } else {
                        if c.line8.as_ref().is_none_or(|(rr, _)| *rr != self.rate) {
                            if let Some((_, old)) = c.line8.take() {
                                c.viol.extend(old.violations.iter().cloned());
                            }
                            c.line8 = Some((self.rate, Checker8::new(lanes, self.rate).with_l0_skp()));
                        }
                        c.line8.as_mut().unwrap().1.clock(&pins.link_in);
                    }
                }
            }
            let po = self.runner.clock(pins);
            self.last_out = po;
            for l in 0..lanes {
                let pidle = po.elec_idle_out >> l & 1 != 0;
                got[l].push((po.link_out[l], pidle));
            }
        }
        for l in 0..lanes {
            self.lb_prev[l] = lb_now[l] || self.lb_tail[l] > 0;
            self.lb_was[l] = lb_now[l];
        }
        let eb_active = self.cfg.skp_adjust != 0 || self.cfg.eb.ppm != 0;
        let (nominal, depth, thresh) = (self.cfg.eb.nominal, self.cfg.eb.depth, self.cfg.eb.thresh);
        let mut res = Vec::new();
        for l in 0..lanes {
            let polarity = self.ln[l].polarity ^ (self.cfg.rx_invert >> l & 1 != 0);
            let mut pushed = 0usize;
            for &(code, pidle) in &got[l] {
                // the line stage: lane-to-lane skew
                let rl = &mut self.rx[l];
                rl.delay.push_back((code, pidle));
                let (code, pidle) = rl.delay.pop_front().unwrap_or((code, pidle));
                pushed += 1;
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
                    rl.primed = false;
                    rl.os = 0;
                    rl.ovf_pending = false;
                    self.dec[l].reset();
                    continue;
                }
                rl.idle = false;
                rl.flushing = false;
                let code = if polarity { code ^ 0x3ff } else { code };
                let mut rx = self.dec[l].decode(code);
                // a stimulus: the n-th SKP symbol of a lane is a bad code group
                if let (Rx::Sym { byte, k: true }, Some((el, n))) = (rx, self.cfg.line_error_skp) {
                    if byte == k::SKP && el == l && rl.locked {
                        rl.skp_seen += 1;
                        if rl.skp_seen == n {
                            rx = Rx::DecodeErr;
                        }
                    }
                }
                let item = match rx {
                    Rx::Sym { byte, k: kk } => {
                        if !rl.locked && kk && byte == k::COM {
                            rl.locked = true;
                        }
                        Some((byte, kk, 0u8))
                    }
                    Rx::DispErr { byte, k: kk } => Some((byte, kk, rxs::DISP_ERR)),
                    Rx::DecodeErr => {
                        // section 8.15.1: an EDB takes the place of the byte that could not be decoded
                        Some(if f.decode_err_no_edb && f.hit(l) { (0xff, false, rxs::DECODE_ERR) } else { (k::EDB, true, rxs::DECODE_ERR) })
                    }
                };
                let Some((byte, kk, mut st)) = item else { continue };
                if !rl.locked {
                    continue;
                }
                let is_plain = st == 0;
                if is_plain && eb_active {
                    // write side of the elastic buffer: a SKP ordered set may be stretched or shrunk by one SKP (sections 8.14)
                    if kk && byte == k::COM {
                        rl.os = 1;
                    } else if kk && byte == k::SKP && rl.os == 1 {
                        rl.os = 2;
                        let est = rl.q.len() as i32 + 1 + (n_arr - pushed) as i32 - w as i32;
                        let rel = est - nominal as i32;
                        let adj = self.cfg.skp_adjust;
                        let com_at_back = rl.q.back().is_some_and(|e| e.0 == k::COM && e.1);
                        #[derive(PartialEq)]
                        enum Act {
                            No,
                            Remove,
                            Add,
                        }
                        let act = if !com_at_back {
                            Act::No
                        } else if adj < 0 {
                            if est >= 2 { Act::Remove } else { Act::No }
                        } else if adj > 0 {
                            if est + 1 + (w as i32) <= depth as i32 { Act::Add } else { Act::No }
                        } else if rel >= thresh {
                            Act::Remove
                        } else if rel <= -thresh {
                            Act::Add
                        } else {
                            Act::No
                        };
                        match act {
                            Act::Remove => {
                                rl.q.back_mut().unwrap().2 = rxs::SKP_REMOVED;
                                self.eb_removed += 1;
                                continue;
                            }
                            Act::Add => {
                                rl.q.back_mut().unwrap().2 = rxs::SKP_ADDED;
                                rl.q.push_back((k::SKP, true, 0));
                                self.eb_added += 1;
                            }
                            Act::No => {}
                        }
                    } else if !(kk && byte == k::SKP) {
                        rl.os = 0;
                    }
                } else if !is_plain {
                    rl.os = 0;
                }
                if eb_active && rl.q.len() >= depth {
                    // overflow: the symbol is dropped, and RxStatus 101 goes with the symbol that takes its place in the stream
                    rl.ovf_pending = true;
                    self.eb_overflow += 1;
                    continue;
                }
                if rl.ovf_pending {
                    rl.ovf_pending = false;
                    if st == 0 {
                        st = rxs::EB_OVERFLOW;
                    }
                }
                rl.q.push_back((byte, kk, st));
            }
            // deliver a word (the elastic buffer starts delivering at nominal + one word and keeps that fill)
            let rl = &mut self.rx[l];
            if eb_active && !rl.flushing && !rl.primed && rl.q.len() >= nominal + w {
                rl.primed = true;
            }
            let holding = eb_active && !rl.flushing && !rl.primed;
            if !holding && rl.q.len() >= w {
                let (mut d, mut kk, mut st) = (0u32, 0u8, 0u8);
                for i in 0..w {
                    let (b, k2, s) = rl.q.pop_front().unwrap();
                    d |= u32::from(b) << (8 * i);
                    kk |= u8::from(k2) << i;
                    self.rx_sym[i] += 1;
                    self.rx_k[i] += u64::from(k2);
                    if status_rank(s) < status_rank(st) {
                        st = s;
                    }
                }
                if rl.q.is_empty() {
                    rl.flushing = false;
                }
                if st == rxs::SKP_ADDED || st == rxs::SKP_REMOVED {
                    if let Some(i) = (0..w).find(|&i| (d >> (8 * i)) as u8 == k::COM && kk >> i & 1 != 0) {
                        self.eb_com_pos[i] += 1;
                    }
                }
                res.push((d, kk, st, true));
            } else if eb_active && rl.primed && !rl.flushing && rl.locked {
                // underflow: the symbols that are there, then an EDB for each one missing (section 8.15.3)
                let (mut d, mut kk) = (0u32, 0u8);
                for i in 0..w {
                    let (b, k2) = if let Some((b, k2, _)) = rl.q.pop_front() { (b, k2) } else { (k::EDB, true) };
                    d |= u32::from(b) << (8 * i);
                    kk |= u8::from(k2) << i;
                    self.rx_sym[i] += 1;
                    self.rx_k[i] += u64::from(k2);
                }
                self.eb_underflow += 1;
                res.push((d, kk, rxs::EB_UNDERFLOW, true));
            } else {
                if rl.flushing {
                    // too few symbols left to make a word: nothing to deliver
                    rl.q.clear();
                    rl.flushing = false;
                }
                res.push((0, 0, 0, false));
            }
        }
        let _ = f;
        res
    }

    /// Block mode (8.0 / 16.0 / 32.0 GT/s, 32-bit data path): one PIPE word per lane in, one out per symbol-time group. The words are
    /// serialised to the lane pins of [`pcievhost::specphy::pins`] (sync header on the first symbol of a block), the partner is
    /// stepped once per symbol, and its lane pins are cut back into words with `RxStartBlock` / `RxSyncHeader` (the same conversion
    /// as `pipeblk`). The PHY deasserts RxDataValid for one slot after every 16 blocks (section 8.27: the 2 sync-header bits per
    /// block are the PHY's backlog); electrical idle is a word with no block.
    fn slot_block(&mut self, m0: &MacSigs) -> Vec<(u32, u8, u8, bool)> {
        let lanes = self.cfg.lanes;
        let word = self.tx_q.pop_front();
        if word.is_none() {
            self.underruns += 1;
            if self.blk_active {
                // a TxDataValid gap inside a stream (section 8.27): the line stalls for one word time, nothing goes out or comes in
                self.rx_dv_low = true;
                self.rx_blk.iter_mut().for_each(|b| *b = (false, 0));
                return (0..lanes).map(|_| (0, 0, 0, false)).collect();
            }
        } else {
            self.words_sent += 1;
            self.blk_words_tx += 1;
        }
        self.blk_active = word.as_ref().is_some_and(|w| !w.idle[0]);
        if let (Some(c), Some(wd)) = (self.mac_chk.as_mut(), word.as_ref()) {
            if c.word_rate != self.rate {
                c.word_rate = self.rate;
                let skp = if self.rate >= 4 { 0x99 } else { 0xAA };
                c.word_ids.extend(c.words.iter().flat_map(|w| w.ids()));
                c.words = (0..lanes).map(|_| WordChecker::new(skp)).collect();
            }
            for l in 0..lanes {
                let s = &wd.sym[l];
                c.words[l].word(&PipeWord { data: [s[0].0, s[1].0, s[2].0, s[3].0], start_block: wd.start[l], sync_header: if wd.start[l] { wd.sync[l] } else { 0 }, elec_idle: wd.idle[l] });
            }
        }
        for l in 0..lanes {
            let pw = match &word {
                Some(wd) if !wd.idle[l] => {
                    let s = &wd.sym[l];
                    PipeWord { data: [s[0].0, s[1].0, s[2].0, s[3].0], start_block: wd.start[l], sync_header: if wd.start[l] { wd.sync[l] } else { 0 }, elec_idle: false }
                }
                _ => PipeWord { elec_idle: true, ..Default::default() },
            };
            self.p2w[l].push_word(&pw);
        }
        for _ in 0..4 {
            let mut pins = PinsIn { not_reset: m0.reset_n, ..Default::default() };
            let mut eidle = 0u16;
            for l in 0..lanes {
                let p = self.p2w[l].pop();
                pins.link_in[l] = p;
                let idle = word.as_ref().is_none_or(|wd| wd.idle[l]);
                if idle {
                    eidle |= 1 << l;
                }
                self.link_tx[l] = (p, idle);
            }
            pins.elec_idle_in = eidle;
            if let Some(c) = self.mac_chk.as_mut() {
                if eidle & 1 != 0 {
                    if let Some((_, k)) = c.line.as_mut() {
                        k.idle();
                    }
                } else if let Some(r) = Rate::from_gen(u32::from(self.rate) + 1) {
                    if c.line.as_ref().is_none_or(|(rr, _)| *rr != self.rate) {
                        if let Some((_, old)) = c.line.take() {
                            c.viol.extend(old.violations.iter().cloned());
                        }
                        c.line = Some((self.rate, Checker128::new(lanes, r, false)));
                    }
                    c.line.as_mut().unwrap().1.clock(&pins.link_in);
                }
            }
            let po = self.runner.clock(pins);
            self.last_out = po;
            for l in 0..lanes {
                let ei = po.elec_idle_out >> l & 1 != 0;
                let pin = if ei { 0 } else { po.link_out[l] };
                if let Some(w) = self.w2p[l].push(pin) {
                    self.rxq[l].push_back(w);
                }
            }
        }
        // one word per lane per slot; a gap slot after every 16 blocks
        self.rx_dv_low = false;
        let mut res = Vec::with_capacity(lanes);
        let gap_due = self.rx_gap && self.rxq.iter().all(|q| q.front().is_some_and(|w| w.start_block));
        if gap_due {
            self.rx_gap = false;
            self.rx_dv_low = true;
            self.rx_blocks = 0;
            for l in 0..lanes {
                self.rx_blk[l] = (false, 0);
                res.push((0, 0, 0, false));
            }
            return res;
        }
        for l in 0..lanes {
            match self.rxq[l].pop_front() {
                Some(w) if !w.elec_idle => {
                    self.rx[l].idle = false;
                    let d = u32::from_le_bytes(w.data);
                    self.rx_blk[l] = (w.start_block, w.sync_header);
                    if l == 0 && w.start_block {
                        self.rx_blocks += 1;
                        if self.rx_blocks >= 16 {
                            self.rx_gap = true;
                        }
                    }
                    self.blk_words_rx += u64::from(l == 0);
                    for i in 0..4 {
                        self.rx_sym[i] += 1;
                    }
                    res.push((d, 0, 0, true));
                }
                Some(_) => {
                    // electrical idle: the block counter restarts with the next stream
                    self.rx[l].idle = true;
                    if l == 0 {
                        self.rx_blocks = 0;
                        self.rx_gap = false;
                    }
                    self.rx_blk[l] = (false, 0);
                    res.push((0, 0, 0, false));
                }
                None => {
                    self.rx_blk[l] = (false, 0);
                    res.push((0, 0, 0, false));
                }
            }
        }
        res
    }

    /// The transmitter setting the spec-mode partner applies on lane `l` (what a receiver evaluation looks at).
    fn partner_coef(&mut self, l: usize) -> Option<pcievhost::specphy::train::Coef> {
        match &mut self.runner {
            Partner::Spec(n) => Some(n.core.tx_setting(l).1),
            Partner::Engine(_) => None,
        }
    }

    fn mbus_step(&mut self, l: usize, m2p: u8, f: &PhyFaults) {
        if self.in_reset {
            return;
        }
        let eqcfg = self.cfg.mb_eq.clone();
        let pc = if eqcfg.is_some() { self.partner_coef(l) } else { None };
        let cycle = self.cycle;
        let rate = self.rate;
        let lat = self.cfg.mb_ack_latency;
        let ef = self.cfg.eq_faults.clone();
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
        if Some(cycle) == f.spurious_write_ack_at && f.hit(l) {
            ln.mb_tx.send(Msg::WriteAck);
        }
        match ln.mb_dec.push(m2p) {
            Dec::Msg(Msg::WriteU { addr, data }) => ln.mb_wbuf.push((addr, data)),
            Dec::Msg(Msg::WriteC { addr, data }) => {
                ln.mb_wbuf.push((addr, data));
                let w = std::mem::take(&mut ln.mb_wbuf);
                if let Some(c) = &eqcfg {
                    ln.eq.on_commit(c, &ef, cycle, rate, &w, &mut ln.regs, pc);
                } else {
                    for &(a, d) in &w {
                        ln.regs.insert(a, d);
                    }
                }
                for &(a, d) in &w {
                    if a == 0x3 {
                        ln.polarity = d & 2 != 0;
                    }
                }
                if !(f.no_write_ack && f.hit(l)) {
                    ln.mb_acks.push_back((lat, Msg::WriteAck));
                }
            }
            Dec::Msg(Msg::Read { addr }) => {
                let d = ln.regs.get(&addr).copied().unwrap_or(0);
                ln.mb_acks.push_back((lat, Msg::ReadCpl { data: d }));
            }
            Dec::Msg(Msg::WriteAck) => ln.eq.on_ack(),
            _ => {}
        }
        if let Some(c) = &eqcfg {
            ln.eq.inject(&ef, cycle);
            let free = !ln.mb_tx.busy();
            if let Some(g) = ln.eq.tick(c, &ef, rate, &mut ln.regs, pc, free) {
                for m in g {
                    ln.mb_tx.send(m);
                }
            }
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
