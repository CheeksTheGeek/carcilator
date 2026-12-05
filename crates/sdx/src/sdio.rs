// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! An SDIO 3.00 card (command level, behind [`crate::eng::CardEng`]): CMD5 / R4 initialisation, CMD3 / CMD7, the CCCR, the FBR of its
//! functions, the CIS (common and per function), CMD52 (R5) and CMD53 (byte and block mode, fixed and incrementing address), level
//! sensitive interrupts on DAT1, I/O abort and suspend (bus release). Everything the (simplified) specification leaves open is "defined
//! here" (`docs/ref/sdx/README.md`): the function register map, the interrupt period, the read wait and resume sequences (not modelled).

use crate::cis;
use crate::eng::*;
use crate::fault::SFault;
use crate::wire::Ps;

/// Function register map of the model functions (defined here): `0x00` status (bit 0: interrupt cause), `0x01` acknowledge (write clears
/// the cause), `0x02` trigger (write 1 raises the cause), `0x20` FIFO port (fixed address), `0x1000 .. 0x1FFF` RAM.
pub const FN_STATUS: u32 = 0x00;
pub const FN_ACK: u32 = 0x01;
pub const FN_TRIGGER: u32 = 0x02;
pub const FN_FIFO: u32 = 0x20;
pub const FN_RAM: u32 = 0x1000;
pub const RAM_SIZE: usize = 0x1000;

#[derive(Clone, Debug)]
pub struct SdioCfg {
    /// Number of I/O functions (1 .. 7).
    pub nfunc: u8,
    /// Suspend / resume, read wait (SBS, SRW).
    pub sbs: bool,
    /// Block mode (SMB).
    pub smb: bool,
    /// CMD5 polls answered not ready.
    pub init_polls: u32,
    /// TPLFE_ENABLE_TIMEOUT_VAL in 10 ms steps and the time the card takes to set IORx.
    pub timeout: u16,
    pub ior_delay_ps: Ps,
    /// Access time of a CMD53 read and busy of a CMD53 write.
    pub access_ps: Ps,
    pub rca: u16,
    pub fault: SFault,
}

impl Default for SdioCfg {
    fn default() -> SdioCfg {
        SdioCfg { nfunc: 2, sbs: true, smb: true, init_polls: 2, timeout: 100, ior_delay_ps: 2_000_000_000, access_ps: 3_000_000, rca: 0x4567, fault: SFault::None }
    }
}

struct Xfer {
    f: u8,
    read: bool,
    addr: u32,
    fixed: bool,
    bs: usize,
    left: Option<u32>,
    halted: bool,
    suspend_req: bool,
    suspended: bool,
    /// The card claims to be suspended (BS clear) but keeps sending (fault `suspend_ignored`).
    fake: bool,
}

pub struct SdioDev {
    pub cfg: SdioCfg,
    now: Ps,
    ready: bool,
    polls: u32,
    rca: u16,
    ioe: u8,
    ioe_at: [Ps; 8],
    ien: u8,
    pend: [bool; 8],
    width: u8,
    cd_disable: bool,
    fs: u8,
    br: bool,
    blksz: [u16; 8],
    cis: Vec<u8>,
    ram: Vec<u8>,
    fifo_rd: u8,
    pub fifo_wr: Vec<u8>,
    xfer: Option<Xfer>,
    irq_edges: u32,
    hold: u32,
}

impl SdioDev {
    pub fn new(cfg: SdioCfg) -> SdioDev {
        let mut cis_space = vec![0u8; (cis::CIS_HI - cis::CIS_LO + 1) as usize];
        let mut put = |at: u32, b: &[u8]| cis_space[(at - cis::CIS_LO) as usize..][..b.len()].copy_from_slice(b);
        put(0x1000, &cis::common_cis());
        for f in 1..=cfg.nfunc {
            let mut c = cis::func_cis(f, 512, cfg.timeout);
            if f == 1 && cfg.fault == SFault::CisNoFuncid {
                c[0] = 0x80;
            }
            put(0x1000 + 0x100 * u32::from(f), &c);
        }
        if cfg.fault == SFault::CisBadChain {
            // the common CIS is a run of NULL tuples without CISTPL_END
            for b in &mut cis_space[0..0x100] {
                *b = 0;
            }
        }
        let polls = cfg.init_polls;
        SdioDev {
            cfg,
            now: 0,
            ready: false,
            polls,
            rca: 0,
            ioe: 0,
            ioe_at: [0; 8],
            ien: 0,
            pend: [false; 8],
            width: 0,
            cd_disable: false,
            fs: 0,
            br: false,
            blksz: [0; 8],
            cis: cis_space,
            ram: vec![0; RAM_SIZE],
            fifo_rd: 0,
            fifo_wr: Vec::new(),
            xfer: None,
            irq_edges: 0,
            hold: 0,
        }
    }

