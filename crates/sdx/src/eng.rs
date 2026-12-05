// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Pin-level engines of the SD bus mode shared by every sdx model: [`HostEng`] (clock generator, command / data transactions) and
//! [`CardEng`] (command receiver, response and data transmitter) around a command-level device ([`Dev`]). The engines know the wire
//! (Section 4.7 of the Physical Layer Specification 9.10), the devices know the commands.
//!
//! Clock-edge conventions (`defined here`, the sdx decoder and checkers use the same): a frame bit driven after rising edge k is sampled
//! at edge k+1. A response starts `ncr` edges after the edge that sampled the end bit of the command (`ncr` = 2 .. 64), read data starts
//! after the end bit of the response, write data `nwr` (>= 2) edges after the end bit of the response, the CRC status token starts 2 edges
//! after the end bit of a written block and busy (DAT0 low) follows it at once.

use crate::wire::*;
use std::collections::VecDeque;

pub use crate::dec::Dir;

/// The response a device gives.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Rsp {
    None,
    /// 48-bit frame with the index and argument field (R1, R5, R6, R7; `fixed`: R3 / R4 with index 111111 and CRC field 1111111).
    F48 { idx: u8, arg: u32, fixed: bool },
    /// R1b: R1 followed by DAT0 low for `busy` ps (measured from the edge that sampled the end bit of the command).
    R1b { idx: u8, arg: u32, busy: Ps },
    R2(u128),
}

/// The data phase a command starts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Data {
    None,
    Read,
    Write,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Reply {
    pub rsp: Rsp,
    pub data: Data,
    /// Edges between the end bit of the command and the start bit of the response (2 .. 64).
    pub ncr: u32,
    /// Extra edges between the end bit of the response and the start bit of read data.
    pub rd_gap: u32,
    /// The read data is not available before this many ps after the command's end bit (a slow card).
    pub rd_delay_ps: Ps,
    /// Cancel any data phase in progress (CMD12).
    pub stop: bool,
}

impl Reply {
    pub fn new(rsp: Rsp) -> Reply {
        Reply { rsp, data: Data::None, ncr: 2, rd_gap: 0, rd_delay_ps: 0, stop: false }
    }
    pub fn none() -> Reply {
        Reply::new(Rsp::None)
    }
    pub fn with(rsp: Rsp, data: Data) -> Reply {
        Reply { rsp, data, ..Reply::new(rsp) }
    }
}

/// What happened to a written block.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WrAck {
    /// CRC status 010; busy for `busy` ps (0: none).
    Accepted { busy: Ps },
    /// CRC status 101.
    CrcError,
    /// CRC status 110.
    WriteError,
    /// No CRC status is sent.
    Ignored,
}

