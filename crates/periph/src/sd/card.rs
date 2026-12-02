// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The pin-level SD card: a clocked engine around the logical [`Core`]. Everything happens on rising edges of CLK: the card samples
//! CMD and DAT at an edge and launches the next bit of its response, data or busy signal at the same edge (it appears `tco` later
//! and is sampled by the host at the next edge). Counting follows `docs/ref/sd/README.md`: NCR, NAC and NWR are the number of rising
//! edges strictly between the end bit of the command (or response) and the start bit that answers it.
//!
//! The same pins serve both modes: the card wakes up in SD bus mode and switches to SPI mode when CMD0 ends with DAT3 (CS) low.

use super::model::{Core, Data, Mode, RdBlk, Reply, Rsp, WrAck};
use super::crc::{Crc16, crc16, crc16_wide, frame_crc7};
use super::fault::Fault;
use super::{Bus, Drive};
use crate::Ps;
use std::collections::VecDeque;

use super::cmds::status;
use super::cmds::timing::NID;

/// Timing and delay choices of the card model ("defined here" inside the windows of the manual).
#[derive(Clone, Copy, Debug)]
pub struct CardTiming {
    /// Output delay after the rising edge (tODLY 0 to 14 ns).
    pub tco: Ps,
    /// Clocks between the command end bit and the response start bit (NCR >= 2).
    pub ncr: u32,
    /// Clocks between the end of the response and the first data bit of a read (NAC >= 2).
    pub nac: u32,
    /// SPI mode: filler bytes before the R1 and before a read data token.
    pub spi_ncr: u32,
    pub spi_nac: u32,
    /// SPI mode: filler bytes between the stop tran token and the start of the busy tokens (NBR 0 to 1).
    pub spi_nbr: u32,
    /// Stimulus: start the read data this many clocks after the command end bit (before the response has ended); the NAC boundary.
    pub nac_early: Option<u32>,
    /// Stimulus: data bits still sent after the end bit of a CMD12 that stops a read (2 = the manual's "two clocks").
    pub stop_keep: usize,
}