    fn fmask(&self) -> u8 {
        // bits 1 ..= nfunc
        (((1u16 << (self.cfg.nfunc + 1)) - 1) as u8) & !1
    }

    fn ior(&self) -> u8 {
        let mut v = 0u8;
        for f in 1..=self.cfg.nfunc {
            if self.ioe >> f & 1 != 0 && self.now >= self.ioe_at[f as usize] + self.cfg.ior_delay_ps && self.cfg.fault != SFault::IorNever {
                v |= 1 << f;
            }
        }
        v
    }

    fn pending_bits(&self) -> u8 {
        (1..=self.cfg.nfunc).fold(0u8, |a, f| a | u8::from(self.pend[f as usize]) << f)
    }

    pub fn irq_level(&self) -> bool {
        if self.cfg.fault == SFault::IrqDisabled {
            return self.pending_bits() != 0;
        }
        self.ien & 1 != 0 && self.pending_bits() & self.ien != 0
    }

    fn bs(&self) -> bool {
        self.xfer.as_ref().is_some_and(|x| x.f == self.fs && !x.suspended && !x.fake && (x.f == 0 || !x.halted))
    }

    fn reg_read(&mut self, f: u8, addr: u32) -> u8 {
        if f == 0 {
            return match addr {
                0x00 => {
                    if self.cfg.fault == SFault::CccrRevReserved { 0x53 } else { 0x43 }
                }
                0x01 => 0x03,
                0x02 => self.ioe | u8::from(self.cfg.fault == SFault::CccrRfuSet),
                0x03 => self.ior(),
                0x04 => self.ien,
                0x05 => self.pending_bits(),
                0x07 => self.width | u8::from(self.cd_disable) << 7,
                0x08 => 0x01 | u8::from(self.cfg.smb) << 1 | u8::from(self.cfg.sbs) << 2 | u8::from(self.cfg.sbs) << 3,
                0x09 => 0x00,
                0x0A => 0x10,
                0x0B => 0x00,
                0x0C => {
                    if self.cfg.sbs {
                        u8::from(self.bs()) | u8::from(self.br) << 1
                    } else {
                        0
                    }
                }
                0x0D => self.fs,
                0x0E => (0..=7).fold(0u8, |a, n| a | u8::from(self.xfer.as_ref().is_some_and(|x| x.f == n && !x.suspended)) << n),
                0x10 => self.blksz[0] as u8,
                0x11 => (self.blksz[0] >> 8) as u8,
                0x100..=0x7FF => {
                    let n = (addr >> 8) as usize;
                    if n > self.cfg.nfunc as usize {
                        return 0;
                    }
                    match addr & 0xff {
                        0x09 => 0x00,
                        0x0A => 0x10 + n as u8,
                        0x10 => self.blksz[n] as u8,
                        0x11 => (self.blksz[n] >> 8) as u8,
                        _ => 0,
                    }
                }
                cis::CIS_LO..=cis::CIS_HI => self.cis[(addr - cis::CIS_LO) as usize],
                _ => 0,
            };
        }
        match addr {
            FN_STATUS => u8::from(self.pend[f as usize]),
            FN_FIFO => {
                self.fifo_rd = self.fifo_rd.wrapping_add(1);
                self.fifo_rd
            }
            a if (FN_RAM..FN_RAM + RAM_SIZE as u32).contains(&a) => self.ram[(a - FN_RAM) as usize],
            _ => 0,
        }
    }