/// A command-level device behind a [`CardEng`].
pub trait Dev: Send {
    /// One command; `crc_ok` false: the CRC7 failed (the device records COM_CRC_ERROR and gives no response).
    fn command(&mut self, idx: u8, arg: u32, crc_ok: bool) -> Reply;
    /// The next block of a read; `None`: no further block.
    fn read_block(&mut self) -> Option<Vec<u8>>;
    /// Payload length of the block the host is writing.
    fn write_len(&self) -> usize;
    fn write_block(&mut self, data: &[u8], crc_ok: bool) -> WrAck;
    /// A busy period the device announced (R1b or CRC status) is over.
    fn busy_done(&mut self);
    /// Is a data write in progress (more blocks expected)?
    fn write_active(&self) -> bool;
    /// 4-bit bus selected (the device decides from ACMD6 / the SDIO bus interface register).
    fn wide(&self) -> bool;
    /// Per-edge hook of the device (DAT1 interrupt handling in SDIO); returns the DAT1 value to drive (None: released).
    fn dat1(&mut self, _in_data: bool) -> Option<bool> {
        None
    }
    /// Card-side fault hook: replace the data cycles of a read block (a corrupted block); default: none.
    fn corrupt_read(&mut self) -> bool {
        false
    }
    /// The time of the evaluation (called at every rising edge before the command is delivered).
    fn tick(&mut self, _t: Ps) {}
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Item {
    Z,
    V(u8, u8),
    Done,
    /// Hold the lines released until this time.
    Until(Ps),
    /// Drive DAT0 low until this time.
    BusyUntil(Ps),
}

impl<D: Dev + ?Sized> Dev for Box<D> {
    fn command(&mut self, idx: u8, arg: u32, crc_ok: bool) -> Reply {
        (**self).command(idx, arg, crc_ok)
    }
    fn read_block(&mut self) -> Option<Vec<u8>> {
        (**self).read_block()
    }
    fn write_len(&self) -> usize {
        (**self).write_len()
    }
    fn write_block(&mut self, data: &[u8], crc_ok: bool) -> WrAck {
        (**self).write_block(data, crc_ok)
    }
    fn busy_done(&mut self) {
        (**self).busy_done();
    }
    fn write_active(&self) -> bool {
        (**self).write_active()
    }
    fn wide(&self) -> bool {
        (**self).wide()
    }
    fn dat1(&mut self, in_data: bool) -> Option<bool> {
        (**self).dat1(in_data)
    }
    fn corrupt_read(&mut self) -> bool {
        (**self).corrupt_read()
    }
    fn tick(&mut self, t: Ps) {
        (**self).tick(t);
    }
}

pub struct CardCfg {
    /// Delay of the card outputs after the edge (ps).
    pub out_dly: Ps,
}

impl Default for CardCfg {
    fn default() -> CardCfg {
        CardCfg { out_dly: 6 * NS }
    }
}

enum WrRx {
    Wait { n: u32 },
    Data { cycles: Vec<u8>, need: usize },
}

pub struct CardEng<D: Dev> {
    pub dev: D,
    pub cfg: CardCfg,
    prev_clk: bool,
    prev: Bus,
    cur: Bus,
    cmd_bits: Vec<bool>,
    cmd_q: VecDeque<Option<bool>>,
    dat_q: VecDeque<Item>,
    rd_active: bool,
    wr: Option<WrRx>,
    drive: Drive,
    pend: Option<(Ps, Drive)>,
    pub edges: u64,
    t: Ps,
    /// Commands received: (index, argument, CRC good).
    pub log: Vec<(u8, u32, bool)>,
}

impl<D: Dev> CardEng<D> {
    pub fn new(dev: D) -> CardEng<D> {
        CardEng {
            dev,
            cfg: CardCfg::default(),
            prev_clk: false,
            prev: Bus::default(),
            cur: Bus::default(),
            cmd_bits: Vec::new(),
            cmd_q: VecDeque::new(),
            dat_q: VecDeque::new(),
            rd_active: false,
            wr: None,
            drive: Drive { cmd: true, cmd_oe: false, dat: 0xf, dat_oe: 0 },
            pend: None,
            edges: 0,
            t: 0,
            log: Vec::new(),
        }
    }

    pub fn eval(&mut self, t: Ps, bus: &Bus) -> Drive {
        if let Some((at, d)) = self.pend
            && t >= at {
                self.drive = d;
                self.pend = None;
            }
        if bus.clk && !self.prev_clk {
            self.edge(t);
        }
        if !bus.clk {
            self.prev = self.cur;
        }
        self.cur = *bus;
        self.prev_clk = bus.clk;
        self.drive
    }

    fn push_resp(&mut self, bits: &[bool], ncr: u32) -> usize {
        for _ in 0..ncr.saturating_sub(1) {
            self.cmd_q.push_back(None);
        }
        for &b in bits {
            self.cmd_q.push_back(Some(b));
        }
        (ncr.saturating_sub(1)) as usize + bits.len()
    }

