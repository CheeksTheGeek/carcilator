// SPDX-License-Identifier: GPL-3.0-or-later
//! A spec-mode training node on the lane pins: the [`Ltssm`] core of `train.rs` with the lane codecs of every coding of the
//! specification under it: 8b/10b code groups with the 16-bit scrambler (2.5, 5.0 GT/s), 128b/130b blocks with the 23-bit scrambler
//! and sync headers (8.0, 16.0, 32.0 GT/s, [`LaneTx`] / [`LaneRx`]) and 1b/1b with PAM4 level bytes (64.0 GT/s, TS0 / TS1 / TS2 with
//! half scrambling and DC Balance Symbols, IDLE flits). The pins are the ones of the engine shell (`Bus`): 10 bits per lane and symbol
//! time, the sync header in bits 9:8 of the first symbol of a block.
//!
//! One core step is one slot of 16 symbol times; SKP Ordered Sets are inserted between slots on their schedule (4.2.8.4) and are not
//! seen by the core. Data traffic is not carried here: in L0 the node sends idle data (Data Blocks of IDL tokens / IDLE flits); the data
//! path of a model that has traffic is `link.rs` (engine) or the PIPE MAC.
#![allow(clippy::collapsible_if, clippy::type_complexity, clippy::collapsible_match, clippy::field_reassign_with_default, clippy::manual_memcpy, clippy::needless_range_loop)]

use super::checker::{Checker128, Checker64, OsStats, Violation};
use super::checker8::Checker8;
use super::compl::{self, Blk128, Blk1b, Pat};
use super::block::{LaneCfg, LaneRx, LaneTx, SYNC_DATA, SYNC_OS};
use super::enc8::{k, Decoder, Encoder, Rx as Dx};
use super::flit::{eieos_1b, eios_1b, infer_os, sds_1b, skp_1b, stripe, unstripe, Os1b, SkpPayload};
use super::flitio::{build_flit, pack_levels, parse_flit, unpack_levels, Dlp};
use super::os::{self, OsKind, Rate};
use super::pam4::{Pam4Rx, Pam4Tx};
use super::scrambler::Lfsr;
use super::tokens;
use super::train::{coding, Cfg, Coding, Ltssm, RateIx, RxOs, St, TxOs};
use super::tsx::{TsKind, TsMsg, K_COM};
use super::pins;
use crate::bus::{PinsIn, PinsOut};
use std::collections::VecDeque;

type Row = [u16; 16];

/// SKP schedule in slots: 1180 symbol times at 8b/10b (4.2.8.4), 372 blocks at 128b/130b, 745 blocks at 1b/1b.
fn skp_interval(c: Coding) -> u32 {
    match c {
        Coding::B8b10b => 74,
        Coding::B128 => 372,
        Coding::B1b1b => 745,
    }
}

/// Everywhere but a Retimer's receive side a Control SKP OS is a SKP OS.
fn plain_skp(o: RxOs) -> RxOs {
    if o == RxOs::CtlSkp {
        RxOs::Skp
    } else {
        o
    }
}

/// The longest interval the specification allows between two SKP Ordered Sets a Transmitter schedules (4.2.8.4 p.539: 1180 .. 1538 Symbol Times at 8b/10b, 370 .. 375 Blocks at
/// 128b/130b), in slots of 16 Symbol Times, less the SKP Ordered Set's own time: a Retimer that forwards the received ones waits that long for the next before it schedules its own.
fn skp_limit(c: Coding) -> u32 {
    match c {
        Coding::B8b10b => 94,
        Coding::B128 => 374,
        Coding::B1b1b => skp_interval(c),
    }
}

/// 16-bit scrambler of 8b/10b (Appendix C.1), as the reference MAC: key from the high byte, COM re-initialises, SKP does not advance.
#[derive(Clone, Copy)]
struct Scr8 {
    lfsr: u32,
}

impl Scr8 {
    fn key(&self) -> u8 {
        crate::codec::BITREV8[((self.lfsr & 0xff00) >> 8) as usize] as u8
    }

    fn advance(&mut self, reset: bool) {
        if reset {
            self.lfsr = 0xffff;
            return;
        }
        let l = self.lfsr;
        let mut n = ((l & 0xff) << 8) | ((l & 0xff00) >> 8);
        n ^= (l & 0xff00) >> 5;
        n ^= (l & 0xff00) >> 4;
        n ^= (l & 0xff00) >> 3;
        self.lfsr = n;
    }
}

/// How one 1b/1b symbol is formed (4.2.3.1.2).
#[derive(Clone, Copy, PartialEq, Eq)]
enum Sym1 {
    Plain,
    Scrambled,
    Half,
}

/// One lane of 1b/1b: scrambler, Gray coding / precoding, PAM4 levels.
#[derive(Clone)]
struct Lane1 {
    lfsr: Lfsr,
    tx: Pam4Tx,
    rx: Pam4Rx,
    dc: i32,
    /// Even parity of the scrambled flit bits sent since the last SKP OS (Port Parity).
    par: u8,
}

fn lvl(p: u8) -> i32 {
    match p & 3 {
        0 => 0,
        1 => 1,
        3 => 2,
        _ => 3,
    }
}

impl Lane1 {
    fn new(l: usize) -> Lane1 {
        Lane1 { lfsr: Lfsr::new(l), tx: Pam4Tx::new(false), rx: Pam4Rx::new(false), dc: 0, par: 0 }
    }

    fn bal(pin: u8) -> i32 {
        (0..4).map(|k| 2 * lvl(pin >> (2 * k)) - 3).sum()
    }

    /// A flit symbol: scrambled, counted into the Port Parity, Gray coded, precoded.
    fn tx_flit_sym(&mut self, b: u8) -> u8 {
        let ks = self.lfsr.step();
        let s = b ^ ks;
        self.par ^= (s.count_ones() & 1) as u8;
        let w = pack_levels(self.tx.symbol(s, true));
        self.dc += Self::bal(w);
        w
    }

    /// One transmitted symbol: the pin byte (four packed levels). The LFSR steps for every symbol of an OS.
    fn tx_sym(&mut self, b: u8, m: Sym1) -> u8 {
        let ks = self.lfsr.step();
        let w = match m {
            Sym1::Plain => pack_levels(self.tx.symbol(b, false)),
            Sym1::Scrambled => pack_levels(self.tx.symbol(b ^ ks, true)),
            Sym1::Half => {
                let s = b ^ ks;
                let mut f = 0u8;
                for k in 0..4 {
                    if s >> (2 * k + 1) & 1 != 0 {
                        f |= 3 << (2 * k);
                    }
                }
                let o = pack_levels(Pam4Tx::new(false).symbol(f, true));
                self.tx.symbol(0, false);
                o
            }
        };
        self.dc += Self::bal(w);
        w
    }

    /// The 16 pin bytes of a TS (`b` = logical bytes of `TsMsg::bytes_1b`): symbols 0 and 8 plain, 1..6 and 9..14 scrambled (half scrambled for
    /// TS0), 7 and 15 the byte parity scrambled or a DC Balance Symbol (00h / FFh) when the running balance is beyond 47.
    fn ts(&mut self, b: &[u8; 16], ts0: bool) -> [u8; 16] {
        let m = if ts0 { Sym1::Half } else { Sym1::Scrambled };
        let mut o = [0u8; 16];
        for i in 0..16 {
            o[i] = match i % 8 {
                0 => self.tx_sym(b[i], Sym1::Plain),
                7 if self.dc > 47 => self.tx_sym(0x00, Sym1::Plain),
                7 if self.dc < -47 => self.tx_sym(0xFF, Sym1::Plain),
                _ => self.tx_sym(b[i], m),
            };
        }
        o
    }

    fn rx_sym(&mut self, w: u8, m: Sym1) -> u8 {
        let ks = self.lfsr.step();
        match m {
            Sym1::Plain => self.rx.symbol(unpack_levels(w), false),
            Sym1::Scrambled => self.rx.symbol(unpack_levels(w), true) ^ ks,
            // TS0 bypasses precoding (4.2.3.1.4): Gray coding only
            Sym1::Half => {
                let g = Pam4Rx::new(false).symbol(unpack_levels(w), true);
                self.rx.symbol([0; 4], false);
                g ^ ks
            }
        }
    }

    /// Decode a TS from 16 pin bytes: the first valid half decides (4.2.3.1.2 p.346).
    fn rx_ts(&mut self, w: &[u8]) -> Option<TsMsg> {
        let ts0 = w[0] == 0x33 || self.peek_plain(w[0]) == 0x33;
        let m = if ts0 { Sym1::Half } else { Sym1::Scrambled };
        let mut d = [0u8; 16];
        let mut dc = [false; 2];
        for i in 0..16 {
            d[i] = if i % 8 == 0 { self.rx_sym(w[i], Sym1::Plain) } else { self.rx_sym(w[i], m) };
            if i % 8 == 7 && (w[i] == 0x00 || w[i] == 0xFF) {
                dc[i / 8] = true;
            }
        }
        for h in 0..2 {
            if dc[h] {
                continue;
            }
            let half: [u8; 8] = d[8 * h..8 * h + 8].try_into().unwrap();
            if let Some(t) = TsMsg::from_half_1b(&half) {
                return Some(t);
            }
        }
        None
    }

    fn peek_plain(&self, w: u8) -> u8 {
        (0..4).fold(0, |a, k| a | ((w >> (2 * k)) & 3) << (2 * k))
    }

    fn reset(&mut self) {
        self.lfsr.reset();
        self.dc = 0;
    }
}

/// Block assembler of one lane at 128b/130b (the sync header marks the first symbol; a SKP OS is variable).
#[derive(Clone, Default)]
struct BlkRx {
    cur: Option<(u8, Vec<u8>)>,
}

impl BlkRx {
    fn push(&mut self, pin: u16, skp: u8) -> Vec<(u8, Vec<u8>)> {
        let (h, b) = pins::unpack(pin);
        let mut out = vec![];
        if h != 0 {
            if let Some(c) = self.cur.take() {
                if c.0 == SYNC_OS && c.1.first() == Some(&skp) {
                    out.push(c);
                }
            }
            self.cur = Some((h, vec![b]));
        } else if let Some(c) = self.cur.as_mut() {
            c.1.push(b);
        }
        if let Some(c) = &self.cur {
            let is_skp = c.0 == SYNC_OS && c.1.first() == Some(&skp);
            if !is_skp && c.1.len() == 16 {
                out.push(self.cur.take().unwrap());
            } else if is_skp {
                // the END group (E1h / 78h) is the first group of 4 whose first symbol is not the SKP symbol; 3 symbols follow it
                let n = c.1.len();
                if n >= 4 {
                    if let Some(end) = (0..n / 4).map(|g| g * 4).find(|&i| c.1[i] != skp) {
                        if n == end + 4 {
                            out.push(self.cur.take().unwrap());
                        }
                    }
                }
            }
        }
        out
    }
}

/// Lanes at 8b/10b: symbol collection per lane.
#[derive(Clone, Default)]
struct Os8 {
    cur: Vec<u16>,
    data: Vec<u16>,
}

/// Counters the tests read.
#[derive(Clone, Debug, Default)]
pub struct NodeStats {
    pub tx_slots: u64,
    pub tx_skp: u64,
    pub rx_ts: u64,
    pub rx_bad: u64,
    pub rx_idle: u64,
    /// Rows of Polling.Compliance patterns the lane checker examined.
    pub cmp_rows: u64,
    /// SKP Ordered Sets this node sent directly after another SKP Ordered Set (the scheduled one of the codec, or a Control SKP OS of the core).
    pub skp_in_row: u64,
}

/// What the node's L0 carries when it runs Flit Mode: a Flit Mode Port above the node (the Data Link / Transaction Layer of `crates/pcie-flit`
/// implements it): one 242-byte flit body (236 TLP bytes + DLP0..5, what the flit CRC covers) per flit time in each direction.
pub trait FlitPort {
    /// The next flit to send (an all-zero body is an IDLE flit).
    fn tx(&mut self) -> [u8; 242];
    /// A flit arrived (`valid`: CRC good after FEC correction).
    fn rx(&mut self, body: &[u8; 242], valid: bool);
    /// The LTSSM reached L0.
    fn l0(&mut self) {}
    /// L0p: the width the Data Link Layer agreed with its partner (4.2.6.7: the L0p Request / Ack handshake of the Link Management DLLPs): the lanes, and
    /// whether this Port made the request. Polled once per flit; `Some` once per agreement.
    fn l0p_width(&mut self) -> Option<(u8, bool)> {
        None
    }
    /// The Link went through Recovery: it is at its configured width again (4.2.6.7 p.446).
    fn recovery(&mut self) {}
    /// Cut-through at 128b/130b and 1b/1b (a Retimer's Pseudo Port, 4.3.8): the port takes the flit as its Blocks arrive ([`FlitPort::rx_chunk`], 16 Symbols per Lane) and sends the Blocks of the
    /// flit it transmits ([`FlitPort::tx_begin`], [`FlitPort::tx_chunk`]) from what has arrived, so a flit leaves 2 Blocks behind the one it comes from instead of after the whole
    /// flit. A port that answers `false` gets the flit as a whole through `tx` / `rx`, as before.
    fn cut_through(&self) -> bool {
        false
    }
    /// The Link reached L0 using 128b/130b or 1b/1b (`true`) or 8b/10b: whether [`FlitPort::cut_through`] applies.
    fn set_cut(&mut self, _on: bool) {}
    /// A Block of the flit being received arrived on `lanes` Lanes: the next 16 x `lanes` bytes of the flit as it is on the wire (256 bytes with its CRC and FEC, striped over the Lanes
    /// as Tables 4-10 .. 4-14: byte k is Symbol k / `lanes` of Lane k mod `lanes`), the Block's last Symbol arrived at node clock `clock`.
    fn rx_chunk(&mut self, _bytes: &[u8], _clock: u64) {}
    /// A flit starts on `lanes` Lanes: whether its Blocks are there to be sent (`true`: the Blocks are asked for by [`FlitPort::tx_chunk`], one per Block time, and
    /// [`FlitPort::tx_end`] follows the last; `false`: send `tx`'s flit instead).
    fn tx_begin(&mut self, _lanes: usize) -> bool {
        false
    }
    /// The next `n` bytes (16 x lanes) of the flit being sent; its Block's first Symbol goes out at node clock `clock`.
    fn tx_chunk(&mut self, _n: usize, _clock: u64) -> Option<Vec<u8>> {
        None
    }
    /// The last Block of the flit went out.
    fn tx_end(&mut self) {}
    /// A SKP Ordered Set came in on the Lanes in L0 (`clock`: its last Symbol).
    fn rx_skp(&mut self, _clock: u64) {}
    /// A port whose transmitter sends a SKP Ordered Set where one was received ([`FlitPort::skp_now`]) instead of at the codec's own interval, which it keeps only as the longest
    /// interval the specification allows without one.
    fn skp_forward(&self) -> bool {
        false
    }
    /// The transmitter sent a SKP Ordered Set of its own, not one that was received (the interval ran out): the next one received is not sent on.
    fn skp_own(&mut self) {}
    /// Asked at each flit boundary of a port that forwards SKP Ordered Sets: one was received since the last one that was sent.
    fn skp_now(&mut self) -> bool {
        false
    }
    /// A flit (whatever its state) was completely received at node clock `clock`: `symbols` Symbol Times per flit on the Lanes it came over (its framing, for a port that wants
    /// its own transmit framing to line up with it).
    fn rx_flit_mark(&mut self, _clock: u64, _symbols: usize) {}
    /// Asked once per slot of Recovery.RcvrCfg before the Port leaves it (the SDS of the Data Stream follows): whether to send TS2 for one more slot, to move the flit framing of the
    /// Data Stream by a slot of 16 Symbols.
    fn hold_sds(&mut self, _clock: u64, _lead: u64) -> bool {
        false
    }
}

pub struct TrainNode {
    pub core: Ltssm,
    w: usize,
    x12: bool,
    clock: u64,
    // ---- transmit
    txq: VecDeque<(Row, u16)>,
    rate: RateIx,
    enc: Vec<Encoder>,
    scr8: Vec<Scr8>,
    ltx: Vec<LaneTx>,
    l1tx: Vec<Lane1>,
    last_data: bool,
    last_quiet: bool,
    since_skp: u32,
    // ---- receive
    rrate: RateIx,
    dec: Vec<Decoder>,
    scr8rx: Vec<Scr8>,
    o8: Vec<Os8>,
    lrx: Vec<LaneRx>,
    brx: Vec<BlkRx>,
    l1rx: Vec<Lane1>,
    q1: Vec<VecDeque<u8>>,
    r1: R1,
    pending: Vec<VecDeque<RxOs>>,
    ei_run: u32,
    rx_ei_prev: bool,
    pub stats: NodeStats,
    chk: Option<Chk>,
    /// A rate change the owner of the PIPE interface must carry out (TxElecIdle high, Rate, PhyStatus) before the first slot of the new rate
    /// goes out ([`TrainNode::gate_rate_changes`]).
    gate: bool,
    held: Option<(Vec<TxOs>, RateIx)>,
    port: Option<Box<dyn FlitPort>>,
    was_l0: bool,
    /// 1b/1b: the SDS pair was just received (the Control SKP OS that follows it starts the flit stream).
    after_sds: bool,
    /// Flit Mode over 128b/130b: the lane bytes of the flit being received.
    flbuf: Vec<Vec<u8>>,
    /// Loopback Follower: the node retransmits the received pins ([`Ltssm::lb_echo`]); `echo_n` counts the clocks to the next core step.
    was_echo: bool,
    echo_n: u32,
    /// Polling.Compliance: the pattern position (symbols per lane at 8b/10b, blocks at 128b/130b and 1b/1b, UIs of the jitter pattern) and the
    /// receive side of the Modified Compliance Pattern (Pattern Lock and Receiver Error Count per lane, 4.2.10).
    comp_on: bool,
    comp_n: u64,
    comp_lock: Vec<bool>,
    comp_err: Vec<u32>,
    comp_hist: Vec<[(u8, bool); 4]>,
    /// L0p (4.2.6.7): the transmit / receive active width, the lanes turned off (electrical idle), the width change in progress.
    aw: usize,
    aw_rx: usize,
    off_tx: u16,
    l0p: Option<L0pOp>,
    rx_ei_mask: u16,
    /// Receive side of an up-size: the target width and the lanes' counters (index lane - `aw_rx`).
    up_rx: Option<(usize, Vec<UpRx>)>,
    pub l0p_log: Vec<String>,
    /// A deliberate defect of the receiving side of an L0p up-size, for the handshake checker's negative tests: 1 a Port that did not request starts the lanes
    /// without waiting for the electrical idle exit, 2 TS2 before eight TS1 / TS2 were received, 0 none.
    pub l0p_fault: u8,
    /// A Retimer's controller (`specphy::retltssm`) that decides what this Pseudo Port transmits each slot instead of its own LTSSM stepping on its own: it is given the
    /// Ordered Sets the lanes received and the core (to adopt into Recovery.Equalization, to set the rate of the codec).
    pub tap: Option<Box<dyn FnMut(&[Option<RxOs>], &mut Ltssm) -> Vec<TxOs>>>,
    /// A Retimer's receive side (`specphy::retltssm`): the Ordered Set a Pseudo Port has received is handed to the Retimer when its last Symbol arrives, not at the next slot of this
    /// Pseudo Port's transmitter (`None`: asked whether the Retimer takes it, `Some`: the Ordered Set, one entry per lane). That keeps the time from the Receiver to the other
    /// Pseudo Port's Transmitter at the 16 Symbol Times of the Ordered Set; waiting for the slot is up to 15 more.
    pub rx_tap: Option<Box<dyn FnMut(Option<&[Option<RxOs>]>) -> bool>>,
    /// A Retimer's cut-in: an Ordered Set to forward is waiting for this Pseudo Port (the Retimer's answer to "may the Transmitter leave electrical idle now").
    pub tap_ready: Option<Box<dyn FnMut() -> bool>>,
    /// A cut-through flit in progress (128b/130b, [`FlitPort::cut_through`]): the next Block and the number of Blocks the flit has on this many Lanes.
    cut: Option<(usize, usize)>,
    /// 1b/1b receive side of a cut-through flit in progress: the descrambled Symbols of each Lane so far.
    flrx: Option<Vec<Vec<u8>>>,
    /// 1b/1b: whether the flit being received is handed to a cut-through port Block by Block, decided at its first unit (a flit that is part way in when the Link reaches L0 is not).
    fl_cut: Option<bool>,
    /// A cut-through flit that starts when the SKP Ordered Set sent in front of it is out.
    cut_wait: Option<Vec<TxOs>>,
    /// 128b/130b: Blocks go to a cut-through port from the first Block of a flit on (what was in progress when the Port reached L0 is not handed over).
    cut_rx: bool,
    /// 1b/1b transmit side of a cut-through flit: what the Lanes being activated by an L0p up-size send in the flit's time (computed at its start, 16 Symbols a Block).
    cut_join: Vec<Vec<u8>>,
    /// Loopback Follower of the Lane under test procedure (4.2.7.10.2 p.527): the Modified Compliance Pattern rows of the Lanes that are not under test, and the checker that
    /// watches them; `lut_fault` is a deliberate defect for the rules' negative tests (1: the Modified Compliance Pattern although the Lead did not ask for it, 2: idle although
    /// it did), `lut_viol` the findings of `PHY-LBK-07` / `PHY-LBK-08` (each once per entry to Loopback.Active).
    mcp_q: VecDeque<([u16; 16], u16)>,
    mcp_c: Option<McpChk>,
    pub lut_fault: u8,
    lut_viol: Vec<Violation>,
    lut_flagged: u8,
    /// The last Ordered Set this node emitted was a SKP OS.
    last_skp: bool,
    /// A Pseudo Port: whether it was in Recovery.Equalization at the last checked row (the Equalization Control chain of the lane checker restarts at a switch of mode).
    pp_eq_prev: bool,
    /// A Pseudo Port: rows still queued ahead of the first row of the stream that took over from the Execution mode (`Ltssm::rt_chain_break`).
    brk: Option<usize>,
}

/// The lane checker on the Modified Compliance Pattern a Loopback Follower sends on the Lanes not under test.
enum McpChk {
    C8(Checker8),
    C128(Checker128),
    C64(Checker64),
}

/// A width change the node is carrying out at the next SKP Ordered Set (4.2.6.7).
#[derive(Clone, Debug)]
pub enum L0pOp {
    /// Down-size to `to` lanes: the lanes above send an EIOS instead of the SKP OS and go to electrical idle.
    Down { to: usize },
    /// Up-size to `to` lanes: the lanes in between train (EIEOS, TS1, TS2, SDS) while the active lanes carry flits, then one SKP OS over all of them.
    Up { to: usize, initiator: bool, lanes: Vec<UpLane>, slots: u64 },
}

/// One lane being activated.
#[derive(Clone, Debug, Default)]
pub struct UpLane {
    /// 0 EIEOS first, 1 TS1, 2 TS2, 3 TS2 (ready), 4 SDS sent.
    pub stage: u8,
    /// Our TS sent (since the stage began), TS2 sent after the first TS2 received.
    pub tx_ts: u32,
    pub ts2_after: u32,
    pub since_eieos: u32,
    pub started: bool,
}

/// The receive side of one lane being activated: consecutive TS1 / TS2, consecutive TS2, the SDS seen.
#[derive(Clone, Debug, Default)]
pub struct UpRx {
    pub run: u32,
    pub run2: u32,
    /// SDS units received (1b/1b sends the SDS twice).
    pub sds: u8,
}

/// Slots (flit times, scaled like the other timeouts of the model: 600 per model millisecond, defined here) in which the lanes being activated must
/// have joined the Link before the LTSSM is directed to Recovery (24 ms, 4.2.6.7 p.447).
pub const L0P_ACTIVATION_TIMEOUT_SLOTS: u64 = 24 * 600;

