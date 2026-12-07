// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! SDIO in SPI mode (SDIO Simplified Specification 3.00 + Physical Layer 9.10 chapter 7): the byte level card ([`SpiSdioCard`], the I/O functions are the
//! [`crate::sdio::SdioDev`] of the SD bus mode behind the SPI command / response / token layer), the rule checker ([`SpiChecker`], `SDX-I1 .. SDX-I10`), the
//! host program ([`SpiProg`]) and a byte-stepped bench ([`SpiBench`]).
//!
//! **Defined here** (the Simplified texts do not carry it): the SPI timing diagrams (PD 7.5, "removed in the Simplified Specification") and with them NCR in
//! bytes: 8 as `periph::sd` (SDP-R2, SD-PM Table 5-5); the byte time of the bench (one byte = 8 clocks of 25 MHz); the start token of a CMD53 block write
//! (FEh for a single block / byte mode, FCh for a multi block write, the count of CMD53 ends the transfer: no Stop Tran token, PD 7.3.3.2 uses FDh to stop
//! a CMD25 style write); the card answers commands only in the bench's SPI mode (the SD mode and the mode selection by CS are modelled by CMD0 with CS low
//! only: the SD bus card is `sdio.rs`). **Not included in the Simplified Specification**: the SDIO chapters on suspend / resume and read wait (they "do not apply
//! to SPI", SDIO 6.4 / 6.5) and Appendix D; the I/O abort of an SPI write ("does not work for SPI write operations", 6.9 ASx) is not modelled.
//!
//! Pins of the SPI bus (as `periph::sd`): SCLK, DI (host to card), DO (card to host), CS (active low) and pin 8 (the interrupt line) of the SDIO card.

use crate::fault::IFault;
use crate::rules::Rule;
use crate::sdio::{SdioCfg, SdioDev};
use crate::eng::{Data, Dev, Reply, Rsp, WrAck};
use crate::uhs2::crc16;
use periph::sd::crc::crc7;
use periph::{Ps, Violation};
use std::collections::VecDeque;

/// One byte time of the bench: 8 clocks of a 25 MHz SCLK (defined here).
pub const BYTE_PS: Ps = 320_000;
/// NCR in bytes (defined here: SD-PM Table 5-5 as `periph::sd`).
pub const NCR_MAX: u32 = 8;
pub const MS_PS: Ps = 1_000_000_000;

/// The six bytes of a command: 01 + index, argument, CRC7 + end bit.
pub fn cmd_bytes(idx: u8, arg: u32, bad_crc: bool) -> [u8; 6] {
    let mut b = [0x40 | (idx & 0x3f), 0, 0, 0, 0, 0];
    b[1..5].copy_from_slice(&arg.to_be_bytes());
    let c = crc7(&b[..5]);
    b[5] = (if bad_crc { c ^ 0x10 } else { c }) << 1 | 1;
    b
}

/// The SPI R1 byte of an SD R5 flag byte (the SD mode flags of the SDIO card -> Figure 5-3 modified R1): illegal command, com CRC error, function number
/// error, parameter error (OUT_OF_RANGE and ERROR).
fn r1_of_flags(flags: u8, idle: bool) -> u8 {
    u8::from(idle) | (flags >> 6 & 1) << 2 | (flags >> 7 & 1) << 3 | (flags >> 1 & 1) << 4 | ((flags & 1) | (flags >> 3 & 1)) << 6
}

struct Wr {
    bs: usize,
    left: u32,
    tok: bool,
    buf: Vec<u8>,
}

pub struct SpiSdioCard {
    pub dev: SdioDev,
    fault: IFault,
    fired: bool,
    spi: bool,
    crc_on: bool,
    idle: bool,
    cmd: Vec<u8>,
    tx: VecDeque<u8>,
    wr: Option<Wr>,
    ecsi: bool,
    ncr: u32,
}

impl SpiSdioCard {
    pub fn new(fault: IFault, ncr: u32) -> SpiSdioCard {
        SpiSdioCard {
            dev: SdioDev::new(SdioCfg { nfunc: 2, init_polls: 3, ..SdioCfg::default() }),
            fault,
            fired: false,
            spi: false,
            crc_on: false,
            idle: true,
            cmd: Vec::new(),
            tx: VecDeque::new(),
            wr: None,
            ecsi: false,
            ncr,
        }
    }