    fn edge(&mut self, t: Ps) {
        self.edges += 1;
        self.t = t;
        self.dev.tick(t);
        let s = self.prev;
        let transmitting = !self.cmd_q.is_empty();
        // ---- command reception
        if !transmitting {
            if self.cmd_bits.is_empty() {
                if !s.cmd {
                    self.cmd_bits.push(false);
                }
            } else {
                self.cmd_bits.push(s.cmd);
                if self.cmd_bits.len() == 48 {
                    let f = parse48(&self.cmd_bits);
                    self.cmd_bits.clear();
                    let ok = f.crc_ok && f.tx && f.end;
                    self.log.push((f.idx, f.arg, ok));
                    self.on_command(f.idx, f.arg, ok);
                }
            }
        }
        // ---- write data reception (DAT0 start bit from the host)
        let wide = self.dev.wide();
        let mask = if wide { 0xf } else { 1 };
        if let Some(w) = self.wr.take() {
            match w {
                WrRx::Wait { n } => {
                    if s.dat & mask == 0 && self.dat_q.is_empty() {
                        let need = 1 + if wide { 2 * self.dev.write_len() } else { 8 * self.dev.write_len() } + 16 + 1;
                        self.wr = Some(WrRx::Data { cycles: vec![s.dat & mask], need });
                    } else {
                        self.wr = Some(WrRx::Wait { n: n + 1 });
                    }
                }
                WrRx::Data { mut cycles, need } => {
                    cycles.push(s.dat & mask);
                    if cycles.len() < need {
                        self.wr = Some(WrRx::Data { cycles, need });
                    } else {
                        self.write_done(&cycles, wide);
                    }
                }
            }
        }
        // ---- lazily fetch further read blocks
        if self.rd_active && self.dat_q.len() < 2 {
            self.fetch_block(wide);
        }
        // ---- outputs for the period after this edge
        let mut d = self.drive;
        match self.cmd_q.pop_front() {
            Some(Some(b)) => {
                d.cmd = b;
                d.cmd_oe = true;
            }
            Some(None) | None => {
                d.cmd = true;
                d.cmd_oe = false;
            }
        }
        d.dat_oe = 0;
        loop {
            match self.dat_q.front().copied() {
                Some(Item::V(v, oe)) => {
                    self.dat_q.pop_front();
                    d.dat = (d.dat & !oe & 0xf) | (v & oe);
                    d.dat_oe |= oe & 0xf;
                }
                Some(Item::BusyUntil(u)) if t < u => {
                    d.dat &= !1;
                    d.dat_oe |= 1;
                }
                Some(Item::Until(u)) if t < u => {}
                Some(Item::Until(_) | Item::BusyUntil(_)) => {
                    self.dat_q.pop_front();
                    continue;
                }
                Some(Item::Done) => {
                    self.dat_q.pop_front();
                    self.dev.busy_done();
                    continue;
                }
                Some(Item::Z) => {
                    self.dat_q.pop_front();
                }
                None => {}
            }
            break;
        }
        // a data transfer is in progress (the padding of a response alignment is not data)
        let in_data = self.rd_active || self.wr.is_some() || self.dat_q.iter().any(|i| matches!(i, Item::V(..) | Item::Until(_)));
        if d.dat_oe & 2 == 0
            && let Some(v) = self.dev.dat1(in_data) {
                d.dat_oe |= 2;
                d.dat = (d.dat & !2) | (u8::from(v) << 1);
            }
        self.pend = Some((t + self.cfg.out_dly, d));
    }

    fn fetch_block(&mut self, wide: bool) {
        match self.dev.read_block() {
            Some(b) => {
                let mut c = if self.dev.corrupt_read() { block_cycles_bad_crc(&b, wide) } else { block_cycles(&b, wide) };
                let oe = if wide { 0xf } else { 1 };
                for v in c.drain(..) {
                    self.dat_q.push_back(Item::V(v, oe));
                }
            }
            None => self.rd_active = false,
        }
    }

    fn on_command(&mut self, idx: u8, arg: u32, ok: bool) {
        let r = self.dev.command(idx, arg, ok);
        if r.stop {
            self.rd_active = false;
            self.dat_q.clear();
            self.wr = None;
        }
        let (bits, busy) = match r.rsp {
            Rsp::None => (Vec::new(), 0),
            Rsp::F48 { idx, arg, fixed } => (resp48(idx, arg, fixed), 0),
            Rsp::R1b { idx, arg, busy } => (resp48(idx, arg, false), busy),
            Rsp::R2(v) => (resp136(v), 0),
        };
        let n = self.push_resp(&bits, r.ncr);
        if !bits.is_empty() {
            // align the data queue with the response: idle items for the response
            while self.dat_q.len() < n {
                self.dat_q.push_back(Item::Z);
            }
        }
        if let Rsp::R1b { .. } = r.rsp {
            if busy > 0 {
                self.dat_q.push_back(Item::BusyUntil(self.t + busy));
            }
            self.dat_q.push_back(Item::Done);
        }
        match r.data {
            Data::Read => {
                for _ in 0..r.rd_gap {
                    self.dat_q.push_back(Item::Z);
                }
                if r.rd_delay_ps > 0 {
                    self.dat_q.push_back(Item::Until(self.t + r.rd_delay_ps));
                }
                self.rd_active = true;
                let wide = self.dev.wide();
                self.fetch_block(wide);
            }
            Data::Write => self.wr = Some(WrRx::Wait { n: 0 }),
            Data::None => {}
        }
    }