    fn reg_write(&mut self, f: u8, addr: u32, v: u8) {
        if f == 0 {
            match addr {
                0x02 => {
                    let new = v & self.fmask();
                    for n in 1..=7u8 {
                        if new >> n & 1 != 0 && self.ioe >> n & 1 == 0 {
                            self.ioe_at[n as usize] = self.now;
                        }
                    }
                    self.ioe = new;
                }
                0x04 => self.ien = v & (self.fmask() | 1),
                0x06 => {
                    if v & 8 != 0 {
                        self.ioe = 0;
                        if self.cfg.fault != SFault::ResetNonzero {
                            self.ien = 0;
                        }
                        self.pend = [false; 8];
                        self.xfer = None;
                        self.ready = false;
                        self.polls = self.cfg.init_polls;
                    }
                    let asx = v & 7;
                    if v & 8 == 0 && self.cfg.fault != SFault::AbortIgnored
                        && let Some(x) = self.xfer.as_mut()
                            && x.f == asx {
                                x.halted = true;
                            }
                }
                0x07 => {
                    self.width = v & 3;
                    self.cd_disable = v & 0x80 != 0;
                }
                0x0C => {
                    if !self.cfg.sbs {
                        return;
                    }
                    self.br = v & 2 != 0;
                    if self.br {
                        let sel = self.fs;
                        if let Some(x) = self.xfer.as_mut() {
                            if x.f == sel {
                                if x.f == 0 && self.cfg.fault != SFault::Fn0Suspended {
                                    // an access to the CIA cannot be suspended: the request is cancelled, BS stays set
                                    self.br = false;
                                } else {
                                    x.suspend_req = true;
                                }
                            } else {
                                self.br = false;
                            }
                        } else {
                            self.br = false;
                        }
                    }
                }
                0x0D => self.fs = v & 0x8f,
                0x10 => self.blksz[0] = self.blksz[0] & 0xff00 | u16::from(v),
                0x11 => self.blksz[0] = self.blksz[0] & 0x00ff | u16::from(v) << 8,
                0x100..=0x7FF => {
                    let n = (addr >> 8) as usize;
                    if n <= self.cfg.nfunc as usize {
                        match addr & 0xff {
                            0x10 => self.blksz[n] = self.blksz[n] & 0xff00 | u16::from(v),
                            0x11 => self.blksz[n] = self.blksz[n] & 0x00ff | u16::from(v) << 8,
                            _ => {}
                        }
                    }
                }
                _ => {}
            }
            return;
        }
        match addr {
            FN_ACK => {
                if v & 1 != 0 {
                    let was = self.irq_level();
                    self.pend[f as usize] = false;
                    if was && self.cfg.fault == SFault::IrqClearSlow {
                        self.hold = 200;
                    }
                }
            }
            FN_TRIGGER => {
                if v & 1 != 0 {
                    self.pend[f as usize] = true;
                    self.irq_edges = 0;
                }
            }
            FN_FIFO => self.fifo_wr.push(v),
            a if (FN_RAM..FN_RAM + RAM_SIZE as u32).contains(&a) => self.ram[(a - FN_RAM) as usize] = v,
            _ => {}
        }
    }

    fn r5(&self, flags: u8, data: u8) -> Rsp {
        let mut fl = flags;
        if self.cfg.fault == SFault::R5Rfu {
            fl |= 4;
        }
        Rsp::F48 { idx: 0, arg: u32::from(fl) << 8 | u32::from(data), fixed: false }
    }

    fn r5_idx(&self, idx: u8, flags: u8, data: u8) -> Rsp {
        match self.r5(flags, data) {
            Rsp::F48 { arg, fixed, .. } => Rsp::F48 { idx, arg, fixed },
            r => r,
        }
    }

    fn state_flags(&self) -> u8 {
        if self.xfer.as_ref().is_some_and(|x| !x.halted && !x.suspended) { 2 << 4 } else { 1 << 4 }
    }

    fn cmd5(&mut self, arg: u32) -> Reply {
        let ocr = arg & 0x00ff_ffff;
        if ocr != 0 {
            if self.polls > 0 {
                self.polls -= 1;
            } else {
                self.ready = true;
            }
        }
        let mut r4: u32 = u32::from(self.ready) << 31 | u32::from(self.cfg.nfunc) << 28 | 0x00ff_8000;
        if self.cfg.fault == SFault::R4Stuff {
            r4 |= 1 << 25;
        }
        let mut r = Reply::new(Rsp::F48 { idx: 5, arg: r4, fixed: true });
        r.ncr = 5;
        r
    }

    fn cmd52(&mut self, arg: u32) -> Reply {
        let (rw, f, raw, addr, data) = (arg >> 31 != 0, ((arg >> 28) & 7) as u8, arg & (1 << 27) != 0, (arg >> 9) & 0x1ffff, arg as u8);
        if f > self.cfg.nfunc {
            let flag = if self.cfg.fault == SFault::FnErrorMissing { 0 } else { 2 };
            return Reply::new(self.r5_idx(52, self.state_flags() | flag, 0));
        }
        let out = if rw {
            self.reg_write(f, addr, data);
            if raw {
                self.reg_read(f, addr)
            } else if self.cfg.fault == SFault::R5RawWrong {
                data ^ 0xff
            } else {
                data
            }
        } else {
            self.reg_read(f, addr)
        };
        Reply::new(self.r5_idx(52, self.state_flags(), out))
    }