/// The lane checkers on the node's transmit pins (rebuilt at every rate change, findings kept).
#[derive(Default)]
struct Chk {
    c128: Option<(Rate, bool, Checker128)>,
    /// The Lane under test procedure is on (the checkers see one lane).
    lutm: bool,
    c64: Option<(bool, Checker64)>,
    /// The Loopback mode of the live checkers (`Some(lead)` inside Loopback) and the compliance pattern they check (modified, special lanes).
    lbm: Option<bool>,
    cmpm: Option<(bool, Option<(Pat, Option<u8>)>)>,
    c8: Option<(u8, Checker8)>,
    viol: Vec<Violation>,
    stats: OsStats,
    blocks: u64,
    flits: u64,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum R1 {
    Hunt,
    /// OS mode (every unit is a 16-byte OS) until the SDS pair and the Control SKP OS.
    Os,
    /// Data stream: flits and OS.
    Flits,
}

impl TrainNode {
    pub fn new(cfg: Cfg) -> TrainNode {
        let w = cfg.lanes;
        assert!(matches!(w, 1 | 2 | 4 | 8 | 16) || (w == 12 && cfg.x12 && cfg.max_rate <= 4 && !cfg.flit), "lane count {w}: x12 is a Base 5.0 width (6.0 4.2.5.11 p.441), non-flit, up to 32.0 GT/s, and needs Cfg::x12");
        let core = Ltssm::new(cfg);
        let mut n = TrainNode {
            x12: w == 12,
            core,
            w,
            clock: 0,
            txq: VecDeque::new(),
            rate: 0,
            enc: vec![],
            scr8: vec![],
            ltx: vec![],
            l1tx: vec![],
            last_data: false,
            last_quiet: true,
            since_skp: 0,
            rrate: 0,
            dec: vec![],
            scr8rx: vec![],
            o8: vec![],
            lrx: vec![],
            brx: vec![],
            l1rx: vec![],
            q1: vec![],
            r1: R1::Hunt,
            pending: vec![VecDeque::new(); w],
            ei_run: 0,
            rx_ei_prev: true,
            stats: NodeStats::default(),
            chk: None,
            gate: false,
            held: None,
            port: None,
            was_l0: false,
            after_sds: false,
            flbuf: vec![vec![]; w],
            was_echo: false,
            echo_n: 0,
            comp_on: false,
            comp_n: 0,
            comp_lock: vec![false; w],
            comp_err: vec![0; w],
            comp_hist: vec![[(0, false); 4]; w],
            aw: w,
            aw_rx: w,
            off_tx: 0,
            l0p: None,
            rx_ei_mask: 0,
            up_rx: None,
            l0p_log: vec![],
            l0p_fault: 0,
            tap: None,
            rx_tap: None,
            tap_ready: None,
            cut: None,
            flrx: None,
            fl_cut: None,
            cut_wait: None,
            cut_rx: false,
            cut_join: vec![],
            mcp_q: VecDeque::new(),
            mcp_c: None,
            lut_fault: 0,
            lut_viol: vec![],
            lut_flagged: 0,
            last_skp: false,
            pp_eq_prev: false,
            brk: None,
        };
        n.tx_init(0);
        n.rx_init(0);
        n
    }

    fn lane_cfg(&self, r: RateIx, tx: bool) -> LaneCfg {
        let rate = Rate::from_gen(u32::from(r) + 1).unwrap_or(Rate::G3);
        LaneCfg { rate, flit: self.core.flit(), precode: if tx { self.core.tx_precode } else { self.core.rx_precode } && r == 4 }
    }

    fn tx_init(&mut self, r: RateIx) {
        self.rate = r;
        self.enc = (0..self.w).map(Encoder::new).collect();
        self.scr8 = vec![Scr8 { lfsr: 0xffff }; self.w];
        if (2..=4).contains(&r) {
            let c = self.lane_cfg(r, true);
            self.ltx = (0..self.w).map(|l| LaneTx::new(l, c)).collect();
        }
        self.l1tx = (0..self.w).map(Lane1::new).collect();
        self.last_data = false;
        self.cut = None;
        self.cut_wait = None;
    }

    fn rx_init(&mut self, r: RateIx) {
        self.rrate = r;
        self.aw_rx = self.w;
        self.up_rx = None;
        self.dec = (0..self.w).map(|_| Decoder::default()).collect();
        self.scr8rx = vec![Scr8 { lfsr: 0xffff }; self.w];
        self.o8 = vec![Os8::default(); self.w];
        if (2..=4).contains(&r) {
            let c = self.lane_cfg(r, false);
            self.lrx = (0..self.w).map(|l| LaneRx::new(l, c)).collect();
        }
        self.brx = vec![BlkRx::default(); self.w];
        self.flbuf = vec![vec![]; self.w];
        self.flrx = None;
        self.fl_cut = None;
        self.cut_rx = false;
        self.l1rx = (0..self.w).map(Lane1::new).collect();
        self.q1 = vec![VecDeque::new(); self.w];
        self.r1 = R1::Hunt;
        self.after_sds = false;
        for p in &mut self.pending {
            p.clear();
        }
    }

    // =============================================================================================================
    // transmit
    // =============================================================================================================

    fn push_rows(&mut self, cols: Vec<Vec<u16>>, ei: bool) {
        let n = cols[0].len();
        // electrical idle of every lane, or of the lanes L0p turned off
        let mask = if ei { 0xffff } else { self.off_tx };
        for t in 0..n {
            let mut row = [0u16; 16];
            for l in 0..self.w {
                row[l] = cols[l][t];
            }
            self.txq.push_back((row, mask));
        }
    }

    /// Eight-b ten-b symbols (K flag in bit 8) to code groups on lane `l`; `scr`: the symbol is data to scramble.
    fn enc8(&mut self, l: usize, s: u16, scr: bool) -> u16 {
        let kk = s & 0x100 != 0;
        let mut b = s as u8;
        let key = self.scr8[l].key();
        if scr && !kk {
            b ^= key;
        }
        let code = self.enc[l].encode(b, kk);
        if kk && b == k::COM {
            self.scr8[l].advance(true);
        } else if !(kk && b == k::SKP) {
            self.scr8[l].advance(false);
        }
        code
    }

    fn slot8(&mut self, tx: &[TxOs]) {
        let kk = |b: u8| 0x100 | b as u16;
        let sy = |o: &TxOs| -> Vec<(u16, bool)> { match o {
            TxOs::Ts(t) => t.syms_8b10b().iter().map(|&s| (s, false)).collect(),
            TxOs::Eieos => {
                let mut v = vec![(K_COM, false)];
                v.extend(std::iter::repeat_n((kk(k::EIE), false), 14));
                v.push((0x4A, false));
                v
            }
            TxOs::Eios => vec![(K_COM, false), (kk(k::IDL), false), (kk(k::IDL), false), (kk(k::IDL), false)],
            _ => vec![(0, true); 16],
        } };
        let cols: Vec<Vec<u16>> = (0..self.w).map(|l| sy(&tx[l]).iter().map(|&(s, d)| self.enc8(l, s, d)).collect()).collect();
        self.push_rows(cols, false);
    }

    fn skp8(&mut self) {
        let kk = |b: u8| 0x100 | b as u16;
        let syms = [K_COM, kk(k::SKP), kk(k::SKP), kk(k::SKP)];
        let cols: Vec<Vec<u16>> = (0..self.w).map(|l| syms.iter().map(|&s| self.enc8(l, s, false)).collect()).collect();
        self.push_rows(cols, false);
        self.stats.tx_skp += 1;
    }

    fn block_cols(&self, blocks: Vec<Vec<u8>>, sync: u8) -> Vec<Vec<u16>> {
        blocks.into_iter().map(|b| b.iter().enumerate().map(|(i, &x)| pins::pack(if i == 0 { sync } else { 0 }, x)).collect()).collect()
    }

    /// An idle Data Block; `eds` puts the EDS token in the last DW (the block before an Ordered Set, 4.2.2.3.2).
    fn idle_block(&mut self, eds: bool) {
        let mut flat = vec![0u8; 16 * self.w];
        if eds {
            let n = flat.len();
            flat[n - 4..].copy_from_slice(&tokens::EDS);
        }
        let blocks: Vec<Vec<u8>> = (0..self.w)
            .map(|l| {
                let mut p = [0u8; 16];
                for (t, x) in p.iter_mut().enumerate() {
                    *x = flat[t * self.w + l];
                }
                self.ltx[l].data_block(&p).to_vec()
            })
            .collect();
        let cols = self.block_cols(blocks, SYNC_DATA);
        self.push_rows(cols, false);
    }

    fn slot128(&mut self, tx: &[TxOs]) {
        let rate = self.ltx[0].cfg.rate;
        let o = &tx[0];
        let is_data = matches!(o, TxOs::Idle);
        let flit = self.core.flit();
        if is_data && flit {
            // a cut-through port (a Retimer's Pseudo Port) sends the flit from what has arrived of it, a Block at a time (`emit_cut_block`)
            let aw = self.aw;
            if self.core.is_l0() && self.core.lb_lut_lane().is_none() && self.port.as_ref().is_some_and(|p| p.cut_through()) {
                if !self.txq.is_empty() {
                    self.cut_wait = Some(tx.to_vec());
                    self.last_data = true;
                    return;
                }
                self.poll_l0p_width();
                if self.port.as_mut().is_some_and(|p| p.tx_begin(aw)) {
                    self.cut = Some((0, 256 / (16 * aw)));
                    self.emit_cut_block();
                    self.last_data = true;
                    return;
                }
            }
            // Flit Mode over 128b/130b: the 256-byte flit striped over the lanes, 16 bytes per lane and Data Block
            let f = self.flit_wire();
            let lanes = stripe(&f, aw);
            let nb = lanes[0].len() / 16;
            for b in 0..nb {
                let mut blocks: Vec<Vec<u8>> = (0..self.w)
                    .map(|l| {
                        if l >= aw {
                            return vec![0u8; 16];
                        }
                        let p: [u8; 16] = lanes[l][16 * b..16 * b + 16].try_into().unwrap();
                        self.ltx[l].data_block(&p).to_vec()
                    })
                    .collect();
                let mut sync = vec![SYNC_DATA; self.w];
                for l in aw..self.w {
                    sync[l] = 0;
                }
                self.l0p_up_blocks(&mut blocks, &mut sync, b as u32, nb as u32);
                let cols: Vec<Vec<u16>> = blocks.into_iter().enumerate().map(|(l, bl)| bl.iter().enumerate().map(|(i, &x)| pins::pack(if i == 0 { sync[l] } else { 0 }, x)).collect()).collect();
                self.push_rows(cols, false);
            }
            self.last_data = true;
            return;
        }
        if self.last_data && !is_data && !flit {
            // the end of a Data Stream: a Data Block with the EDS token first
            self.idle_block(true);
        }
        if is_data {
            self.idle_block(false);
            self.last_data = true;
            return;
        }
        self.last_data = false;
        let blocks: Vec<Vec<u8>> = (0..self.w)
            .map(|l| match &tx[l] {
                TxOs::Ts(t) => self.ltx[l].os_block(&t.syms_128()),
                TxOs::Eieos => self.ltx[l].os_block(&os::eieos(rate)),
                TxOs::Eios => self.ltx[l].os_block(&os::EIOS),
                TxOs::Sds => self.ltx[l].os_block(&os::sds(rate)),
                TxOs::CtlSkp => self.ltx[l].skp_ctl(3, 0),
                _ => unreachable!(),
            })
            .collect();
        let cols = self.block_cols(blocks, SYNC_OS);
        self.push_rows(cols, false);
    }

    fn skp128(&mut self) {
        if self.last_data && !self.core.flit() {
            // a SKP OS ends the Data Block run: EDS in the last DW of the block before it (4.2.2.3.2)
            self.idle_block(true);
        }
        let after = self.last_data;
        self.last_data = false;
        // L0p (4.2.6.7): at the scheduled SKP OS the lanes being turned off send an EIOSQ instead, the lanes being activated join the SKP OS
        let (down_to, up_to) = match &self.l0p {
            Some(L0pOp::Down { to }) => (Some(*to), None),
            Some(L0pOp::Up { to, lanes, .. }) if lanes.iter().all(|u| u.stage == 4) => (None, Some(*to)),
            _ => (None, None),
        };
        let aw = self.aw;
        // lanes that send an Ordered Set block now: the active lanes (an EIOS from those turned off) and the lanes being activated
        let live: Vec<bool> = (0..self.w).map(|l| l < aw || matches!(&self.l0p, Some(L0pOp::Up { to, .. }) if l < *to)).collect();
        let blocks: Vec<Vec<u8>> = (0..self.w)
            .map(|l| {
                if !live[l] {
                    return vec![0u8; 16];
                }
                if down_to.is_some_and(|to| l >= to) {
                    return self.ltx[l].os_block(&os::EIOS);
                }
                self.ltx[l].skp_std(3, after && l < aw)
            })
            .collect();
        let sync: Vec<u8> = live.iter().map(|&v| if v { SYNC_OS } else { 0 }).collect();
        let cols: Vec<Vec<u16>> = blocks.into_iter().enumerate().map(|(l, bl)| bl.iter().enumerate().map(|(i, &x)| pins::pack(if i == 0 { sync[l] } else { 0 }, x)).collect()).collect();
        self.push_rows(cols, false);
        self.stats.tx_skp += 1;
        if let Some(to) = down_to {
            for l in to..aw {
                self.off_tx |= 1 << l;
            }
            self.l0p_log.push(format!("[{}] down-size {} -> {} lanes at the SKP OS", self.clock, aw, to));
            self.aw = to;
            self.l0p = None;
        } else if let Some(to) = up_to {
            for l in aw..to {
                self.off_tx &= !(1 << l);
            }
            self.l0p_log.push(format!("[{}] up-size {} -> {} lanes at the SKP OS", self.clock, aw, to));
            self.aw = to;
            self.l0p = None;
        }
    }

    /// Rows of 1b/1b symbols, one vector per lane. L0p (4.2.6.7): a lane whose vector is shorter than the longest one is in electrical idle for the
    /// rows it has no symbol (the EIOS lanes of a SKP OS time: 16 of the 40 symbols), and so is every lane turned off (`off_tx`).
    fn push_1b(&mut self, per_lane: Vec<Vec<u8>>) {
        let n = per_lane.iter().map(Vec::len).max().unwrap_or(0);
        for t in 0..n {
            let mut row = [0u16; 16];
            let mut mask = self.off_tx;
            for l in 0..self.w {
                match per_lane[l].get(t) {
                    Some(&b) => row[l] = u16::from(b),
                    None => mask |= 1 << l,
                }
            }
            self.txq.push_back((row, mask));
        }
    }

    /// An unscrambled OS of 16 symbols on every lane (the LFSR steps over it).
    fn os1(&mut self, s: &[u8]) {
        let v: Vec<Vec<u8>> = (0..self.w).map(|l| s.iter().map(|&b| self.l1tx[l].tx_sym(b, Sym1::Plain)).collect()).collect();
        self.push_1b(v);
    }

    fn slot1b(&mut self, tx: &[TxOs]) {
        let o = &tx[0];
        let was_data = self.last_data;
        let is_data = matches!(o, TxOs::Idle);
        self.last_data = is_data;
        if was_data && !is_data {
            // the end of the Data Stream: the EIEOS / EIOS the core sends is the OS that ends it (4.2.3.1.5); nothing to add
        }
        match o {
            TxOs::Ts(_) => {
                let v: Vec<Vec<u8>> = (0..self.w)
                    .map(|l| {
                        let TxOs::Ts(t) = &tx[l] else { panic!("1b/1b: lane {l} sends {:?} while lane 0 sends a training set", tx[l]) };
                        self.l1tx[l].ts(&t.bytes_1b(), t.kind == TsKind::Ts0).to_vec()
                    })
                    .collect();
                self.push_1b(v);
            }
            TxOs::Eieos => {
                self.os1(&eieos_1b());
                for l in &mut self.l1tx {
                    l.reset();
                }
            }
            TxOs::Eios => self.os1(&eios_1b()),
            TxOs::Sds => {
                // sent twice back to back (Table 4-43)
                self.os1(&sds_1b());
                self.os1(&sds_1b());
            }
            TxOs::CtlSkp => self.skp1(),
            TxOs::Idle => {
                // a cut-through port (a Retimer's Pseudo Port) sends the flit from what has arrived of it, 16 Symbols of every Lane at a time (`emit_cut_block`)
                if self.core.is_l0() && self.core.lb_lut_lane().is_none() && self.port.as_ref().is_some_and(|p| p.cut_through()) {
                    if !self.txq.is_empty() {
                        self.cut_wait = Some(tx.to_vec());
                        return;
                    }
                    self.poll_l0p_width();
                    let aw = self.aw;
                    if self.port.as_mut().is_some_and(|p| p.tx_begin(aw)) {
                        let nb = 256 / (16 * aw);
                        // the Lanes an L0p up-size is activating send their units in the flit's time
                        let mut join: Vec<Vec<u8>> = vec![vec![]; self.w];
                        self.l0p_up_units1b(&mut join, nb as u32);
                        self.cut_join = join;
                        self.cut = Some((0, nb));
                        self.emit_cut_block();
                        return;
                    }
                }
                let f = self.flit_wire();
                // L0p: the flit is striped over the active lanes only (Tables 4-10..4-14 by width), the lanes above it are off or being activated
                // (the Lane under test procedure of Loopback: the Lead's valid data is on that one Lane, a x1 stripe)
                let lutl = self.core.lb_lut_lane();
                let aw = if lutl.is_some() { 1 } else { self.aw };
                let lanes = stripe(&f, aw);
                let mut v: Vec<Vec<u8>> = (0..self.w)
                    .map(|l| match lutl {
                        Some(t) if l == t => lanes[0].iter().map(|&b| self.l1tx[l].tx_flit_sym(b)).collect(),
                        Some(_) => vec![],
                        None if l < aw => lanes[l].iter().map(|&b| self.l1tx[l].tx_flit_sym(b)).collect(),
                        None => vec![],
                    })
                    .collect();
                // a flit steps the LFSR per symbol exactly like a scrambled data symbol
                self.l0p_up_units1b(&mut v, (256 / aw / 16) as u32);
                self.push_1b(v);
            }
            TxOs::Quiet | TxOs::Loop | TxOs::Comp { .. } | TxOs::Skp => {}
        }
    }

    fn skp1(&mut self) {
        // SKP: no LFSR advance, symbols not scrambled; the PHY Payload carries the lane's LFSR and the Port Parity (Table 4-55)
        // L0p (4.2.6.7 p.447, 4.2.3.4.5 p.391): at the scheduled SKP OS the lanes being turned off send an EIOS (16 symbols) where the others send the
        // Control SKP OS (40 symbols) and are idle for the rest of its time; the lanes being activated join the SKP OS after their SDS
        let (down_to, up_to) = match &self.l0p {
            Some(L0pOp::Down { to }) => (Some(*to), None),
            Some(L0pOp::Up { to, lanes, .. }) if lanes.iter().all(|u| u.stage == 4) => (None, Some(*to)),
            _ => (None, None),
        };
        let aw = self.aw;
        let sending = up_to.unwrap_or(aw);
        let v: Vec<Vec<u8>> = (0..self.w)
            .map(|l| {
                if l >= sending {
                    return vec![];
                }
                if down_to.is_some_and(|to| l >= to) {
                    self.l1tx[l].par = 0;
                    return eios_1b().iter().map(|&b| self.l1tx[l].tx_sym(b, Sym1::Plain)).collect();
                }
                let p = SkpPayload::lfsr(self.l1tx[l].lfsr.state, self.l1tx[l].par);
                self.l1tx[l].par = 0;
                skp_1b(p.to_bytes()).iter().map(|&b| pack_levels(self.l1tx[l].tx.symbol(b, false))).collect()
            })
            .collect();
        self.push_1b(v);
        self.stats.tx_skp += 1;
        if let Some(to) = down_to {
            for l in to..aw {
                self.off_tx |= 1 << l;
            }
            self.l0p_log.push(format!("[{}] down-size {} -> {} lanes at the SKP OS", self.clock, aw, to));
            self.aw = to;
            self.l0p = None;
        } else if let Some(to) = up_to {
            for l in aw..to {
                self.off_tx &= !(1 << l);
            }
            self.l0p_log.push(format!("[{}] up-size {} -> {} lanes at the SKP OS", self.clock, aw, to));
            self.aw = to;
            self.l0p = None;
        }
    }

    /// Attach the Flit Mode Port the L0 data stream carries (64.0 GT/s, and Flit Mode at 8.0 / 16.0 / 32.0 GT/s).
    pub fn set_flit_port(&mut self, p: Box<dyn FlitPort>) {
        self.port = Some(p);
    }

    /// The 256-byte flit of this flit time: the port's flit once in L0, an IDLE flit before.
    fn flit_wire(&mut self) -> [u8; 256] {
        let body = match (&mut self.port, self.core.is_l0() || self.core.lb_lead_active()) {
            (Some(p), true) => p.tx(),
            _ => [0u8; 242],
        };
        // L0p: the Data Link Layer's agreed width change goes to the lanes at the next SKP OS
        let agreed = match (&mut self.port, self.core.is_l0()) {
            (Some(p), true) => p.l0p_width(),
            _ => None,
        };
        if let Some((to, initiator)) = agreed {
            if let Err(e) = self.l0p_resize(usize::from(to), initiator) {
                self.l0p_log.push(format!("[{}] resize to {to}: {e}", self.clock));
            }
        }
        let mut d = [0u8; 6];
        d.copy_from_slice(&body[236..]);
        build_flit(&body[..236], &Dlp::from_bytes(&d))
    }

    /// L0p: the width the Data Link Layer agreed goes to the lanes at the next SKP OS (the same poll `flit_wire` makes per flit).
    fn poll_l0p_width(&mut self) {
        let agreed = match (&mut self.port, self.core.is_l0()) {
            (Some(p), true) => p.l0p_width(),
            _ => None,
        };
        if let Some((to, initiator)) = agreed {
            if let Err(e) = self.l0p_resize(usize::from(to), initiator) {
                self.l0p_log.push(format!("[{}] resize to {to}: {e}", self.clock));
            }
        }
    }

    /// The next Data Block of a cut-through flit (128b/130b, see [`FlitPort::cut_through`]): 16 bytes per Lane taken from the port, every Lane's block scrambled by its own LFSR as
    /// the Blocks of a flit built whole are, in the same clock as the port was asked (the Block's first Symbol is the next row out).
    fn emit_cut_block(&mut self) {
        let Some((b, nb)) = self.cut else { return };
        let aw = self.aw;
        let clock = self.clock;
        let bytes = self.port.as_mut().and_then(|p| p.tx_chunk(16 * aw, clock)).filter(|v| v.len() == 16 * aw).unwrap_or_else(|| vec![0; 16 * aw]);
        if coding(self.rate) == Coding::B1b1b {
            // 1b/1b: 16 Symbols a Lane, scrambled Symbol by Symbol like a flit built whole; the Lanes an up-size is activating take their share of the flit's time
            let v: Vec<Vec<u8>> = (0..self.w)
                .map(|l| {
                    if l < aw {
                        (0..16).map(|t| self.l1tx[l].tx_flit_sym(bytes[t * aw + l])).collect()
                    } else {
                        self.cut_join.get(l).map(|j| j.iter().skip(16 * b).take(16).copied().collect()).unwrap_or_default()
                    }
                })
                .collect();
            self.push_1b(v);
            if b + 1 == nb {
                self.cut = None;
                if let Some(p) = &mut self.port {
                    p.tx_end();
                }
                self.poll_l0p_width();
            } else {
                self.cut = Some((b + 1, nb));
            }
            return;
        }
        let mut blocks: Vec<Vec<u8>> = (0..self.w)
            .map(|l| {
                if l >= aw {
                    return vec![0u8; 16];
                }
                let mut p = [0u8; 16];
                for (t, x) in p.iter_mut().enumerate() {
                    *x = bytes[t * aw + l];
                }
                self.ltx[l].data_block(&p).to_vec()
            })
            .collect();
        let mut sync = vec![SYNC_DATA; self.w];
        for s in sync.iter_mut().skip(aw) {
            *s = 0;
        }
        self.l0p_up_blocks(&mut blocks, &mut sync, b as u32, nb as u32);
        let cols: Vec<Vec<u16>> = blocks.into_iter().enumerate().map(|(l, bl)| bl.iter().enumerate().map(|(i, &x)| pins::pack(if i == 0 { sync[l] } else { 0 }, x)).collect()).collect();
        self.push_rows(cols, false);
        if b + 1 == nb {
            self.cut = None;
            if let Some(p) = &mut self.port {
                p.tx_end();
            }
            self.poll_l0p_width();
        } else {
            self.cut = Some((b + 1, nb));
        }
    }