    fn hit(&mut self, f: IFault) -> bool {
        self.fault == f && !std::mem::replace(&mut self.fired, true)
    }

    fn respond(&mut self, bytes: &[u8]) {
        let ncr = if self.hit(IFault::NcrLong) { NCR_MAX + 1 } else { self.ncr };
        self.tx.extend(std::iter::repeat_n(0xffu8, ncr as usize));
        self.tx.extend(bytes.iter().copied());
    }

    /// One byte slot: `mosi` is what the host sends while the card sends the returned byte (DO). CS high: DO is released (reads 1s).
    pub fn byte(&mut self, t: Ps, cs_low: bool, mosi: u8) -> u8 {
        let out = self.begin_byte(t, cs_low);
        self.end_byte(cs_low, mosi);
        out
    }

    /// The first half of a byte slot: the byte the card sends during it (it does not depend on the host's byte of the same slot). CS high: the card is
    /// deselected (it forgets a partial command and block) and DO is released. The bit level engine ([`crate::spi_bit`]) calls this when the slot starts.
    pub fn begin_byte(&mut self, t: Ps, cs_low: bool) -> u8 {
        self.dev.tick(t);
        if !cs_low {
            self.cmd.clear();
            self.tx.clear();
            self.wr = None;
            return 0xff;
        }
        self.tx.pop_front().unwrap_or(0xff)
    }

    /// The second half of a byte slot: the card has seen the host's byte `mosi` (CS low only).
    pub fn end_byte(&mut self, cs_low: bool, mosi: u8) {
        if !cs_low {
            return;
        }
        if self.wr.is_some() {
            self.wr_byte(mosi);
        } else if self.cmd.is_empty() {
            if mosi & 0xc0 == 0x40 {
                self.cmd.push(mosi);
            }
        } else {
            self.cmd.push(mosi);
            if self.cmd.len() == 6 {
                let c = std::mem::take(&mut self.cmd);
                self.exec(&c);
            }
        }
    }

    /// The level of the interrupt pin (pin 8): low while an enabled interrupt is pending and the card is selected, or not selected but both SCSI and ECSI are set
    /// (SDIO 8.1.1, CCCR 07h).
    pub fn irq_high(&mut self, cs_low: bool) -> bool {
        let asserted = self.dev.irq_level();
        let allowed = cs_low || self.ecsi || self.fault == IFault::IrqNoCs;
        !(asserted && allowed)
    }

    fn exec(&mut self, c: &[u8]) {
        let idx = c[0] & 0x3f;
        let arg = u32::from_be_bytes([c[1], c[2], c[3], c[4]]);
        let crc_ok = c[5] >> 1 == crc7(&c[..5]) && c[5] & 1 == 1;
        if !self.spi && idx != 0 {
            return;
        }
        let must = self.crc_on || idx == 0 || idx == 8;
        if must && !crc_ok && !(self.crc_on && self.fault == IFault::CrcIgnored) {
            self.respond(&[0x08 | u8::from(self.idle)]);
            return;
        }
        match idx {
            0 => {
                self.spi = true;
                self.idle = true;
                self.crc_on = false;
                self.ecsi = false;
                self.dev.command(0, 0, true);
                let r1 = if self.fault == IFault::NoIdle { 0x00 } else { 0x01 };
                self.respond(&[r1]);
            }
            5 => {
                let r = self.dev.command(5, arg, true);
                if let Rsp::F48 { arg: mut a, .. } = r.rsp {
                    if self.fault == IFault::R4Stuff {
                        a |= 1 << 25;
                    }
                    if a >> 31 != 0 {
                        self.idle = false;
                    }
                    let mut v = vec![u8::from(self.idle)];
                    v.extend_from_slice(&a.to_be_bytes());
                    self.respond(&v);
                } else {
                    self.respond(&[0x04 | u8::from(self.idle)]);
                }
            }
            52 | 53 => self.io_rw(idx, arg),
            59 => {
                self.crc_on = arg & 1 != 0;
                let rfu = if self.hit(IFault::R1Rfu) { 0x20 } else { 0 };
                self.respond(&[u8::from(self.idle) | rfu]);
            }
            9 if self.fault == IFault::NoIllegal => self.respond(&[u8::from(self.idle)]),
            // every other command of the memory command set: not supported by an I/O only card (SDIO 4.10.2 - 4.10.8, Table C-2)
            _ => self.respond(&[0x04 | u8::from(self.idle)]),
        }
    }

