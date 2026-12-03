// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The SDIO 3.00 host program: CMD5 / CMD3 / CMD7 initialisation, CCCR / FBR reads, CIS walk and validation, I/O reset, function enable,
//! CMD52 / CMD53 (byte and block mode, fixed and incrementing address), interrupts, suspend and abort, with the host faults of [`SFault`].
//! Returns the scoreboard mismatches (the checker's rules are separate).

use crate::cis;
use crate::eng::*;
use crate::fault::SFault;
use crate::link::Link;
use crate::wire::*;

const MS_PS: Ps = 1_000_000_000;

pub struct SdioSc<'a> {
    pub l: &'a mut dyn Link,
    pub errs: Vec<String>,
    f: SFault,
    fired: bool,
    rca: u16,
}

fn blk(n: u8, bs: usize) -> Vec<u8> {
    (0..bs).map(|k| (k as u8).wrapping_mul(5) ^ n ^ 0x3c).collect()
}

impl<'a> SdioSc<'a> {
    pub fn new(l: &'a mut dyn Link, f: SFault) -> SdioSc<'a> {
        SdioSc { l, errs: Vec::new(), f, fired: false, rca: 0 }
    }

    fn fault(&mut self, f: SFault) -> bool {
        self.f == f && !std::mem::replace(&mut self.fired, true)
    }

    fn check(&mut self, ok: bool, msg: &str) {
        if !ok {
            self.errs.push(msg.to_string());
        }
    }

    fn cmd(&mut self, idx: u8, arg: u32, kind: RespKind) -> Done {
        self.l.txn(Txn::new(idx, arg, kind))
    }

    pub fn a52(write: bool, f: u8, addr: u32, data: u8, raw: bool) -> u32 {
        u32::from(write) << 31 | u32::from(f & 7) << 28 | u32::from(raw) << 27 | (addr & 0x1ffff) << 9 | u32::from(data)
    }

    pub fn a53(write: bool, f: u8, block: bool, incr: bool, addr: u32, count: u32) -> u32 {
        u32::from(write) << 31 | u32::from(f & 7) << 28 | u32::from(block) << 27 | u32::from(incr) << 26 | (addr & 0x1ffff) << 9 | (count & 0x1ff)
    }

    fn rd8(&mut self, f: u8, addr: u32) -> u8 {
        let d = self.cmd(52, Self::a52(false, f, addr, 0, false), RespKind::R5);
        self.check(d.got_resp, "CMD52 read answered");
        d.arg as u8
    }

    fn wr8(&mut self, f: u8, addr: u32, v: u8) -> Done {
        let d = self.cmd(52, Self::a52(true, f, addr, v, false), RespKind::R5);
        self.check(d.got_resp, "CMD52 write answered");
        d
    }

    fn rd_bytes(&mut self, f: u8, addr: u32, incr: bool, n: usize) -> Vec<u8> {
        let mut t = Txn::new(53, Self::a53(false, f, false, incr, addr, n as u32), RespKind::R5);
        t.data = Dd::Rd { len: if n == 0 { 512 } else { n }, blocks: 1 };
        let d = self.l.txn(t);
        self.check(d.got_resp && d.blocks.len() == 1 && d.blocks_crc_ok, "CMD53 byte read");
        d.blocks.into_iter().next().unwrap_or_default()
    }

    fn wr_bytes(&mut self, f: u8, addr: u32, incr: bool, data: Vec<u8>) {
        let n = data.len();
        let mut t = Txn::new(53, Self::a53(true, f, false, incr, addr, n as u32), RespKind::R5);
        t.data = Dd::Wr { blocks: vec![data], bad_crc: vec![] };
        let d = self.l.txn(t);
        self.check(d.got_resp && d.crc_status == vec![CRCST_OK], "CMD53 byte write");
    }

    fn rd_blocks(&mut self, f: u8, addr: u32, bs: usize, n: u32) -> Vec<Vec<u8>> {
        let mut t = Txn::new(53, Self::a53(false, f, true, true, addr, n), RespKind::R5);
        t.data = Dd::Rd { len: bs, blocks: n };
        let d = self.l.txn(t);
        self.check(d.got_resp && d.blocks_crc_ok, "CMD53 block read");
        d.blocks
    }

    fn wr_blocks(&mut self, f: u8, addr: u32, blocks: Vec<Vec<u8>>) {
        let n = blocks.len() as u32;
        let mut t = Txn::new(53, Self::a53(true, f, true, true, addr, n), RespKind::R5);
        t.data = Dd::Wr { blocks, bad_crc: vec![] };
        let d = self.l.txn(t);
        self.check(d.got_resp && d.crc_status.iter().all(|&s| s == CRCST_OK), "CMD53 block write");
    }

    /// Read a CIS chain with CMD53 byte reads from function 0 and validate it as a host would (bounded).
    fn read_cis(&mut self, ptr: u32, kind: cis::Kind) -> Option<cis::Info> {
        let mut bytes: Vec<u8> = Vec::new();
        for _ in 0..8 {
            let chunk = self.rd_bytes(0, ptr + bytes.len() as u32, true, 32);
            bytes.extend_from_slice(&chunk);
            let b = bytes.clone();
            match cis::walk(&|a| a.checked_sub(ptr).and_then(|i| b.get(i as usize).copied()), ptr, kind, 4) {
                cis::Res::Incomplete => {}
                cis::Res::Ok(i) => return Some(i),
                cis::Res::Chain(m) | cis::Res::Tuples(m) => {
                    self.errs.push(format!("CIS at {ptr:#x}: {m}"));
                    return None;
                }
            }
        }
        self.errs.push(format!("CIS at {ptr:#x}: no end of chain within the bounded read"));
        None
    }

    pub fn init(&mut self) {
        self.cmd(0, 0, RespKind::None);
        let d = self.cmd(5, 0, RespKind::R4);
        self.check(d.got_resp && (d.arg >> 28) & 7 == 2 && d.arg >> 31 == 0, "CMD5 inquiry: two functions, not ready");
        let mut ready = false;
        for i in 0..16 {
            let mut a = 0x00ff_8000;
            if i == 0 && self.fault(SFault::Cmd5Stuff) {
                a |= 1 << 25;
            }
            let d = self.cmd(5, a, RespKind::R4);
            if d.got_resp && d.arg >> 31 != 0 {
                ready = true;
                break;
            }
        }
        self.check(ready, "CMD5 never ready");
        let d = self.cmd(3, 0, RespKind::R6);
        self.rca = (d.arg >> 16) as u16;
        self.cmd(7, u32::from(self.rca) << 16, RespKind::R1b);
        // CD disable (SDIO 6.9, 07h: shall be 1 before CMD53)
        self.wr8(0, 0x07, 0x80);
    }

    pub fn registers(&mut self) {
        let v = self.rd8(0, 0x00);
        self.check(v == 0x43, "CCCR / SDIO revision");
        let v = self.rd8(0, 0x01);
        self.check(v == 0x03, "SD format version");
        for a in [0x02, 0x03, 0x04, 0x05, 0x07, 0x0C, 0x0D, 0x12, 0x14, 0x16] {
            self.rd8(0, a);
        }
        let v = self.rd8(0, 0x08);
        self.check(v & 2 != 0, "SMB");
        if self.fault(SFault::Cmd52Stuff) {
            let d = self.cmd(52, Self::a52(false, 0, 0x00, 0, false) | 1 << 8, RespKind::R5);
            self.check(d.got_resp, "CMD52 with a stuff bit answered");
        }
        let mut p = [0u32; 3];
        for (n, slot) in [0u32, 1, 2].into_iter().zip(p.iter_mut()) {
            let base = if n == 0 { 0x09 } else { 0x100 * n + 0x09 };
            let b: Vec<u8> = (0..3).map(|i| self.rd8(0, base + i)).collect();
            *slot = u32::from(b[0]) | u32::from(b[1]) << 8 | u32::from(b[2]) << 16;
        }
        self.check(p == [0x1000, 0x1100, 0x1200], "CIS pointers");
    }

    pub fn cis_walk(&mut self) -> u16 {
        let c = self.read_cis(0x1000, cis::Kind::Common);
        self.check(c.is_some() || self.f == SFault::CisBadChain, "common CIS");
        let f1 = self.read_cis(0x1100, cis::Kind::Func);
        self.check(f1.is_some() || self.f == SFault::CisNoFuncid, "function 1 CIS");
        self.read_cis(0x1200, cis::Kind::Func);
        f1.and_then(|i| i.enable_timeout).unwrap_or(100)
    }

    pub fn reset_and_enable(&mut self, timeout: u16) {
        // an I/O card reset clears the enable registers
        self.wr8(0, 0x02, 0x02);
        self.wr8(0, 0x04, 0x03);
        self.wr8(0, 0x06, 0x08);
        let v = self.rd8(0, 0x02);
        self.check(v == 0, "IOE after the reset");
        let v = self.rd8(0, 0x04);
        self.check(v == 0, "IEN after the reset");
        // enable function 1 and wait for IOR1 up to the CIS timeout
        self.wr8(0, 0x02, 0x02);
        let mut ready = false;
        let polls = (u64::from(timeout) * 10 / 5 + 4) as usize;
        for _ in 0..polls {
            let v = self.rd8(0, 0x03);
            if v & 2 != 0 {
                ready = true;
                break;
            }
            self.l.idle(5 * MS_PS);
        }
        self.check(ready, "IOR1 never set");
    }

    pub fn transfers(&mut self) {
        let bad_block = self.fault(SFault::Cmd53BlockNoSize);
        if bad_block {
            // block mode before the block size of function 1 was written
            let mut t = Txn::new(53, Self::a53(false, 1, true, true, 0x1000, 1), RespKind::R5);
            t.data = Dd::Rd { len: 64, blocks: 1 };
            t.no_data = true;
            self.l.txn(t);
        }
        // block sizes of function 0 and 1, CD disable + 4-bit bus
        self.wr8(0, 0x10, 32);
        self.wr8(0, 0x11, 0);
        self.wr8(0, 0x110, 64);
        self.wr8(0, 0x111, 0);
        self.wr8(0, 0x07, 0x82);
        self.l.set_wide(true);
        // byte mode, incrementing address
        let d1 = blk(1, 16);
        self.wr_bytes(1, 0x1000, true, d1.clone());
        let r = self.rd_bytes(1, 0x1000, true, 16);
        self.check(r == d1, "byte read-back (incrementing)");
        // fixed address (FIFO port): the card returns a counter
        self.wr_bytes(1, 0x20, false, blk(2, 8));
        let r = self.rd_bytes(1, 0x20, false, 8);
        self.check(r == (1..=8).collect::<Vec<u8>>(), "FIFO read (fixed address)");
        // block mode
        let w: Vec<Vec<u8>> = (0..3).map(|n| blk(10 + n, 64)).collect();
        self.wr_blocks(1, 0x1100, w.clone());
        let r = self.rd_blocks(1, 0x1100, 64, 3);
        self.check(r == w, "block read-back");
        // R5 content: RAW = 0 returns the write data, RAW = 1 the register
        let d = self.wr8(1, 0x1200, 0xa5);
        self.check(d.arg as u8 == 0xa5, "R5 data of a write");
        let d = self.cmd(52, Self::a52(true, 1, 0x1200, 0x5a, true), RespKind::R5);
        self.check(d.arg as u8 == 0x5a, "R5 data with RAW");
        // a function number the card does not have
        let d = self.cmd(52, Self::a52(false, 7, 0x00, 0, false), RespKind::R5);
        self.check(d.got_resp && d.arg & 0x200 != 0, "FUNCTION_NUMBER error");
    }

    pub fn interrupts(&mut self) {
        // raise the cause with the interrupts disabled: DAT1 stays high; read INT1
        self.wr8(0, 0x04, 0x00);
        self.wr8(1, 0x02, 1);
        for _ in 0..2 {
            self.rd8(0, 0x00);
        }
        let v = self.rd8(0, 0x05);
        self.check(v & 2 != 0, "INT1 pending");
        // enable: the card signals on DAT1 and holds it
        self.wr8(0, 0x04, 0x03);
        for _ in 0..3 {
            self.rd8(0, 0x00);
        }
        let held = self.l.irq();
        // clear the cause with an access to the function, then read INT1
        self.wr8(1, 0x01, 1);
        let v = self.rd8(0, 0x05);
        self.check(v & 2 == 0, "INT1 cleared");
        for _ in 0..3 {
            self.rd8(0, 0x00);
        }
        let after = self.l.irq();
        self.check(!after, "DAT1 released after the clear");
        if self.f != SFault::IrqReleasedEarly {
            self.check(held, "DAT1 held until the clear");
        }
    }

    pub fn suspend_and_abort(&mut self) {
        // an endless block read of function 1, suspended by a bus release request
        let t = {
            let mut t = Txn::new(53, Self::a53(false, 1, true, true, 0x1000, 0), RespKind::R5);
            t.data = Dd::RdBg { len: 64 };
            t
        };
        self.l.txn(t);
        self.wr8(0, 0x0D, 0x01);
        self.wr8(0, 0x0C, 0x02);
        let mut suspended = false;
        for _ in 0..8 {
            let v = self.rd8(0, 0x0C);
            if v & 3 == 0 {
                suspended = true;
                break;
            }
        }
        self.check(suspended, "function 1 never reported suspended");
        let n1 = self.l.bg_take().len();
        self.check(n1 >= 1, "no block before the suspend");
        for _ in 0..6 {
            self.rd8(0, 0x00);
        }
        let more = self.l.bg_take().len();
        if self.f != SFault::SuspendIgnored {
            self.check(more == 0, "blocks after the suspend");
        }
        // an endless block read of function 0 cannot be suspended, an abort halts it
        let t = {
            let mut t = Txn::new(53, Self::a53(false, 0, true, true, 0x1000, 0), RespKind::R5);
            t.data = Dd::RdBg { len: 32 };
            t
        };
        self.l.txn(t);
        self.wr8(0, 0x0D, 0x00);
        self.wr8(0, 0x0C, 0x02);
        let v = self.rd8(0, 0x0C);
        if self.f != SFault::Fn0Suspended {
            self.check(v & 1 != 0, "BS cleared for function 0");
        }
        self.l.bg_take();
        self.wr8(0, 0x06, 0x00);
        self.l.bg_take();
        for _ in 0..6 {
            self.rd8(0, 0x00);
        }
        let more = self.l.bg_take().len();
        if self.f != SFault::AbortIgnored && self.f != SFault::Fn0Suspended {
            self.check(more == 0, "blocks after the abort");
        }
    }

    pub fn run(&mut self) -> Vec<String> {
        self.l.set_ff(10 * MS_PS);
        self.init();
        self.registers();
        let timeout = self.cis_walk();
        self.reset_and_enable(timeout);
        self.transfers();
        self.interrupts();
        self.suspend_and_abort();
        std::mem::take(&mut self.errs)
    }
}