    /// A received flit (the decoded wire) to the port and as an event for the core.
    fn flit_rx(&mut self, f: &[u8; 256]) -> RxOs {
        let (ev, body, valid) = match parse_flit(f) {
            Ok(p) => {
                let mut body = [0u8; 242];
                body[..236].copy_from_slice(&p.tl);
                body[236..].copy_from_slice(&p.dlp.to_bytes());
                (if p.dlp == Dlp::default() { RxOs::Idle } else { RxOs::Data }, body, true)
            }
            Err(_) => {
                self.stats.rx_bad += 1;
                (RxOs::Data, [0u8; 242], false)
            }
        };
        let (clock, symbols) = (self.clock, 256 / self.aw_rx.max(1));
        if let Some(p) = &mut self.port {
            p.rx_flit_mark(clock, symbols);
            p.rx(&body, valid);
        }
        if ev == RxOs::Idle {
            self.stats.rx_idle += 1;
        }
        ev
    }

    /// Hold every rate change of the core until [`TrainNode::rate_ack`]: the node drives electrical idle meanwhile and
    /// [`TrainNode::rate_pending`] names the new rate (a PIPE MAC changes Rate and waits for PhyStatus in between).
    pub fn gate_rate_changes(&mut self) {
        self.gate = true;
    }

    pub fn rate_pending(&self) -> Option<RateIx> {
        self.held.as_ref().map(|h| h.1)
    }

    /// The owner changed the rate: the first slot of the new rate goes out now.
    pub fn rate_ack(&mut self) {
        if let Some((tx, r)) = self.held.take() {
            self.txq.clear();
            self.gate = false;
            self.tx_init(r);
            self.emit(tx);
            self.gate = true;
        }
    }

    /// Resize the Link to `to` lanes (4.2.6.7): called by the Port above once both ends agreed (the L0p DLLP handshake of `pcie-flit`'s `L0pEngine`);
    /// `initiator`: this Port made the request (an up-size is initiated by the requester; the other Port waits for the electrical idle exit of the lanes
    /// to activate). The change happens at the next SKP OS: down-size: the lanes above `to` send an EIOS in its place and go idle; up-size: the lanes in between
    /// train while the active lanes carry flits (EIEOS and TS1, TS2 after eight TS1 / TS2 received, SDS just before the SKP OS) and join in it.
    pub fn l0p_resize(&mut self, to: usize, initiator: bool) -> Result<(), &'static str> {
        if !self.core.is_l0() || !self.core.flit() {
            return Err("L0p is only used in L0 in Flit Mode");
        }
        if !self.core.l0p_capable {
            return Err("L0p was not negotiated in Configuration.Complete");
        }
        if !matches!(coding(self.rate), Coding::B128 | Coding::B1b1b) {
            return Err("L0p is carried out in Flit Mode at 8.0 / 16.0 / 32.0 GT/s (128b/130b) and 64.0 GT/s (1b/1b)");
        }
        if !matches!(to, 1 | 2 | 4 | 8 | 16) || to > self.w {
            return Err("not a legal L0p width");
        }
        if self.l0p.is_some() || self.up_rx.is_some() {
            return Err("a width change is in progress");
        }
        if to == self.aw {
            return Err("already that wide");
        }
        if to < self.aw {
            self.l0p = Some(L0pOp::Down { to });
        } else {
            let n = to - self.aw;
            self.l0p = Some(L0pOp::Up { to, initiator, lanes: vec![UpLane::default(); n], slots: 0 });
            self.up_rx = Some((to, vec![UpRx::default(); n]));
            for l in self.aw..to {
                if coding(self.rate) == Coding::B1b1b {
                    // the lane keeps its PAM4 precoder state (the transmitter's goes on from where the lane stopped); the scrambler restarts with its EIEOS
                    self.l1rx[l].reset();
                    self.q1[l].clear();
                    self.l1tx[l].reset();
                    self.l1tx[l].par = 0;
                } else {
                    self.lrx[l] = LaneRx::new(l, self.lane_cfg(self.rate, false));
                    self.brx[l] = BlkRx::default();
                }
            }
        }
        Ok(())
    }

    /// Lanes the transmitter carries flits on / the receiver expects them on.
    pub fn l0p_width(&self) -> (usize, usize) {
        (self.aw, self.aw_rx)
    }

    fn l0p_reset(&mut self) {
        self.aw = self.w;
        self.aw_rx = self.w;
        self.off_tx = 0;
        self.l0p = None;
        self.up_rx = None;
    }

    /// The Ordered Set blocks of the lanes being activated in block time `b` of a flit of `nb` (4.2.6.7 p.447, 4.2.3.4.5 p.391).
    fn l0p_up_blocks(&mut self, blocks: &mut [Vec<u8>], sync: &mut [u8], b: u32, nb: u32) {
        if !matches!(self.l0p, Some(L0pOp::Up { .. })) {
            return;
        }
        let Some(L0pOp::Up { to, initiator, mut lanes, mut slots }) = self.l0p.take() else { return };
        let aw = self.aw;
        let rate = Rate::from_gen(u32::from(self.rate) + 1).unwrap_or(Rate::G3);
        if b == 0 {
            slots += 1;
        }
        let ready = lanes.iter().all(|u| u.stage >= 3);
        // the next flit time starts with a SKP OS: the SDS goes in this last block time
        let skp_next = self.since_skp + nb > skp_interval(coding(self.rate));
        for i in 0..lanes.len() {
            let l = aw + i;
            let up = &mut lanes[i];
            if !up.started {
                if initiator || (self.rx_ei_mask >> l) & 1 == 0 || self.l0p_fault == 1 {
                    up.started = true;
                    self.off_tx &= !(1 << l);
                    self.ltx[l].exit_idle();
                } else {
                    continue;
                }
            }
            // (a partner that was quicker has finished the receive side of the activation already (`up_rx` is gone): its Training Sequences and SDS were all seen)
            let rx_done = UpRx { run: 16, run2: 16, sds: 2 };
            let rx = self.up_rx.as_ref().map_or(&rx_done, |r| &r.1[i]);
            let ts = |s: &Self, two: bool| -> Vec<u8> {
                let t = s.core.l0p_ts(l, two);
                t.syms_128().to_vec()
            };
            let bytes: Vec<u8> = match up.stage {
                0 => {
                    up.stage = 1;
                    up.since_eieos = 0;
                    self.ltx[l].os_block(&os::eieos(rate))
                }
                1 => {
                    if rx.run >= 8 || self.l0p_fault == 2 {
                        up.stage = 2;
                    }
                    if up.since_eieos >= 32 {
                        up.since_eieos = 0;
                        self.ltx[l].os_block(&os::eieos(rate))
                    } else {
                        up.since_eieos += 1;
                        up.tx_ts += 1;
                        let t = ts(self, false);
                        self.ltx[l].os_block(&t)
                    }
                }
                _ => {
                    if up.stage == 2 && rx.run2 >= 8 && up.ts2_after >= 16 {
                        up.stage = 3;
                    }
                    if rx.run2 >= 1 {
                        up.ts2_after += 1;
                    }
                    if up.stage >= 3 && ready && skp_next && b + 1 == nb {
                        up.stage = 4;
                        self.ltx[l].os_block(&os::sds(rate))
                    } else if up.stage == 4 {
                        // the SDS went out; nothing else before the SKP OS (this cannot happen: the SDS is the last block time)
                        vec![0u8; 16]
                    } else if up.since_eieos >= 32 {
                        up.since_eieos = 0;
                        self.ltx[l].os_block(&os::eieos(rate))
                    } else {
                        up.since_eieos += 1;
                        up.tx_ts += 1;
                        let t = ts(self, true);
                        self.ltx[l].os_block(&t)
                    }
                }
            };
            blocks[l] = bytes;
            sync[l] = SYNC_OS;
        }
        if slots > L0P_ACTIVATION_TIMEOUT_SLOTS {
            self.l0p_log.push("up-size timed out: Recovery".into());
            self.core.l0p_recovery();
            self.up_rx = None;
            for l in aw..to {
                self.off_tx |= 1 << l;
            }
            return;
        }
        self.l0p = Some(L0pOp::Up { to, initiator, lanes, slots });
    }

    /// 1b/1b: the 16-symbol units of the lanes being activated in the flit time of `nb` units (4.2.6.7 p.447, 4.2.3.4.5 p.391). The lanes start at the first unit of
    /// a flit time; the requester starts at once, the other Port when the electrical idle of the lane has ended. The SDS (sent twice, Table 4-43) takes the last two
    /// units before the SKP OS that joins the lanes.
    fn l0p_up_units1b(&mut self, per: &mut [Vec<u8>], nb: u32) {
        if coding(self.rate) != Coding::B1b1b || !matches!(self.l0p, Some(L0pOp::Up { .. })) {
            return;
        }
        let Some(L0pOp::Up { to, initiator, mut lanes, mut slots }) = self.l0p.take() else { return };
        let aw = self.aw;
        slots += 1;
        let skp_next = self.since_skp + nb > skp_interval(Coding::B1b1b);
        let ready = lanes.iter().all(|u| u.stage >= 3);
        for i in 0..lanes.len() {
            let l = aw + i;
            let up = &mut lanes[i];
            if !up.started {
                if initiator || (self.rx_ei_mask >> l) & 1 == 0 || self.l0p_fault == 1 {
                    up.started = true;
                    self.off_tx &= !(1 << l);
                    self.l1tx[l].reset();
                } else {
                    continue;
                }
            }
            let rx = self.up_rx.as_ref().map_or(UpRx { run: 16, run2: 16, sds: 2 }, |r| r.1[i].clone());
            let mut bytes: Vec<u8> = Vec::with_capacity(16 * nb as usize);
            let mut b = 0;
            while b < nb {
                b += 1;
                match up.stage {
                    0 => {
                        up.stage = 1;
                        up.since_eieos = 0;
                        bytes.extend(eieos_1b().iter().map(|&x| self.l1tx[l].tx_sym(x, Sym1::Plain)));
                        self.l1tx[l].reset();
                    }
                    1 => {
                        if rx.run >= 8 || self.l0p_fault == 2 {
                            up.stage = 2;
                        }
                        if up.since_eieos >= 32 {
                            up.since_eieos = 0;
                            bytes.extend(eieos_1b().iter().map(|&x| self.l1tx[l].tx_sym(x, Sym1::Plain)));
                            self.l1tx[l].reset();
                        } else {
                            up.since_eieos += 1;
                            up.tx_ts += 1;
                            let t = self.core.l0p_ts(l, false);
                            bytes.extend(self.l1tx[l].ts(&t.bytes_1b(), false));
                        }
                    }
                    _ => {
                        if up.stage == 2 && rx.run2 >= 8 && up.ts2_after >= 16 {
                            up.stage = 3;
                        }
                        if rx.run2 >= 1 {
                            up.ts2_after += 1;
                        }
                        if up.stage >= 3 && ready && skp_next && b + 1 == nb {
                            // the SDS pair in the last two units
                            up.stage = 4;
                            for _ in 0..2 {
                                bytes.extend(sds_1b().iter().map(|&x| self.l1tx[l].tx_sym(x, Sym1::Plain)));
                            }
                            b += 1;
                        } else if up.stage == 4 {
                            break;
                        } else if up.since_eieos >= 32 {
                            up.since_eieos = 0;
                            bytes.extend(eieos_1b().iter().map(|&x| self.l1tx[l].tx_sym(x, Sym1::Plain)));
                            self.l1tx[l].reset();
                        } else {
                            up.since_eieos += 1;
                            up.tx_ts += 1;
                            let t = self.core.l0p_ts(l, true);
                            bytes.extend(self.l1tx[l].ts(&t.bytes_1b(), false));
                        }
                    }
                }
            }
            per[l] = bytes;
        }
        if slots > L0P_ACTIVATION_TIMEOUT_SLOTS {
            self.l0p_log.push("up-size timed out: Recovery".into());
            self.core.l0p_recovery();
            self.up_rx = None;
            for l in aw..to {
                self.off_tx |= 1 << l;
            }
            return;
        }
        self.l0p = Some(L0pOp::Up { to, initiator, lanes, slots });
    }

    /// 1b/1b: the lanes being activated on the receive side take their 16-symbol units (EIEOS, TS1, TS2, the SDS pair) while the active lanes carry flits; the
    /// SKP OS that follows the SDS is taken with the SKP OS of the active lanes.
    fn l0p_up_rx1(&mut self) {
        let Some((to, _)) = self.up_rx.as_ref() else { return };
        let to = *to;
        for l in self.aw_rx..to {
            let i = l - self.aw_rx;
            while self.q1[l].len() >= 16 && self.up_rx.as_ref().is_some_and(|(_, r)| r[i].sds < 2) {
                let v: Vec<u8> = self.q1[l].drain(..16).collect();
                let first8: [u8; 8] = v[..8].try_into().unwrap();
                match infer_os(&first8) {
                    Os1b::Eieos => {
                        for &x in &v {
                            self.l1rx[l].rx_sym(x, Sym1::Plain);
                        }
                        self.l1rx[l].reset();
                    }
                    Os1b::Other if v[0] == 0xB1 => {
                        for &x in &v {
                            self.l1rx[l].rx_sym(x, Sym1::Plain);
                        }
                        if let Some((_, r)) = self.up_rx.as_mut() {
                            r[i].sds += 1;
                        }
                    }
                    Os1b::Other => {
                        let t = self.l1rx[l].rx_ts(&v);
                        if let Some((_, r)) = self.up_rx.as_mut() {
                            match t {
                                Some(t) if t.kind == TsKind::Ts1 || t.kind == TsKind::Ts2 => {
                                    r[i].run += 1;
                                    if t.kind == TsKind::Ts2 {
                                        r[i].run2 += 1;
                                    } else {
                                        r[i].run2 = 0;
                                    }
                                }
                                _ => {}
                            }
                        }
                    }
                    _ => {}
                }
            }
        }
    }

    /// The receive side of a lane being activated saw a block.
    fn l0p_up_rx(&mut self, l: usize, b: &super::block::RxBlock) {
        let Some((to, rxs)) = self.up_rx.as_mut() else { return };
        let i = l - self.aw_rx;
        match b.kind {
            Some(OsKind::Ts1) | Some(OsKind::Ts2) => {
                rxs[i].run += 1;
                if b.kind == Some(OsKind::Ts2) {
                    rxs[i].run2 += 1;
                } else {
                    rxs[i].run2 = 0;
                }
            }
            Some(OsKind::Sds) => rxs[i].sds = 2,
            Some(OsKind::Skp) => {
                // the SKP OS across the wider Link, after the SDS on every lane being activated: flits follow on `to` lanes
                if l + 1 == *to && rxs.iter().all(|r| r.sds >= 2) {
                    let to = *to;
                    self.l0p_log.push(format!("[{}] receive width {} -> {}", self.clock, self.aw_rx, to));
                    self.aw_rx = to;
                    self.up_rx = None;
                }
            }
            _ => {}
        }
    }

    /// A Retimer: the Ordered Sets that completed in this clock go to the Retimer's receive side now (see [`TrainNode::rx_tap`]).
    fn rx_early(&mut self) {
        while self.rx_tap.is_some() && !self.pending[0].is_empty() && self.rx_tap.as_mut().is_some_and(|f| f(None)) {
            let rx: Vec<Option<RxOs>> = (0..self.w).map(|l| self.pending[l].pop_front()).collect();
            if let Some(f) = self.rx_tap.as_mut() {
                f(Some(&rx));
            }
        }
    }

    fn gen_slot(&mut self) {
        if !self.core.is_l0() && (self.aw != self.w || self.aw_rx != self.w || self.l0p.is_some() || self.up_rx.is_some()) {
            // an entry to Recovery takes the Link to its configured width (4.2.6.7 p.446)
            self.l0p_reset();
        }
        // what each lane received in the last slot
        // one OS per lane and slot; a SKP OS the partner inserted takes no slot of its own (4.2.8.4: it is not part of the TS count)
        // Recovery.Idle of a Flit Mode Port takes one event per slot, and a slot of IDLE flits is long (256 Symbol Times at x1) where the partner's TS2 come every 16: of a run of
        // training sets only the last one counts (any training set clears the count of IDLE flits), what stood in front of it is no longer on the Link
        if self.core.state() == St::RecIdle && self.core.flit() && coding(self.rate) == Coding::B1b1b {
            for q in self.pending.iter_mut() {
                while q.len() > 1 && matches!(q[0], RxOs::Ts(_) | RxOs::Eieos) && matches!(q[1], RxOs::Ts(_) | RxOs::Eieos) {
                    q.pop_front();
                }
            }
        }
        let rx: Vec<Option<RxOs>> = (0..self.w)
            .map(|l| {
                let mut o = self.pending[l].pop_front().map(plain_skp);
                while matches!(o, Some(RxOs::Skp)) && !self.pending[l].is_empty() {
                    o = self.pending[l].pop_front().map(plain_skp);
                }
                o
            })
            .collect();
        // a Flit Mode port may hold the Port in Recovery.RcvrCfg for a slot (the SDS then leaves one slot later): `FlitPort::hold_sds`
        self.core.rt_sds_hold = match (&mut self.port, self.core.state() == St::RcvrCfg && self.core.flit() && coding(self.core.rate()) != Coding::B8b10b) {
            (Some(p), true) => p.hold_sds(self.clock, if coding(self.core.rate()) == Coding::B1b1b { 72 } else { 32 }),
            _ => false,
        };
        let tx = match self.tap.as_mut() {
            Some(t) => t(&rx, &mut self.core),
            None => self.core.step(&rx, self.clock > 4),
        };
        if self.core.is_l0() && !self.was_l0 {
            let cut = coding(self.rate) != Coding::B8b10b;
            if let Some(p) = &mut self.port {
                p.l0();
                p.set_cut(cut);
            }
        }
        if self.was_l0 && !self.core.is_l0() {
            if let Some(p) = &mut self.port {
                p.recovery();
            }
        }
        self.was_l0 = self.core.is_l0();
        if self.gate && self.core.rate() != self.rate {
            // the lanes stay in electrical idle until the owner has changed the rate of the PHY (Recovery.Speed, PIPE Rate)
            self.held = Some((tx, self.core.rate()));
            for _ in 0..4 {
                self.txq.push_back(([0; 16], 0xffff));
            }
            self.last_quiet = true;
            self.last_data = false;
            return;
        }
        if self.core.rate() != self.rate {
            self.tx_init(self.core.rate());
        }
        self.emit(tx);
    }

    /// The rows of one slot of the core's output. Lanes the core leaves quiet while others send (the Lane under test procedure of Loopback: only that Lane takes part,
    /// 4.2.7.10.1 p.526) are in electrical idle for the rows of the slot.
    fn emit(&mut self, mut tx: Vec<TxOs>) {
        let mut qmask = 0u16;
        if let Some(lead_ix) = tx.iter().position(|t| !matches!(t, TxOs::Quiet)) {
            if tx.iter().any(|t| matches!(t, TxOs::Quiet)) {
                let o = tx[lead_ix].clone();
                for (l, t) in tx.iter_mut().enumerate() {
                    if matches!(t, TxOs::Quiet) {
                        qmask |= 1 << l;
                        *t = o.clone();
                    }
                }
            }
        }
        let n0 = self.txq.len();
        self.emit_all(tx);
        if qmask != 0 {
            for r in self.txq.iter_mut().skip(n0) {
                r.1 |= qmask;
                for l in 0..self.w {
                    if qmask >> l & 1 != 0 {
                        r.0[l] = 0;
                    }
                }
            }
        }
    }

    fn emit_all(&mut self, tx: Vec<TxOs>) {
        let o = tx[0].clone();
        if matches!(o, TxOs::Loop) {
            return;
        }
        let c = coding(self.rate);
        let quiet = matches!(o, TxOs::Quiet);
        if quiet {
            for _ in 0..16 {
                self.txq.push_back(([0; 16], 0xffff));
            }
            self.last_quiet = true;
            self.last_data = false;
            self.since_skp = 0;
            return;
        }
        if self.last_quiet {
            // electrical idle exit: DC Balance and disparity restart
            for e in &mut self.enc {
                e.reset();
            }
            for l in &mut self.ltx {
                l.exit_idle();
            }
            for l in &mut self.l1tx {
                l.dc = 0;
            }
            self.last_quiet = false;
            self.since_skp = 0;
        }
        if let TxOs::Comp { modified, special, preset } = o {
            self.emit_comp(modified, special, preset);
            return;
        }
        // precoding follows the core's decision for the rate
        if self.rate >= 4 {
            let p = self.core.tx_precode;
            if self.rate == 4 {
                for l in &mut self.ltx {
                    l.cfg.precode = p;
                }
            } else {
                for l in &mut self.l1tx {
                    l.tx.precode = p;
                }
            }
        }
        if matches!(o, TxOs::Skp) {
            // a Retimer forwards the SKP Ordered Set it received: it is the one that is scheduled now
            self.since_skp = 0;
            if self.last_skp {
                self.stats.skp_in_row += 1;
            }
            self.last_skp = true;
            match c {
                Coding::B8b10b => self.skp8(),
                Coding::B128 => self.skp128(),
                Coding::B1b1b => self.skp1(),
            }
            return;
        }
        self.stats.tx_slots += 1;
        // time in blocks of 16 symbols: a flit slot of a 128b/130b or 1b/1b data stream spans 256 / w / 16 of them
        let flit_blocks = |s: &Self| if matches!(o, TxOs::Idle) && (c == Coding::B1b1b || (c == Coding::B128 && s.core.flit())) { (256 / (if s.core.lb_lut_lane().is_some() { 1 } else { s.aw }) as u32 / 16).max(1) } else { 1 };
        let mut nb = flit_blocks(self);
        if matches!(o, TxOs::Sds) && c == Coding::B128 && self.core.cfg.pseudo_port && self.port.is_some() {
            // the Data Stream starts: its SKP Ordered Sets are counted from here (the Control SKP OS after the SDS is the first)
            self.since_skp = 0;
        }
        // a Pseudo Port that forwards the received SKP Ordered Sets (`Ltssm::rt_fwd_skp`) schedules its own only when they stop for the longest interval
        let fwd_port = self.core.is_l0() && self.port.as_ref().is_some_and(|p| p.skp_forward());
        let limit = if self.core.rt_fwd_skp || fwd_port { skp_limit(c) } else { skp_interval(c) };
        let forwarded = fwd_port && self.since_skp > 0 && matches!(o, TxOs::Idle) && self.port.as_mut().is_some_and(|p| p.skp_now());
        if (forwarded || self.since_skp + nb > limit) && !matches!(o, TxOs::Eios | TxOs::Sds) {
            if fwd_port && !forwarded {
                if let Some(p) = &mut self.port {
                    p.skp_own();
                }
            }
            self.since_skp = 0;
            if self.last_skp {
                self.stats.skp_in_row += 1;
            }
            self.last_skp = true;
            match c {
                Coding::B8b10b => self.skp8(),
                Coding::B128 => self.skp128(),
                Coding::B1b1b => self.skp1(),
            }
            // an L0p width change at this SKP OS changes the time a flit takes
            nb = flit_blocks(self);
        }
        self.since_skp += nb;
        if matches!(o, TxOs::CtlSkp) {
            if self.last_skp {
                self.stats.skp_in_row += 1;
            }
            self.last_skp = true;
            // the Control SKP OS that starts a Data Stream is the last SKP Ordered Set sent: the interval to the next is counted from it (a cut-through port lines its flit framing up
            // for the flits that follow, `FlitPort::hold_sds`, which a SKP Ordered Set of its own in front of them would move)
            if c == Coding::B128 && self.core.cfg.pseudo_port && self.port.is_some() {
                self.since_skp = 0;
            }
        } else {
            self.last_skp = false;
        }
        match c {
            Coding::B8b10b => self.slot8(&tx),
            Coding::B128 => self.slot128(&tx),
            Coding::B1b1b => self.slot1b(&tx),
        }
    }