    fn io_rw(&mut self, idx: u8, arg: u32) {
        let (write, f, addr, data) = (arg >> 31 != 0, (arg >> 28 & 7) as u8, arg >> 9 & 0x1ffff, arg as u8);
        let mut a = arg;
        let scsi_reg = idx == 52 && f == 0 && addr == 0x07;
        if scsi_reg && write {
            // CCCR 07h: SCSI (bit 6) is read only, ECSI (bit 5) is R/W when SCSI is set (SDIO 6.9)
            self.ecsi = data & 0x20 != 0;
            a = (arg & !0xff) | u32::from(data & !0x60);
        }
        let rep = self.dev.command(idx, a, true);
        let Rsp::F48 { arg: ra, .. } = rep.rsp else {
            self.respond(&[0x04 | u8::from(self.idle)]);
            return;
        };
        let mut flags = (ra >> 8) as u8;
        if self.fault == IFault::NoFnError {
            flags &= !0x02;
        }
        let r1 = r1_of_flags(flags, self.idle);
        let mut d = ra as u8;
        if scsi_reg && write && arg >> 27 & 1 == 0 {
            d = data;
        }
        if scsi_reg && !write {
            d = (d & !0x60) | 0x40 | u8::from(self.ecsi) << 5;
        }
        if idx == 53 {
            d = if self.fault == IFault::R5Data { 0x5a } else { 0x00 };
        }
        self.respond(&[r1, d]);
        if r1 & 0x5c != 0 {
            return;
        }
        match (idx, rep.data) {
            (53, Data::Read) => {
                while let Some(b) = self.dev.read_block() {
                    if self.fault != IFault::NoToken {
                        self.tx.push_back(0xfe);
                    }
                    self.tx.extend(b.iter().copied());
                    let c = crc16(&b);
                    self.tx.extend(c.to_be_bytes());
                }
            }
            (53, Data::Write) => {
                let block = arg >> 27 & 1 != 0;
                let n = (arg & 0x1ff).max(1);
                self.wr = Some(Wr { bs: self.dev.write_len(), left: if block { n } else { 1 }, tok: false, buf: Vec::new() });
            }
            _ => {}
        }
    }

    fn wr_byte(&mut self, mosi: u8) {
        let crc_on = self.crc_on;
        let Some(w) = self.wr.as_mut() else { return };
        if !w.tok {
            match mosi {
                0xfe | 0xfc => w.tok = true,
                0xfd => self.wr = None,
                _ => {}
            }
            return;
        }
        w.buf.push(mosi);
        if w.buf.len() < w.bs + 2 {
            return;
        }
        let buf = std::mem::take(&mut w.buf);
        let (data, crc) = (&buf[..w.bs], u16::from_be_bytes([buf[w.bs], buf[w.bs + 1]]));
        let ok = !crc_on || crc16(data) == crc;
        w.left -= 1;
        w.tok = false;
        let done = w.left == 0;
        let ack = self.dev.write_block(&buf[..buf.len() - 2], ok);
        match ack {
            WrAck::Accepted { busy } => {
                self.tx.push_back(if self.fault == IFault::BadRespToken { 0x04 } else { 0x05 });
                let n = (busy / BYTE_PS).min(64) as usize;
                self.tx.extend(std::iter::repeat_n(0u8, n));
            }
            WrAck::CrcError => self.tx.push_back(0x0b),
            WrAck::WriteError => self.tx.push_back(0x0d),
            WrAck::Ignored => {}
        }
        self.dev.busy_done();
        if done {
            self.wr = None;
        }
    }
}

// ---------------------------------------------------------------------------------------------------------------------------- checker

enum Stage {
    Idle,
    WaitR1,
    Extra { left: usize },
    ReadTok,
    ReadData { left: usize },
    WriteHost,
    WriteResp,
    Busy,
}

struct Pend {
    idx: u8,
    arg: u32,
    crc_bad: bool,
    /// 0xFF bytes seen since the end of the command.
    ff: u32,
    r1: u8,
    got: Vec<u8>,
    blocks: u32,
    bs: usize,
}

pub struct SpiChecker {
    pub v: Vec<Violation<Rule>>,
    cmd: Vec<u8>,
    st: Stage,
    p: Option<Pend>,
    crc_on: bool,
    nfunc: Option<u8>,
    scsi: bool,
    ecsi: bool,
    bs: [usize; 8],
    buf: Vec<u8>,
    host_buf: usize,
}