    fn write_done(&mut self, cycles: &[u8], wide: bool) {
        let len = self.dev.write_len();
        let (data, crc_ok, _se) = decode_block(cycles, wide, len).expect("length");
        let ack = self.dev.write_block(&data, crc_ok);
        let (status, busy) = match ack {
            WrAck::Accepted { busy } => (Some(CRCST_OK), busy),
            WrAck::CrcError => (Some(CRCST_CRC), 0),
            WrAck::WriteError => (Some(CRCST_WR), 0),
            WrAck::Ignored => (None, 0),
        };
        if let Some(st) = status {
            self.dat_q.clear();
            self.dat_q.push_back(Item::Z);
            for b in crc_status_bits(st) {
                self.dat_q.push_back(Item::V(u8::from(b), 1));
            }
            if busy > 0 {
                self.dat_q.push_back(Item::BusyUntil(self.t + busy));
                self.dat_q.push_back(Item::Done);
            }
        }
        if self.dev.write_active() {
            self.wr = Some(WrRx::Wait { n: 0 });
        }
    }
}

// ---------------------------------------------------------------------------------------------------------------------------- host

/// What the host does in one transaction.
#[derive(Clone, Debug)]
pub enum Dd {
    None,
    /// Read `blocks` blocks of `len` bytes.
    Rd { len: usize, blocks: u32 },
    /// Read blocks of `len` bytes in the background after the response: the transaction ends with the response, the blocks are collected until
    /// the host takes them ([`HostEng::bg_take`]); a CMD can be sent while the card streams (SDIO suspend / abort).
    RdBg { len: usize },
    /// Write these blocks (each sent as a data block; `bad_crc`: the CRC16 of the listed block indices is inverted).
    Wr { blocks: Vec<Vec<u8>>, bad_crc: Vec<usize> },
    /// Write `blocks` blocks that are supplied one at a time while the transaction runs ([`HostEng::feed_block`], a PIO write through the Buffer Data
    /// Port): the response is reported at once ([`HostEng::resp_evt`]), the clock keeps running and the next block starts when it has been fed.
    WrPio { blocks: u32 },
}

#[derive(Clone, Debug)]
pub struct Txn {
    pub idx: u8,
    pub arg: u32,
    pub kind: RespKind,
    pub data: Dd,
    /// Idle edges before the command (None: `HostCfg::ncc`).
    pub gap: Option<u32>,
    /// Edges between the response and a written block's start bit (None: `HostCfg::nwr`).
    pub nwr: Option<u32>,
    /// Send the command with a wrong CRC7.
    pub bad_crc7: bool,
    /// Do not wait for the data phase after the response (the host sends its next command instead).
    pub no_data: bool,
}

impl Txn {
    pub fn new(idx: u8, arg: u32, kind: RespKind) -> Txn {
        Txn { idx, arg, kind, data: Dd::None, gap: None, nwr: None, bad_crc7: false, no_data: false }
    }
}

#[derive(Clone, Debug, Default)]
pub struct Done {
    pub idx: u8,
    /// The response frame fields (`arg` is the 32-bit argument field; `r2` the register of an R2).
    pub got_resp: bool,
    pub resp_idx: u8,
    pub arg: u32,
    pub r2: u128,
    pub crc_ok: bool,
    pub blocks: Vec<Vec<u8>>,
    pub blocks_crc_ok: bool,
    pub crc_status: Vec<u8>,
    pub timeout: Option<&'static str>,
}

#[derive(Clone, Debug)]
pub struct HostCfg {
    pub half_ps: Ps,
    pub out_dly: Ps,
    /// Idle edges between a transaction and the next command (the base spec's NCC / NRC are 8).
    pub ncc: u32,
    pub nwr: u32,
    pub wide: bool,
    /// Edges the host waits for read data / busy before it gives up.
    pub rd_timeout: u64,
    pub busy_timeout: u64,
    /// When non-zero the host stops the clock for this many ps at a time while it waits for read data or for a busy period to end (a long
    /// wait costs a few clock edges instead of millions; the card's timers run on simulation time).
    pub ff_ps: Ps,
    /// Edges after the command's end bit within which the response must start (the SD bus: 64, PD 4.7.4 NCR; SDHC 3.00 2.2.23 Auto CMD Timeout Error).
    pub resp_timeout: u32,
}

impl HostCfg {
    pub fn new(half_ps: Ps) -> HostCfg {
        HostCfg { half_ps, out_dly: 3 * NS, ncc: 8, nwr: 2, wide: false, rd_timeout: 5_000_000, busy_timeout: 5_000_000, ff_ps: 0, resp_timeout: 64 }
    }
}

enum Hs {
    Idle { n: u32 },
    Tx { bits: Vec<bool>, pos: usize },
    WaitResp { n: u32 },
    Resp { bits: Vec<bool> },
    /// After an R1b response: busy on DAT0 begins within 2 edges and ends when DAT0 is high.
    RBusy { n: u32, seen: bool },
    RdWait { n: u64 },
    RdCol { cycles: Vec<u8>, need: usize },
    WrGap { n: u32 },
    WrTx { cycles: VecDeque<u8> },
    WrStatus { n: u32, bits: Vec<bool> },
    WrBusy { n: u64, seen: bool },
}

pub struct HostEng {
    pub cfg: HostCfg,
    clk: bool,
    next_edge: Option<Ps>,
    prev_clk: bool,
    prev: Bus,
    cur: Bus,
    drive: Drive,
    pend: Option<(Ps, Drive)>,
    st: Hs,
    cur_txn: Option<Txn>,
    cur_done: Done,
    q: VecDeque<Txn>,
    pub done: VecDeque<Done>,
    stop_for: Option<Ps>,
    resume_at: Option<Ps>,
    pub jump: Ps,
    pub edges: u64,
    blocks_left: u32,
    wr_blocks: VecDeque<(Vec<u8>, bool)>,
    nwr_cur: u32,
    bg: Option<(usize, Option<Vec<u8>>)>,
    bg_blocks: Vec<Vec<u8>>,
    /// DAT1 was low at the last rising edge outside a data block (an SDIO interrupt, or any DAT1 level in 1-bit mode).
    pub dat1_low: bool,
    /// The response of a [`Dd::WrPio`] transaction was received (the transaction itself is still running).
    pub resp_evt: VecDeque<Done>,
    /// Data blocks whose busy period ended (all write transactions).
    pub wr_blocks_done: u64,
    /// Every command frame put on the wire: (index, argument).
    pub sent: Vec<(u8, u32)>,
}

impl HostEng {
    pub fn new(cfg: HostCfg) -> HostEng {
        HostEng {
            cfg,
            clk: false,
            next_edge: None,
            prev_clk: false,
            prev: Bus::default(),
            cur: Bus::default(),
            drive: Drive { cmd: true, cmd_oe: false, dat: 0xf, dat_oe: 0 },
            pend: None,
            st: Hs::Idle { n: 0 },
            cur_txn: None,
            cur_done: Done::default(),
            q: VecDeque::new(),
            done: VecDeque::new(),
            stop_for: None,
            resume_at: None,
            jump: 0,
            edges: 0,
            blocks_left: 0,
            wr_blocks: VecDeque::new(),
            nwr_cur: 2,
            bg: None,
            bg_blocks: Vec::new(),
            dat1_low: false,
            resp_evt: VecDeque::new(),
            wr_blocks_done: 0,
            sent: Vec::new(),
        }
    }