    /// One slot (16 symbol times) of the compliance pattern of 4.2.9 .. 4.2.17 on every lane.
    fn emit_comp(&mut self, modified: bool, special: Option<(Pat, Option<u8>)>, preset: u8) {
        if !self.comp_on {
            self.comp_on = true;
            self.comp_n = 0;
            self.comp_lock = vec![false; self.w];
            self.comp_err = vec![0; self.w];
            self.comp_hist = vec![[(0, false); 4]; self.w];
            for l in &mut self.ltx {
                l.lfsr.reset();
            }
            for l in &mut self.l1tx {
                l.reset();
            }
        }
        let w = self.w;
        let on = |l: usize| special.is_some_and(|(_, ln)| ln.is_none_or(|x| usize::from(x) == l % 8));
        let n = self.comp_n;
        self.stats.tx_slots += 1;
        match coding(self.rate) {
            Coding::B8b10b => {
                let cols: Vec<Vec<u16>> = (0..w)
                    .map(|l| {
                        let es = compl::error_status(self.comp_lock[l], self.comp_err[l]);
                        (0..16u64).map(|i| {
                            let (b, kk) = compl::sym8(l, n * 16 + i, modified, es);
                            self.enc[l].encode(b, kk)
                        }).collect()
                    })
                    .collect();
                self.push_rows(cols, false);
            }
            Coding::B128 => {
                let rate = self.rate;
                let r = Rate::from_gen(u32::from(rate) + 1).unwrap_or(Rate::G3);
                let i = n as u32;
                let mut cols: Vec<Vec<u16>> = Vec::with_capacity(w);
                for l in 0..w {
                    let blk = if on(l) && matches!(special, Some((Pat::Jitter, _))) {
                        Blk128::Os(compl::JITTER128)
                    } else if modified {
                        compl::mod128_block(i, rate)
                    } else {
                        compl::comp128_block(l, i, rate, preset)
                    };
                    let es = compl::error_status(self.comp_lock[l], self.comp_err[l]);
                    let (sync, bytes) = match blk {
                        Blk128::Os(b) => (SYNC_OS, self.ltx[l].os_block(&b)),
                        Blk128::Eieos => (SYNC_OS, self.ltx[l].os_block(&os::eieos(r))),
                        Blk128::Idle => (SYNC_DATA, self.ltx[l].data_block(&[0u8; 16]).to_vec()),
                        Blk128::Skp => {
                            let mut v = os::skp_std(r, 3, self.ltx[l].lfsr.state, 0, false);
                            let nlen = v.len();
                            v[nlen - 3..].copy_from_slice(&[0xAA, es, !es]);
                            (SYNC_OS, self.ltx[l].os_block(&v))
                        }
                    };
                    cols.push(bytes.iter().enumerate().map(|(t, &x)| pins::pack(if t == 0 { sync } else { 0 }, x)).collect());
                }
                // blocks of different length (a SKP OS is 16 symbols here): pad nothing, every lane sends 16 symbols
                self.push_rows(cols, false);
            }
            Coding::B1b1b => {
                let i = n as u32;
                let blks: Vec<Blk1b> = (0..w)
                    .map(|l| if modified { compl::mod1b_block(i) } else { compl::comp1b_block(l, i) })
                    .collect();
                let mut per: Vec<Vec<u8>> = vec![];
                for l in 0..w {
                    let sp = on(l).then(|| special.map(|x| x.0)).flatten();
                    let v: Vec<u8> = match (sp, blks[l]) {
                        (Some(Pat::Jitter), _) => (0..16u64).map(|s| (0..4u64).fold(0u8, |a, k| a | compl::jitter1b_level((n * 64 + s * 4 + k) % 52) << (2 * k))).collect(),
                        (Some(Pat::ToggleHigh), _) => vec![compl::toggle1b_byte(true); 16],
                        (Some(Pat::ToggleLow), _) => vec![compl::toggle1b_byte(false); 16],
                        (_, Blk1b::Raw(b)) => b.to_vec(),
                        (_, Blk1b::Eieos) => {
                            let v: Vec<u8> = eieos_1b().iter().map(|&b| self.l1tx[l].tx_sym(b, Sym1::Plain)).collect();
                            self.l1tx[l].reset();
                            v
                        }
                        (_, Blk1b::Idle) => (0..16).map(|_| self.l1tx[l].tx_flit_sym(0)).collect(),
                        (_, Blk1b::Skp) => {
                            let p = SkpPayload::lfsr(self.l1tx[l].lfsr.state, self.l1tx[l].par);
                            self.l1tx[l].par = 0;
                            skp_1b(p.to_bytes()).iter().map(|&b| pack_levels(self.l1tx[l].tx.symbol(b, false))).collect()
                        }
                    };
                    per.push(v);
                }
                // a SKP OS is 40 symbols: lanes that send idle blocks meanwhile are padded with level-0 symbols so that the rows stay square
                let mx = per.iter().map(Vec::len).max().unwrap_or(16);
                for v in &mut per {
                    v.resize(mx, 0);
                }
                self.push_1b(per);
            }
        }
        self.comp_n += 1;
        self.last_data = false;
    }

    // =============================================================================================================
    // receive
    // =============================================================================================================

    fn rx8(&mut self, l: usize, code: u16) {
        let (b, kk) = match self.dec[l].decode(code) {
            Dx::Sym { byte, k } | Dx::DispErr { byte, k } => (byte, k),
            Dx::DecodeErr => {
                self.stats.rx_bad += 1;
                if self.comp_on && self.comp_lock[l] {
                    self.comp_err[l] += 1;
                }
                return;
            }
        };
        let key = self.scr8rx[l].key();
        if kk && b == k::COM {
            self.scr8rx[l].advance(true);
        } else if !(kk && b == k::SKP) {
            self.scr8rx[l].advance(false);
        }
        if self.comp_on {
            // Modified Compliance Pattern receiver (4.2.7.2.2 p.460): lock on K28.5 D21.5 K28.5 D10.2
            let h = &mut self.comp_hist[l];
            h.rotate_left(1);
            h[3] = (b, kk);
            if *h == [(k::COM, true), (compl::D21_5, false), (k::COM, true), (compl::D10_2, false)] {
                self.comp_lock[l] = true;
            }
        }
        let s = if kk { 0x100 | b as u16 } else { b as u16 };
        let o = &mut self.o8[l];
        if !o.cur.is_empty() || (kk && b == k::COM) {
            o.cur.push(s);
            let c = &o.cur;
            let done = if c.len() == 2 {
                // after COM: SKP / IDL(EIOS) are 4 symbols, anything else is a 16-symbol set
                false
            } else {
                false
            };
            let _ = done;
            let n = o.cur.len();
            let want = if n >= 2 { if o.cur[1] == 0x100 | k::SKP as u16 || o.cur[1] == 0x100 | k::IDL as u16 { 4 } else { 16 } } else { 99 };
            if n == want {
                let v = std::mem::take(&mut o.cur);
                let ev = if v[1] == 0x100 | k::SKP as u16 {
                    Some(RxOs::Skp)
                } else if v[1] == 0x100 | k::IDL as u16 {
                    Some(RxOs::Eios)
                } else if v[1] == 0x100 | k::EIE as u16 {
                    Some(RxOs::Eieos)
                } else {
                    let a: [u16; 16] = v.clone().try_into().unwrap();
                    TsMsg::from_syms_8b10b(&a).map(|t| {
                        self.stats.rx_ts += 1;
                        RxOs::Ts(t)
                    })
                };
                if let Some(e) = ev {
                    self.pending[l].push_back(e);
                } else {
                    self.stats.rx_bad += 1;
                }
            }
            return;
        }
        // a data symbol outside any OS: idle data when it descrambles to zero
        let d = if kk { 0xff } else { b ^ key };
        o.data.push(d as u16);
        if o.data.len() == 16 {
            let idle = o.data.iter().all(|&x| x == 0);
            o.data.clear();
            self.pending[l].push_back(if idle { RxOs::Idle } else { RxOs::Data });
            if idle {
                self.stats.rx_idle += 1;
            }
        }
    }

    fn rx128(&mut self, l: usize, pin: u16) {
        let skp = self.lrx[l].cfg.rate.skp_symbol();
        if l >= self.aw_rx && self.up_rx.as_ref().is_none_or(|(to, _)| l >= *to) {
            return;
        }
        for (sync, raw) in self.brx[l].push(pin, skp) {
            self.lrx[l].compliance = self.comp_on;
            let b = self.lrx[l].block(sync, &raw);
            if l >= self.aw_rx {
                self.l0p_up_rx(l, &b);
                continue;
            }
            if self.core.is_l0() && self.core.flit() && sync == SYNC_OS && matches!(b.kind, Some(OsKind::Eios)) {
                // L0p down-size: the EIOS the lanes being turned off send in place of the SKP OS (4.2.6.7 p.447)
                self.aw_rx = self.aw_rx.min(l);
                self.l0p_log.push(format!("[{}] receive width -> {}", self.clock, self.aw_rx));
                continue;
            }
            if self.comp_on {
                // Pattern Lock on Block Alignment (EIEOS), then every non-idle Symbol of a Data Block is a receiver error (4.2.7.2.2 p.461)
                if sync == SYNC_OS && matches!(b.kind, Some(OsKind::Eieos)) {
                    self.comp_lock[l] = true;
                } else if sync == SYNC_DATA && self.comp_lock[l] {
                    self.comp_err[l] += b.symbols.iter().filter(|&&x| x != 0).count() as u32;
                }
            }
            if sync == SYNC_DATA {
                if self.core.flit() {
                    self.flbuf[l].extend_from_slice(&b.symbols);
                    let aw = self.aw_rx;
                    // a cut-through port takes the flit a Block round at a time (the Block of every Lane is in: the Lanes' Blocks arrive in the same clock)
                    if l + 1 == aw && self.core.is_l0() && self.port.as_ref().is_some_and(|p| p.cut_through()) {
                        let have = self.flbuf[0].len();
                        if have == 16 {
                            self.cut_rx = true;
                        }
                        if self.cut_rx && have.is_multiple_of(16) && self.flbuf[..aw].iter().all(|v| v.len() == have) {
                            let chunk: Vec<u8> = (have - 16..have).flat_map(|p| (0..aw).map(move |ln| (ln, p))).map(|(ln, p)| self.flbuf[ln][p]).collect();
                            let clock = self.clock;
                            if let Some(p) = &mut self.port {
                                p.rx_chunk(&chunk, clock);
                            }
                        }
                    }
                    if l == aw - 1 && self.flbuf[..aw].iter().all(|v| v.len() == 256 / aw) {
                        let lanes: Vec<Vec<u8>> = self.flbuf[..aw].to_vec();
                        self.flbuf = vec![vec![]; self.w];
                        let ev = self.flit_rx(&unstripe(&lanes));
                        for p in self.pending.iter_mut().take(aw) {
                            p.push_back(ev.clone());
                        }
                    }
                    continue;
                }
                let idle = b.symbols.iter().all(|&x| x == 0);
                self.stats.rx_idle += u64::from(idle);
                self.pending[l].push_back(if idle { RxOs::Idle } else { RxOs::Data });
                continue;
            }
            let ev = match b.kind {
                Some(OsKind::Ts1) | Some(OsKind::Ts2) => {
                    let a: Result<[u8; 16], _> = b.symbols.clone().try_into();
                    match a.ok().map(|a| TsMsg::from_syms_128(&a)) {
                        Some(Ok(t)) => {
                            self.stats.rx_ts += 1;
                            Some(RxOs::Ts(t))
                        }
                        _ => {
                            self.stats.rx_bad += 1;
                            None
                        }
                    }
                }
                Some(OsKind::Eieos) => Some(RxOs::Eieos),
                Some(OsKind::Eios) => Some(RxOs::Eios),
                Some(OsKind::Sds) => {
                    self.flbuf[l].clear();
                    Some(RxOs::Sds)
                }
                // a Retimer's receive side tells a Control SKP OS (SKP_END_CTL after three groups of SKP symbols) from a Standard one
                Some(OsKind::Skp) if self.rx_tap.is_some() && b.symbols.get(12) == Some(&os::SKP_END_CTL) => Some(RxOs::CtlSkp),
                Some(OsKind::Skp) => {
                    if l == 0 && self.core.is_l0() && self.core.flit() {
                        let clock = self.clock;
                        if let Some(p) = &mut self.port {
                            p.rx_skp(clock);
                        }
                    }
                    Some(RxOs::Skp)
                }
                _ => None,
            };
            if let Some(e) = ev {
                self.pending[l].push_back(e);
            }
        }
    }

    fn rx1(&mut self, pins: &Row) {
        // L0p: the active lanes and, once their partner left electrical idle, the lanes being activated
        let joining_to = self.up_rx.as_ref().map_or(self.aw_rx, |(to, _)| *to);
        for l in 0..self.w {
            if l < self.aw_rx || (l < joining_to && (self.rx_ei_mask >> l) & 1 == 0) {
                self.q1[l].push_back(pins[l] as u8);
            }
        }
        self.l0p_up_rx1();
        // the Lane under test procedure: only that Lane carries symbols
        let lut = self.core.lb_lut_lane();
        let ix = lut.unwrap_or(0);
        let lanes: Vec<usize> = match lut {
            Some(l) => vec![l],
            None => (0..self.w).collect(),
        };
        loop {
            match self.r1 {
                R1::Hunt => {
                    if self.q1[ix].len() < 16 {
                        return;
                    }
                    let eios = lanes.iter().all(|&l| self.q1[l].iter().take(16).copied().eq(eios_1b()));
                    if eios {
                        // consecutive EIOS (Loopback.Exit sends eight): each is an event
                        for l in 0..self.w {
                            self.q1[l].drain(..16);
                            self.pending[l].push_back(RxOs::Eios);
                        }
                        continue;
                    }
                    let hit = lanes.iter().all(|&l| self.q1[l].iter().take(16).copied().eq(eieos_1b()));
                    if hit {
                        for l in 0..self.w {
                            for _ in 0..16 {
                                self.q1[l].pop_front();
                            }
                            self.l1rx[l].reset();
                            for s in 0..16 {
                                self.l1rx[l].rx_sym(eieos_1b()[s], Sym1::Plain);
                            }
                            self.l1rx[l].reset();
                        }
                        for l in 0..self.w {
                            self.pending[l].push_back(RxOs::Eieos);
                            if self.comp_on {
                                self.comp_lock[l] = true;
                            }
                        }
                        self.r1 = R1::Os;
                    } else {
                        for l in 0..self.w {
                            self.q1[l].pop_front();
                        }
                    }
                }
                R1::Os | R1::Flits => {
                    if self.q1[ix].len() < 16 {
                        return;
                    }
                    if self.flrx.is_some() {
                        // a cut-through flit in progress (`FlitPort::cut_through`): its next 16 Symbols of every Lane go to the port as they are, descrambled
                        let aw = self.aw_rx;
                        let mut bufs = self.flrx.take().unwrap_or_default();
                        for l in 0..aw {
                            let v: Vec<u8> = self.q1[l].drain(..16).collect();
                            bufs[l].extend(v.iter().map(|&x| self.l1rx[l].rx_sym(x, Sym1::Scrambled)));
                        }
                        let have = bufs[0].len();
                        let chunk: Vec<u8> = (have - 16..have).flat_map(|p| (0..aw).map(move |l| (l, p))).map(|(l, p)| bufs[l][p]).collect();
                        let clock = self.clock;
                        if let Some(p) = &mut self.port {
                            p.rx_chunk(&chunk, clock);
                        }
                        if have == 256 / aw {
                            self.fl_cut = None;
                            let f = unstripe(&bufs);
                            let ev = self.flit_rx(&f);
                            for l in 0..aw {
                                self.pending[l].push_back(ev.clone());
                            }
                        } else {
                            self.flrx = Some(bufs);
                        }
                        continue;
                    }
                    let first8: [u8; 8] = self.q1[ix].iter().take(8).copied().collect::<Vec<_>>().try_into().unwrap();
                    let kind = infer_os(&first8);
                    let b0 = first8[0];
                    let unit16 = |s: &mut Self, f: &mut dyn FnMut(&mut Lane1, &[u8]) -> Option<RxOs>| {
                        for l in 0..s.aw_rx {
                            let v: Vec<u8> = s.q1[l].drain(..16).collect();
                            if let Some(e) = f(&mut s.l1rx[l], &v) {
                                s.pending[l].push_back(e);
                            }
                        }
                    };
                    match kind {
                        Os1b::Skp => {
                            if self.q1[ix].len() < 40 {
                                return;
                            }
                            if self.r1 == R1::Flits && self.core.is_l0() {
                                let clock = self.clock;
                                if let Some(p) = &mut self.port {
                                    p.rx_skp(clock);
                                }
                            }
                            // L0p down-size (4.2.6.7 p.447): the lanes being turned off carry an EIOS where lane 0 carries the SKP OS
                            if self.r1 == R1::Flits && self.aw_rx > 1 && self.core.l0p_capable {
                                let eios: Vec<bool> = (0..self.aw_rx)
                                    .map(|l| {
                                        let h: Vec<u8> = self.q1[l].iter().take(8).copied().collect();
                                        infer_os(&h.try_into().unwrap()) == Os1b::Eios
                                    })
                                    .collect();
                                if let Some(from) = eios.iter().position(|&e| e) {
                                    if eios[from..].iter().all(|&e| e) && matches!(from, 1 | 2 | 4 | 8) {
                                        for l in 0..self.aw_rx {
                                            self.q1[l].drain(..40);
                                            if l < from {
                                                self.pending[l].push_back(RxOs::Skp);
                                            }
                                        }
                                        self.l0p_log.push(format!("[{}] receive width {} -> {}", self.clock, self.aw_rx, from));
                                        self.aw_rx = from;
                                        continue;
                                    }
                                }
                            }
                            // L0p up-size: the SKP OS across the wider Link joins the lanes that sent the SDS
                            let joined = match &self.up_rx {
                                Some((to, rxs)) if self.r1 == R1::Flits && rxs.iter().all(|r| r.sds >= 2) => Some(*to),
                                _ => None,
                            };
                            if let Some(to) = joined {
                                if (self.aw_rx..to).any(|l| self.q1[l].len() < 40) {
                                    return;
                                }
                            }
                            for l in 0..self.aw_rx {
                                self.q1[l].drain(..40);
                                self.pending[l].push_back(RxOs::Skp);
                            }
                            if let Some(to) = joined {
                                for l in self.aw_rx..to {
                                    self.q1[l].drain(..40);
                                    self.pending[l].push_back(RxOs::Skp);
                                }
                                self.l0p_log.push(format!("[{}] receive width {} -> {}", self.clock, self.aw_rx, to));
                                self.aw_rx = to;
                                self.up_rx = None;
                            }
                            if self.r1 == R1::Os && self.after_sds {
                                // the Control SKP OS after the SDS pair starts the data stream
                                self.r1 = R1::Flits;
                            }
                            self.after_sds = false;
                        }
                        Os1b::Eios => {
                            unit16(self, &mut |l, v| {
                                for (i, &x) in v.iter().enumerate() {
                                    let _ = (i, l.rx_sym(x, Sym1::Plain));
                                }
                                Some(RxOs::Eios)
                            });
                            self.r1 = R1::Hunt;
                        }
                        Os1b::Eieos => {
                            unit16(self, &mut |l, v| {
                                for &x in v {
                                    l.rx_sym(x, Sym1::Plain);
                                }
                                l.reset();
                                Some(RxOs::Eieos)
                            });
                            // the training sets follow an EIEOS that ends a Data Stream
                            self.r1 = R1::Os;
                        }
                        Os1b::Other => {
                            if self.r1 == R1::Os {
                                if b0 == 0xB1 {
                                    // SDS: sent twice back to back
                                    if self.q1[ix].len() < 32 {
                                        return;
                                    }
                                    unit16(self, &mut |l, v| {
                                        for &x in v {
                                            l.rx_sym(x, Sym1::Plain);
                                        }
                                        Some(RxOs::Sds)
                                    });
                                    self.after_sds = true;
                                    for l in 0..self.aw_rx {
                                        // the second SDS of the pair: consumed without an event of its own
                                        let v: Vec<u8> = self.q1[l].drain(..16).collect();
                                        for &x in &v {
                                            self.l1rx[l].rx_sym(x, Sym1::Plain);
                                        }
                                    }
                                } else {
                                    unit16(self, &mut |l, v| l.rx_ts(v).map(RxOs::Ts));
                                    for l in 0..self.aw_rx {
                                        if let Some(RxOs::Ts(_)) = self.pending[l].back() {
                                            self.stats.rx_ts += 1;
                                        }
                                    }
                                }
                            } else {
                                // a flit: 256 / w symbols per lane (the Lane under test procedure: the whole flit on that one Lane)
                                let n = if lut.is_some() { 256 } else { 256 / self.aw_rx };
                                let cut_now = lut.is_none() && self.core.is_l0() && self.port.as_ref().is_some_and(|p| p.cut_through());
                                if *self.fl_cut.get_or_insert(cut_now) {
                                    self.flrx = Some(vec![vec![]; self.aw_rx]);
                                    continue;
                                }
                                if self.q1[ix].len() < n {
                                    return;
                                }
                                if let Some(lut) = lut {
                                    // the Lane under test procedure: the Lead's idle data comes back on that Lane only (the IDLE flit scrambles to zeros there)
                                    let mut idle = true;
                                    for l in 0..self.aw_rx {
                                        let v: Vec<u8> = self.q1[l].drain(..n).collect();
                                        if l == lut {
                                            for &x in &v {
                                                idle &= self.l1rx[l].rx_sym(x, Sym1::Scrambled) == 0;
                                            }
                                        }
                                    }
                                    self.fl_cut = None;
                                    self.stats.rx_idle += u64::from(idle);
                                    for l in 0..self.aw_rx {
                                        self.pending[l].push_back(if idle { RxOs::Idle } else { RxOs::Data });
                                    }
                                    continue;
                                }
                                let lanes: Vec<Vec<u8>> = (0..self.aw_rx)
                                    .map(|l| {
                                        let v: Vec<u8> = self.q1[l].drain(..n).collect();
                                        v.iter().map(|&x| self.l1rx[l].rx_sym(x, Sym1::Scrambled)).collect()
                                    })
                                    .collect();
                                let f = unstripe(&lanes);
                                self.fl_cut = None;
                                let ev = self.flit_rx(&f);
                                for l in 0..self.aw_rx {
                                    self.pending[l].push_back(ev.clone());
                                }
                            }
                        }
                    }
                }
            }
        }
    }

    fn rx_clock(&mut self, link_in: &Row, ei: bool) {
        // receive coding follows the core (the new rate from the start of Recovery.Speed)
        if self.core.rx_rate() != self.rrate {
            self.rx_init(self.core.rx_rate());
        }
        if ei {
            self.ei_run += 1;
            if self.ei_run == 16 {
                self.ei_run = 0;
                for l in 0..self.w {
                    self.pending[l].push_back(RxOs::Quiet);
                }
            }
            self.rx_ei_prev = true;
            return;
        }
        if self.rx_ei_prev {
            // exit from electrical idle: assemblers start over
            let r = self.rrate;
            self.rx_init(r);
            self.ei_run = 0;
            self.rx_ei_prev = false;
            self.core.rx_ei_exit();
        }
        if self.rrate >= 4 {
            let p = self.core.rx_precode;
            if self.rrate == 4 {
                for l in &mut self.lrx {
                    l.cfg.precode = p;
                }
            } else {
                for l in &mut self.l1rx {
                    l.rx.precode = p;
                }
            }
        }
        match coding(self.rrate) {
            Coding::B8b10b => {
                for l in 0..self.w {
                    self.rx8(l, link_in[l]);
                }
            }
            Coding::B128 => {
                for l in 0..self.w {
                    self.rx128(l, link_in[l]);
                }
            }
            Coding::B1b1b => self.rx1(link_in),
        }
    }

    /// Watch this node's transmit pins with the lane checker (rules in `docs/ref/pcie-phy/rules.md`).
    pub fn enable_check(&mut self) {
        self.chk = Some(Chk::default());
    }

    /// What the 128b/130b lane checker saw on the lanes being activated by an L0p up-size (see `Checker128::act_log`).
    pub fn l0p_act_log(&self) -> Vec<(usize, u64, char)> {
        let Some(c) = self.chk.as_ref() else { return vec![] };
        match (&c.c128, &c.c64) {
            (Some((_, _, k)), _) if coding(self.rate) == Coding::B128 => k.act_log.clone(),
            (_, Some((_, k))) => k.act_log.clone(),
            _ => vec![],
        }
    }

    /// The active width the 128b/130b lane checker has found from the pins (L0p).
    pub fn checker_width(&self) -> Option<usize> {
        let c = self.chk.as_ref()?;
        if coding(self.rate) == Coding::B1b1b {
            return c.c64.as_ref().map(|(_, k)| k.active_width());
        }
        c.c128.as_ref().map(|(_, _, k)| k.active_width())
    }