impl Default for SpiChecker {
    fn default() -> SpiChecker {
        SpiChecker::new()
    }
}

impl SpiChecker {
    pub fn new() -> SpiChecker {
        SpiChecker { v: Vec::new(), cmd: Vec::new(), st: Stage::Idle, p: None, crc_on: false, nfunc: None, scsi: false, ecsi: false, bs: [0; 8], buf: Vec::new(), host_buf: 0 }
    }

    fn viol(&mut self, rule: Rule, t: Ps, msg: String) {
        if !crate::mutation::rule_off(rule.id()) {
            self.v.push(Violation { rule, t, msg });
        }
    }

    pub fn ids(&self) -> Vec<&'static str> {
        let mut v: Vec<&'static str> = self.v.iter().map(|x| x.rule.id()).collect();
        v.sort_unstable();
        v.dedup();
        v
    }

    /// One byte slot of the bus.
    pub fn slot(&mut self, t: Ps, cs_low: bool, mosi: u8, miso: u8, irq_high: bool) {
        if !irq_high && !cs_low && !(self.scsi && self.ecsi) {
            self.viol(Rule::SpiIrq, t, "the interrupt pin is low while the card is not selected and ECSI is not set".into());
        }
        if !cs_low {
            self.cmd.clear();
            self.st = Stage::Idle;
            self.p = None;
            return;
        }
        // the card's side first (it answers what the host sent in earlier slots), then the host's byte
        self.card_byte(t, miso);
        self.host_byte(t, mosi);
    }

    fn card_byte(&mut self, t: Ps, miso: u8) {
        match std::mem::replace(&mut self.st, Stage::Idle) {
            Stage::WaitR1 => {
                let Some(p) = self.p.as_mut() else { return };
                if miso == 0xff {
                    p.ff += 1;
                    self.st = Stage::WaitR1;
                    if p.ff > crate::mutation::lim("spi_ncr", u64::from(NCR_MAX)) as u32 {
                        let n = p.ff;
                        self.viol(Rule::SpiNcr, t, format!("no response within {n} bytes"));
                        self.p = None;
                        self.st = Stage::Idle;
                    }
                    return;
                }
                let (idx, arg, crc_bad, ff) = (p.idx, p.arg, p.crc_bad, p.ff);
                p.r1 = miso;
                let _ = ff;
                self.r1(t, idx, arg, crc_bad, miso);
            }
            Stage::Extra { left } => {
                if let Some(p) = self.p.as_mut() {
                    p.got.push(miso);
                }
                if left > 1 {
                    self.st = Stage::Extra { left: left - 1 };
                } else {
                    self.extra_done(t);
                }
            }
            Stage::ReadTok => {
                if miso == 0xff {
                    self.st = Stage::ReadTok;
                    return;
                }
                if miso != 0xfe {
                    self.viol(Rule::SpiData, t, format!("read data starts with {miso:#04x}, not the start block token FEh"));
                }
                self.buf.clear();
                let bs = self.p.as_ref().map_or(0, |p| p.bs);
                self.st = Stage::ReadData { left: bs + 2 };
                if miso != 0xfe {
                    // a data byte without a token: count it as the first byte of the block
                    self.buf.push(miso);
                    self.st = Stage::ReadData { left: bs + 1 };
                }
            }
            Stage::ReadData { left } => {
                self.buf.push(miso);
                if left > 1 {
                    self.st = Stage::ReadData { left: left - 1 };
                    return;
                }
                let bs = self.p.as_ref().map_or(0, |p| p.bs);
                if self.buf.len() == bs + 2 && crc16(&self.buf[..bs]) != u16::from_be_bytes([self.buf[bs], self.buf[bs + 1]]) {
                    self.viol(Rule::SpiData, t, "CRC16 of a read block".into());
                }
                let more = self.p.as_mut().is_some_and(|p| {
                    p.blocks -= 1;
                    p.blocks > 0
                });
                self.st = if more { Stage::ReadTok } else { Stage::Idle };
                if !more {
                    self.p = None;
                }
            }
            Stage::WriteResp => {
                if miso == 0xff {
                    self.st = Stage::WriteResp;
                    return;
                }
                if miso & 0x11 != 0x01 {
                    self.viol(Rule::SpiData, t, format!("data response token {miso:#04x} is not xxx0sss1"));
                } else if miso & 0x0e != 0x04 {
                    self.viol(Rule::SpiData, t, format!("data response token {miso:#04x}: block not accepted"));
                }
                self.st = Stage::Busy;
            }
            Stage::Busy => {
                if miso == 0x00 {
                    self.st = Stage::Busy;
                } else {
                    let more = self.p.as_mut().is_some_and(|p| {
                        p.blocks -= 1;
                        p.blocks > 0
                    });
                    self.st = if more { Stage::WriteHost } else { Stage::Idle };
                    if !more {
                        self.p = None;
                    }
                    self.host_buf = 0;
                }
            }
            other => self.st = other,
        }
    }

    fn host_byte(&mut self, t: Ps, mosi: u8) {
        match self.st {
            Stage::WriteHost => {
                // the host's token and block: count them, then the card answers
                if self.host_buf == 0 {
                    if mosi == 0xfe || mosi == 0xfc {
                        self.host_buf = 1;
                    }
                    return;
                }
                self.host_buf += 1;
                let bs = self.p.as_ref().map_or(0, |p| p.bs);
                if self.host_buf == bs + 3 {
                    self.st = Stage::WriteResp;
                }
            }
            Stage::Idle | Stage::WaitR1 | Stage::Extra { .. } | Stage::ReadTok | Stage::ReadData { .. } | Stage::WriteResp | Stage::Busy => {
                if matches!(self.st, Stage::Idle) {
                    if self.cmd.is_empty() {
                        if mosi & 0xc0 == 0x40 {
                            self.cmd.push(mosi);
                        }
                    } else {
                        self.cmd.push(mosi);
                        if self.cmd.len() == 6 {
                            let c = std::mem::take(&mut self.cmd);
                            let idx = c[0] & 0x3f;
                            let arg = u32::from_be_bytes([c[1], c[2], c[3], c[4]]);
                            let crc_bad = c[5] >> 1 != crc7(&c[..5]);
                            self.p = Some(Pend { idx, arg, crc_bad, ff: 0, r1: 0, got: Vec::new(), blocks: 0, bs: 0 });
                            self.st = Stage::WaitR1;
                        }
                    }
                }
                let _ = t;
            }
        }
    }

    fn r1(&mut self, t: Ps, idx: u8, arg: u32, crc_bad: bool, r1: u8) {
        if r1 & 0x80 != 0 || r1 & 0x22 != 0 {
            self.viol(Rule::SpiR1Format, t, format!("R1 {r1:#04x}: start bit or RFU bit set"));
        }
        if idx == 0 && r1 != 0x01 {
            self.viol(Rule::SpiEntry, t, format!("CMD0 with CS low answered {r1:#04x}, not the idle state R1 01h"));
        }
        let supported = matches!(idx, 0 | 5 | 52 | 53 | 59);
        if supported != (r1 & 0x04 == 0) {
            self.viol(Rule::SpiIllegal, t, format!("CMD{idx} answered {r1:#04x}"));
        }
        let crc_err = self.crc_on && crc_bad;
        if (idx == 0 || idx == 8) && crc_bad {
            // CMD0 and CMD8 are always checked
        } else if crc_err != (r1 & 0x08 != 0) {
            self.viol(Rule::SpiCrc, t, format!("CMD{idx} with {} CRC7 answered {r1:#04x}", if crc_bad { "a bad" } else { "a good" }));
        }
        let f = (arg >> 28 & 7) as u8;
        if matches!(idx, 52 | 53)
            && let Some(n) = self.nfunc
            && (f > n) != (r1 & 0x10 != 0)
        {
            self.viol(Rule::SpiFnError, t, format!("CMD{idx} to function {f} of {n}: R1 {r1:#04x}"));
        }
        if r1 & 0x0c != 0 || !supported {
            self.st = Stage::Idle;
            self.p = None;
            return;
        }
        if idx == 59 {
            self.crc_on = arg & 1 != 0;
            self.st = Stage::Idle;
            self.p = None;
            return;
        }
        let left = match idx {
            5 => 4,
            52 | 53 => 1,
            _ => 0,
        };
        if left == 0 || r1 & 0x50 != 0 {
            self.st = Stage::Idle;
            self.p = None;
        } else {
            self.st = Stage::Extra { left };
        }
    }

    fn extra_done(&mut self, t: Ps) {
        let Some(p) = self.p.take() else { return };
        match p.idx {
            5 => {
                let a = u32::from_be_bytes([p.got[0], p.got[1], p.got[2], p.got[3]]);
                if a >> 24 & 7 != 0 {
                    self.viol(Rule::SpiR4, t, format!("R4 stuff bits (26:24) are {:#x}", a >> 24 & 7));
                }
                self.nfunc = Some((a >> 28 & 7) as u8);
                self.st = Stage::Idle;
            }
            52 => {
                let (write, f, addr, data) = (p.arg >> 31 != 0, (p.arg >> 28 & 7) as u8, p.arg >> 9 & 0x1ffff, p.arg as u8);
                let raw = p.arg >> 27 & 1 != 0;
                if write && !raw && p.got[0] != data {
                    self.viol(Rule::SpiR5, t, format!("R5 data {:#04x} of a write of {data:#04x}", p.got[0]));
                }
                if f == 0 && addr == 0x07 {
                    if write {
                        self.ecsi = self.scsi && data & 0x20 != 0;
                    } else {
                        self.scsi = p.got[0] & 0x40 != 0;
                        self.ecsi = self.scsi && p.got[0] & 0x20 != 0;
                    }
                }
                if write && addr & 0xff == 0x10 && addr < 0x800 {
                    let n = (addr >> 8) as usize;
                    self.bs[n] = self.bs[n] & 0xff00 | usize::from(data);
                }
                if write && addr & 0xff == 0x11 && addr < 0x800 {
                    let n = (addr >> 8) as usize;
                    self.bs[n] = self.bs[n] & 0xff | usize::from(data) << 8;
                }
                self.st = Stage::Idle;
            }
            53 => {
                if p.got[0] != 0 {
                    self.viol(Rule::SpiR5, t, format!("the data field of the CMD53 R5 is {:#04x}, not 00h", p.got[0]));
                }
                let (write, f, block, cnt) = (p.arg >> 31 != 0, (p.arg >> 28 & 7) as usize, p.arg >> 27 & 1 != 0, (p.arg & 0x1ff) as usize);
                let (bs, blocks) = if block { (self.bs[f], cnt as u32) } else { (if cnt == 0 { 512 } else { cnt }, 1) };
                self.host_buf = 0;
                self.p = Some(Pend { blocks, bs, ..p });
                self.st = if write { Stage::WriteHost } else { Stage::ReadTok };
            }
            _ => self.st = Stage::Idle,
        }
    }
}