    fn cmd53(&mut self, arg: u32) -> Reply {
        let (rw, f, block, op, addr, count) = (arg >> 31 != 0, ((arg >> 28) & 7) as u8, arg & (1 << 27) != 0, arg & (1 << 26) != 0, (arg >> 9) & 0x1ffff, arg & 0x1ff);
        if f > self.cfg.nfunc {
            return Reply::new(self.r5_idx(53, self.state_flags() | 2, 0));
        }
        let bs = if block { usize::from(self.blksz[f as usize]) } else if count == 0 { 512 } else { count as usize };
        if bs == 0 || bs > 512 {
            return Reply::new(self.r5_idx(53, self.state_flags() | 8, 0));
        }
        let left = if block { if count == 0 { None } else { Some(count) } } else { Some(1) };
        self.xfer = Some(Xfer { f, read: !rw, addr, fixed: !op, bs, left, halted: false, suspend_req: false, suspended: false, fake: false });
        let r = self.r5_idx(53, 2 << 4, 0);
        if rw {
            Reply::with(r, Data::Write)
        } else {
            let mut x = Reply::with(r, Data::Read);
            x.rd_delay_ps = if self.cfg.fault == SFault::AccessSlow { 1_000_000_000_000 + 1_000_000_000 } else { self.cfg.access_ps };
            x
        }
    }
}

impl Dev for SdioDev {
    fn tick(&mut self, t: Ps) {
        self.now = t;
    }

    fn wide(&self) -> bool {
        self.width == 2
    }

    fn command(&mut self, idx: u8, arg: u32, crc_ok: bool) -> Reply {
        if !crc_ok {
            return Reply::none();
        }
        match idx {
            0 => {
                self.ready = false;
                self.polls = self.cfg.init_polls;
                self.ioe = 0;
                self.ien = 0;
                self.pend = [false; 8];
                self.width = 0;
                self.xfer = None;
                Reply::none()
            }
            5 => self.cmd5(arg),
            3 if self.ready => {
                self.rca = self.cfg.rca;
                let mut r = Reply::new(Rsp::F48 { idx: 3, arg: u32::from(self.rca) << 16, fixed: false });
                r.ncr = 5;
                r
            }
            7 if self.ready => {
                if (arg >> 16) as u16 == self.rca {
                    Reply::new(Rsp::R1b { idx: 7, arg: 0, busy: 0 })
                } else {
                    Reply::none()
                }
            }
            52 => self.cmd52(arg),
            53 => self.cmd53(arg),
            _ => Reply::none(),
        }
    }

    fn read_block(&mut self) -> Option<Vec<u8>> {
        let (f, bs, fixed, addr, done) = {
            let x = self.xfer.as_mut()?;
            if !x.read || x.halted || x.suspended {
                return None;
            }
            if x.suspend_req {
                self.br = false;
                x.suspend_req = false;
                if self.cfg.fault == SFault::SuspendIgnored {
                    x.fake = true;
                } else {
                    x.suspended = true;
                    return None;
                }
            }
            let a = x.addr;
            if !x.fixed {
                x.addr += x.bs as u32;
            }
            let done = match &mut x.left {
                Some(n) => {
                    *n -= 1;
                    *n == 0
                }
                None => false,
            };
            (x.f, x.bs, x.fixed, a, done)
        };
        let mut b = Vec::with_capacity(bs);
        for i in 0..bs {
            let a = if fixed { addr } else { addr + i as u32 };
            b.push(self.reg_read(f, a));
        }
        if done {
            self.xfer = None;
        }
        Some(b)
    }

    fn write_len(&self) -> usize {
        self.xfer.as_ref().map_or(512, |x| x.bs)
    }

    fn write_block(&mut self, data: &[u8], crc_ok: bool) -> WrAck {
        if !crc_ok {
            return WrAck::CrcError;
        }
        let Some((f, fixed, addr)) = self.xfer.as_ref().filter(|x| !x.read).map(|x| (x.f, x.fixed, x.addr)) else { return WrAck::Ignored };
        for (i, &b) in data.iter().enumerate() {
            let a = if fixed { addr } else { addr + i as u32 };
            self.reg_write(f, a, b);
        }
        let x = self.xfer.as_mut().expect("xfer");
        if !x.fixed {
            x.addr += data.len() as u32;
        }
        let done = match &mut x.left {
            Some(n) => {
                *n -= 1;
                *n == 0
            }
            None => false,
        };
        if done || x.halted {
            self.xfer = None;
        }
        let busy = if self.cfg.fault == SFault::AccessBusyLong { 1_000_000_000_000 + 1_000_000_000 } else { self.cfg.access_ps };
        WrAck::Accepted { busy }
    }

    fn busy_done(&mut self) {}

    fn write_active(&self) -> bool {
        self.xfer.as_ref().is_some_and(|x| !x.read && !x.halted)
    }

    fn dat1(&mut self, in_data: bool) -> Option<bool> {
        let level = self.irq_level();
        if self.hold > 0 && !level {
            self.hold -= 1;
            return Some(false);
        }
        if !level {
            return None;
        }
        self.irq_edges += 1;
        if self.cfg.fault == SFault::IrqReleasedEarly && self.irq_edges > 40 {
            return None;
        }
        if self.wide() && in_data {
            return None;
        }
        Some(false)
    }
}