    /// Violations the checker found (all rates so far).
    pub fn violations(&self) -> Vec<Violation> {
        let Some(c) = &self.chk else { return vec![] };
        let mut v = c.viol.clone();
        v.extend(self.lut_viol.iter().cloned());
        match &self.mcp_c {
            Some(McpChk::C8(k)) => v.extend(k.violations.iter().cloned()),
            Some(McpChk::C128(k)) => v.extend(k.violations.iter().cloned()),
            Some(McpChk::C64(k)) => v.extend(k.violations.iter().cloned()),
            None => {}
        }
        if let Some((_, _, k)) = &c.c128 {
            v.extend(k.violations.iter().cloned());
        }
        if let Some((_, k)) = &c.c64 {
            v.extend(k.violations.iter().cloned());
        }
        if let Some((_, k)) = &c.c8 {
            v.extend(k.violations.iter().cloned());
        }
        v
    }

    /// What the checker decoded (training sets by kind and EC, SKP, SDS, EIEOS, EIOS) and the blocks / flits it parsed.
    pub fn checked(&self) -> (OsStats, u64, u64) {
        let Some(c) = &self.chk else { return Default::default() };
        let mut s = c.stats.clone();
        let (mut b, mut f) = (c.blocks, c.flits);
        if let Some((_, _, k)) = &c.c128 {
            s.add(&k.stats);
            b += k.blocks;
            f += k.flits;
        }
        if let Some((_, k)) = &c.c64 {
            s.add(&k.stats);
            f += k.flits;
        }
        (s, b, f)
    }

    fn check(&mut self, row: &Row, ei: bool, mask: u16) {
        let (rate, w, x12) = (self.rate, self.w, self.x12);
        let (pre, flit) = (self.core.tx_precode, self.core.flit());
        let pseudo = self.core.cfg.pseudo_port;
        let aw = self.aw;
        let lbm = self.core.in_loopback().then(|| self.core.lb_is_lead());
        let lut = self.core.lb_lut_lane();
        let (lut_mode, lut_from_eq) = (lut.is_some(), self.core.lb_from_eq());
        // the lane checkers decode the training sets of lane 0: the rules about the Lane under test's TS1 apply when that is lane 0
        let lutp = self.core.lb_lut() == Some(0);
        // the lane checkers see a one-lane Link (the Lane under test, lane 0 only: the lane scrambler seed is the lane number)
        let w = if lut_mode { 1 } else { w };
        let cmpm = self.core.compliance_checking().map(|(m, sp, _)| (m, sp));
        let pp_eq = pseudo && self.core.state() == St::Equalization;
        let pp_switch = pseudo && pp_eq != self.pp_eq_prev;
        self.pp_eq_prev = pp_eq;
        let Some(c) = &mut self.chk else { return };
        if pp_switch {
            if let Some((_, _, k)) = &mut c.c128 {
                k.eq_restart();
            }
            if let Some((_, k)) = &mut c.c64 {
                k.eq_restart();
            }
        }
        if lut.is_some_and(|l| l != 0) {
            return;
        }
        if cmpm.is_some() && !ei {
            self.stats.cmp_rows += 1;
        }
        if ei {
            if let Some((_, _, k)) = &mut c.c128 {
                k.idle();
            }
            if let Some((_, k)) = &mut c.c64 {
                k.idle();
            }
            if let Some((_, k)) = &mut c.c8 {
                k.idle();
            }
            return;
        }
        match coding(rate) {
            Coding::B8b10b => {
                if c.c8.as_ref().is_none_or(|(rr, _)| *rr != rate) || c.lbm != lbm || c.cmpm != cmpm {
                    if let Some((_, old)) = c.c8.take() {
                        c.viol.extend(old.violations.iter().cloned());
                    }
                    let k = Checker8::new(w, rate);
                    let k = if pseudo { k.with_retimer_port() } else { k };
                    let k = if let Some(lead) = lbm { k.with_loopback(lead) } else { k };
                    let k = if let Some((m, _)) = cmpm { k.with_compliance(m) } else { k };
                    c.c8 = Some((rate, k));
                    c.lbm = lbm;
                    c.cmpm = cmpm;
                }
                c.c8.as_mut().unwrap().1.lb_flags(lutp, lut_from_eq);
                c.c8.as_mut().unwrap().1.clock(row);
            }
            Coding::B128 => {
                let r = Rate::from_gen(u32::from(rate) + 1).unwrap();
                let p = pre && rate == 4;
                // Loopback entered from Recovery continues the stream (no idle, no rate change): the checker is told, not rebuilt
                if let (Some(lead), None, true) = (lbm, c.lbm, c.cmpm == cmpm && c.lutm == lut_mode && c.c128.as_ref().is_some_and(|(rr, pp, _)| *rr == r && *pp == p)) {
                    c.c128.as_mut().unwrap().2.set_loopback(lead);
                    c.lbm = lbm;
                }
                if c.c128.as_ref().is_none_or(|(rr, pp, _)| *rr != r || *pp != p) || c.lbm != lbm || c.cmpm != cmpm || c.lutm != lut_mode {
                    if let Some((_, _, old)) = c.c128.take() {
                        c.viol.extend(old.violations.iter().cloned());
                        c.stats.add(&old.stats);
                        c.blocks += old.blocks;
                        c.flits += old.flits;
                    }
                    let k = Checker128::new(w, r, p).with_flit(flit);
                    let k = if x12 { k.allow_x12() } else { k };
                    let k = if pseudo { k.with_retimer_port() } else { k };
                    let k = if let Some(lead) = lbm { k.with_loopback(lead) } else { k };
                    c.c128 = Some((r, p, if let Some((m, sp)) = cmpm { k.with_compliance(m, sp) } else { k }));
                    c.lbm = lbm;
                    c.cmpm = cmpm;
                    c.lutm = lut_mode;
                }
                let _ = aw;
                c.c128.as_mut().unwrap().2.lb_flags(lutp, lut_from_eq);
                c.c128.as_mut().unwrap().2.clock_masked(row, mask);
            }
            Coding::B1b1b => {
                // Loopback entered from Recovery continues the stream (no idle, no rate change): the checker is told, not rebuilt
                if let (Some(lead), None, true) = (lbm, c.lbm, c.cmpm == cmpm && c.lutm == lut_mode && c.c64.as_ref().is_some_and(|(pp, _)| *pp == pre)) {
                    c.c64.as_mut().unwrap().1.set_loopback(lead);
                    c.lbm = lbm;
                }
                if c.c64.as_ref().is_none_or(|(pp, _)| *pp != pre) || c.lbm != lbm || c.cmpm != cmpm || c.lutm != lut_mode {
                    if let Some((_, old)) = c.c64.take() {
                        c.viol.extend(old.violations.iter().cloned());
                        c.stats.add(&old.stats);
                        c.flits += old.flits;
                    }
                    let k = Checker64::new(w, pre, false);
                    let k = if let Some(lead) = lbm { k.with_loopback(lead) } else { k };
                    c.c64 = Some((pre, if let Some((m, sp)) = cmpm { k.with_compliance(m, sp) } else { k }));
                    c.lbm = lbm;
                    c.cmpm = cmpm;
                    c.lutm = lut_mode;
                }
                c.c64.as_mut().unwrap().1.lb_flags(lutp, lut_from_eq);
                c.c64.as_mut().unwrap().1.clock_masked(row, mask);
            }
        }
    }

    /// One clock edge: `pins.link_in` / `elec_idle_in & 1` in, the node's lane pins and electrical idle out.
    pub fn clock(&mut self, pins: PinsIn) -> PinsOut {
        self.clock += 1;
        self.rx_ei_mask = pins.elec_idle_in;
        self.core.rx_idle_mask = pins.elec_idle_in;
        let lut = self.core.lb_lut_lane();
        self.rx_clock(&pins.link_in, (pins.elec_idle_in >> lut.unwrap_or(0)) & 1 != 0);
        if self.core.lb_echo() {
            return self.echo_out(&pins);
        }
        if self.was_echo {
            self.was_echo = false;
            self.last_quiet = true;
        }
        if self.comp_on && !self.core.in_compliance() {
            self.comp_on = false;
        } else if self.comp_on && self.core.compliance_pattern().is_none() && self.txq.is_empty() {
            // between patterns (EIOS, idle): the pattern restarts at the next one
            self.comp_on = false;
        }
        self.rx_early();
        if self.txq.is_empty() && self.held.is_none() && self.cut_wait.is_some() {
            // the flit that waited for the SKP Ordered Set in front of it to go out starts now: what has arrived is what counts when its first Block leaves
            let tx = self.cut_wait.take().unwrap_or_default();
            match coding(self.rate) {
                Coding::B128 => self.slot128(&tx),
                Coding::B1b1b => self.slot1b(&tx),
                Coding::B8b10b => {}
            }
        }
        if self.txq.is_empty() && self.held.is_none() && self.cut.is_some() {
            self.emit_cut_block();
        }
        // a Retimer's Transmitter that is in electrical idle starts the Ordered Set it has to forward at once instead of at the end of the slot of idle (nothing is cut that was
        // being sent: electrical idle rows carry no scrambler or disparity state)
        let cut_in = self.held.is_none() && !self.txq.is_empty() && self.txq.iter().all(|r| r.1 == 0xffff) && self.tap_ready.as_mut().is_some_and(|f| f());
        if cut_in {
            self.txq.clear();
        }
        if self.txq.is_empty() && self.held.is_none() {
            let before = self.txq.len();
            self.gen_slot();
            if std::mem::take(&mut self.core.rt_chain_break) {
                self.brk = Some(before);
            }
            // the core became a Loopback Follower of the Lane under test procedure in this slot (Compliance Receive: Loopback.Active at once, the Ordered Set in progress may be
            // truncated, 4.2.7.10.1 p.526): what goes out is the echo of this clock, not an idle row (the other entries to Loopback.Active keep the one idle row that makes the
            // Lead's 1b/1b receiver hunt for the flit stream again)
            if self.txq.is_empty() && self.core.lb_echo() && self.core.lb_lut().is_some() {
                let o = self.echo_out(&pins);
                // the core stepped in this clock: the next step is 16 clocks away
                self.echo_n = 0;
                return o;
            }
        }
        let (row, mask) = self.txq.pop_front().unwrap_or(([0; 16], 0xffff));
        if let Some(n) = self.brk {
            if n == 0 {
                self.brk = None;
                if let Some(c) = &mut self.chk {
                    if let Some((_, _, k)) = &mut c.c128 {
                        k.eq_restart();
                    }
                    if let Some((_, k)) = &mut c.c64 {
                        k.eq_restart();
                    }
                }
            } else {
                self.brk = Some(n - 1);
            }
        }
        self.check(&row, mask == 0xffff, mask);
        PinsOut { link_out: row, elec_idle_out: mask, ..Default::default() }
    }

    /// The Lanes that are not under test of a Loopback Follower in Loopback.Active (4.2.7.10.2 p.527): the Modified Compliance Pattern when the Lead's TS1 asked for it
    /// (`transmit_modified_compliance_pattern_in_loopback`, 4.2.7.10.1 p.525), electrical idle otherwise. `PHY-LBK-07` / `PHY-LBK-08` watch the result.
    fn lut_others(&mut self, lut: usize, out: &mut [u16; 16], mask: &mut u16) {
        let all: u16 = if self.w >= 16 { 0xffff } else { (1u16 << self.w) - 1 };
        let others = all & !(1u16 << lut);
        let active = self.core.state() == St::LoopActive;
        let flag = self.core.lb_mcp_lanes();
        let send = active
            && match self.lut_fault {
                1 => true,
                2 => false,
                _ => flag,
            };
        if send {
            if self.mcp_q.is_empty() {
                let saved = std::mem::take(&mut self.txq);
                self.emit_comp(true, None, 0);
                let rows = std::mem::replace(&mut self.txq, saved);
                self.mcp_q.extend(rows);
            }
            if let Some((row, _)) = self.mcp_q.pop_front() {
                for l in 0..self.w {
                    if others >> l & 1 != 0 {
                        out[l] = row[l];
                    }
                }
                self.stats.cmp_rows += 1;
                if self.chk.is_some() {
                    self.mcp_check(&row);
                }
            }
            *mask &= !others;
        } else {
            self.mcp_q.clear();
            *mask |= others;
        }
        if active && self.chk.is_some() {
            let busy = !*mask & others;
            let clock = self.clock;
            if flag && busy != others && self.lut_flagged & 2 == 0 {
                self.lut_flagged |= 2;
                self.lut_viol.push(Violation { id: "PHY-LBK-08", clock, detail: format!("Follower with transmit_modified_compliance_pattern_in_loopback = 1b: Lanes not under test idle ({busy:#06x} of {others:#06x} active)") });
            }
            if !flag && busy != 0 && self.lut_flagged & 1 == 0 {
                self.lut_flagged |= 1;
                self.lut_viol.push(Violation { id: "PHY-LBK-07", clock, detail: format!("Follower with transmit_modified_compliance_pattern_in_loopback = 0b: Lanes not under test transmit ({busy:#06x})") });
            }
        } else if !active {
            self.lut_flagged = 0;
        }
    }

    /// The Modified Compliance Pattern rows of the Lanes not under test through the lane checker for the pattern (the Lane under test's column is the generator's, not the wire's).
    fn mcp_check(&mut self, row: &[u16; 16]) {
        let rate = self.rate;
        if self.mcp_c.is_none() {
            self.mcp_c = Some(match coding(rate) {
                Coding::B8b10b => McpChk::C8(Checker8::new(self.w, rate).with_compliance(true)),
                Coding::B128 => {
                    let p = self.ltx.first().is_some_and(|l| l.cfg.precode);
                    McpChk::C128(Checker128::new(self.w, Rate::from_gen(u32::from(rate) + 1).unwrap_or(Rate::G3), p).with_compliance(true, None))
                }
                Coding::B1b1b => McpChk::C64(Checker64::new(self.w, self.l1tx.first().is_some_and(|l| l.tx.precode), false).with_compliance(true, None)),
            });
        }
        match self.mcp_c.as_mut().unwrap() {
            McpChk::C8(k) => k.clock(row),
            McpChk::C128(k) => k.clock_masked(row, 0),
            McpChk::C64(k) => k.clock_masked(row, 0),
        }
    }

    /// One clock of a Loopback Follower in Loopback.Active / Exit (4.2.7.10.2): the received bits go back unmodified, lane by lane; the core still steps once per slot to
    /// see the EIOS.
    fn echo_out(&mut self, pins: &PinsIn) -> PinsOut {
        let lut = self.core.lb_lut_lane();
        // Loopback Follower (4.2.7.10.2): the received bits go back unmodified, lane by lane; the core still steps once per slot to see the EIOS
        if !self.was_echo {
            self.was_echo = true;
            self.txq.clear();
            self.echo_n = 0;
            if let Some(c) = &mut self.chk {
                if let Some((_, _, k)) = &mut c.c128 {
                    k.restart();
                }
                if let Some((_, k)) = &mut c.c64 {
                    k.restart();
                }
                if let Some((_, k)) = &mut c.c8 {
                    k.restart();
                }
            }
        }
        self.echo_n += 1;
        if self.echo_n >= 16 {
            self.echo_n = 0;
            self.gen_slot();
        }
        let ei = (pins.elec_idle_in >> lut.unwrap_or(0)) & 1 != 0;
        self.last_quiet = ei;
        // the Lane under test procedure: the other Lanes are idle, and stay so
        let mut mask = if lut.is_some() { pins.elec_idle_in } else if ei { 0xffff } else { 0 };
        let mut out = pins.link_in;
        if let Some(lt) = lut {
            self.lut_others(lt, &mut out, &mut mask);
        }
        PinsOut { link_out: out, elec_idle_out: mask, ..Default::default() }
    }

    /// Drive the link to `rate` from L0 (Downstream Port).
    pub fn request_speed(&mut self, rate: RateIx) {
        self.core.request_speed(rate);
    }

    pub fn is_l0(&self) -> bool {
        self.core.is_l0()
    }

    pub fn rate(&self) -> RateIx {
        self.core.rate()
    }

