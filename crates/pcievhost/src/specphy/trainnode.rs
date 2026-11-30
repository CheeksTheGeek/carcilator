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
#![allow(clippy::collapsible_if, clippy::field_reassign_with_default, clippy::manual_memcpy, clippy::needless_range_loop)]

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
use super::train::{coding, Cfg, Coding, Ltssm, RateIx, RxOs, TxOs};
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
}

pub struct TrainNode {
    pub core: Ltssm,
    w: usize,
    x12: bool,
    clock: u64,
    // ---- transmit
    txq: VecDeque<(Row, bool)>,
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
}

/// The lane checkers on the node's transmit pins (rebuilt at every rate change, findings kept).
#[derive(Default)]
struct Chk {
    c128: Option<(Rate, bool, Checker128)>,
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
    }

    fn rx_init(&mut self, r: RateIx) {
        self.rrate = r;
        self.dec = (0..self.w).map(|_| Decoder::default()).collect();
        self.scr8rx = vec![Scr8 { lfsr: 0xffff }; self.w];
        self.o8 = vec![Os8::default(); self.w];
        if (2..=4).contains(&r) {
            let c = self.lane_cfg(r, false);
            self.lrx = (0..self.w).map(|l| LaneRx::new(l, c)).collect();
        }
        self.brx = vec![BlkRx::default(); self.w];
        self.flbuf = vec![vec![]; self.w];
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
        for t in 0..n {
            let mut row = [0u16; 16];
            for l in 0..self.w {
                row[l] = cols[l][t];
            }
            self.txq.push_back((row, ei));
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
            // Flit Mode over 128b/130b: the 256-byte flit striped over the lanes, 16 bytes per lane and Data Block
            let f = self.flit_wire();
            let lanes = stripe(&f, self.w);
            for b in 0..lanes[0].len() / 16 {
                let blocks: Vec<Vec<u8>> = (0..self.w)
                    .map(|l| {
                        let p: [u8; 16] = lanes[l][16 * b..16 * b + 16].try_into().unwrap();
                        self.ltx[l].data_block(&p).to_vec()
                    })
                    .collect();
                let cols = self.block_cols(blocks, SYNC_DATA);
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
        let blocks: Vec<Vec<u8>> = (0..self.w).map(|l| self.ltx[l].skp_std(3, after)).collect();
        let cols = self.block_cols(blocks, SYNC_OS);
        self.push_rows(cols, false);
        self.stats.tx_skp += 1;
    }

    fn push_1b(&mut self, per_lane: Vec<Vec<u8>>) {
        let cols: Vec<Vec<u16>> = per_lane.into_iter().map(|v| v.into_iter().map(u16::from).collect()).collect();
        self.push_rows(cols, false);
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
                        let TxOs::Ts(t) = &tx[l] else { unreachable!() };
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
                let f = self.flit_wire();
                let lanes = stripe(&f, self.w);
                let v: Vec<Vec<u8>> = lanes.iter().enumerate().map(|(l, bytes)| bytes.iter().map(|&b| self.l1tx[l].tx_flit_sym(b)).collect()).collect();
                // a flit steps the LFSR per symbol exactly like a scrambled data symbol
                self.push_1b(v);
            }
            TxOs::Quiet | TxOs::Loop | TxOs::Comp { .. } => {}
        }
    }

    fn skp1(&mut self) {
        // SKP: no LFSR advance, symbols not scrambled; the PHY Payload carries the lane's LFSR and the Port Parity (Table 4-55)
        let v: Vec<Vec<u8>> = (0..self.w)
            .map(|l| {
                let p = SkpPayload::lfsr(self.l1tx[l].lfsr.state, self.l1tx[l].par);
                self.l1tx[l].par = 0;
                skp_1b(p.to_bytes()).iter().map(|&b| pack_levels(self.l1tx[l].tx.symbol(b, false))).collect()
            })
            .collect();
        self.push_1b(v);
        self.stats.tx_skp += 1;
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
        let mut d = [0u8; 6];
        d.copy_from_slice(&body[236..]);
        build_flit(&body[..236], &Dlp::from_bytes(&d))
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
        if let Some(p) = &mut self.port {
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

    fn gen_slot(&mut self) {
        // what each lane received in the last slot
        // one OS per lane and slot; a SKP OS the partner inserted takes no slot of its own (4.2.8.4: it is not part of the TS count)
        let rx: Vec<Option<RxOs>> = (0..self.w)
            .map(|l| {
                let mut o = self.pending[l].pop_front();
                while matches!(o, Some(RxOs::Skp)) && !self.pending[l].is_empty() {
                    o = self.pending[l].pop_front();
                }
                o
            })
            .collect();
        let tx = self.core.step(&rx, self.clock > 4);
        if self.core.is_l0() && !self.was_l0 {
            if let Some(p) = &mut self.port {
                p.l0();
            }
        }
        self.was_l0 = self.core.is_l0();
        if self.gate && self.core.rate() != self.rate {
            // the lanes stay in electrical idle until the owner has changed the rate of the PHY (Recovery.Speed, PIPE Rate)
            self.held = Some((tx, self.core.rate()));
            for _ in 0..4 {
                self.txq.push_back(([0; 16], true));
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

    /// The rows of one slot of the core's output.
    fn emit(&mut self, tx: Vec<TxOs>) {
        let o = tx[0].clone();
        if matches!(o, TxOs::Loop) {
            return;
        }
        let c = coding(self.rate);
        let quiet = matches!(o, TxOs::Quiet);
        if quiet {
            for _ in 0..16 {
                self.txq.push_back(([0; 16], true));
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
        self.stats.tx_slots += 1;
        // time in blocks of 16 symbols: a flit slot of a 128b/130b or 1b/1b data stream spans 256 / w / 16 of them
        let nb = if matches!(o, TxOs::Idle) && (c == Coding::B1b1b || (c == Coding::B128 && self.core.flit())) { (256 / self.w as u32 / 16).max(1) } else { 1 };
        if self.since_skp + nb > skp_interval(c) && !matches!(o, TxOs::Eios | TxOs::Sds) {
            self.since_skp = 0;
            match c {
                Coding::B8b10b => self.skp8(),
                Coding::B128 => self.skp128(),
                Coding::B1b1b => self.skp1(),
            }
        }
        self.since_skp += nb;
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
        for (sync, raw) in self.brx[l].push(pin, skp) {
            self.lrx[l].compliance = self.comp_on;
            let b = self.lrx[l].block(sync, &raw);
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
                    if l == self.w - 1 && self.flbuf.iter().all(|v| v.len() == 256 / self.w) {
                        let lanes = std::mem::replace(&mut self.flbuf, vec![vec![]; self.w]);
                        let ev = self.flit_rx(&unstripe(&lanes));
                        for p in &mut self.pending {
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
                Some(OsKind::Skp) => Some(RxOs::Skp),
                _ => None,
            };
            if let Some(e) = ev {
                self.pending[l].push_back(e);
            }
        }
    }

    fn rx1(&mut self, pins: &Row) {
        for l in 0..self.w {
            self.q1[l].push_back(pins[l] as u8);
        }
        loop {
            match self.r1 {
                R1::Hunt => {
                    if self.q1[0].len() < 16 {
                        return;
                    }
                    let eios = (0..self.w).all(|l| self.q1[l].iter().take(16).copied().eq(eios_1b()));
                    if eios {
                        // consecutive EIOS (Loopback.Exit sends eight): each is an event
                        for l in 0..self.w {
                            self.q1[l].drain(..16);
                            self.pending[l].push_back(RxOs::Eios);
                        }
                        continue;
                    }
                    let hit = (0..self.w).all(|l| self.q1[l].iter().take(16).copied().eq(eieos_1b()));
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
                    if self.q1[0].len() < 16 {
                        return;
                    }
                    let first8: [u8; 8] = self.q1[0].iter().take(8).copied().collect::<Vec<_>>().try_into().unwrap();
                    let kind = infer_os(&first8);
                    let b0 = first8[0];
                    let unit16 = |s: &mut Self, f: &mut dyn FnMut(&mut Lane1, &[u8]) -> Option<RxOs>| {
                        for l in 0..s.w {
                            let v: Vec<u8> = s.q1[l].drain(..16).collect();
                            if let Some(e) = f(&mut s.l1rx[l], &v) {
                                s.pending[l].push_back(e);
                            }
                        }
                    };
                    match kind {
                        Os1b::Skp => {
                            if self.q1[0].len() < 40 {
                                return;
                            }
                            for l in 0..self.w {
                                self.q1[l].drain(..40);
                                self.pending[l].push_back(RxOs::Skp);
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
                                    if self.q1[0].len() < 32 {
                                        return;
                                    }
                                    unit16(self, &mut |l, v| {
                                        for &x in v {
                                            l.rx_sym(x, Sym1::Plain);
                                        }
                                        Some(RxOs::Sds)
                                    });
                                    self.after_sds = true;
                                    for l in 0..self.w {
                                        // the second SDS of the pair: consumed without an event of its own
                                        let v: Vec<u8> = self.q1[l].drain(..16).collect();
                                        for &x in &v {
                                            self.l1rx[l].rx_sym(x, Sym1::Plain);
                                        }
                                    }
                                } else {
                                    unit16(self, &mut |l, v| l.rx_ts(v).map(RxOs::Ts));
                                    for l in 0..self.w {
                                        if let Some(RxOs::Ts(_)) = self.pending[l].back() {
                                            self.stats.rx_ts += 1;
                                        }
                                    }
                                }
                            } else {
                                // a flit: 256 / w symbols per lane
                                let n = 256 / self.w;
                                if self.q1[0].len() < n {
                                    return;
                                }
                                let lanes: Vec<Vec<u8>> = (0..self.w)
                                    .map(|l| {
                                        let v: Vec<u8> = self.q1[l].drain(..n).collect();
                                        v.iter().map(|&x| self.l1rx[l].rx_sym(x, Sym1::Scrambled)).collect()
                                    })
                                    .collect();
                                let f = unstripe(&lanes);
                                let ev = self.flit_rx(&f);
                                for l in 0..self.w {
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

    /// Violations the checker found (all rates so far).
    pub fn violations(&self) -> Vec<Violation> {
        let Some(c) = &self.chk else { return vec![] };
        let mut v = c.viol.clone();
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

    fn check(&mut self, row: &Row, ei: bool) {
        let (rate, w, x12) = (self.rate, self.w, self.x12);
        let (pre, flit) = (self.core.tx_precode, self.core.flit());
        let pseudo = self.core.cfg.pseudo_port;
        let lbm = self.core.in_loopback().then(|| self.core.lb_is_lead());
        let cmpm = self.core.compliance_checking().map(|(m, sp, _)| (m, sp));
        let Some(c) = &mut self.chk else { return };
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
                c.c8.as_mut().unwrap().1.clock(row);
            }
            Coding::B128 => {
                let r = Rate::from_gen(u32::from(rate) + 1).unwrap();
                let p = pre && rate == 4;
                if c.c128.as_ref().is_none_or(|(rr, pp, _)| *rr != r || *pp != p) || c.lbm != lbm || c.cmpm != cmpm {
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
                }
                c.c128.as_mut().unwrap().2.clock(row);
            }
            Coding::B1b1b => {
                if c.c64.as_ref().is_none_or(|(pp, _)| *pp != pre) || c.lbm != lbm || c.cmpm != cmpm {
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
                }
                c.c64.as_mut().unwrap().1.clock(row);
            }
        }
    }

    /// One clock edge: `pins.link_in` / `elec_idle_in & 1` in, the node's lane pins and electrical idle out.
    pub fn clock(&mut self, pins: PinsIn) -> PinsOut {
        self.clock += 1;
        self.rx_clock(&pins.link_in, pins.elec_idle_in & 1 != 0);
        if self.core.lb_echo() {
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
            let ei = pins.elec_idle_in & 1 != 0;
            self.last_quiet = ei;
            return PinsOut { link_out: pins.link_in, elec_idle_out: if ei { 0xffff } else { 0 }, ..Default::default() };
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
        if self.txq.is_empty() && self.held.is_none() {
            self.gen_slot();
        }
        let (row, ei) = self.txq.pop_front().unwrap_or(([0; 16], true));
        self.check(&row, ei);
        PinsOut { link_out: row, elec_idle_out: if ei { 0xffff } else { 0 }, ..Default::default() }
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
        cd.loop_lead = Some(LbCfg { rate: target, compliance_receive: comp_rx, modified: false });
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