impl Default for CardTiming {
    fn default() -> CardTiming {
        CardTiming { tco: 3_000, ncr: 4, nac: 4, spi_ncr: 1, spi_nac: 1, spi_nbr: 0, nac_early: None, stop_keep: 2 }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Item {
    /// Lanes released.
    Z,
    /// Drive `val` on the lanes of `oe`.
    D { val: u8, oe: u8 },
}

/// The cycle values of a data block as they appear on the DAT lines: start, payload, CRC16, end. In 4-bit mode (`wide`) a cycle value
/// is the nibble on DAT3..DAT0, otherwise the bit on DAT0.
pub fn block_cycles(data: &[u8], wide: bool) -> Vec<u8> {
    let mut v = Vec::new();
    if wide {
        v.push(0);
        for &b in data {
            v.push(b >> 4);
            v.push(b & 15);
        }
        let c = crc16_wide(data);
        for i in (0..16).rev() {
            v.push((0..4).fold(0u8, |a, l| a | ((((c[l] >> i) & 1) as u8) << l)));
        }
        v.push(0xf);
    } else {
        v.push(0);
        for &b in data {
            for i in (0..8).rev() {
                v.push((b >> i) & 1);
            }
        }
        let c = crc16(data);
        for i in (0..16).rev() {
            v.push(((c >> i) & 1) as u8);
        }
        v.push(1);
    }
    v
}

fn push_bits(out: &mut Vec<bool>, v: u64, n: u32) {
    for i in (0..n).rev() {
        out.push((v >> i) & 1 != 0);
    }
}

/// The bits of a response frame (without the Z / P bits before it).
pub fn resp_bits(rsp: &Rsp, f: Fault) -> Vec<bool> {
    let tx = f == Fault::RespTxBit1;
    let bad = |crc: u8| if f == Fault::RespBadCrc { crc ^ 1 } else { crc };
    let mut out: Vec<bool> = vec![false, tx];
    match *rsp {
        Rsp::R1 { idx, status } | Rsp::R1b { idx, status, .. } => {
            let idx = if f == Fault::RespWrongIndex { idx ^ 1 } else { idx };
            push_bits(&mut out, u64::from(idx), 6);
            push_bits(&mut out, u64::from(status), 32);
            push_bits(&mut out, u64::from(bad(frame_crc7(false, idx, status))), 7);
        }
        Rsp::R6 { rca, bits } => {
            let arg = (u32::from(rca) << 16) | u32::from(bits);
            push_bits(&mut out, 3, 6);
            push_bits(&mut out, u64::from(arg), 32);
            push_bits(&mut out, u64::from(bad(frame_crc7(false, 3, arg))), 7);
        }
        Rsp::R7(arg) => {
            push_bits(&mut out, 8, 6);
            push_bits(&mut out, u64::from(arg), 32);
            push_bits(&mut out, u64::from(bad(frame_crc7(false, 8, arg))), 7);
        }
        Rsp::R3(ocr) => {
            push_bits(&mut out, 0x3f, 6);
            push_bits(&mut out, u64::from(ocr), 32);
            push_bits(&mut out, if f == Fault::R3BadFixed { 0 } else { 0x7f }, 7);
        }
        Rsp::R2(reg) => {
            push_bits(&mut out, 0x3f, 6);
            let reg = if f == Fault::RespBadCrc { reg ^ 2 } else { reg };
            // bits 127:1 of the register, bit 0 is replaced by the end bit
            for i in (1..128).rev() {
                out.push((reg >> i) & 1 != 0);
            }
        }
        _ => {}
    }
    out.push(f != Fault::RespEndBit0);
    out
}

enum SpiRx {
    Idle,
    Cmd(Vec<u8>),
    WrToken,
    WrData { buf: Vec<u8>, need: usize },
}

enum WrRx {
    /// Waiting for a start bit on DAT0.
    Wait,
    /// Collecting cycle samples of a block.
    Data { cycles: Vec<u8>, need: usize },
}

pub struct Card {
    pub core: Core,
    pub timing: CardTiming,
    pub fault: Fault,
    fired: bool,
    prev_clk: Option<bool>,
    cmd_n: u32,
    cmd_acc: u64,
    cmd_q: VecDeque<Option<bool>>,
    dat_q: VecDeque<Item>,
    busy_pending: Option<u32>,
    busy_left: u32,
    cur: Drive,
    pend: Option<(Ps, Drive)>,
    rd_active: bool,
    rd_gap: u32,
    rd_early: bool,
    wr: Option<WrRx>,
    spi_rx: SpiRx,
    spi_sh: u8,
    spi_n: u32,
    prev_cs_low: bool,
    glitch: bool,
    polls_r3: u32,
    spi_pending_nac: u32,
    /// The card drove DAT0 in the previous clock (what the host sees now is partly its own signal).
    drove_dat0: bool,
    /// ... and CMD.
    drove_cmd: bool,
    pub edges: u64,
    /// Commands as received (index, argument, CRC good), for tests.
    pub log: Vec<(u8, u32, bool)>,
}

impl Card {
    pub fn new(core: Core, timing: CardTiming) -> Card {
        Card {
            core,
            timing,
            fault: Fault::None,
            fired: false,
            prev_clk: None,
            cmd_n: 0,
            cmd_acc: 0,
            cmd_q: VecDeque::new(),
            dat_q: VecDeque::new(),
            busy_pending: None,
            busy_left: 0,
            cur: Drive::default(),
            pend: None,
            rd_active: false,
            rd_gap: 0,
            rd_early: false,
            wr: None,
            spi_rx: SpiRx::Idle,
            spi_sh: 0,
            spi_n: 0,
            prev_cs_low: false,
            glitch: false,
            polls_r3: 0,
            spi_pending_nac: 0,
            drove_dat0: false,
            drove_cmd: false,
            edges: 0,
            log: Vec::new(),
        }
    }

    pub fn set_fault(&mut self, f: Fault) {
        self.fault = f;
        self.fired = false;
        if f == Fault::SlowOut {
            self.timing.tco = 20_000;
        }
    }

    /// Does fault `f` fire now? A persistent fault is always in force, any other fires once.
    fn hit(&mut self, f: Fault) -> bool {
        if self.fault != f {
            return false;
        }
        if f.persistent() {
            return true;
        }
        if self.fired {
            return false;
        }
        self.fired = true;
        true
    }

    /// The earliest time at which the card wants an evaluation without an input change (a pending output change).
    pub fn wake(&self) -> Option<Ps> {
        self.pend.map(|p| p.0)
    }

    /// Evaluate at time `t` with the resolved bus: acts on a rising CLK edge when it sees it, applies a due output change.
    pub fn eval(&mut self, t: Ps, bus: &Bus) -> Drive {
        let rising = self.prev_clk == Some(false) && bus.clk;
        self.prev_clk = Some(bus.clk);
        if let Some((due, d)) = self.pend
            && t >= due
        {
            self.cur = d;
            self.pend = None;
        }
        if rising {
            let d = self.edge(bus);
            if d != self.cur {
                // a change due after an earlier pending one replaces it only when this edge is the later one (always)
                if self.timing.tco == 0 {
                    self.cur = d;
                    self.pend = None;
                } else {
                    if let Some((_, p)) = self.pend {
                        self.cur = p;
                    }
                    self.pend = Some((t + self.timing.tco, d));
                }
            } else {
                self.pend = None;
            }
        }
        self.cur
    }

    fn edge(&mut self, bus: &Bus) -> Drive {
        self.edges += 1;
        let cs_low = bus.dat & 8 == 0;
        match self.core.mode {
            Mode::Sd => self.edge_sd(bus, cs_low),
            Mode::Spi => self.edge_spi(bus, cs_low),
        }
        self.pop_outputs(cs_low)
    }

    // ------------------------------------------------------------------------------------------------------------- SD bus mode

    fn edge_sd(&mut self, bus: &Bus, cs_low: bool) {
        // command reception (not while the card itself is sending a response)
        if self.cmd_q.is_empty() && !self.drove_cmd {
            if self.cmd_n == 0 {
                if !bus.cmd {
                    self.cmd_acc = 0;
                    self.cmd_n = 1;
                }
            } else {
                self.cmd_acc = (self.cmd_acc << 1) | u64::from(bus.cmd);
                self.cmd_n += 1;
                if self.cmd_n == 11 && self.hit(Fault::CmdGlitch) {
                    self.glitch = true;
                }
                if self.cmd_n == 48 {
                    let acc = self.cmd_acc;
                    self.cmd_n = 0;
                    self.frame_sd(acc, cs_low);
                }
            }
        }
        self.write_rx(bus);
        self.read_gen();
    }

    fn frame_sd(&mut self, acc: u64, cs_low: bool) {
        // bits: 47 start(0) 46 T 45..40 idx 39..8 arg 7..1 crc 0 end (acc holds bits after the start bit at 46..0)
        let tx = (acc >> 46) & 1 != 0;
        let idx = ((acc >> 40) & 0x3f) as u8;
        let arg = (acc >> 8) as u32;
        let crc = ((acc >> 1) & 0x7f) as u8;
        let end = acc & 1 != 0;
        if !tx || !end {
            return;
        }
        let mut crc_ok = frame_crc7(true, idx, arg) == crc;
        self.log.push((idx, arg, crc_ok));
        if !crc_ok && self.hit(Fault::RespOnBadCrc) {
            crc_ok = true;
        }
        // stopping a transfer
        if idx == 12 && self.core.mode == Mode::Sd {
            match self.core.st {
                super::cmds::State::Data => {
                    if self.fault != Fault::IgnoreStop {
                        self.dat_q.truncate(self.timing.stop_keep);
                    }
                    self.rd_active = false;
                    self.rd_early = false;
                }
                super::cmds::State::Rcv => {
                    self.wr = None;
                    self.dat_q.clear();
                    self.busy_pending = None;
                    self.busy_left = 0;
                    self.core.busy = false;
                }
                _ => {}
            }
        }
        if idx == 0 {
            self.rd_active = false;
            self.wr = None;
            self.dat_q.clear();
            self.busy_pending = None;
            self.busy_left = 0;
        }
        let ill_before = self.core.status & status::ILLEGAL_COMMAND;
        let mut reply = self.core.command(idx, arg, crc_ok, cs_low);
        if self.core.mode == Mode::Spi {
            self.enter_spi(reply);
            return;
        }
        if reply.rsp == Rsp::None && self.core.status & status::ILLEGAL_COMMAND != 0 && ill_before == 0 && self.hit(Fault::AcceptIllegal) {
            self.core.status &= !status::ILLEGAL_COMMAND;
            reply.rsp = Rsp::R1 { idx, status: u32::from(self.core.st.code()) << 9 | status::READY_FOR_DATA | status::ILLEGAL_COMMAND };
        }
        if idx == 0 && reply.rsp == Rsp::None && self.hit(Fault::RespToCmd0) {
            reply.rsp = Rsp::R1 { idx: 0, status: u32::from(self.core.st.code()) << 9 | status::READY_FOR_DATA };
        }
        if matches!(reply.rsp, Rsp::R1 { .. }) && self.core.st == super::cmds::State::Tran && idx == 13 && self.hit(Fault::DropResp) {
            reply.rsp = Rsp::None;
        }
        self.apply_status_faults(&mut reply);
        self.send_reply(reply);
    }

    fn apply_status_faults(&mut self, reply: &mut Reply) {
        match &mut reply.rsp {
            Rsp::R1 { status, .. } | Rsp::R1b { status, .. } => {
                if *status & status::COM_CRC_ERROR != 0 && self.hit(Fault::CrcErrBitMissing) {
                    *status &= !status::COM_CRC_ERROR;
                }
                if *status & status::ILLEGAL_COMMAND != 0 && self.hit(Fault::IllegalBitMissing) {
                    *status &= !status::ILLEGAL_COMMAND;
                }
                // the first response that carries APP_CMD loses it (the response to CMD55 or to the ACMD)
                if *status & status::APP_CMD != 0 && self.hit(Fault::AppBitClear) {
                    *status &= !status::APP_CMD;
                }
                if self.fault == Fault::WrongStateField && !self.fired && self.core.st == super::cmds::State::Tran {
                    self.fired = true;
                    *status ^= 1 << 9;
                }
            }
            Rsp::R6 { rca, .. } => {
                if self.hit(Fault::RcaZero) {
                    *rca = 0;
                    self.core.rca = 0;
                }
            }
            Rsp::R3(o) => {
                self.polls_r3 += 1;
                if self.fault == Fault::OcrDrift && self.polls_r3 == 2 {
                    *o ^= 1 << 17;
                }
            }
            _ => {}
        }
    }

    fn send_reply(&mut self, reply: Reply) {
        let bits = resp_bits(&reply.rsp, self.fault);
        if matches!(reply.rsp, Rsp::None) {
            return;
        }
        let ncr = if self.fault == Fault::NcrLong {
            65
        } else if reply.ident && self.fault != Fault::IdentNcr {
            NID
        } else {
            self.timing.ncr
        };
        for _ in 0..ncr.min(2) {
            self.cmd_q.push_back(None);
        }
        for _ in 2..ncr {
            self.cmd_q.push_back(Some(true));
        }
        for b in bits {
            self.cmd_q.push_back(Some(b));
        }
        if let Rsp::R1b { busy, .. } = reply.rsp
            && busy > 0
        {
            self.busy_pending = Some(if self.hit(Fault::BusyForever) { u32::MAX / 2 } else { busy });
        }
        match reply.data {
            Data::Read => {
                self.rd_active = true;
                if self.fault == Fault::NacShort {
                    self.rd_early = true;
                    self.rd_gap = 1;
                } else if let Some(g) = self.timing.nac_early {
                    self.rd_early = true;
                    self.rd_gap = g;
                } else {
                    self.rd_early = false;
                    self.rd_gap = self.timing.nac;
                }
            }
            Data::Write => self.wr = Some(WrRx::Wait),
            Data::None => {}
        }
    }

    /// Generate the next read block when the previous one is out and the gap is over.
    fn read_gen(&mut self) {
        if !self.rd_active {
            return;
        }
        if !self.rd_early && !self.cmd_q.is_empty() {
            return;
        }
        // the NAC gap before a block is counted from the end of the previous block (SD-PM Figure 4-17), i.e. only once its bits are all out
        if !self.dat_q.is_empty() {
            return;
        }
        if self.rd_gap > 0 {
            self.rd_gap -= 1;
            return;
        }
        match self.core.read_next() {
            RdBlk::Block { data, last } => {
                if self.hit(Fault::ReadNoData) {
                    self.rd_active = false;
                    return;
                }
                let wide = self.core.bus4;
                let mut cyc = block_cycles(&data, wide);
                let n = cyc.len();
                if wide && self.hit(Fault::CardDatStartSkew) {
                    cyc[0] = 0xe;
                }
                if self.hit(Fault::CardDatEndBit0) {
                    cyc[n - 1] = if wide { 0xe } else { 0 };
                }
                if self.hit(Fault::CardDatBadCrc) {
                    cyc[n - 5] ^= 1;
                }
                let oe = if wide { 0xf } else { 1 };
                if !wide && self.hit(Fault::CardDat1Drive) {
                    self.dat_q.push_back(Item::D { val: 0xf, oe: 0xe });
                }
                for c in cyc {
                    self.dat_q.push_back(Item::D { val: c, oe });
                }
                if last {
                    self.rd_active = false;
                } else {
                    self.rd_gap = self.timing.nac;
                }
                self.rd_early = false;
            }
            RdBlk::Err(_) => {
                self.rd_active = false;
            }
        }
    }

    fn write_rx(&mut self, bus: &Bus) {
        let Some(w) = self.wr.take() else {
            return;
        };
        let busy = !self.dat_q.is_empty() || self.busy_left > 0 || self.busy_pending.is_some() || !self.cmd_q.is_empty() || self.drove_dat0;
        let wide = self.core.bus4;
        match w {
            WrRx::Wait => {
                if !busy && bus.dat & 1 == 0 {
                    let len = self.core.write_len();
                    let need = if wide { len * 2 + 16 + 1 } else { len * 8 + 16 + 1 };
                    self.wr = Some(WrRx::Data { cycles: Vec::new(), need });
                } else {
                    self.wr = Some(WrRx::Wait);
                }
            }
            WrRx::Data { mut cycles, need } => {
                cycles.push(if wide { bus.dat & 0xf } else { bus.dat & 1 });
                if cycles.len() < need {
                    self.wr = Some(WrRx::Data { cycles, need });
                    return;
                }
                let len = self.core.write_len();
                let n_data = if wide { len * 2 } else { len * 8 };
                let mut data = vec![0u8; len];
                let mut lane_crc = [Crc16::default(); 4];
                let mut got = [0u16; 4];
                if wide {
                    for (i, &c) in cycles[..n_data].iter().enumerate() {
                        data[i / 2] |= if i % 2 == 0 { c << 4 } else { c };
                        for (l, lc) in lane_crc.iter_mut().enumerate() {
                            lc.bit((c >> l) & 1 != 0);
                        }
                    }
                    for &c in &cycles[n_data..n_data + 16] {
                        for (l, g) in got.iter_mut().enumerate() {
                            *g = (*g << 1) | u16::from((c >> l) & 1);
                        }
                    }
                } else {
                    for (i, &c) in cycles[..n_data].iter().enumerate() {
                        data[i / 8] |= c << (7 - i % 8);
                        lane_crc[0].bit(c != 0);
                    }
                    for &c in &cycles[n_data..n_data + 16] {
                        got[0] = (got[0] << 1) | u16::from(c);
                    }
                }
                let lanes = if wide { 4 } else { 1 };
                let end_ok = cycles[need - 1] == if wide { 0xf } else { 1 };
                let crc_good = end_ok && (0..lanes).all(|l| lane_crc[l].0 == got[l]);
                let ack = self.core.write_block(&data, crc_good);
                self.crc_status(ack);
                if self.core.write_active() {
                    self.wr = Some(WrRx::Wait);
                }
            }
        }
    }

    /// The CRC status token on DAT0 (two clocks after the end bit) and the busy signal behind it.
    fn crc_status(&mut self, ack: WrAck) {
        let (bits, busy): ([bool; 3], u32) = match ack {
            WrAck::Accepted { busy } => ([false, true, false], busy),
            WrAck::CrcError => ([true, false, true], 0),
            WrAck::WriteError => ([true, false, true], 0),
            WrAck::Ignored => return,
        };
        let bits = if self.hit(Fault::CrcStatusWrong) && ack == (WrAck::Accepted { busy }) { [true, false, true] } else { bits };
        self.dat_q.push_back(Item::Z);
        self.dat_q.push_back(Item::Z);
        if self.hit(Fault::CrcStatusLate) {
            self.dat_q.push_back(Item::Z);
        }
        self.dat_q.push_back(Item::D { val: 0, oe: 1 });
        for b in bits {
            self.dat_q.push_back(Item::D { val: u8::from(b), oe: 1 });
        }
        self.dat_q.push_back(Item::D { val: 1, oe: 1 });
        if busy > 0 {
            self.busy_pending = Some(if self.hit(Fault::BusyForever) { u32::MAX / 2 } else { busy });
        }
    }

    fn pop_outputs(&mut self, cs_low: bool) -> Drive {
        let mut d = Drive::default();
        let spi = self.core.mode == Mode::Spi;
        // the busy signal starts in the clock after the response and the data frames are out
        if self.busy_left == 0 && self.cmd_q.is_empty() && self.dat_q.is_empty() && !(spi && !cs_low)
            && let Some(b) = self.busy_pending.take() {
                self.busy_left = b;
            }
        if let Some(Some(v)) = self.cmd_q.pop_front() {
            d.cmd = v;
            d.cmd_oe = true;
        }
        if self.glitch {
            self.glitch = false;
            d.cmd = true;
            d.cmd_oe = true;
        }
        // busy counting runs regardless of the host's chip select
        let busy_now = self.busy_left > 0;
        if busy_now {
            self.busy_left -= 1;
            if self.busy_left == 0 {
                self.core.prog_done();
            }
        }
        let item = if spi && !cs_low { None } else { self.dat_q.pop_front() };
        match item {
            Some(Item::D { val, oe }) => {
                d.dat = val;
                d.dat_oe = oe;
            }
            Some(Item::Z) => {}
            None => {
                if busy_now && (!spi || cs_low) {
                    d.dat = 0;
                    d.dat_oe = 1;
                } else if spi && cs_low {
                    d.dat = 1;
                    d.dat_oe = 1;
                }
            }
        }
        self.drove_dat0 = d.dat_oe & 1 != 0;
        self.drove_cmd = d.cmd_oe;
        d
    }

    // ------------------------------------------------------------------------------------------------------------- SPI mode

    fn enter_spi(&mut self, reply: Reply) {
        self.spi_rx = SpiRx::Idle;
        self.spi_sh = 0;
        self.spi_n = 0;
        self.prev_cs_low = true;
        self.cmd_q.clear();
        self.spi_reply(reply, 0);
    }

    fn push_byte(&mut self, b: u8) {
        for i in (0..8).rev() {
            self.dat_q.push_back(Item::D { val: (b >> i) & 1, oe: 1 });
        }
    }

    fn spi_reply(&mut self, reply: Reply, idx: u8) {
        if reply.rsp == Rsp::None {
            return;
        }
        if idx == 0 && self.hit(Fault::SpiNoEntry) {
            return;
        }
        let fill = if self.fault == Fault::SpiNcrLong && self.log.len() > 8 && !self.fired { 9 } else { self.timing.spi_ncr };
        if fill == 9 {
            self.fired = true;
        }
        for _ in 0..fill {
            self.push_byte(0xff);
        }
        let r1_fix = |b: u8, me: &mut Card| -> u8 {
            let mut b = b;
            if me.hit(Fault::SpiR1Msb1) {
                b |= 0x80;
            }
            if idx == 0 && me.hit(Fault::SpiIdleBitWrong) {
                b &= !1;
            }
            if b & 4 != 0 && me.hit(Fault::SpiNoIllegalFlag) {
                b &= !4;
            }
            b
        };
        match reply.rsp {
            Rsp::S1(r) => {
                let r = r1_fix(r, self);
                self.push_byte(r);
            }
            Rsp::S1b(r, busy) => {
                let r = r1_fix(r, self);
                self.push_byte(r);
                if busy > 0 {
                    self.busy_pending = Some(if self.hit(Fault::SpiBusyForever) { u32::MAX / 2 } else { busy });
                }
            }
            Rsp::S2(r, b2) => {
                let r = r1_fix(r, self);
                self.push_byte(r);
                self.push_byte(b2);
            }
            Rsp::S3(r, ocr) | Rsp::S7(r, ocr) => {
                let r = r1_fix(r, self);
                self.push_byte(r);
                let ocr = if self.hit(Fault::SpiOcrReadyWrong) { ocr ^ 0x8000_0000 } else { ocr };
                for b in ocr.to_be_bytes() {
                    self.push_byte(b);
                }
            }
            _ => {}
        }
        match reply.data {
            Data::Read => {
                self.rd_active = true;
                self.rd_early = false;
                self.rd_gap = 0;
                self.spi_pending_nac = self.timing.spi_nac;
            }
            Data::Write => self.spi_rx = SpiRx::WrToken,
            Data::None => {}
        }
    }

    fn edge_spi(&mut self, bus: &Bus, cs_low: bool) {
        if !cs_low {
            if self.prev_cs_low {
                self.spi_rx = SpiRx::Idle;
                self.spi_n = 0;
                if self.rd_active || !self.dat_q.is_empty() {
                    self.rd_active = false;
                    self.dat_q.clear();
                }
            }
            self.prev_cs_low = false;
            return;
        }
        if !self.prev_cs_low {
            self.spi_n = 0;
            self.spi_sh = 0;
        }
        self.prev_cs_low = true;
        self.spi_sh = (self.spi_sh << 1) | u8::from(bus.cmd);
        self.spi_n += 1;
        if self.spi_n == 8 {
            self.spi_n = 0;
            let b = self.spi_sh;
            self.spi_byte(b);
        }
        self.spi_read_gen();
    }

    fn spi_byte(&mut self, b: u8) {
        match std::mem::replace(&mut self.spi_rx, SpiRx::Idle) {
            SpiRx::Idle => {
                if b & 0xc0 == 0x40 {
                    self.spi_rx = SpiRx::Cmd(vec![b]);
                }
            }
            SpiRx::Cmd(mut v) => {
                v.push(b);
                if v.len() < 6 {
                    self.spi_rx = SpiRx::Cmd(v);
                    return;
                }
                let idx = v[0] & 0x3f;
                let arg = u32::from_be_bytes([v[1], v[2], v[3], v[4]]);
                let mut crc_ok = frame_crc7(true, idx, arg) == v[5] >> 1;
                self.log.push((idx, arg, crc_ok));
                if !crc_ok && self.core.crc_on && self.hit(Fault::SpiExecBadCrc) {
                    crc_ok = true;
                }
                if idx == 12 {
                    self.rd_active = false;
                    self.dat_q.clear();
                }
                // a card that is busy rejects every command (SD-PM 5.1.9.1) and holds DO low
                if self.core.busy {
                    return;
                }
                let reply = self.core.command(idx, arg, crc_ok, true);
                self.spi_reply(reply, idx);
            }
            SpiRx::WrToken => {
                let multi = self.core.write_multi();
                match b {
                    0xfe if !multi => {
                        let need = self.core.write_len() + 2;
                        self.spi_rx = SpiRx::WrData { buf: Vec::new(), need };
                    }
                    0xfc if multi => {
                        let need = self.core.write_len() + 2;
                        self.spi_rx = SpiRx::WrData { buf: Vec::new(), need };
                    }
                    0xfd if multi => {
                        let busy = self.core.spi_stop_tran();
                        let stuff = if self.hit(Fault::SpiNbrLate) { 2 } else { self.timing.spi_nbr };
                        for _ in 0..stuff {
                            self.push_byte(0xff);
                        }
                        self.busy_pending = Some(if self.hit(Fault::SpiBusyForever) { u32::MAX / 2 } else { busy });
                    }
                    _ => self.spi_rx = SpiRx::WrToken,
                }
            }
            SpiRx::WrData { mut buf, need } => {
                buf.push(b);
                if buf.len() < need {
                    self.spi_rx = SpiRx::WrData { buf, need };
                    return;
                }
                let len = need - 2;
                let crc_rx = u16::from_be_bytes([buf[len], buf[len + 1]]);
                let crc_good = !self.core.crc_on || crc16(&buf[..len]) == crc_rx;
                let ack = self.core.write_block(&buf[..len], crc_good);
                let (tok, busy) = match ack {
                    WrAck::Accepted { busy } => (0x05u8, busy),
                    WrAck::CrcError => (0x0b, 0),
                    WrAck::WriteError | WrAck::Ignored => (0x0d, 0),
                };
                let tok = if self.hit(Fault::SpiRespBadFormat) {
                    tok | 0x10
                } else if ack == (WrAck::Accepted { busy }) && self.hit(Fault::SpiRespWrongValue) {
                    0x0b
                } else {
                    tok
                };
                self.push_byte(tok);
                if busy > 0 {
                    self.busy_pending = Some(if self.hit(Fault::SpiBusyForever) { u32::MAX / 2 } else { busy });
                }
                if self.core.write_active() {
                    self.spi_rx = SpiRx::WrToken;
                }
            }
        }
    }

    fn spi_read_gen(&mut self) {
        if !self.rd_active || !self.dat_q.is_empty() {
            return;
        }
        if self.spi_pending_nac > 0 {
            self.spi_pending_nac -= 1;
            self.push_byte(0xff);
            return;
        }
        match self.core.read_next() {
            RdBlk::Block { data, last } => {
                if self.hit(Fault::SpiReadNoToken) {
                    self.rd_active = false;
                    return;
                }
                let tok = if self.hit(Fault::SpiBadToken) { 0xfa } else { 0xfe };
                self.push_byte(tok);
                for &b in &data {
                    self.push_byte(b);
                }
                let mut c = crc16(&data);
                if self.hit(Fault::SpiReadBadCrc) {
                    c ^= 1;
                }
                self.push_byte((c >> 8) as u8);
                self.push_byte(c as u8);
                if last {
                    self.rd_active = false;
                } else {
                    self.spi_pending_nac = self.timing.spi_nac;
                }
            }
            RdBlk::Err(s) => {
                self.rd_active = false;
                let tok = if s & status::OUT_OF_RANGE != 0 { 0x08 } else { 0x01 };
                self.push_byte(tok);
            }
        }
    }
}