    /// The TS kind check used by the tests.
    pub fn _kind(t: &TsMsg) -> TsKind {
        t.kind
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use super::super::train::{ComplCfg, LbCfg, Role, St};

    pub fn bench(max_rate: RateIx, lanes: usize, target: RateIx, steps: u64) -> (TrainNode, TrainNode, bool) {
        bench_p(max_rate, lanes, target, steps, false, true)
    }

    pub fn bench_p(max_rate: RateIx, lanes: usize, target: RateIx, steps: u64, precode: bool, check: bool) -> (TrainNode, TrainNode, bool) {
        let (mut cd, mut cu) = (Cfg::new(Role::Dsp, lanes, max_rate), Cfg::new(Role::Usp, lanes, max_rate));
        cd.precode_req = precode;
        cu.precode_req = precode;
        cd.x12 = lanes == 12;
        cu.x12 = lanes == 12;
        let mut d = TrainNode::new(cd);
        let mut u = TrainNode::new(cu);
        d.request_speed(target);
        if check {
            d.enable_check();
            u.enable_check();
        }
        let mut dp = PinsOut { elec_idle_out: 0xffff, ..Default::default() };
        let mut up = PinsOut { elec_idle_out: 0xffff, ..Default::default() };
        let mut ok = false;
        for _ in 0..steps {
            let a = d.clock(PinsIn { link_in: up.link_out, elec_idle_in: up.elec_idle_out & 1, rx_detect: 0, not_reset: true });
            let b = u.clock(PinsIn { link_in: dp.link_out, elec_idle_in: dp.elec_idle_out & 1, rx_detect: 0, not_reset: true });
            dp = a;
            up = b;
            if d.is_l0() && u.is_l0() && d.rate() == target && u.rate() == target && d.core.stats.slots > 100 {
                ok = true;
                break;
            }
        }
        (d, u, ok)
    }

    #[test]
    fn gen2_pins_speed_change_without_equalization() {
        let (d, u, ok) = bench_p(1, 4, 1, 3_000_000, false, false);
        assert!(ok, "{:?} {:?} {:?} {:?}\n{:?}\n{:?}", d.core.state(), u.core.state(), d.stats, u.stats, d.core.log, u.core.log);
        assert_eq!((d.core.stats.fallbacks, u.core.stats.fallbacks), (0, 0));
    }

    #[test]
    fn gen1_pins_train_to_l0() {
        let (d, u, ok) = bench(0, 4, 0, 400_000);
        assert!(ok, "{:?} {:?} {:?}", d.core.state(), u.core.state(), d.stats);
    }

    #[test]
    fn pins_train_to_each_rate_with_every_training_os_checked() {
        for target in 2..=4u8 {
            let (d, u, ok) = bench(4, 4, target, 6_000_000);
            assert!(ok, "target {target}: {:?} {:?} {:?} {:?}", d.core.state(), u.core.state(), d.stats, u.stats);
            for n in [&d, &u] {
                assert_eq!((n.core.stats.timeouts, n.core.stats.fallbacks), (0, 0), "target {target} {:?}\n{:?}\n{:?}", n.core.stats, n.core.log, n.core.eq_log);
                let v = n.violations();
                assert!(v.is_empty(), "target {target}: {:?}", v.iter().take(5).collect::<Vec<_>>());
                let (s, blocks, _) = n.checked();
                assert!(blocks > 100 && s.eieos > 10 && s.sds >= 1 && s.ts2 >= 16, "target {target}: {blocks} {s:?}");
                // equalization was on the wire in every phase, and a Reject was seen
                assert!(s.ts1_ec[1] > 0 && s.ts1_ec[2] > 0 && s.ts1_ec[3] > 0 && s.ts1_ec[0] > 0, "target {target}: {s:?}");
                assert!(s.reject > 0, "target {target}: no Reject Coefficient Values on the wire");
                if target >= 3 {
                    // the EQ TS2 of the first hop is 8b/10b (symbol 6); the 128b/130b EQ TS2 appear from the second hop on
                    assert!(s.eq_ts2 > 0, "target {target}: no 128b/130b EQ TS2");
                    assert!(s.skp_ctl > 0, "Control SKP at 16.0 GT/s and above");
                }
            }
        }
    }

    /// A x12 Link (Base 5.0 4.2.4.11 p.310) trains through every non-flit rate with the 128b/130b lane checker on 12 lanes (the lane
    /// scrambler seeds repeat modulo 8, lanes 8..11 use the seeds of lanes 0..3; 6.0 4.2.5.11 p.441 dropped the width).
    #[test]
    fn x12_links_train_through_every_non_flit_rate() {
        for target in [0u8, 1, 2, 3, 4] {
            let (d, u, ok) = bench_p(4, 12, target, 6_000_000, false, true);
            assert!(ok, "x12 target {target}: {:?} {:?}", d.core.state(), u.core.state());
            assert_eq!((d.core.lanes(), u.core.lanes()), (12, 12));
            for n in [&d, &u] {
                assert_eq!((n.core.stats.timeouts, n.core.stats.fallbacks), (0, 0), "x12 target {target}");
                let v = n.violations();
                assert!(v.is_empty(), "x12 target {target}: {:?}", v.iter().take(5).collect::<Vec<_>>());
                if target >= 2 {
                    assert!(n.checked().1 > 100, "x12 target {target}: the checker saw no blocks");
                }
            }
        }
    }

    #[test]
    #[should_panic(expected = "x12 is a Base 5.0 width")]
    fn x12_needs_the_pre_6_0_opt_in() {
        let _ = TrainNode::new(Cfg::new(Role::Dsp, 12, 2));
    }

    /// A Loopback Lead (DSP) and Follower (USP) from Detect: Polling, Configuration.Linkwidth.Start, Loopback.Entry (the Lead directed to `target`),
    /// `hold` clocks of Loopback.Active, then the Lead is directed out: Loopback.Exit and back to Detect. Returns the nodes and whether both reached
    /// Active at `target` and both left through Loopback.Exit.
    fn bench_lb(max_rate: RateIx, lanes: usize, target: RateIx, comp_rx: bool, hold: u64) -> (TrainNode, TrainNode, bool) {
        let mut cd = Cfg::new(Role::Dsp, lanes, max_rate);
        let cu = Cfg::new(Role::Usp, lanes, max_rate);
        cd.loop_lead = Some(LbCfg { rate: target, compliance_receive: comp_rx, modified: false, lut: None });
        let (mut d, mut u) = (TrainNode::new(cd), TrainNode::new(cu));
        d.enable_check();
        let mut dp = PinsOut { elec_idle_out: 0xffff, ..Default::default() };
        let mut up = PinsOut { elec_idle_out: 0xffff, ..Default::default() };
        let (mut active_at, mut exited) = (None, false);
        for clk in 0..40_000_000u64 {
            let a = d.clock(PinsIn { link_in: up.link_out, elec_idle_in: up.elec_idle_out & 1, rx_detect: 0, not_reset: true });
            let b = u.clock(PinsIn { link_in: dp.link_out, elec_idle_in: dp.elec_idle_out & 1, rx_detect: 0, not_reset: true });
            dp = a;
            up = b;
            if active_at.is_none() && d.core.state() == St::LoopActive && u.core.state() == St::LoopActive && d.rate() == target && u.rate() == target {
                active_at = Some(clk);
            }
            if let Some(t0) = active_at {
                if clk == t0 + hold {
                    d.core.request_loop_exit();
                }
                if d.core.stats.lb_exits >= 1 && u.core.stats.lb_exits >= 1 {
                    exited = true;
                    break;
                }
            }
        }
        (d, u, active_at.is_some() && exited)
    }

    /// Loopback at every rate (4.2.7.10): the Lead sends valid data, the Follower retransmits it unmodified, the Lead's receiver (its own descrambler)
    /// sees idle data come back; the lane checker on the Lead's pins is clean.
    #[test]
    fn loopback_lead_and_follower_at_every_rate() {
        for (max, target, comp) in [(4u8, 0u8, false), (4, 1, false), (4, 2, false), (4, 3, false), (4, 4, false), (5, 5, false), (4, 0, true), (4, 2, true), (5, 5, true)] {
            let (d, u, ok) = bench_lb(max, 2, target, comp, 60_000);
            assert!(ok, "loopback at {target} (compliance receive {comp}): {:?} {:?} {:?}\n{:?}\n{:?}", d.core.state(), u.core.state(), d.core.eq_log, d.core.stats, u.core.stats);
            assert_eq!((d.core.stats.lb_entered, u.core.stats.lb_entered, d.core.stats.lb_active, u.core.stats.lb_active), (1, 1, 1, 1));
            assert_eq!(d.core.stats.lb_rate_changes, u32::from(target > 0), "{target}");
            assert!(d.stats.rx_idle > 20, "target {target} {comp}: the Lead saw {} idle slots come back", d.stats.rx_idle);
            let v = d.violations();
            assert!(v.is_empty(), "target {target} {comp}: {:?}", v.iter().take(5).collect::<Vec<_>>());
        }
    }

    /// 2.5 GT/s through Forwarding Retimers on the pins (4.3.6.7 p.578): `FwdLanes::with_retimer_present` decodes the lanes, sets Retimer Present (and, behind another Retimer,
    /// Two Retimers Present) in the Training Control symbol of every TS2 and encodes the symbols again; the 8b/10b lane checker for a Retimer's Pseudo Port
    /// (`Checker8::with_retimer_port`, `PHY-RT-03`) watches what comes out of each forwarder and both Ports record what they saw (Link Status 2). `fault`: the first
    /// forwarder leaves the TS2 as they were. Returns the Ports, the rule ids per forwarder output and the TS2 each forwarder rewrote.
    fn retimers_on_the_pins_at_8b10b(retimers: usize, fault: bool) -> (TrainNode, TrainNode, Vec<Vec<&'static str>>, Vec<u64>) {
        use super::super::retfwd::FwdLanes;
        let w = 2;
        let mut cd = Cfg::new(Role::Dsp, w, 4);
        let mut cu = Cfg::new(Role::Usp, w, 4);
        for c in [&mut cd, &mut cu] {
            c.retimer_detect = true;
            c.two_retimers_detect = true;
        }
        let (mut d, mut u) = (TrainNode::new(cd), TrainNode::new(cu));
        let mk = |fault: bool| {
            let mut f = FwdLanes::new(w, 24).with_retimer_present(4);
            f.rtp_fault = fault;
            f
        };
        // retimer k: its Downstream-going direction and its Upstream-going one
        let mut down: Vec<FwdLanes> = (0..retimers).map(|k| mk(fault && k == 0)).collect();
        let mut up: Vec<FwdLanes> = (0..retimers).map(|k| mk(fault && k == 0)).collect();
        let mut chk: Vec<Checker8> = (0..retimers).map(|_| Checker8::new(w, 0).with_retimer_port()).collect();
        let (mut dp, mut upn) = (PinsOut { elec_idle_out: 0xffff, ..Default::default() }, PinsOut { elec_idle_out: 0xffff, ..Default::default() });
        let mut ok = false;
        for _ in 0..600_000u64 {
            let a = d.clock(PinsIn { link_in: upn.link_out, elec_idle_in: upn.elec_idle_out, rx_detect: 0, not_reset: true });
            let b = u.clock(PinsIn { link_in: dp.link_out, elec_idle_in: dp.elec_idle_out, rx_detect: 0, not_reset: true });
            let (mut r1, mut m1) = (a.link_out, a.elec_idle_out);
            for (k, f) in down.iter_mut().enumerate() {
                (r1, m1) = f.clock(&r1, m1);
                if m1 & 1 != 0 { chk[k].idle() } else { chk[k].clock(&r1) }
            }
            let (mut r2, mut m2) = (b.link_out, b.elec_idle_out);
            for f in up.iter_mut().rev() {
                (r2, m2) = f.clock(&r2, m2);
            }
            dp = PinsOut { link_out: r1, elec_idle_out: m1, ..Default::default() };
            upn = PinsOut { link_out: r2, elec_idle_out: m2, ..Default::default() };
            if d.core.is_l0() && u.core.is_l0() && d.core.stats.slots > 400 && u.core.stats.slots > 400 {
                ok = true;
                break;
            }
        }
        assert!(ok, "{retimers} retimers: {:?} {:?}", d.core.state(), u.core.state());
        let ids = chk.iter().map(|c| c.ids()).collect();
        let rw = down.iter().map(|f| f.ts2_rewritten()).collect();
        (d, u, ids, rw)
    }

    #[test]
    fn the_pins_forwarder_sets_retimer_present_in_the_8b10b_ts2() {
        let (d, u, ids, rw) = retimers_on_the_pins_at_8b10b(1, false);
        assert!(d.core.retimer_present_detected && u.core.retimer_present_detected, "both Ports saw the Retimer");
        assert!(!d.core.two_retimers_detected && !u.core.two_retimers_detected, "one Retimer is not two");
        assert!(rw[0] > 8, "TS2 rewritten: {}", rw[0]);
        assert!(ids[0].is_empty(), "{:?}", ids);
        let (d, u, ids, rw) = retimers_on_the_pins_at_8b10b(2, false);
        assert!(d.core.retimer_present_detected && u.core.retimer_present_detected && d.core.two_retimers_detected && u.core.two_retimers_detected, "two Retimers");
        assert!(rw.iter().all(|&n| n > 8) && ids.iter().all(|i| i.is_empty()), "{rw:?} {ids:?}");
    }

    /// A x4 Link at 2.5 GT/s through one Retimer on the pins (`FwdLanes`, with or without Lane-to-Lane de-skew) whose input lanes arrive `skew[l]` Symbol Times late (the
    /// channel skew on the Retimer's Receivers, within LRX-SKEW = 5 Symbol Times at 2.5 GT/s). Returns whether both Ports reached L0 and the forwarded rows of each direction
    /// (`PHY-RTF-14` is checked on them).
    fn skewed_lanes_through_a_retimer(skew: [usize; 4], deskew: bool) -> (bool, Vec<([u16; 16], u16)>, Vec<([u16; 16], u16)>) {
        use super::super::retfwd::{Coding, FwdLanes};
        use std::collections::VecDeque;
        let w = 4;
        let (mut d, mut u) = (TrainNode::new(Cfg::new(Role::Dsp, w, 0)), TrainNode::new(Cfg::new(Role::Usp, w, 0)));
        let mk = || {
            let f = FwdLanes::new(w, 24);
            if deskew { f.with_deskew(Coding::B8b10b, 5) } else { f }
        };
        let (mut down, mut up) = (mk(), mk());
        // the channel: lane l is delayed `skew[l]` Symbol Times on its way into the Retimer
        let line = |skew: [usize; 4]| -> Vec<VecDeque<(u16, bool)>> { (0..w).map(|l| std::iter::repeat_n((0u16, true), skew[l]).collect()).collect() };
        let (mut ld, mut lu) = (line(skew), line(skew));
        let through = |ln: &mut Vec<VecDeque<(u16, bool)>>, p: &PinsOut| -> ([u16; 16], u16) {
            let (mut r, mut m) = ([0u16; 16], 0u16);
            for l in 0..w {
                ln[l].push_back((p.link_out[l], (p.elec_idle_out >> l) & 1 != 0));
                let (c, i) = ln[l].pop_front().unwrap();
                r[l] = c;
                if i {
                    m |= 1 << l;
                }
            }
            (r, m | 0xfff0)
        };
        let (mut dp, mut upn) = (PinsOut { elec_idle_out: 0xffff, ..Default::default() }, PinsOut { elec_idle_out: 0xffff, ..Default::default() });
        let (mut rd, mut ru) = (vec![], vec![]);
        let mut ok = false;
        for _ in 0..200_000u64 {
            let a = d.clock(PinsIn { link_in: upn.link_out, elec_idle_in: upn.elec_idle_out, rx_detect: 0, not_reset: true });
            let b = u.clock(PinsIn { link_in: dp.link_out, elec_idle_in: dp.elec_idle_out, rx_detect: 0, not_reset: true });
            let (r, m) = through(&mut ld, &a);
            let (r1, m1) = down.clock(&r, m);
            let (r, m) = through(&mut lu, &b);
            let (r2, m2) = up.clock(&r, m);
            rd.push((r1, m1));
            ru.push((r2, m2));
            dp = PinsOut { link_out: r1, elec_idle_out: m1, ..Default::default() };
            upn = PinsOut { link_out: r2, elec_idle_out: m2, ..Default::default() };
            if d.core.is_l0() && u.core.is_l0() && d.core.stats.slots > 400 && u.core.stats.slots > 400 {
                ok = true;
                break;
            }
        }
        (ok, rd, ru)
    }

    #[test]
    fn skewed_lanes_train_through_a_deskewing_retimer_on_the_pins() {
        use super::super::retfwd::{check_deskew, Coding};
        let skew = [0, 5, 2, 4];
        let (ok, rd, ru) = skewed_lanes_through_a_retimer(skew, true);
        assert!(ok, "the Link did not reach L0 through the de-skewing Retimer");
        for rows in [&rd, &ru] {
            let f = check_deskew(rows, 4, Coding::B8b10b);
            assert!(f.is_empty(), "{f:?}");
        }
        // without the de-skew the Retimer passes the skew on: PHY-RTF-14 in both directions
        let (_, rd, ru) = skewed_lanes_through_a_retimer(skew, false);
        for rows in [&rd, &ru] {
            let ids: Vec<_> = check_deskew(rows, 4, Coding::B8b10b).iter().map(|x| x.0).collect();
            assert_eq!(ids, vec!["PHY-RTF-14"]);
        }
        // no skew, no difference: the Link trains with and without
        assert!(skewed_lanes_through_a_retimer([0; 4], false).0);
        assert!(skewed_lanes_through_a_retimer([0; 4], true).0);
    }

    #[test]
    fn neg_phy_rt_03_on_the_pins_forwarder_at_8b10b() {
        let (d, u, ids, rw) = retimers_on_the_pins_at_8b10b(1, true);
        assert_eq!(rw[0], 0);
        assert_eq!(ids[0], vec!["PHY-RT-03"], "{ids:?}");
        assert!(!d.core.retimer_present_detected && !u.core.retimer_present_detected, "the Ports did not see a Retimer");
    }

    /// The Lane under test procedure (4.2.7.10.1 pp.522-526): a Loopback Lead directed to equalize one Lane (`lut`) at 32.0 GT/s (and, for `target` 5, at 64.0 GT/s
    /// after it). From Detect through Polling and Configuration.Linkwidth.Start the Lead sends 16 TS1 (Loopback bit, Enhanced Link Behavior Control 01b on that
    /// Lane), an EIOSQ, idles 1 ms and changes the rate; Recovery.Equalization runs on the Lane under test only (the other Lanes idle); Loopback.Entry follows with TS1 of
    /// Equalization Control 00b and Loopback.Active when the Lane under test received two TS1 with the Loopback bit. Returns the nodes, whether both reached Active at
    /// `target` and left through Loopback.Exit.
    fn bench_lb_lut(lanes: usize, target: RateIx, lut: usize, hold: u64) -> (TrainNode, TrainNode, bool) {
        bench_lb_lut_x(lanes, target, lut, hold, false, false, 0)
    }

    /// `modified`: the Lead asks for the Modified Compliance Pattern on the Lanes not under test (Transmit Modified Compliance Pattern in Loopback), `comp_rx`: the Lead
    /// asserts Compliance Receive in its Loopback.Entry TS1, `fault`: `TrainNode::lut_fault` of the Follower.
    fn bench_lb_lut_x(lanes: usize, target: RateIx, lut: usize, hold: u64, modified: bool, comp_rx: bool, fault: u8) -> (TrainNode, TrainNode, bool) {
        let mut cd = Cfg::new(Role::Dsp, lanes, 5);
        let cu = Cfg::new(Role::Usp, lanes, 5);
        cd.loop_lead = Some(LbCfg { rate: target, compliance_receive: comp_rx, modified, lut: Some(lut as u8) });
        let (mut d, mut u) = (TrainNode::new(cd), TrainNode::new(cu));
        u.lut_fault = fault;
        d.enable_check();
        u.enable_check();
        let mut dp = PinsOut { elec_idle_out: 0xffff, ..Default::default() };
        let mut up = PinsOut { elec_idle_out: 0xffff, ..Default::default() };
        let (mut active_at, mut exited) = (None, false);
        for clk in 0..60_000_000u64 {
            let a = d.clock(PinsIn { link_in: up.link_out, elec_idle_in: up.elec_idle_out, rx_detect: 0, not_reset: true });
            let b = u.clock(PinsIn { link_in: dp.link_out, elec_idle_in: dp.elec_idle_out, rx_detect: 0, not_reset: true });
            dp = a;
            up = b;
            if active_at.is_none() && d.core.state() == St::LoopActive && u.core.state() == St::LoopActive && d.rate() == target && u.rate() == target {
                active_at = Some(clk);
            }
            if let Some(t0) = active_at {
                if clk == t0 + hold {
                    d.core.request_loop_exit();
                }
                if d.core.stats.lb_exits >= 1 && u.core.stats.lb_exits >= 1 {
                    exited = true;
                    break;
                }
            }
        }
        (d, u, active_at.is_some() && exited)
    }

    #[test]
    fn loopback_equalizes_the_lane_under_test_at_32_and_64_gts() {
        for (target, lut) in [(4u8, 0usize), (4, 2), (5, 0), (5, 3)] {
            let (d, u, ok) = bench_lb_lut(4, target, lut, 40_000);
            assert!(ok, "target {target} lane {lut}: {:?} {:?}\nD {:?}\nU {:?}", d.core.state(), u.core.state(), d.core.eq_log.iter().rev().take(12).collect::<Vec<_>>(), u.core.eq_log.iter().rev().take(12).collect::<Vec<_>>());
            for n in [&d, &u] {
                assert_eq!(n.core.lb_lut(), None, "the procedure state is cleared by Loopback.Exit");
                assert!(n.core.eq_done(4), "target {target}: equalization at 32.0 GT/s");
                assert_eq!(n.core.eq_done(5), target == 5, "target {target}: equalization at 64.0 GT/s");
                assert_eq!((n.core.stats.lb_entered, n.core.stats.lb_active), (1, 1), "target {target}");
                // 2.5 -> 32.0 (-> 64.0): rate changes inside Loopback.Entry
                assert_eq!(n.core.stats.lb_rate_changes, if target == 5 { 2 } else { 1 }, "target {target}");
            }
            assert!(d.stats.rx_idle > 20, "target {target} lane {lut}: the Lead saw {} idle slots come back on the Lane under test", d.stats.rx_idle);
            assert!(d.core.eq_log.iter().any(|l| l.contains("equalization at rate 4 done")), "D {:?}\nU {:?}\n{:?} {:?}\n{:?} {:?}", d.core.eq_log, u.core.eq_log, d.stats, u.stats, d.core.stats, u.core.stats);
            let v = d.violations();
            assert!(v.is_empty(), "target {target} lane {lut}: {:?}", v.iter().take(5).collect::<Vec<_>>());
        }
    }

    fn ids(v: &[Violation]) -> Vec<&'static str> {
        let mut i: Vec<_> = v.iter().map(|x| x.id).collect();
        i.sort_unstable();
        i.dedup();
        i
    }

    /// The Follower of the Lane under test procedure transmits the Modified Compliance Pattern on the Lanes not under test when the Lead's TS1 carried the Transmit
    /// Modified Compliance Pattern in Loopback bit, and is idle there otherwise (4.2.7.10.2 p.527); the pattern goes through the lane checker for it (`PHY-CMP-*`).
    #[test]
    fn the_follower_sends_the_modified_compliance_pattern_on_the_lanes_not_under_test() {
        for (target, lut) in [(4u8, 2usize), (4, 0), (5, 3), (5, 1)] {
            for modified in [false, true] {
                let (d, u, ok) = bench_lb_lut_x(4, target, lut, 40_000, modified, false, 0);
                assert!(ok, "target {target} lane {lut} modified {modified}: {:?} {:?}", d.core.state(), u.core.state());
                assert!(d.stats.rx_idle > 20, "the Lead's valid data still comes back on the Lane under test");
                if modified {
                    assert!(u.stats.cmp_rows > 200, "target {target} lane {lut}: {} rows of the Modified Compliance Pattern", u.stats.cmp_rows);
                } else {
                    assert_eq!(u.stats.cmp_rows, 0, "target {target} lane {lut}: idle on the Lanes not under test");
                }
                assert!(u.violations().is_empty(), "target {target} lane {lut} modified {modified}: {:?}", u.violations().iter().take(4).collect::<Vec<_>>());
                assert!(d.violations().is_empty(), "target {target} lane {lut} modified {modified}: {:?}", d.violations().iter().take(4).collect::<Vec<_>>());
            }
        }
    }

    #[test]
    fn neg_phy_lbk_07_modified_compliance_pattern_that_was_not_asked_for() {
        for target in [4u8, 5] {
            let (_, u, _) = bench_lb_lut_x(4, target, 2, 20_000, false, false, 1);
            assert_eq!(ids(&u.violations()), vec!["PHY-LBK-07"], "target {target}: {:?}", u.violations().iter().take(3).collect::<Vec<_>>());
        }
    }

    #[test]
    fn neg_phy_lbk_08_idle_although_the_pattern_was_asked_for() {
        for target in [4u8, 5] {
            let (_, u, _) = bench_lb_lut_x(4, target, 2, 20_000, true, false, 2);
            assert_eq!(ids(&u.violations()), vec!["PHY-LBK-08"], "target {target}: {:?}", u.violations().iter().take(3).collect::<Vec<_>>());
        }
    }

    /// The Compliance Receive path of the Lane under test procedure: the Lead asserts Compliance Receive in its Loopback.Entry TS1; after the equalization it goes to
    /// Loopback.Active 2 ms later without waiting for a TS1, and the Follower goes there on the bit alone (4.2.7.10.1 p.524, p.526).
    #[test]
    fn compliance_receive_in_the_lane_under_test_procedure() {
        for (target, lut) in [(4u8, 0usize), (4, 2), (5, 3)] {
            let (d, u, ok) = bench_lb_lut_x(4, target, lut, 20_000, false, true, 0);
            assert!(ok, "target {target} lane {lut}: {:?} {:?}\nD {:?}\nU {:?}", d.core.state(), u.core.state(), d.core.eq_log.iter().rev().take(8).collect::<Vec<_>>(), u.core.eq_log.iter().rev().take(8).collect::<Vec<_>>());
            for n in [&d, &u] {
                assert!(n.core.eq_done(4), "target {target}: equalization at 32.0 GT/s");
                assert_eq!(n.core.eq_done(5), target == 5);
                assert_eq!((n.core.stats.lb_entered, n.core.stats.lb_active, n.core.stats.lb_exits), (1, 1, 1), "target {target}");
            }
            // the Follower goes to Loopback.Active on the bit alone as soon as the equalization is over, the Lead 2 ms after its Loopback.Entry at the target rate
            let at = |n: &TrainNode, st: St, from: usize| n.core.log.iter().skip(from).find(|e| e.1 == st && e.2 == target).map(|e| e.0);
            let d_entry = d.core.log.iter().rposition(|e| e.1 == St::LoopEntry && e.2 == target).expect("Lead Loopback.Entry at the target rate");
            let (d_ent, d_act) = (d.core.log[d_entry].0, at(&d, St::LoopActive, d_entry).expect("Lead Loopback.Active"));
            let need = d_ent + crate::specphy::train::LB_COMPLIANCE_RX_PS.div_ceil(crate::specphy::train::slot_ps(target));
            assert!(d_act >= need, "target {target} lane {lut}: the Lead went Active after {} slots, 2 ms is {}", d_act - d_ent, need - d_ent);
            let u_entry = u.core.log.iter().rposition(|e| e.1 == St::LoopEntry && e.2 == target).expect("Follower Loopback.Entry at the target rate");
            assert_eq!(at(&u, St::LoopActive, u_entry), Some(u.core.log[u_entry].0), "target {target} lane {lut}: the Follower is Active in the slot it left the equalization");
            assert!(d.violations().is_empty(), "target {target} lane {lut}: {:?}\nD {:?}\nDlog {:?}", d.violations().iter().take(4).collect::<Vec<_>>(), d.core.eq_log, d.core.log);
            assert!(u.violations().is_empty(), "target {target} lane {lut}: {:?}\nU {:?}\nUlog {:?}\nDlog {:?}\nD {:?}", u.violations().iter().take(4).collect::<Vec<_>>(), u.core.eq_log, u.core.log, d.core.log, d.core.eq_log);
        }
    }

    /// Loopback entered from Recovery with LinkUp = 1 (4.2.7.4.7 / 4.2.7.10.1): a Link trains to L0 at `target`, the DSP is directed to be the Loopback Lead,
    /// goes through Recovery with the Loopback bit in its TS1 / TS2 and leaves Recovery.Idle for Loopback.Entry at the rate it is at, the USP follows on two TS1 with
    /// the Loopback bit; `hold` clocks of Loopback.Active, then the Lead is directed out. Returns the nodes and whether both reached Active at `target` (no rate
    /// change) and left through Loopback.Exit.
    fn bench_lb_from_recovery(target: RateIx, hold: u64) -> (TrainNode, TrainNode, bool) {
        bench_lb_from_recovery_f(target, hold, false)
    }

    /// `flit`: a Flit Mode Link (8.0 .. 64.0 GT/s): the Follower is directed by the Loopback bit of the eight consecutive TS2 that took it to Recovery.Idle.
    fn bench_lb_from_recovery_f(target: RateIx, hold: u64, flit: bool) -> (TrainNode, TrainNode, bool) {
        let (mut cd, mut cu) = (Cfg::new(Role::Dsp, 2, if flit { 5 } else { 4 }), Cfg::new(Role::Usp, 2, if flit { 5 } else { 4 }));
        cd.flit = flit;
        cu.flit = flit;
        let (mut d, mut u) = (TrainNode::new(cd), TrainNode::new(cu));
        d.core.request_speed(target);
        d.enable_check();
        let mut dp = PinsOut { elec_idle_out: 0xffff, ..Default::default() };
        let mut up = PinsOut { elec_idle_out: 0xffff, ..Default::default() };
        let (mut l0_at, mut active_at, mut exited) = (None, None, false);
        for clk in 0..40_000_000u64 {
            let a = d.clock(PinsIn { link_in: up.link_out, elec_idle_in: up.elec_idle_out & 1, rx_detect: 0, not_reset: true });
            let b = u.clock(PinsIn { link_in: dp.link_out, elec_idle_in: dp.elec_idle_out & 1, rx_detect: 0, not_reset: true });
            dp = a;
            up = b;
            if l0_at.is_none() && d.core.is_l0() && u.core.is_l0() && d.rate() == target && u.rate() == target && d.core.stats.slots > 100 {
                l0_at = Some(clk);
            }
            if let Some(t0) = l0_at {
                if clk == t0 + 20_000 {
                    d.core.request_loopback(LbCfg { rate: 0, compliance_receive: false, modified: false, lut: None });
                }
            }
            if active_at.is_none() && d.core.state() == St::LoopActive && u.core.state() == St::LoopActive {
                active_at = Some(clk);
            }
            if let Some(t0) = active_at {
                if clk == t0 + hold {
                    d.core.request_loop_exit();
                }
                if d.core.stats.lb_exits >= 1 && u.core.stats.lb_exits >= 1 {
                    exited = true;
                    break;
                }
            }
        }
        (d, u, l0_at.is_some() && active_at.is_some() && exited)
    }

    #[test]
    fn loopback_entry_from_recovery_at_every_non_flit_rate() {
        for target in [0u8, 1, 2, 3, 4] {
            let (d, u, ok) = bench_lb_from_recovery(target, 60_000);
            assert!(ok, "target {target}: {:?} {:?}\nD {:?}\nU {:?}", d.core.state(), u.core.state(), d.core.log.iter().rev().take(24).collect::<Vec<_>>(), u.core.log.iter().rev().take(24).collect::<Vec<_>>());
            assert_eq!((d.core.stats.lb_entered, u.core.stats.lb_entered, d.core.stats.lb_active, u.core.stats.lb_active), (1, 1, 1, 1), "target {target}");
            assert_eq!((d.core.stats.lb_rate_changes, u.core.stats.lb_rate_changes), (0, 0), "no rate change when entered from Recovery at the current rate");
            assert!(d.stats.rx_idle > 20, "target {target}: the Lead saw {} idle slots come back", d.stats.rx_idle);
            let v = d.violations();
            assert!(v.is_empty(), "target {target}: {:?}", v.iter().take(5).collect::<Vec<_>>());
        }
    }

