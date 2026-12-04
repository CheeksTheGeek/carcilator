// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The Physical Layer 9.10 host program: initialisation (HCS / HO2T), SDUC addressing with CMD22, extension register access, cache and
//! command queue, with the host side faults of [`PFault`] built in. The program is straight-line code against [`Link`]; it returns the
//! scoreboard mismatches (data compared against what it wrote, response fields against the specification), never the checker's rules.

use crate::eng::*;
use crate::fault::PFault;
use crate::link::Link;
use crate::phys::PEF_FNO;
use crate::wire::*;

pub struct Sc<'a> {
    pub l: &'a mut dyn Link,
    pub rca: u16,
    pub errs: Vec<String>,
    pub f: PFault,
    pub sduc: bool,
    fired: bool,
}

fn blk(i: u8) -> Vec<u8> {
    (0..512usize).map(|k| (k as u8).wrapping_mul(3) ^ i ^ 0x5a).collect()
}

const MS_PS: Ps = 1_000_000_000;

impl<'a> Sc<'a> {
    pub fn new(l: &'a mut dyn Link, sduc: bool, f: PFault) -> Sc<'a> {
        Sc { l, rca: 0, errs: Vec::new(), f, sduc, fired: false }
    }

    fn fault(&mut self, f: PFault) -> bool {
        self.f == f && !std::mem::replace(&mut self.fired, true)
    }

    fn check(&mut self, ok: bool, msg: &str) {
        if !ok {
            self.errs.push(msg.to_string());
        }
    }

    pub fn cmd(&mut self, idx: u8, arg: u32, kind: RespKind) -> Done {
        self.l.txn(Txn::new(idx, arg, kind))
    }

    fn app(&mut self) {
        let a = u32::from(self.rca) << 16;
        self.cmd(55, a, RespKind::R1);
    }

    pub fn acmd(&mut self, idx: u8, arg: u32, kind: RespKind) -> Done {
        self.app();
        self.cmd(idx, arg, kind)
    }

    fn rd(&mut self, idx: u8, arg: u32, len: usize, blocks: u32) -> Done {
        let mut t = Txn::new(idx, arg, RespKind::R1);
        t.data = Dd::Rd { len, blocks };
        self.l.txn(t)
    }

    fn wr(&mut self, idx: u8, arg: u32, blocks: Vec<Vec<u8>>) -> Done {
        let mut t = Txn::new(idx, arg, RespKind::R1);
        t.data = Dd::Wr { blocks, bad_crc: vec![] };
        self.l.txn(t)
    }

    /// Extension register command argument.
    fn ext_arg(mio: bool, fno: u8, mw_bus: bool, page: u8, off: u32, len: u32) -> u32 {
        u32::from(mio) << 31 | u32::from(fno & 0xf) << 27 | u32::from(mw_bus) << 26 | u32::from(page) << 18 | (off & 0x1ff) << 9 | (len & 0x1ff)
    }

    pub fn init(&mut self) {
        self.cmd(0, 0, RespKind::None);
        // CMD8 with the SD Express bits: PCIe 1.2 V support (13), PCIe availability (12)
        let mut a8 = 0x1aa | 3 << 12;
        if self.fault(PFault::Cmd8Rsvd) {
            a8 |= 1 << 14;
        }
        let d = self.cmd(8, a8, RespKind::R7);
        self.check(d.got_resp && d.arg & 0xfff == 0x1aa, "CMD8 echo");
        let mut ready = false;
        for i in 0..24 {
            let mut arg: u32 = 0x00ff_8000 | 1 << 30;
            if self.sduc {
                arg |= 1 << 27;
            }
            if i == 0 && self.fault(PFault::Ho2tNoHcs) {
                arg = 0x00ff_8000 | 1 << 27;
            }
            if self.f == PFault::SducReadyNoHost && i < 4 {
                arg = 0x00ff_8000 | 1 << 30;
            }
            let d = self.acmd(41, arg, RespKind::R3);
            if d.got_resp && d.arg >> 31 != 0 {
                self.check((d.arg >> 30) & 1 == 1, "CCS");
                ready = true;
                break;
            }
        }
        self.check(ready, "ACMD41 never completed");
        let d = self.cmd(2, 0, RespKind::R2);
        self.check(d.got_resp && d.crc_ok, "CMD2");
        let d = self.cmd(3, 0, RespKind::R6);
        self.rca = (d.arg >> 16) as u16;
        let rca = u32::from(self.rca) << 16;
        let d = self.cmd(9, rca, RespKind::R2);
        self.check(d.got_resp && d.crc_ok, "CMD9");
        self.cmd(7, rca, RespKind::R1b);
        let d = self.acmd(6, 2, RespKind::R1);
        self.check(d.got_resp, "ACMD6");
        self.l.set_wide(true);
        // SD Status
        self.app();
        let d = self.rd(13, 0, 64, 1);
        self.check(d.blocks.len() == 1 && d.blocks[0][0] >> 6 == 2 && d.blocks[0][8] == 4, "SD Status");
    }

    /// 38-bit address of block `lo` in the upper part of the card (SDUC) or plain.
    fn upper(&self) -> u32 {
        1
    }

    fn cmd22(&mut self, arg: u32) {
        self.cmd(22, arg, RespKind::R1);
    }

    pub fn memory(&mut self) {
        let w: Vec<Vec<u8>> = (0..3).map(blk).collect();
        let hi = self.upper();
        // write 3 blocks with CMD23 + CMD22 + CMD25
        self.cmd(23, 3, RespKind::R1);
        if self.sduc {
            if self.fault(PFault::Cmd22AfterCmd23) {
                // wrong order: the memory command extension sent before CMD23 (CMD22, CMD23)
                self.cmd22(hi);
                self.cmd(23, 3, RespKind::R1);
            } else if self.fault(PFault::Cmd22ArgRsvd) {
                self.cmd22(hi | 0x40);
            } else if !self.fault(PFault::Cmd22Missing) {
                self.cmd22(hi);
            }
        }
        let d = self.wr(25, 0x10, w.clone());
        self.check(d.got_resp && d.crc_status == vec![CRCST_OK; 3], "CMD25 CRC status");
        // read them back
        self.cmd(23, 3, RespKind::R1);
        if self.sduc {
            self.cmd22(hi);
        }
        let d = self.rd(18, 0x10, 512, 3);
        self.check(d.blocks == w && d.blocks_crc_ok, "CMD18 data");
        if self.sduc {
            self.cmd22(0);
        }
        let d = self.rd(17, 5, 512, 1);
        self.check(d.blocks.len() == 1 && d.blocks_crc_ok, "CMD17");
        let rca = u32::from(self.rca) << 16;
        let d = self.cmd(13, rca, RespKind::R1);
        self.check(d.got_resp && (d.arg >> 9) & 0xf == 4, "CMD13 state tran");
        if !self.sduc {
            return;
        }
        // ACMD22: 64-bit count
        self.app();
        let d = self.rd(22, 0, 8, 1);
        self.check(d.blocks.len() == 1 && d.blocks[0] == 3u64.to_be_bytes().to_vec(), "ACMD22 count");
        // out of range: beyond the 3 TiB
        self.cmd22(0x3f);
        let mut t = Txn::new(17, 0xffff_fff0, RespKind::R1);
        t.data = Dd::Rd { len: 512, blocks: 1 };
        t.no_data = true;
        let d = self.l.txn(t);
        self.check(d.got_resp && d.arg & (1 << 31) != 0, "OUT_OF_RANGE in R1");
        self.cmd(13, rca, RespKind::R1);
        self.cmd(12, 0, RespKind::R1b);
        // a command that is not allowed after CMD22
        self.cmd22(0);
        let d = self.cmd(16, 512, RespKind::R1);
        self.check(d.got_resp && d.arg & (1 << 30) != 0, "ADDRESS_ERROR after CMD22 + CMD16");
        // ACMD23 on SDUC: no response, ILLEGAL_COMMAND in the next R1
        let d = self.acmd(23, 5, RespKind::R1);
        self.check(!d.got_resp, "ACMD23 answered");
        let d = self.cmd(13, rca, RespKind::R1);
        self.check(d.got_resp && d.arg & (1 << 22) != 0, "ILLEGAL_COMMAND after ACMD23");
        // CMD12 in the transfer state
        let d = self.cmd(12, 0, RespKind::R1b);
        self.check(d.got_resp && (d.arg >> 9) & 0xf == 4, "CMD12 in tran");
        // Video Speed Class: Set Free AU (SDUC: CMD22 supplies the upper address bits), then a Release DIR
        self.cmd22(1);
        let mut a20 = 7u32 << 28 | 1 << 27 | 0x40;
        if self.fault(PFault::Cmd20Rsvd) {
            a20 |= 1 << 22;
        }
        let d = self.cmd(20, a20, RespKind::R1b);
        self.check(d.got_resp, "CMD20 Set Free AU");
        self.cmd(20, 8u32 << 28 | 1 << 27, RespKind::R1b);
        // erase with the 38-bit addresses
        self.cmd22(1);
        self.cmd(32, 0x100, RespKind::R1);
        self.cmd22(1);
        self.cmd(33, 0x200, RespKind::R1);
        let d = self.cmd(38, 0, RespKind::R1b);
        self.check(d.got_resp && d.arg & (1 << 27) == 0, "CMD38");
    }

    pub fn extension(&mut self) {
        // General Information of function 0
        let mut a = Self::ext_arg(false, 0, false, 0, 0, 7);
        let d = self.rd(48, a, 512, 1);
        self.check(d.blocks.len() == 1 && d.blocks[0][1] == 1 && d.blocks[0][4] == PEF_FNO, "General Information");
        // Performance Enhancement function: support bytes
        a = Self::ext_arg(false, PEF_FNO, false, 0, 0, 15);
        if self.fault(PFault::ExtRsvdBit) {
            a |= 1 << 26;
        }
        let d = self.rd(48, a, 512, 1);
        self.check(d.blocks.len() == 1 && d.blocks[0][4] == 1 && d.blocks[0][6] == 7, "PEF support bytes");
        if self.fault(PFault::ExtIoFnoBit) {
            let a = Self::ext_arg(true, 1, false, 0, 0, 3);
            self.rd(48, a, 512, 1);
        }
        if self.fault(PFault::ExtCrossPage) {
            let a = Self::ext_arg(false, PEF_FNO, false, 0, 500, 100);
            self.rd(48, a, 512, 1);
        }
        // enable the cache, read it back
        if self.f != PFault::CqWithoutCache {
            let mut b = vec![0u8; 512];
            b[0] = 1;
            let a = Self::ext_arg(false, PEF_FNO, false, 0, 260, 0);
            let d = self.wr(49, a, vec![b]);
            self.check(d.got_resp && d.crc_status == vec![CRCST_OK], "CMD49 cache enable");
            let a = Self::ext_arg(false, PEF_FNO, false, 0, 260, 2);
            let d = self.rd(48, a, 512, 1);
            self.check(d.blocks.len() == 1 && d.blocks[0][0] & 1 == 1, "cache enable reads back");
        }
        // mask write of the (unused) FX_EVENT enable bits
        let mut b = vec![0u8; 512];
        b[0] = 0xff;
        let mut a = Self::ext_arg(false, PEF_FNO, true, 0, 257, 0) | 0x01 << 8;
        if self.fault(PFault::ExtMaskLen) {
            a |= 1 << 16;
        }
        self.wr(49, a, vec![b]);
        // flush the cache and wait for the end of it
        if self.f != PFault::CqWithoutCache {
            let mut b = vec![0u8; 512];
            b[0] = 1;
            let a = Self::ext_arg(false, PEF_FNO, false, 0, 261, 0);
            self.wr(49, a, vec![b]);
            self.l.idle(1_050 * MS_PS);
            let a = Self::ext_arg(false, PEF_FNO, false, 0, 261, 0);
            let d = self.rd(48, a, 512, 1);
            self.check(d.blocks.len() == 1 && d.blocks[0][0] & 1 == 0, "flush completed");
        }
    }

    fn task_addr_ext(&self) -> u32 {
        if self.sduc { 1 << 24 } else { 0 }
    }

    pub fn queue(&mut self) {
        let rca = u32::from(self.rca) << 16;
        // enable command queue
        let mut b = vec![0u8; 512];
        b[0] = 1;
        let a = Self::ext_arg(false, PEF_FNO, false, 0, 262, 0);
        self.wr(49, a, vec![b]);
        let e = self.task_addr_ext();
        // task 0: write 2 blocks, task 1: read 2 blocks
        self.cmd(44, e | 2, RespKind::R1);
        self.cmd(45, 0x40, RespKind::R1);
        self.cmd(44, 1 << 30 | e | 1 << 16 | 2, RespKind::R1);
        self.cmd(45, 0x50, RespKind::R1);
        // invalid submissions get no response: duplicate ID, ID beyond the depth, zero blocks
        let d = self.cmd(44, e | 2, RespKind::R1);
        self.check(!d.got_resp, "CMD44 task 0 again was answered");
        let d = self.cmd(44, e | 31 << 16 | 2, RespKind::R1);
        self.check(!d.got_resp, "CMD44 ID 31 was answered");
        let d = self.cmd(44, e | 2 << 16, RespKind::R1);
        self.check(!d.got_resp, "CMD44 with zero blocks was answered");
        // CMD45 that does not follow a valid CMD44
        let d = self.cmd(45, 0x60, RespKind::R1);
        self.check(!d.got_resp, "CMD45 without CMD44 was answered");
        // wait for the tasks to become ready, then read the task status
        self.l.idle(260 * MS_PS);
        let d = self.cmd(13, rca | 1 << 15, RespKind::R1);
        self.check(d.got_resp && d.arg & 3 == 3, "task status: tasks 0 and 1 ready");
        let d = self.rd(46, 1 << 16, 512, 2);
        self.check(d.got_resp && d.blocks.len() == 2 && d.blocks_crc_ok, "CMD46 data");
        let d = self.wr(47, 0, vec![blk(7), blk(8)]);
        self.check(d.got_resp && d.crc_status == vec![CRCST_OK; 2], "CMD47 data");
        // tasks that are not queued, commands outside the queue mode list
        let d = self.cmd(46, 5 << 16, RespKind::R1);
        self.check(!d.got_resp, "CMD46 of an unqueued task was answered");
        if self.sduc {
            self.cmd22(0);
        }
        let d = self.cmd(17, 0, RespKind::R1);
        self.check(!d.got_resp, "CMD17 in queue mode was answered");
        let d = self.cmd(13, rca, RespKind::R1);
        self.check(d.got_resp && (d.arg >> 9) & 0xf == 4, "CMD13 state CQ tran");
        // CMD43: an invalid operation code gets ERROR, an abort of an empty queue does not
        let d = self.cmd(43, 3, RespKind::R1b);
        self.check(d.got_resp && d.arg & (1 << 19) != 0, "CMD43 invalid operation code");
        let d = self.cmd(43, 1, RespKind::R1b);
        self.check(d.got_resp && d.arg & (1 << 19) == 0, "CMD43 abort of an empty queue");
        // disable the queue; the class 1 commands are illegal again
        let b = vec![0u8; 512];
        let a = Self::ext_arg(false, PEF_FNO, false, 0, 262, 0);
        self.wr(49, a, vec![b]);
        let d = self.cmd(44, e | 2, RespKind::R1);
        self.check(!d.got_resp, "CMD44 with the queue disabled was answered");
    }

    pub fn run(&mut self) -> Vec<String> {
        self.l.set_ff(10 * MS_PS);
        self.init();
        self.memory();
        self.extension();
        self.queue();
        std::mem::take(&mut self.errs)
    }
}