    /// Hand the next block of a [`Dd::WrPio`] transaction to the engine.
    pub fn feed_block(&mut self, b: Vec<u8>) {
        self.wr_blocks.push_back((b, false));
    }

    /// The blocks the background read has collected so far.
    pub fn bg_take(&mut self) -> Vec<Vec<u8>> {
        std::mem::take(&mut self.bg_blocks)
    }

    /// Stop the background read.
    pub fn bg_stop(&mut self) {
        self.bg = None;
    }

    fn bg_edge(&mut self, s: &Bus) {
        let wide = self.cfg.wide;
        let mask: u8 = if wide { 0xf } else { 1 };
        let Some((len, col)) = self.bg.take() else { return };
        match col {
            None => {
                if s.dat & mask == 0 {
                    self.bg = Some((len, Some(vec![s.dat & mask])));
                } else {
                    self.bg = Some((len, None));
                }
            }
            Some(mut c) => {
                c.push(s.dat & mask);
                let need = 1 + if wide { 2 * len } else { 8 * len } + 16 + 1;
                if c.len() < need {
                    self.bg = Some((len, Some(c)));
                } else {
                    let (data, ok, se) = decode_block(&c, wide, len).expect("need");
                    if ok && se {
                        self.bg_blocks.push(data);
                    }
                    self.bg = Some((len, None));
                }
            }
        }
    }