    /// Flit Mode: the Lead goes through Recovery with the Loopback bit in its TS2, the Follower leaves Recovery.RcvrCfg for Loopback on the eight consecutive TS2 that carry it
    /// (4.2.7.4.5 p.511) and does not send IDLE flits first; Loopback.Active at the rate the Link is at, at 8.0 .. 64.0 GT/s.
    #[test]
    fn loopback_entry_from_recovery_in_flit_mode() {
        for target in [2u8, 3, 4, 5] {
            let (d, u, ok) = bench_lb_from_recovery_f(target, 60_000, true);
            assert!(ok, "target {target}: {:?} {:?}\nD {:?}\nU {:?}", d.core.state(), u.core.state(), d.core.log.iter().skip_while(|e| e.1 != St::L0).take(14).collect::<Vec<_>>(), u.core.log.iter().skip_while(|e| e.1 != St::L0).take(14).collect::<Vec<_>>());
            assert!(d.core.flit() || u.core.lb_lut().is_none());
            assert_eq!((d.core.stats.lb_entered, u.core.stats.lb_entered, d.core.stats.lb_active, u.core.stats.lb_active), (1, 1, 1, 1), "target {target}");
            assert_eq!((d.core.stats.lb_rate_changes, u.core.stats.lb_rate_changes), (0, 0), "target {target}: no rate change when entered from Recovery");
            assert!(d.stats.rx_idle > 20, "target {target}: the Lead saw {} idle slots come back", d.stats.rx_idle);
            let v = d.violations();
            assert!(v.is_empty(), "target {target}: {:?}", v.iter().take(5).collect::<Vec<_>>());
        }
    }

    /// Two nodes that both enter Polling.Compliance (Link Control 2 or Compliance Receive TS1), `rows` clocks of pattern, then the exit.
    fn bench_comp(cd: Cfg, cu: Cfg, rows: u64, exit_after_pattern: bool) -> (TrainNode, TrainNode) {
        let (mut d, mut u) = (TrainNode::new(cd), TrainNode::new(cu));
        d.enable_check();
        u.enable_check();
        let mut dp = PinsOut { elec_idle_out: 0xffff, ..Default::default() };
        let mut up = PinsOut { elec_idle_out: 0xffff, ..Default::default() };
        let mut pat_rows = 0u64;
        let mut asked = false;
        for _ in 0..30_000_000u64 {
            let a = d.clock(PinsIn { link_in: up.link_out, elec_idle_in: up.elec_idle_out & 1, rx_detect: 0, not_reset: true });
            let b = u.clock(PinsIn { link_in: dp.link_out, elec_idle_in: dp.elec_idle_out & 1, rx_detect: 0, not_reset: true });
            dp = a;
            up = b;
            if d.core.compliance_pattern().is_some() && u.core.compliance_pattern().is_some() {
                pat_rows += 1;
            }
            if exit_after_pattern && pat_rows == rows && !asked {
                asked = true;
                d.core.set_enter_compliance(false);
                u.core.set_enter_compliance(false);
            }
            if asked && d.core.stats.comp_exits >= 1 && u.core.stats.comp_exits >= 1 && d.core.state() == St::PollActive && u.core.state() == St::PollActive {
                break;
            }
            if !exit_after_pattern && pat_rows >= rows {
                break;
            }
        }
        (d, u)
    }

    fn lc2(role: Role, target: RateIx, modified: bool, preset: u8) -> Cfg {
        let mut c = Cfg::new(role, 2, 5);
        c.compl = ComplCfg { enter: true, modified, target, preset, send_compliance_receive: false };
        c
    }

    /// Polling.Compliance entered by the Enter Compliance bit of Link Control 2 (4.2.7.2.1, 4.2.7.2.2): both ports send the Compliance Pattern of
    /// their rate (8b/10b, 128b/130b, 1b/1b) with the lane checkers watching every row, then the bit is cleared: eight EIOS, idle, Polling.Active
    /// at 2.5 GT/s again.
    #[test]
    fn compliance_pattern_by_link_control_2_at_every_rate() {
        for target in 0..=5u8 {
            let rows = 20_000;
            let (d, u) = bench_comp(lc2(Role::Dsp, target, false, 7), lc2(Role::Usp, target, false, 7), rows, true);
            for n in [&d, &u] {
                assert_eq!((n.core.stats.comp_entered, n.core.stats.comp_exits), (1, 1), "rate {target}: {:?}", n.core.comp_log);
                assert_eq!((n.core.state(), n.core.rate()), (St::PollActive, 0), "rate {target}");
                let v = n.violations();
                assert!(v.is_empty(), "rate {target}: {:?}", v.iter().take(5).collect::<Vec<_>>());
                assert!(n.stats.cmp_rows >= rows - 100, "rate {target}: only {} pattern rows were checked", n.stats.cmp_rows);
            }
        }
    }

    /// The Modified Compliance Pattern: both ports lock onto each other's pattern and report Pattern Lock in their error status symbols (checked by
    /// the lane checker: a pair of identical error status symbols, PHY-CMP-08); the pattern lock bit is seen in the nodes' transmitted symbols.
    #[test]
    fn modified_compliance_pattern_reports_lock() {
        for target in [0u8, 1, 2, 3, 4, 5] {
            let (d, u) = bench_comp(lc2(Role::Dsp, target, true, 4), lc2(Role::Usp, target, true, 4), 40_000, false);
            for n in [&d, &u] {
                let v = n.violations();
                assert!(v.is_empty(), "rate {target}: {:?}", v.iter().take(5).collect::<Vec<_>>());
                if target <= 4 {
                    assert!(n.comp_lock.iter().all(|&x| x), "rate {target}: no Pattern Lock on every lane {:?}", n.comp_lock);
                    assert!(n.comp_err.iter().all(|&e| e == 0), "rate {target}: receiver errors {:?}", n.comp_err);
                }
            }
        }
    }

    /// Eight consecutive TS1 with the Compliance Receive bit (and without the Loopback bit) in Polling.Active send the Port to Polling.Compliance after
    /// the 24 ms timeout with the Modified Compliance Pattern at the highest common rate (4.2.7.2.1, 4.2.7.2.2); "if directed" it goes on to Detect.
    #[test]
    fn compliance_receive_ts1_enter_the_modified_compliance_pattern() {
        for max in [2u8, 4] {
            let mut cd = Cfg::new(Role::Dsp, 2, max);
            cd.compl.send_compliance_receive = true;
            let cu = Cfg::new(Role::Usp, 2, max);
            let (mut d, mut u) = (TrainNode::new(cd), TrainNode::new(cu));
            u.enable_check();
            let mut dp = PinsOut { elec_idle_out: 0xffff, ..Default::default() };
            let mut up = PinsOut { elec_idle_out: 0xffff, ..Default::default() };
            let mut pat = 0u64;
            for _ in 0..20_000_000u64 {
                let a = d.clock(PinsIn { link_in: up.link_out, elec_idle_in: up.elec_idle_out & 1, rx_detect: 0, not_reset: true });
                let b = u.clock(PinsIn { link_in: dp.link_out, elec_idle_in: dp.elec_idle_out & 1, rx_detect: 0, not_reset: true });
                dp = a;
                up = b;
                if u.core.compliance_pattern().is_some() {
                    pat += 1;
                    if pat == 30_000 {
                        u.core.request_compliance_exit();
                    }
                }
                if pat >= 30_000 && u.core.stats.comp_exits == 1 {
                    break;
                }
            }
            assert_eq!(u.core.stats.comp_entered, 1, "max {max}: {:?} {:?}", u.core.comp_log, u.core.log);
            assert!(u.core.comp_log[0].contains("Ts1Bits") && u.core.comp_log[0].contains(&format!("rate {max}")) && u.core.comp_log[0].contains("modified true"), "{:?}", u.core.comp_log);
            assert_eq!(u.core.stats.comp_exits, 1);
            let v = u.violations();
            assert!(v.is_empty(), "max {max}: {:?}", v.iter().take(5).collect::<Vec<_>>());
            assert!(u.stats.cmp_rows > 25_000, "{}", u.stats.cmp_rows);
        }
    }

    /// With no activity on the Receivers the Port enters Polling.Compliance after 24 ms; each exit (electrical idle exit at the Receiver of a Lane: the
    /// compliance load board) and re-entry steps through Table 4-49: #1 2.5 GT/s, #2 and #3 5.0 GT/s (-3.5 dB, -6 dB), #4 8.0 GT/s preset 0 ...
    #[test]
    fn the_compliance_setting_sequence_steps_on_every_entry() {
        let mut c = Cfg::new(Role::Dsp, 2, 3);
        c.compl = ComplCfg::default();
        let mut d = TrainNode::new(c);
        d.enable_check();
        let quiet = PinsIn { link_in: [0; 16], elec_idle_in: 1, rx_detect: 0, not_reset: true };
        let want = [(1u32, 0u8), (2, 1), (3, 1), (4, 2), (5, 2)];
        for (setting, rate) in want {
            let mut pat = 0u64;
            for _ in 0..30_000_000u64 {
                d.clock(quiet);
                if d.core.compliance_pattern().is_some() {
                    pat += 1;
                    if pat == 5_000 {
                        assert_eq!((d.core.stats.comp_setting, d.core.rate()), (setting, rate), "{:?}", d.core.comp_log);
                        d.core.rx_ei_exit();
                    }
                }
                if pat > 5_000 && d.core.state() == St::PollActive {
                    break;
                }
            }
            assert!(pat > 5_000, "setting {setting}: no pattern: {:?}", d.core.comp_log);
        }
        let v = d.violations();
        assert!(v.is_empty(), "{:?}", v.iter().take(5).collect::<Vec<_>>());
    }

    /// DSP - Retimer(s) - USP: every Retimer is a pair of Pseudo Ports (`Cfg::pseudo_port`), the Upstream Pseudo Port facing the Downstream Port and the
    /// Downstream Pseudo Port the Upstream Port (4.3.2). Each segment trains on its own (Execution mode); at 2.5 GT/s every TS2 a Pseudo Port sends carries
    /// Retimer Present, and Two Retimers Present when the other Pseudo Port of its Retimer received a TS2 with Retimer Present set (4.3.6.7). The end Ports
    /// record what they saw in Configuration.Complete (Link Status 2: Retimer Presence Detected / Two Retimers Presence Detected).
    fn retimer_chain(max: RateIx, target: RateIx, retimers: usize) -> Vec<TrainNode> {
        let mk = |role: Role, pseudo: bool| {
            let mut c = Cfg::new(role, 2, max);
            c.pseudo_port = pseudo;
            c.retimer_detect = !pseudo;
            c.two_retimers_detect = !pseudo;
            c
        };
        // nodes: [DSP, PPU1, PPD1, PPU2, PPD2, ..., USP]
        let mut nodes = vec![TrainNode::new(mk(Role::Dsp, false))];
        for _ in 0..retimers {
            nodes.push(TrainNode::new(mk(Role::Usp, true)));
            nodes.push(TrainNode::new(mk(Role::Dsp, true)));
        }
        nodes.push(TrainNode::new(mk(Role::Usp, false)));
        for n in &mut nodes {
            n.enable_check();
            if n.core.cfg.role == Role::Dsp {
                n.request_speed(target);
            }
        }
        // pins of every node, links between nodes 2i and 2i+1
        let mut out: Vec<PinsOut> = vec![PinsOut { elec_idle_out: 0xffff, ..Default::default() }; nodes.len()];
        for _ in 0..8_000_000u64 {
            let prev = out.clone();
            for i in 0..nodes.len() {
                let peer = if i % 2 == 0 { i + 1 } else { i - 1 };
                out[i] = nodes[i].clock(PinsIn { link_in: prev[peer].link_out, elec_idle_in: prev[peer].elec_idle_out & 1, rx_detect: 0, not_reset: true });
            }
            // the two Pseudo Ports of a Retimer tell each other what they received
            for r in 0..retimers {
                let (a, b) = (1 + 2 * r, 2 + 2 * r);
                let (ra, rb) = (nodes[a].core.rt_received().0, nodes[b].core.rt_received().0);
                nodes[a].core.rt_other_side(rb);
                nodes[b].core.rt_other_side(ra);
            }
            if nodes.iter().all(|n| n.core.is_l0() && n.core.rate() == target) && nodes.iter().all(|n| n.core.stats.slots > 200) {
                break;
            }
        }
        nodes
    }

    #[test]
    fn retimers_set_the_presence_bits_and_the_end_ports_detect_them() {
        for retimers in [1usize, 2] {
            for target in [0u8, 2, 3, 4] {
                let nodes = retimer_chain(4, target, retimers);
                for (i, n) in nodes.iter().enumerate() {
                    assert!(n.core.is_l0() && n.core.rate() == target, "{retimers} retimers target {target}: node {i} {:?} rate {}", n.core.state(), n.core.rate());
                    let v = n.violations();
                    assert!(v.is_empty(), "{retimers} retimers target {target}: node {i}: {:?}", v.iter().take(4).collect::<Vec<_>>());
                }
                let (d, u) = (&nodes[0], nodes.last().unwrap());
                assert!(d.core.retimer_present_detected && u.core.retimer_present_detected, "{retimers} retimers: Retimer Presence Detected");
                assert_eq!((d.core.two_retimers_detected, u.core.two_retimers_detected), (retimers == 2, retimers == 2), "{retimers} retimers: Two Retimers Presence Detected");
            }
        }
        // no Retimer: nothing is detected
        let (d, u, ok) = bench_p(4, 2, 2, 3_000_000, false, true);
        assert!(ok && !d.core.retimer_present_detected && !u.core.two_retimers_detected);
    }

    /// Every lane equalizes on its own (4.2.7.4.2): the Upstream Port's requester evaluates a different list of presets on each lane, the Downstream Port
    /// answers each lane's TS on that lane, and each lane ends with its own setting; the checker sees per-lane requests on the wire.
    #[test]
    fn each_lane_equalizes_independently() {
        for (max, target) in [(2u8, 2u8), (3, 3)] {
            let mut cd = Cfg::new(Role::Dsp, 4, max);
            let mut cu = Cfg::new(Role::Usp, 4, max);
            cu.lane_cands = vec![vec![7, 5, 4], vec![7, 5], vec![7], vec![5, 4]];
            cd.lane_cands = vec![vec![4], vec![7], vec![5, 7], vec![7, 5, 4]];
            let (mut d, mut u) = (TrainNode::new(cd), TrainNode::new(cu));
            d.request_speed(target);
            d.enable_check();
            u.enable_check();
            let mut dp = PinsOut { elec_idle_out: 0xffff, ..Default::default() };
            let mut up = PinsOut { elec_idle_out: 0xffff, ..Default::default() };
            let mut ok = false;
            for _ in 0..6_000_000u64 {
                let a = d.clock(PinsIn { link_in: up.link_out, elec_idle_in: up.elec_idle_out & 1, rx_detect: 0, not_reset: true });
                let b = u.clock(PinsIn { link_in: dp.link_out, elec_idle_in: dp.elec_idle_out & 1, rx_detect: 0, not_reset: true });
                dp = a;
                up = b;
                if d.core.is_l0() && u.core.is_l0() && d.core.rate() == target && u.core.rate() == target && d.core.stats.slots > 100 {
                    ok = true;
                    break;
                }
            }
            assert!(ok, "max {max}: {:?} {:?}", d.core.state(), u.core.state());
            // the Downstream Port's transmitter on lane l is what the Upstream Port's requester chose for lane l (best of its list by `train::score`: P4 > P5 > P7),
            // and the Upstream Port's what the Downstream Port's requester chose
            let dres: Vec<u8> = (0..4).map(|l| d.core.eq_result(l, target).unwrap().0).collect();
            let ures: Vec<u8> = (0..4).map(|l| u.core.eq_result(l, target).unwrap().0).collect();
            assert_eq!(dres, vec![4, 5, 7, 4], "max {max}: DSP transmitter presets per lane");
            assert_eq!(ures, vec![4, 7, 5, 4], "max {max}: USP transmitter presets per lane");
            for n in [&d, &u] {
                let v = n.violations();
                assert!(v.is_empty(), "max {max}: {:?}", v.iter().take(4).collect::<Vec<_>>());
            }
        }
    }

    /// A Flit Mode port above the node for the L0p tests: payload flits with a running Flit Sequence Number and a counter pattern, counted at the receiver.
    #[derive(Default)]
    struct SeqPort {
        sent: u32,
        rx: std::rc::Rc<std::cell::RefCell<Vec<u16>>>,
        bad: std::rc::Rc<std::cell::RefCell<u32>>,
    }

    impl FlitPort for SeqPort {
        fn tx(&mut self) -> [u8; 242] {
            self.sent += 1;
            let seq = ((self.sent % 511) * 2 + 1) as u16;
            let mut body = [0u8; 242];
            for (i, b) in body[..236].iter_mut().enumerate() {
                *b = (i as u8).wrapping_mul(7).wrapping_add(seq as u8);
            }
            let d = Dlp { usage: 1, seq, ..Default::default() };
            body[236..].copy_from_slice(&d.to_bytes());
            body
        }

        fn rx(&mut self, body: &[u8; 242], valid: bool) {
            let mut d = [0u8; 6];
            d.copy_from_slice(&body[236..]);
            let dlp = Dlp::from_bytes(&d);
            if !valid {
                *self.bad.borrow_mut() += 1;
            } else if dlp.usage == 1 {
                let ok = body[..236].iter().enumerate().all(|(i, &b)| b == (i as u8).wrapping_mul(7).wrapping_add(dlp.seq as u8));
                if !ok {
                    *self.bad.borrow_mut() += 1;
                }
                self.rx.borrow_mut().push(dlp.seq);
            }
        }
    }

    type Rxlog = std::rc::Rc<std::cell::RefCell<Vec<u16>>>;

    /// Two 8-lane Flit Mode nodes at `target` (8.0 / 16.0 / 32.0 GT/s) with sequence ports; `steps` returns the nodes and their receive logs.
    fn flit_pair(target: RateIx) -> (TrainNode, TrainNode, Rxlog, Rxlog, std::rc::Rc<std::cell::RefCell<u32>>) {
        flit_pair_w(target, 8)
    }

    fn flit_pair_w(target: RateIx, lanes: usize) -> (TrainNode, TrainNode, Rxlog, Rxlog, std::rc::Rc<std::cell::RefCell<u32>>) {
        let mut cd = Cfg::new(Role::Dsp, lanes, target);
        let mut cu = Cfg::new(Role::Usp, lanes, target);
        cd.flit = true;
        cu.flit = true;
        cd.l0p = true;
        cu.l0p = true;
        let (mut d, mut u) = (TrainNode::new(cd), TrainNode::new(cu));
        let (pd, pu) = (SeqPort::default(), SeqPort::default());
        let (rd, ru, bad) = (pd.rx.clone(), pu.rx.clone(), pd.bad.clone());
        let badu = pu.bad.clone();
        d.set_flit_port(Box::new(pd));
        u.set_flit_port(Box::new(pu));
        d.request_speed(target);
        d.enable_check();
        u.enable_check();
        let _ = badu;
        (d, u, rd, ru, bad)
    }

    struct Wire {
        dp: PinsOut,
        up: PinsOut,
    }

    impl Wire {
        fn new() -> Wire {
            Wire { dp: PinsOut { elec_idle_out: 0xffff, ..Default::default() }, up: PinsOut { elec_idle_out: 0xffff, ..Default::default() } }
        }

        /// One clock of both nodes with the full per-lane electrical idle masks.
        fn clock(&mut self, d: &mut TrainNode, u: &mut TrainNode) {
            let a = d.clock(PinsIn { link_in: self.up.link_out, elec_idle_in: self.up.elec_idle_out, rx_detect: 0, not_reset: true });
            let b = u.clock(PinsIn { link_in: self.dp.link_out, elec_idle_in: self.dp.elec_idle_out, rx_detect: 0, not_reset: true });
            self.dp = a;
            self.up = b;
        }
    }

    /// L0p over the pins in Flit Mode over 128b/130b (4.2.6.7): x8 -> x4 -> x8 -> x2 -> x8. The lanes being turned off send an EIOS in place of the SKP OS and
    /// go idle, the lanes being activated train (EIEOS, TS1, TS2, SDS) while the others carry flits and join in a SKP OS; every flit that is sent arrives, in order,
    /// intact, and the lane checker (which finds the widths from the pins) is silent.
    #[test]
    fn l0p_resizes_the_link_over_the_pins() {
        // 2..4 are 128b/130b Flit Mode, 5 is 64.0 GT/s 1b/1b (the EIOS lanes of a SKP OS time are 16 symbols, the SKP OS lanes 40)
        for target in [2u8, 3, 4, 5] {
            let (mut d, mut u, rd, ru, bad) = flit_pair(target);
            let mut w = Wire::new();
            let mut clk = 0u64;
            let run = |n: u64, d: &mut TrainNode, u: &mut TrainNode, w: &mut Wire, clk: &mut u64| {
                for _ in 0..n {
                    w.clock(d, u);
                    *clk += 1;
                }
            };
            // train
            let mut l0 = false;
            for _ in 0..6_000_000u64 {
                w.clock(&mut d, &mut u);
                if d.core.is_l0() && u.core.is_l0() && d.core.rate() == target && u.core.rate() == target && d.core.stats.slots > 100 {
                    l0 = true;
                    break;
                }
            }
            assert!(l0, "target {target}: {:?} {:?}", d.core.state(), u.core.state());
            run(20_000, &mut d, &mut u, &mut w, &mut clk);
            for (to, lead) in [(4usize, true), (8, false), (2, false), (8, true)] {
                let (a, b) = if lead { (&mut d, &mut u) } else { (&mut u, &mut d) };
                a.l0p_resize(to, true).unwrap_or_else(|e| panic!("target {target} resize {to}: {e}"));
                b.l0p_resize(to, false).unwrap_or_else(|e| panic!("target {target} resize {to}: {e}"));
                let mut done = false;
                for _ in 0..400_000u64 {
                    w.clock(&mut d, &mut u);
                    if d.l0p_width() == (to, to) && u.l0p_width() == (to, to) {
                        done = true;
                        break;
                    }
                }
                assert_eq!((d.checker_width(), u.checker_width()), (Some(to), Some(to)), "target {target} resize to {to}");
                assert!(done, "target {target} resize to {to}: {:?} {:?} {:?} {:?} skp {} {} op {:?} {:?}", d.l0p_width(), u.l0p_width(), d.l0p_log, u.l0p_log, d.stats.tx_skp, u.stats.tx_skp, d.l0p, d.core.state());
                run(30_000, &mut d, &mut u, &mut w, &mut clk);
            }
            for (n, log) in [("DSP", &rd), ("USP", &ru)] {
                let v = log.borrow();
                assert!(v.len() > 200, "target {target}: {n} received only {} flits", v.len());
                // every flit arrived once, in order (Flit Sequence Numbers 1, 3, ..., 1021, wrapping)
                for w2 in v.windows(2) {
                    let next = if w2[0] == 1021 { 1 } else { w2[0] + 2 };
                    assert!(w2[1] == next, "target {target}: {n}: flit {} then {}", w2[0], w2[1]);
                }
            }
            assert_eq!(*bad.borrow(), 0, "target {target}: bad flits");
            for n in [&d, &u] {
                let v = n.violations();
                assert!(v.is_empty(), "target {target}: {} violations, first {:?} last {:?} {:?}", v.len(), v.iter().take(12).map(|x| x.clock).collect::<Vec<_>>(), v.last(), n.l0p_log);
                assert_eq!(n.core.stats.timeouts, 0);
            }
        }
    }