// ---------------------------------------------------------------------------------------------------------------------------- host program and bench

pub trait SpiLink {
    /// One byte slot: CS (true = asserted), the byte on DI; returns the byte on DO.
    fn xfer(&mut self, cs_low: bool, mosi: u8) -> u8;
    /// The level of pin 8 at the last slot (true = high = no interrupt).
    fn irq_high(&self) -> bool;
}

pub struct SpiProg<'a> {
    pub l: &'a mut dyn SpiLink,
    pub errs: Vec<String>,
    cs: bool,
}

impl<'a> SpiProg<'a> {
    pub fn new(l: &'a mut dyn SpiLink) -> SpiProg<'a> {
        SpiProg { l, errs: Vec::new(), cs: false }
    }

    fn check(&mut self, ok: bool, msg: &str) {
        if !ok {
            self.errs.push(msg.to_string());
        }
    }

    fn idle_bytes(&mut self, n: usize) {
        for _ in 0..n {
            self.l.xfer(self.cs, 0xff);
        }
    }

    /// Send a command and read its response: R1, the extra bytes of R4 / R5 (`CMD5` 4, `CMD52` / `CMD53` 1).
    fn cmd(&mut self, idx: u8, arg: u32, bad_crc: bool) -> Vec<u8> {
        for b in cmd_bytes(idx, arg, bad_crc) {
            self.l.xfer(self.cs, b);
        }
        let mut r1 = 0xff;
        for _ in 0..16 {
            r1 = self.l.xfer(self.cs, 0xff);
            if r1 != 0xff {
                break;
            }
        }
        let mut v = vec![r1];
        let extra = if r1 & 0x0c != 0 || r1 == 0xff { 0 } else { match idx { 5 => 4, 52 | 53 => 1, _ => 0 } };
        for _ in 0..extra {
            v.push(self.l.xfer(self.cs, 0xff));
        }
        v
    }

    fn rd8(&mut self, f: u8, addr: u32) -> u8 {
        let r = self.cmd(52, crate::sdio_scen::SdioSc::a52(false, f, addr, 0, false), false);
        self.check(r.len() == 2 && r[0] & 0x5c == 0, "CMD52 read answered");
        r.get(1).copied().unwrap_or(0xff)
    }

    fn wr8(&mut self, f: u8, addr: u32, v: u8) -> Vec<u8> {
        let r = self.cmd(52, crate::sdio_scen::SdioSc::a52(true, f, addr, v, false), false);
        self.check(r.len() == 2 && r[0] & 0x5c == 0, "CMD52 write answered");
        r
    }

    fn wr_bytes(&mut self, f: u8, addr: u32, data: &[u8]) {
        let r = self.cmd(53, crate::sdio_scen::SdioSc::a53(true, f, false, true, addr, data.len() as u32), false);
        self.check(r.len() == 2 && r[0] & 0x5c == 0, "CMD53 byte write answered");
        self.write_block(0xfe, data);
    }

    fn write_block(&mut self, token: u8, data: &[u8]) {
        self.l.xfer(self.cs, token);
        for &b in data {
            self.l.xfer(self.cs, b);
        }
        for b in crc16(data).to_be_bytes() {
            self.l.xfer(self.cs, b);
        }
        let mut resp = 0xff;
        for _ in 0..16 {
            resp = self.l.xfer(self.cs, 0xff);
            if resp != 0xff {
                break;
            }
        }
        self.check(resp & 0x1f == 0x05, "data response token: data accepted");
        for _ in 0..200 {
            if self.l.xfer(self.cs, 0xff) != 0x00 {
                break;
            }
        }
    }

    fn rd_bytes(&mut self, f: u8, addr: u32, n: usize) -> Vec<u8> {
        let r = self.cmd(53, crate::sdio_scen::SdioSc::a53(false, f, false, true, addr, n as u32), false);
        self.check(r.len() == 2 && r[0] & 0x5c == 0, "CMD53 byte read answered");
        self.read_block(n)
    }

    fn read_block(&mut self, n: usize) -> Vec<u8> {
        let mut tok = 0xff;
        for _ in 0..64 {
            tok = self.l.xfer(self.cs, 0xff);
            if tok != 0xff {
                break;
            }
        }
        self.check(tok == 0xfe, "start block token");
        let d: Vec<u8> = (0..n + 2).map(|_| self.l.xfer(self.cs, 0xff)).collect();
        self.check(crc16(&d[..n]).to_be_bytes() == [d[n], d[n + 1]], "CRC16 of a read block");
        d[..n].to_vec()
    }

    pub fn run(&mut self) -> Vec<String> {
        // power up: CS high with idle clocks, then CMD0 with CS low selects SPI mode
        self.cs = false;
        self.idle_bytes(10);
        self.cs = true;
        let r = self.cmd(0, 0, false);
        self.check(r == [0x01], "CMD0: R1 idle");
        let r = self.cmd(5, 0, false);
        self.check(r.len() == 5 && r[1] >> 4 & 7 == 2 && r[1] >> 7 == 0, "CMD5 inquiry: two functions, not ready");
        let mut ready = false;
        for _ in 0..16 {
            let r = self.cmd(5, 0x00ff_8000, false);
            if r.len() == 5 && r[1] >> 7 != 0 {
                ready = true;
                self.check(r[0] & 1 == 0, "R1 of CMD5 after ready is not idle");
                break;
            }
        }
        self.check(ready, "CMD5 never ready");
        let v = self.rd8(0, 0x00);
        self.check(v == 0x43, "CCCR / SDIO revision");
        self.wr8(0, 0x02, 0x02);
        let mut ior = false;
        for _ in 0..4000 {
            if self.rd8(0, 0x03) & 2 != 0 {
                ior = true;
                break;
            }
            self.idle_bytes(400);
        }
        self.check(ior, "IOR1 never set");
        self.wr8(0, 0x04, 0x03);
        // CCCR 07h: SCSI is set, ECSI starts clear
        let v = self.rd8(0, 0x07);
        self.check(v & 0x40 != 0 && v & 0x20 == 0, "CCCR 07h: SCSI set, ECSI clear");
        // block sizes and transfers
        self.wr8(0, 0x110, 64);
        self.wr8(0, 0x111, 0);
        let d1: Vec<u8> = (0..16u8).map(|k| k.wrapping_mul(5) ^ 0x3c).collect();
        self.wr_bytes(1, 0x1000, &d1);
        let r = self.rd_bytes(1, 0x1000, 16);
        self.check(r == d1, "byte read-back");
        let w: Vec<Vec<u8>> = (0..2u8).map(|n| (0..64u8).map(|k| k.wrapping_mul(7) ^ n).collect()).collect();
        let rr = self.cmd(53, crate::sdio_scen::SdioSc::a53(true, 1, true, true, 0x1100, 2), false);
        self.check(rr.len() == 2 && rr[0] & 0x5c == 0, "CMD53 block write answered");
        for b in &w {
            self.write_block(0xfc, b);
        }
        let rr = self.cmd(53, crate::sdio_scen::SdioSc::a53(false, 1, true, true, 0x1100, 2), false);
        self.check(rr.len() == 2 && rr[0] & 0x5c == 0, "CMD53 block read answered");
        for b in &w {
            let got = self.read_block(64);
            self.check(&got == b, "block read-back");
        }
        // R5 of a write returns the byte written
        let r = self.wr8(1, 0x1200, 0xa5);
        self.check(r.get(1) == Some(&0xa5), "R5 data of a write");
        // interrupts (SDIO 8.1.1): the pin is low only while the card is selected (ECSI clear)
        self.wr8(1, 0x02, 1);
        self.idle_bytes(2);
        self.check(!self.l.irq_high(), "pin 8 low while selected with an interrupt pending");
        self.cs = false;
        self.idle_bytes(2);
        self.check(self.l.irq_high(), "pin 8 high while not selected with ECSI clear");
        self.cs = true;
        self.idle_bytes(1);
        self.wr8(0, 0x07, 0x20);
        let v = self.rd8(0, 0x07);
        self.check(v & 0x60 == 0x60, "ECSI set, SCSI still set");
        self.cs = false;
        self.idle_bytes(2);
        self.check(!self.l.irq_high(), "pin 8 low while not selected with ECSI set");
        self.cs = true;
        self.idle_bytes(1);
        self.wr8(1, 0x01, 1);
        self.idle_bytes(2);
        self.check(self.l.irq_high(), "pin 8 released after the clear");
        // commands an I/O only card does not support, a function it does not have
        let r = self.cmd(9, 0x1234_0000, false);
        self.check(r[0] & 0x04 != 0, "CMD9: illegal command");
        let r = self.cmd(52, crate::sdio_scen::SdioSc::a52(false, 7, 0x00, 0, false), false);
        self.check(r[0] & 0x10 != 0, "function number error");
        // CRC on (CMD59): a command with a bad CRC7 is answered with the com CRC error and not executed
        let r = self.cmd(59, 1, false);
        self.check(r == [0x00], "CMD59 R1");
        let r = self.cmd(52, crate::sdio_scen::SdioSc::a52(true, 1, 0x1200, 0x11, false), true);
        self.check(r == [0x08], "bad CRC7: com CRC error only");
        let v = self.rd8(1, 0x1200);
        self.check(v == 0xa5, "the command with the bad CRC was not executed");
        self.cs = false;
        self.idle_bytes(2);
        std::mem::take(&mut self.errs)
    }
}

/// The byte-stepped bench: the card, the rule checker and the host program run against each other.
pub struct SpiBench {
    pub card: SpiSdioCard,
    pub ck: SpiChecker,
    pub t: Ps,
    irq: bool,
}

impl SpiBench {
    pub fn new(fault: IFault, ncr: u32) -> SpiBench {
        SpiBench { card: SpiSdioCard::new(fault, ncr), ck: SpiChecker::new(), t: MS_PS, irq: true }
    }
}

impl SpiLink for SpiBench {
    fn xfer(&mut self, cs_low: bool, mosi: u8) -> u8 {
        let miso = self.card.byte(self.t, cs_low, mosi);
        self.irq = self.card.irq_high(cs_low);
        self.ck.slot(self.t, cs_low, mosi, miso, self.irq);
        self.t += BYTE_PS;
        miso
    }
    fn irq_high(&self) -> bool {
        self.irq
    }
}

pub fn bench(fault: IFault, ncr: u32) -> (Vec<String>, SpiChecker) {
    let mut b = SpiBench::new(fault, ncr);
    let errs = SpiProg::new(&mut b).run();
    (errs, b.ck)
}

#[allow(dead_code)]
fn _unused(_: &dyn Dev, _: Reply) {}