    pub fn submit(&mut self, t: Txn) {
        self.q.push_back(t);
    }

    /// Stop the clock (held low) for `ps` once the engine is idle.
    pub fn stop_clock(&mut self, ps: Ps) {
        self.stop_for = Some(ps);
    }

    pub fn idle(&self) -> bool {
        self.q.is_empty() && self.cur_txn.is_none() && self.stop_for.is_none() && self.resume_at.is_none()
    }

    /// Evaluate at time `t`; returns the clock level and the drive.
    pub fn eval(&mut self, t: Ps, bus: &Bus) -> (bool, Drive) {
        if let Some((at, d)) = self.pend
            && t >= at {
                self.drive = d;
                self.pend = None;
            }
        if let Some(r) = self.resume_at
            && t >= r {
                self.resume_at = None;
                self.jump = 0;
                self.next_edge = Some(r + self.cfg.half_ps);
            }
        let next = *self.next_edge.get_or_insert(t + self.cfg.half_ps);
        if self.resume_at.is_none() && t >= next {
            self.clk = !self.clk;
            self.next_edge = Some(next + self.cfg.half_ps);
            if !self.clk && self.q.is_empty() && self.cur_txn.is_none()
                && let Some(ps) = self.stop_for.take() {
                    // hold the clock low and let the testbench jump over the idle time
                    self.resume_at = Some(t + ps);
                    self.jump = ps.saturating_sub(NS);
                }
            if !self.clk && self.cfg.ff_ps > 0 && self.resume_at.is_none() && self.ff_wait() {
                self.resume_at = Some(t + self.cfg.ff_ps);
                self.jump = self.cfg.ff_ps.saturating_sub(NS);
            }
            if self.clk {
                self.prev = self.cur;
                self.edges += 1;
                self.edge(t);
            }
        }
        self.cur = Bus { clk: self.clk, ..*bus };
        let _ = self.prev_clk;
        self.prev_clk = self.clk;
        (self.clk, self.drive)
    }

    fn ff_wait(&self) -> bool {
        matches!(self.st, Hs::RdWait { n } if n >= 8) || matches!(self.st, Hs::WrBusy { seen: true, .. } | Hs::RBusy { seen: true, .. })
    }

    fn set(&mut self, t: Ps, f: impl FnOnce(&mut Drive)) {
        let mut d = self.pend.map_or(self.drive, |p| p.1);
        f(&mut d);
        self.pend = Some((t + self.cfg.out_dly, d));
    }

    fn finish(&mut self, t: Ps) {
        let mut d = std::mem::take(&mut self.cur_done);
        d.blocks_crc_ok = d.blocks_crc_ok || d.blocks.is_empty();
        self.done.push_back(d);
        self.cur_txn = None;
        self.set(t, |d| {
            d.cmd_oe = false;
            d.dat_oe = 0;
        });
        self.st = Hs::Idle { n: 0 };
    }