    /// The up-size handshake checked from both directions (`l0plink`): a clean x4 -> x8 -> x2 -> x8 sequence raises nothing, and a Port that starts the lanes
    /// without waiting for the electrical idle exit (`l0p_fault` 1) or sends TS2 before it received eight TS1 / TS2 (`l0p_fault` 2) is caught by its own rule id.
    #[test]
    fn l0p_up_size_handshake_is_checked_from_both_directions() {
        use super::super::l0plink::check_up_size;
        for (rate, fault, want) in [(2u8, 0u8, None), (2, 1, Some("PHY6-L0P-07")), (2, 2, Some("PHY6-L0P-08")), (5, 0, None), (5, 1, Some("PHY6-L0P-07")), (5, 2, Some("PHY6-L0P-08"))] {
            let (mut d, mut u, _rd, _ru, _bad) = flit_pair(rate);
            let mut w = Wire::new();
            let mut l0 = false;
            for _ in 0..6_000_000u64 {
                w.clock(&mut d, &mut u);
                if d.core.is_l0() && u.core.is_l0() && d.core.rate() == rate && u.core.rate() == rate && d.core.stats.slots > 100 {
                    l0 = true;
                    break;
                }
            }
            assert!(l0);
            for _ in 0..20_000 {
                w.clock(&mut d, &mut u);
            }
            let mut found: Vec<&'static str> = vec![];
            let mut episodes = 0;
            // the DSP down-sizes to x4 (nothing to check), then up-sizes: once requested by the DSP (the USP responds), once by the USP
            for (to, dsp_requests) in [(4usize, true), (8, true), (4, false), (8, false)] {
                let (a, b) = if dsp_requests { (&mut d, &mut u) } else { (&mut u, &mut d) };
                let (la, lb) = (a.l0p_act_log().len(), b.l0p_act_log().len());
                if to == 8 {
                    b.l0p_fault = fault;
                }
                a.l0p_resize(to, true).unwrap();
                b.l0p_resize(to, false).unwrap();
                let mut done = false;
                for _ in 0..400_000u64 {
                    w.clock(&mut d, &mut u);
                    if d.l0p_width() == (to, to) && u.l0p_width() == (to, to) {
                        done = true;
                        break;
                    }
                }
                assert!(done, "rate {rate} fault {fault} resize to {to}: {:?} {:?}", d.l0p_log, u.l0p_log);
                for _ in 0..30_000 {
                    w.clock(&mut d, &mut u);
                }
                let (a, b) = if dsp_requests { (&d, &u) } else { (&u, &d) };
                if to == 8 {
                    episodes += 1;
                    let (ea, eb): (Vec<_>, Vec<_>) = (a.l0p_act_log()[la..].to_vec(), b.l0p_act_log()[lb..].to_vec());
                    assert!(!ea.is_empty() && !eb.is_empty(), "both Ports' lanes were seen activating");
                    found.extend(check_up_size(&ea, &eb).iter().map(|x| x.0));
                }
                if to == 8 {
                    // the Port that was the responder this time is clean again for the next one
                    (if dsp_requests { &mut u } else { &mut d }).l0p_fault = 0;
                }
            }
            found.sort_unstable();
            found.dedup();
            assert_eq!(episodes, 2);
            match want {
                None => assert!(found.is_empty(), "rate {rate} clean run: {found:?}"),
                Some(id) => assert!(found.contains(&id), "rate {rate} fault {fault}: {found:?}"),
            }
        }
    }

    /// L0p at 64.0 GT/s (1b/1b) on a x16 Link: x16 -> x8 -> x4 -> x8 -> x16 -> x2 -> x16 -> x1 -> x16. A flit is striped over the active lanes (256 / width
    /// symbols per lane), the Control SKP OS interval follows the width (Table 4-21), the turned-off lanes send a 16-symbol EIOS where the others send the
    /// 40-symbol Control SKP OS; every flit arrives once, in order, and the 1b/1b lane checker (`Checker64`, which finds the width from the pins) is silent.
    #[test]
    fn l0p_at_64_gts_resizes_a_x16_link() {
        let (mut d, mut u, rd, ru, bad) = flit_pair_w(5, 16);
        let mut w = Wire::new();
        let mut l0 = false;
        for _ in 0..8_000_000u64 {
            w.clock(&mut d, &mut u);
            if d.core.is_l0() && u.core.is_l0() && d.core.rate() == 5 && u.core.rate() == 5 && d.core.stats.slots > 100 {
                l0 = true;
                break;
            }
        }
        assert!(l0, "{:?} {:?}", d.core.state(), u.core.state());
        for _ in 0..20_000 {
            w.clock(&mut d, &mut u);
        }
        for (to, lead) in [(8usize, true), (4, false), (8, true), (16, false), (2, true), (16, false), (1, false), (16, true)] {
            let (a, b) = if lead { (&mut d, &mut u) } else { (&mut u, &mut d) };
            a.l0p_resize(to, true).unwrap_or_else(|e| panic!("resize {to}: {e}"));
            b.l0p_resize(to, false).unwrap_or_else(|e| panic!("resize {to}: {e}"));
            let mut done = false;
            for _ in 0..600_000u64 {
                w.clock(&mut d, &mut u);
                if d.l0p_width() == (to, to) && u.l0p_width() == (to, to) {
                    done = true;
                    break;
                }
            }
            assert!(done, "resize to {to}: {:?} {:?} {:?} {:?}", d.l0p_width(), u.l0p_width(), d.l0p_log, u.l0p_log);
            assert_eq!((d.checker_width(), u.checker_width()), (Some(to), Some(to)), "resize to {to}");
            for _ in 0..30_000 {
                w.clock(&mut d, &mut u);
            }
        }
        for (n, log) in [("DSP", &rd), ("USP", &ru)] {
            let v = log.borrow();
            assert!(v.len() > 200, "{n} received only {} flits", v.len());
            for w2 in v.windows(2) {
                let next = if w2[0] == 1021 { 1 } else { w2[0] + 2 };
                assert!(w2[1] == next, "{n}: flit {} then {}", w2[0], w2[1]);
            }
        }
        assert_eq!(*bad.borrow(), 0, "bad flits");
        for n in [&d, &u] {
            let v = n.violations();
            assert!(v.is_empty(), "{} violations {:?} {:?}", v.len(), v.iter().take(6).collect::<Vec<_>>(), n.l0p_log);
            assert_eq!(n.core.stats.timeouts, 0);
        }
    }

    /// The same at 64.0 GT/s (1b/1b, Flit Mode): the forwarder on the pins (`FwdLanes::new_1b`) rewrites the First Retimer Data Parity bit of every Control SKP OS the Downstream
    /// Port sent (the four replicated copies in the PHY Payload, Table 4-55) with the parity of the scrambled flit symbols it received since the previous one, the L0p slots
    /// (a 16-symbol EIOS where the other lanes send the 40-symbol Control SKP OS) leave on the lanes they entered on, flits arrive once and in order, both lane checkers are
    /// silent. `fault` 1: the forwarder puts the EIOS on every lane (`PHY-RTF-12`), 2: it writes the inverse parity (`PHY-RTF-13`).
    #[test]
    fn l0p_and_control_skp_parity_through_a_forwarding_retimer_at_64_gts() {
        use super::super::retfwd::{check_ctl_skp_1b, check_eios, eios_slots_1b, FwdLanes, RtParity};
        for fault in [0u8, 1, 2] {
            let target = 5u8;
            let (mut d, mut u, rd, ru, bad) = flit_pair(target);
            let mut down = FwdLanes::new_1b(8, 24).with_ctl_skp_parity(RtParity::First, 0);
            let mut up = FwdLanes::new_1b(8, 24);
            down.fault = fault == 1;
            down.parity_fault = fault == 2;
            let (mut dp, mut up_pins) = (PinsOut { elec_idle_out: 0xffff, ..Default::default() }, PinsOut { elec_idle_out: 0xffff, ..Default::default() });
            let (mut in_rows, mut out_rows): (Vec<(Row, u16)>, Vec<(Row, u16)>) = (vec![], vec![]);
            let mut step = |d: &mut TrainNode, u: &mut TrainNode, record: bool, down: &mut FwdLanes| {
                let a = d.clock(PinsIn { link_in: up_pins.link_out, elec_idle_in: up_pins.elec_idle_out, rx_detect: 0, not_reset: true });
                let b = u.clock(PinsIn { link_in: dp.link_out, elec_idle_in: dp.elec_idle_out, rx_detect: 0, not_reset: true });
                let (r1, m1) = down.clock(&a.link_out, a.elec_idle_out);
                let (r2, m2) = up.clock(&b.link_out, b.elec_idle_out);
                if record {
                    in_rows.push((a.link_out, a.elec_idle_out));
                    out_rows.push((r1, m1));
                }
                dp = PinsOut { link_out: r1, elec_idle_out: m1, ..Default::default() };
                up_pins = PinsOut { link_out: r2, elec_idle_out: m2, ..Default::default() };
            };
            let mut l0 = false;
            for _ in 0..6_000_000u64 {
                step(&mut d, &mut u, false, &mut down);
                if d.core.is_l0() && u.core.is_l0() && d.core.rate() == target && u.core.rate() == target && d.core.stats.slots > 100 {
                    l0 = true;
                    break;
                }
            }
            assert!(l0, "fault {fault}: {:?} {:?}", d.core.state(), u.core.state());
            for _ in 0..60_000 {
                step(&mut d, &mut u, true, &mut down);
            }
            for (to, lead) in [(4usize, true), (8, false), (2, false), (8, true)] {
                let (a, b) = if lead { (&mut d, &mut u) } else { (&mut u, &mut d) };
                a.l0p_resize(to, true).unwrap_or_else(|e| panic!("resize {to}: {e}"));
                b.l0p_resize(to, false).unwrap_or_else(|e| panic!("resize {to}: {e}"));
                let mut done = false;
                for _ in 0..600_000u64 {
                    step(&mut d, &mut u, true, &mut down);
                    if d.l0p_width() == (to, to) && u.l0p_width() == (to, to) {
                        done = true;
                        break;
                    }
                    if fault == 1 && down.l0p_slots > 0 {
                        for _ in 0..400 {
                            step(&mut d, &mut u, true, &mut down);
                        }
                        break;
                    }
                }
                if fault == 1 {
                    break;
                }
                assert!(done, "fault {fault}: resize to {to}: {:?} {:?} {:?} {:?}", d.l0p_width(), u.l0p_width(), d.l0p_log, u.l0p_log);
                for _ in 0..60_000 {
                    step(&mut d, &mut u, true, &mut down);
                }
            }
            // PHY-RTF-13 on lane 0 (the Control SKP OS the forwarder rewrote)
            let lane = |rows: &Vec<(Row, u16)>| -> Vec<u8> { rows.iter().filter(|(_, m)| m & 1 == 0).map(|(r, _)| r[0] as u8).collect() };
            let f13 = if fault == 1 { vec![] } else { check_ctl_skp_1b(&lane(&in_rows), &lane(&out_rows), RtParity::First) };
            assert!(down.ctl_skp_rewritten > 4, "fault {fault}: {} Control SKP OS rewritten", down.ctl_skp_rewritten);
            if fault == 1 {
                // the EIOS fault breaks the Control SKP OS of the slot: only PHY-RTF-12 is looked at
            } else if fault == 2 {
                assert!(!f13.is_empty() && f13.iter().all(|x| x.0 == "PHY-RTF-13"), "a forwarder that writes the inverse parity: {f13:?}");
                continue;
            } else {
                assert!(f13.is_empty(), "fault {fault}: {:?}", f13.iter().take(3).collect::<Vec<_>>());
            }
            // PHY-RTF-12 on the pins
            let (si, so) = (eios_slots_1b(&in_rows, 8), eios_slots_1b(&out_rows, 8));
            let mut found: Vec<&'static str> = vec![];
            let mut slots = 0;
            for (row, eios_in, skp_in) in &si {
                slots += 1;
                let active: Vec<bool> = (0..8).map(|l| eios_in[l] || skp_in[l]).collect();
                let sent: Vec<bool> = so.iter().find(|(r, ..)| *r == row + 24).map(|x| x.1.clone()).unwrap_or(vec![false; 8]);
                found.extend(check_eios(eios_in, &active, false, true, &sent).iter().map(|x| x.0));
            }
            assert!(slots >= 1, "fault {fault}: no L0p slot went through the forwarder");
            if fault == 1 {
                assert!(found.contains(&"PHY-RTF-12"), "a forwarder that sends the EIOS on every lane: {found:?}");
                continue;
            }
            assert!(found.is_empty(), "clean forwarder: {found:?}");
            assert!(slots >= 2, "{slots} L0p down-size slots");
            for (n, log) in [("DSP", &rd), ("USP", &ru)] {
                let v = log.borrow();
                assert!(v.len() > 200, "{n} received only {} flits", v.len());
                for w2 in v.windows(2) {
                    let next = if w2[0] == 1021 { 1 } else { w2[0] + 2 };
                    assert!(w2[1] == next, "{n}: flit {} then {}", w2[0], w2[1]);
                }
            }
            assert_eq!(*bad.borrow(), 0, "bad flits");
            for n in [&d, &u] {
                let v = n.violations();
                assert!(v.is_empty(), "{} violations {:?} {:?}", v.len(), v.iter().take(4).collect::<Vec<_>>(), n.l0p_log);
                assert_eq!(n.core.stats.timeouts, 0);
            }
        }
    }

    /// L0p through a Retimer in Forwarding mode (4.3.6.5, 4.2.6.7): the Link DSP - FwdLanes - USP (every lane's symbols and electrical idle forwarded after 24 symbol
    /// times in each direction) trains to L0 in Flit Mode over 128b/130b and resizes x8 -> x4 -> x8 -> x2 -> x8; the L0p slots (EIOS on the lanes being
    /// turned off, the SKP OS on the others) come out of the forwarder on the lanes they went in on (`PHY-RTF-12`, `retfwd::check_eios`), the lane checkers of both Ports are
    /// silent and every flit arrives once, in order. A forwarder that sends the EIOS of an L0p slot on every lane (`fault`) is caught by `PHY-RTF-12`.
    #[test]
    fn l0p_through_a_forwarding_retimer_on_the_pins() {
        use super::super::retfwd::{check_eios, eios_slots, FwdLanes};
        for fault in [false, true] {
            let target = 3u8;
            let (mut d, mut u, rd, ru, bad) = flit_pair(target);
            let (mut down, mut up) = (FwdLanes::new(8, 24), FwdLanes::new(8, 24));
            down.fault = fault;
            let (mut dp, mut up_pins) = (PinsOut { elec_idle_out: 0xffff, ..Default::default() }, PinsOut { elec_idle_out: 0xffff, ..Default::default() });
            let (mut in_rows, mut out_rows): (Vec<(Row, u16)>, Vec<(Row, u16)>) = (vec![], vec![]);
            let mut step = |d: &mut TrainNode, u: &mut TrainNode, record: bool, down: &mut FwdLanes| {
                let a = d.clock(PinsIn { link_in: up_pins.link_out, elec_idle_in: up_pins.elec_idle_out, rx_detect: 0, not_reset: true });
                let b = u.clock(PinsIn { link_in: dp.link_out, elec_idle_in: dp.elec_idle_out, rx_detect: 0, not_reset: true });
                // the Retimer: what the DSP sent goes to the USP and the other way
                let (r1, m1) = down.clock(&a.link_out, a.elec_idle_out);
                let (r2, m2) = up.clock(&b.link_out, b.elec_idle_out);
                if record {
                    in_rows.push((a.link_out, a.elec_idle_out));
                    out_rows.push((r1, m1));
                }
                dp = PinsOut { link_out: r1, elec_idle_out: m1, ..Default::default() };
                up_pins = PinsOut { link_out: r2, elec_idle_out: m2, ..Default::default() };
            };
            let mut l0 = false;
            for _ in 0..6_000_000u64 {
                step(&mut d, &mut u, false, &mut down);
                if d.core.is_l0() && u.core.is_l0() && d.core.rate() == target && u.core.rate() == target && d.core.stats.slots > 100 {
                    l0 = true;
                    break;
                }
            }
            assert!(l0, "fault {fault}: {:?} {:?}", d.core.state(), u.core.state());
            for _ in 0..20_000 {
                step(&mut d, &mut u, true, &mut down);
            }
            for (to, lead) in [(4usize, true), (8, false), (2, false), (8, true)] {
                let (a, b) = if lead { (&mut d, &mut u) } else { (&mut u, &mut d) };
                a.l0p_resize(to, true).unwrap_or_else(|e| panic!("resize {to}: {e}"));
                b.l0p_resize(to, false).unwrap_or_else(|e| panic!("resize {to}: {e}"));
                let mut done = false;
                for _ in 0..400_000u64 {
                    step(&mut d, &mut u, true, &mut down);
                    if d.l0p_width() == (to, to) && u.l0p_width() == (to, to) {
                        done = true;
                        break;
                    }
                    if fault && down.l0p_slots > 0 {
                        // the first L0p slot went through the faulty forwarder: enough
                        for _ in 0..200 {
                            step(&mut d, &mut u, true, &mut down);
                        }
                        break;
                    }
                }
                if fault {
                    break;
                }
                assert!(done, "resize to {to}: {:?} {:?} {:?} {:?}", d.l0p_width(), u.l0p_width(), d.l0p_log, u.l0p_log);
                for _ in 0..30_000 {
                    step(&mut d, &mut u, true, &mut down);
                }
            }
            // PHY-RTF-12 on the forwarder's pins: every L0p slot of the input comes out on the same lanes
            let (si, so) = (eios_slots(&in_rows, 8), eios_slots(&out_rows, 8));
            let mut found: Vec<&'static str> = vec![];
            let mut slots = 0;
            for (row, eios_in, skp_in) in &si {
                let l0p_slot = skp_in.iter().any(|&k| k) && eios_in.iter().any(|&e| e);
                if !l0p_slot {
                    continue;
                }
                slots += 1;
                let active: Vec<bool> = (0..8).map(|l| eios_in[l] || skp_in[l]).collect();
                let sent: Vec<bool> = so.iter().find(|(r, ..)| *r == row + 24).map(|x| x.1.clone()).unwrap_or(vec![false; 8]);
                found.extend(check_eios(eios_in, &active, false, true, &sent).iter().map(|x| x.0));
            }
            assert!(slots >= 1, "fault {fault}: no L0p slot went through the forwarder");
            if fault {
                assert!(found.contains(&"PHY-RTF-12"), "a forwarder that sends the EIOS on every lane: {found:?}");
                continue;
            }
            assert!(found.is_empty(), "clean forwarder: {found:?}");
            assert!(slots >= 2, "{slots} L0p down-size slots");
            for (n, log) in [("DSP", &rd), ("USP", &ru)] {
                let v = log.borrow();
                assert!(v.len() > 200, "{n} received only {} flits", v.len());
                for w2 in v.windows(2) {
                    let next = if w2[0] == 1021 { 1 } else { w2[0] + 2 };
                    assert!(w2[1] == next, "{n}: flit {} then {}", w2[0], w2[1]);
                }
            }
            assert_eq!(*bad.borrow(), 0, "bad flits");
            for n in [&d, &u] {
                let v = n.violations();
                assert!(v.is_empty(), "{} violations {:?} {:?}", v.len(), v.iter().take(4).collect::<Vec<_>>(), n.l0p_log);
                assert_eq!(n.core.stats.timeouts, 0);
            }
        }
    }

    #[test]
    fn gen6_pins_train_to_l0() {
        let (d, u, ok) = bench_p(5, 4, 5, 3_000_000, true, true);
        if !ok {
            for l in d.core.eq_log.iter().chain(u.core.eq_log.iter()).filter(|l| l.contains("(rate 5)") || l.contains("rate 5") || l.contains("timeout")).take(40) {
                eprintln!("{l}");
            }
        }
        assert!(ok, "{:?} {:?} {:?} {:?}", d.core.state(), u.core.state(), d.stats, u.stats);
        for n in [&d, &u] {
            let v = n.violations();
            assert!(v.is_empty(), "{:?}", v.iter().take(8).collect::<Vec<_>>());
            let (s, blocks, flits) = n.checked();
            assert!(blocks > 100 && flits >= 2, "{blocks} blocks {flits} flits");
            assert!(s.ts0_ec.iter().all(|&c| c > 0) || s.ts0_ec[0] > 0, "TS0 on the 1b/1b wire: {s:?}");
            assert!(s.ts1_ec[1] > 0 && s.ts1_ec[2] > 0 && s.ts1_ec[3] > 0, "{s:?}");
            assert!(s.sds >= 3 && s.skp_ctl > 0, "{s:?}");
            assert_eq!((n.core.stats.timeouts, n.core.stats.fallbacks), (0, 0), "no step of the ladder fell back: {:?}", n.core.stats);
            assert!(n.core.eq_done(5) && n.core.eq_done(4), "equalization at 32 and 64 GT/s");
            assert!(n.core.tx_precode, "precoding was requested at 64 GT/s");
        }
    }

    type Got = std::rc::Rc<std::cell::RefCell<Vec<([u8; 242], bool)>>>;

    struct Pat {
        n: u32,
        seed: u8,
        got: Got,
        sent: std::rc::Rc<std::cell::RefCell<Vec<[u8; 242]>>>,
    }

    impl FlitPort for Pat {
        fn tx(&mut self) -> [u8; 242] {
            self.n += 1;
            let mut b = [0u8; 242];
            for (i, x) in b.iter_mut().enumerate() {
                *x = (i as u8).wrapping_mul(7) ^ (self.n as u8) ^ self.seed;
            }
            // a payload flit: usage 01b, sequence number = n
            b[236] = 0x40 | ((self.n >> 8) as u8 & 3);
            b[237] = self.n as u8;
            self.sent.borrow_mut().push(b);
            b
        }

        fn rx(&mut self, body: &[u8; 242], valid: bool) {
            self.got.borrow_mut().push((*body, valid));
        }
    }

    fn flit_carriage(rate: RateIx, w: usize) {
        let (mut cd, mut cu) = (Cfg::new(Role::Dsp, w, rate), Cfg::new(Role::Usp, w, rate));
        cd.flit = true;
        cu.flit = true;
        let (mut d, mut u) = (TrainNode::new(cd), TrainNode::new(cu));
        let mk = |seed| {
            let g = std::rc::Rc::new(std::cell::RefCell::new(vec![]));
            let s = std::rc::Rc::new(std::cell::RefCell::new(vec![]));
            (Pat { n: 0, seed, got: g.clone(), sent: s.clone() }, g, s)
        };
        let (pa, ga, sa) = mk(0x11);
        let (pb, gb, sb) = mk(0x77);
        d.set_flit_port(Box::new(pa));
        u.set_flit_port(Box::new(pb));
        d.request_speed(rate);
        d.enable_check();
        u.enable_check();
        let mut dp = PinsOut { elec_idle_out: 0xffff, ..Default::default() };
        let mut up = PinsOut { elec_idle_out: 0xffff, ..Default::default() };
        for _ in 0..(3_000_000 + 400 * 256 / w as u64) {
            let a = d.clock(PinsIn { link_in: up.link_out, elec_idle_in: up.elec_idle_out & 1, rx_detect: 0, not_reset: true });
            let b = u.clock(PinsIn { link_in: dp.link_out, elec_idle_in: dp.elec_idle_out & 1, rx_detect: 0, not_reset: true });
            dp = a;
            up = b;
            if d.is_l0() && u.is_l0() && sa.borrow().len() > 300 && sb.borrow().len() > 300 {
                break;
            }
        }
        assert!(sa.borrow().len() > 300, "{:?} {:?}", d.core.state(), u.core.state());
        // what B received is what A sent, flit by flit (the first flits can be lost while the receiver still hunts)
        for (g, s, who) in [(&gb, &sa, "A->B"), (&ga, &sb, "B->A")] {
            let got = g.borrow();
            let sent = s.borrow();
            let good: Vec<&[u8; 242]> = got.iter().filter(|(b, v)| *v && b[236] >> 6 == 1).map(|(b, _)| b).collect();
            let bad = got.iter().filter(|(_, v)| !*v).count();
            if bad > 0 {
                eprintln!("{who}: bad positions {:?}", got.iter().enumerate().filter(|(_, (_, v))| !*v).map(|(i, _)| i).take(40).collect::<Vec<_>>());
            }
            assert!(good.len() > 250 && bad == 0, "rate {rate} x{w} {who}: {} good {} bad", good.len(), bad);
            let first = sent.iter().position(|x| x == good[0]).expect("a received flit that was never sent");
            for (i, g) in good.iter().enumerate().take(250) {
                assert_eq!(**g, sent[first + i], "rate {rate} x{w} {who} flit {i}");
            }
        }
        for n in [&d, &u] {
            let v = n.violations();
            assert!(v.is_empty(), "rate {rate} x{w}: {:?}", v.iter().take(4).collect::<Vec<_>>());
        }
    }

    #[test]
    fn payload_flits_cross_the_trained_link_unchanged() {
        for (r, w) in [(2u8, 4usize), (3, 16), (4, 2), (5, 1), (5, 4), (5, 16)] {
            flit_carriage(r, w);
        }
    }
}