    fn edge(&mut self, t: Ps) {
        let s = self.prev;
        let wide = self.cfg.wide;
        let mask: u8 = if wide { 0xf } else { 1 };
        let in_block = matches!(self.st, Hs::RdCol { .. }) || matches!(self.bg, Some((_, Some(_))));
        if !(wide && in_block) {
            self.dat1_low = s.dat & 2 == 0;
        }
        if self.bg.is_some() {
            self.bg_edge(&s);
        }
        match std::mem::replace(&mut self.st, Hs::Idle { n: 0 }) {
            Hs::Idle { n } => {
                let need = self.q.front().map_or(0, |x| x.gap.unwrap_or(self.cfg.ncc));
                if self.q.is_empty() {
                    self.st = Hs::Idle { n: n + 1 };
                } else if n >= need {
                    let x = self.q.pop_front().expect("queue");
                    let mut bits = cmd_bits(x.idx, x.arg);
                    if x.bad_crc7 {
                        bits[40] = !bits[40];
                    }
                    self.cur_done = Done { idx: x.idx, blocks_crc_ok: true, ..Done::default() };
                    self.nwr_cur = x.nwr.unwrap_or(self.cfg.nwr);
                    self.blocks_left = match &x.data {
                        Dd::Rd { blocks, .. } => *blocks,
                        Dd::Wr { blocks, .. } => blocks.len() as u32,
                        Dd::WrPio { blocks } => *blocks,
                        Dd::None | Dd::RdBg { .. } => 0,
                    };
                    if let Dd::Wr { blocks, bad_crc } = &x.data {
                        self.wr_blocks = blocks.iter().enumerate().map(|(i, b)| (b.clone(), bad_crc.contains(&i))).collect();
                    }
                    let b0 = bits[0];
                    self.sent.push((x.idx, x.arg));
                    self.cur_txn = Some(x);
                    self.set(t, |d| {
                        d.cmd = b0;
                        d.cmd_oe = true;
                    });
                    self.st = Hs::Tx { bits, pos: 1 };
                } else {
                    self.st = Hs::Idle { n: n + 1 };
                }
            }
            Hs::Tx { bits, pos } => {
                if pos < 48 {
                    let b = bits[pos];
                    self.set(t, |d| d.cmd = b);
                    self.st = Hs::Tx { bits, pos: pos + 1 };
                } else {
                    // the end bit was sampled at this edge: release CMD
                    self.set(t, |d| d.cmd_oe = false);
                    let kind = self.cur_txn.as_ref().expect("txn").kind;
                    if kind == RespKind::None {
                        self.after_resp(t);
                    } else {
                        self.st = Hs::WaitResp { n: 0 };
                    }
                }
            }
            Hs::WaitResp { n } => {
                let n = n + 1;
                // the start bit sampled at edge n after the command's end bit: later than `resp_timeout` (64) edges is no response (the old order
                // accepted a start bit at edge 65: found by the Auto CMD Timeout at-limit test)
                if n > self.cfg.resp_timeout {
                    self.cur_done.timeout = Some("no response");
                    self.finish(t);
                } else if !s.cmd {
                    self.st = Hs::Resp { bits: vec![false] };
                } else {
                    self.st = Hs::WaitResp { n };
                }
            }
            Hs::Resp { mut bits } => {
                bits.push(s.cmd);
                let kind = self.cur_txn.as_ref().expect("txn").kind;
                if bits.len() < kind.bits() {
                    self.st = Hs::Resp { bits };
                    return;
                }
                self.cur_done.got_resp = true;
                if kind == RespKind::R2 {
                    self.cur_done.r2 = parse136(&bits) | 1;
                    self.cur_done.crc_ok = reg_crc_ok(self.cur_done.r2);
                    self.cur_done.resp_idx = 0x3f;
                } else {
                    let f = parse48(&bits);
                    self.cur_done.arg = f.arg;
                    self.cur_done.resp_idx = f.idx;
                    self.cur_done.crc_ok = if kind.fixed_crc() { f.crc == 0x7f } else { f.crc_ok };
                }
                if kind == RespKind::R1b {
                    self.st = Hs::RBusy { n: 0, seen: false };
                } else {
                    self.after_resp(t);
                }
            }
            Hs::RBusy { n, seen } => {
                let low = s.dat & 1 == 0;
                if low {
                    self.st = Hs::RBusy { n, seen: true };
                } else if seen || n >= 1 {
                    self.after_resp(t);
                } else {
                    self.st = Hs::RBusy { n: n + 1, seen };
                }
            }
            Hs::RdWait { n } => {
                if s.dat & mask == 0 {
                    self.st = Hs::RdCol { cycles: vec![s.dat & mask], need: 0 };
                    if let Some(Dd::Rd { len, .. }) = self.cur_txn.as_ref().map(|x| &x.data) {
                        let need = 1 + if wide { 2 * len } else { 8 * len } + 16 + 1;
                        self.st = Hs::RdCol { cycles: vec![s.dat & mask], need };
                    }
                } else if n > self.cfg.rd_timeout {
                    self.cur_done.timeout = Some("read data timeout");
                    self.finish(t);
                } else {
                    self.st = Hs::RdWait { n: n + 1 };
                }
            }
            Hs::RdCol { mut cycles, need } => {
                cycles.push(s.dat & mask);
                if cycles.len() < need {
                    self.st = Hs::RdCol { cycles, need };
                    return;
                }
                let len = match self.cur_txn.as_ref().map(|x| &x.data) {
                    Some(Dd::Rd { len, .. }) => *len,
                    _ => 0,
                };
                let (data, ok, se) = decode_block(&cycles, wide, len).expect("need");
                self.cur_done.blocks.push(data);
                self.cur_done.blocks_crc_ok &= ok && se;
                self.blocks_left -= 1;
                if self.blocks_left > 0 {
                    self.st = Hs::RdWait { n: 0 };
                } else {
                    self.finish(t);
                }
            }
            Hs::WrGap { n } => {
                // the start bit is driven after edge R + nwr - 1 and sampled at R + nwr
                if n + 2 >= self.nwr_cur && self.wr_blocks.is_empty() {
                    // a PIO write: the block has not been written to the Buffer Data Port yet, the clock keeps running
                    self.st = Hs::WrGap { n };
                } else if n + 2 >= self.nwr_cur {
                    let (blk, bad) = self.wr_blocks.pop_front().expect("block");
                    let mut c: VecDeque<u8> = if bad { block_cycles_bad_crc(&blk, wide) } else { block_cycles(&blk, wide) }.into();
                    let first = c.pop_front().expect("cycles");
                    let oe = mask;
                    self.set(t, |d| {
                        d.dat = (d.dat & !oe) | (first & oe);
                        d.dat_oe = oe;
                    });
                    self.st = Hs::WrTx { cycles: c };
                } else {
                    self.st = Hs::WrGap { n: n + 1 };
                }
            }
            Hs::WrTx { mut cycles } => match cycles.pop_front() {
                Some(c) => {
                    self.set(t, |d| d.dat = (d.dat & !mask) | (c & mask));
                    self.st = Hs::WrTx { cycles };
                }
                None => {
                    // the end bit was sampled at this edge
                    self.set(t, |d| d.dat_oe = 0);
                    self.st = Hs::WrStatus { n: 0, bits: Vec::new() };
                }
            },
            Hs::WrStatus { n, mut bits } => {
                if bits.is_empty() {
                    if s.dat & 1 == 0 {
                        self.st = Hs::WrStatus { n, bits: vec![false] };
                    } else if n >= 8 {
                        self.cur_done.timeout = Some("no CRC status");
                        self.finish(t);
                    } else {
                        self.st = Hs::WrStatus { n: n + 1, bits };
                    }
                } else {
                    bits.push(s.dat & 1 != 0);
                    if bits.len() < 5 {
                        self.st = Hs::WrStatus { n, bits };
                    } else {
                        let st = (u8::from(bits[1]) << 2) | (u8::from(bits[2]) << 1) | u8::from(bits[3]);
                        self.cur_done.crc_status.push(st);
                        self.st = Hs::WrBusy { n: 0, seen: false };
                    }
                }
            }
            Hs::WrBusy { n, seen } => {
                let low = s.dat & 1 == 0;
                if low {
                    if n > self.cfg.busy_timeout {
                        self.cur_done.timeout = Some("busy timeout");
                        self.finish(t);
                    } else {
                        self.st = Hs::WrBusy { n: n + 1, seen: true };
                    }
                } else {
                    self.blocks_left -= 1;
                    self.wr_blocks_done += 1;
                    if self.blocks_left == 0 {
                        self.finish(t);
                    } else {
                        let _ = seen;
                        self.st = Hs::WrGap { n: 0 };
                    }
                }
            }
        }
    }

    /// The response (if any) is over, `t` is the edge that sampled its end bit (or the command's when there is none).
    fn after_resp(&mut self, t: Ps) {
        let x = self.cur_txn.as_ref().expect("txn");
        let no_data = x.no_data;
        if let Dd::RdBg { len } = x.data {
            if self.cur_done.got_resp {
                self.bg = Some((len, None));
            }
            self.finish(t);
            return;
        }
        match &x.data {
            Dd::Rd { .. } if !no_data && self.cur_done.got_resp => self.st = Hs::RdWait { n: 0 },
            Dd::Wr { .. } if !no_data && self.cur_done.got_resp => self.st = Hs::WrGap { n: 0 },
            Dd::WrPio { .. } if !no_data && self.cur_done.got_resp => {
                self.resp_evt.push_back(self.cur_done.clone());
                self.st = Hs::WrGap { n: 0 };
            }
            _ => self.finish(t),
        }
    }
}
