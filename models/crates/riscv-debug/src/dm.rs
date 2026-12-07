// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The reference Debug Module (spec chapter 3) with a set of [`crate::hart::Hart`]s and a RAM: the register semantics of
//! `dmcontrol`, `dmstatus`, `hartinfo`, `haltsum*`, `hawindow*`, `abstractcs`, `command` (Access Register, Quick Access, Access
//! Memory), `abstractauto`, `data*`, `progbuf*`, `authdata`, `sbcs` and the system bus access block, `confstrptr*`, `nextdm`.
//!
//! It is a [`Dmi`] slave: the DTM calls [`Dmi::dmi_read`] / [`Dmi::dmi_write`]; [`DebugModule::tick`] advances the harts, the
//! abstract command engine and the system bus master by one clock. Every register access, system bus access and hart halt / resume
//! is also logged as an [`Event`] for the rule checker (white-box probes: what a real DM would expose on a debug port).
//!
//! Implementation choices are "defined here" where the spec leaves them open (it says so per item); [`Fault`] injects one
//! deliberate spec violation for the negative tests of the checker rules.

use crate::hart::{Bus, Flow, Hart, MEM_BASE, Mem, exc};
use crate::regs::{DmControl, addr, cause, cmderr, sberror};
use periph::Ps;

/// The DMI bus as the DM sees it (spec 3.1): read and write of 32-bit registers. `Err` is the DMI error response (dmistat 2).
pub trait Dmi {
    fn dmi_read(&mut self, a: u32) -> Result<u32, ()>;
    fn dmi_write(&mut self, a: u32, v: u32) -> Result<(), ()>;
    fn tick(&mut self, t: Ps);
}

/// One deliberate defect of the reference DM, for the negative tests of the rule checker (each is caught by exactly one rule).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Fault {
    None,
    /// haltreq is ignored.
    NoHalt,
    /// resumereq resumes even when haltreq is set in the same write.
    ResumeWithHaltreq,
    /// dpc is the next-next instruction when halting for haltreq.
    DpcWrong,
    /// dcsr.cause is 2 (trigger) for a halt request.
    WrongCause,
    /// A single step executes two instructions.
    StepTwo,
    /// Resuming leaves the pc one instruction past dpc.
    ResumePcWrong,
    /// A command written while cmderr is non-zero still starts.
    CmdWhileCmderr,
    /// A second error overwrites cmderr.
    CmderrOverwrite,
    /// Writing command while busy does not set cmderr = 1.
    NoBusyError,
    /// cmdtype 7 is accepted silently.
    UnsupportedCmdOk,
    /// A write to data0 is lost.
    DataLost,
    /// The command never completes (busy stuck).
    StuckBusy,
    /// abstractauto re-executes on the wrong word (data0 does not trigger).
    AutoexecIgnored,
    /// aarsize 5 (reserved) is accepted.
    BadAarsizeOk,
    /// A register number in 0x1040..0xbfff is accepted as a no-op.
    BadRegnoOk,
    /// anyhalted stays 0 while allhalted is 1.
    AllWithoutAny,
    /// dmstatus bit 21 (reserved) reads 1.
    ReservedBit,
    /// haltsum0 reads inverted.
    HaltsumWrong,
    /// dmstatus claims running although the hart is halted.
    StatusWrong,
    /// resumeack never reads 1 and resumes do not acknowledge.
    NoResumeack,
    /// ndmreset does not set havereset.
    NoHavereset,
    /// sbaccess = 4 (128 bit) is performed although unsupported.
    SbUnsupportedPerformed,
    /// sbautoincrement does not increment.
    SbNoAutoincrement,
    /// A bus access while sbbusy does not set sbbusyerror.
    SbBusyNoError,
    /// sberror clears itself when read.
    SbErrorNotSticky,
    /// sbreadonaddr is ignored.
    SbReadOnAddrOff,
    /// A write through sbdata0 goes to sbaddress + 4.
    SbWriteWrongAddr,
    /// sbreadondata is ignored.
    SbReadOnDataOff,
    /// An unimplemented register reads 0xdead.
    UnimplementedJunk,
    /// dmstatus.version = 0.
    VersionZero,
    /// haltreq reads back as written.
    WoReadback,
    /// hartsel reads back with bit 19 set.
    HartselNotMasked,
    /// An unauthenticated DM still reads data0.
    AuthLeak,
    /// dmactive = 0 does not reset data0 and cmderr.
    DmactiveNoReset,
    /// hawindow reads back bits that were never written.
    HawindowJunk,
    /// A system bus access is started although sberror / sbbusyerror is set.
    SbIgnoresError,
    /// A hart leaving reset ignores its halt-on-reset request.
    NoResetHalt,
    /// resumereq is ignored.
    ResumeIgnored,
    /// ackhavereset is ignored.
    AckIgnored,
    /// sbversion reads 5 (reserved).
    SbVersionWrong,
    /// dcsr.xdebugver reads 0 while the hart is halted.
    XdebugverWrong,
    /// progbufsize = 1 but impebreak = 0.
    ImpebreakWrong,
    /// datacount reads 13.
    DatacountBad,
    /// abstractcs.cmderr cleared by writing 0.
    CmderrNotW1c,
}

#[derive(Clone, Debug)]
pub struct SbCfg {
    /// Address width in bits (sbasize), at most 64 here.
    pub sbasize: u32,
    /// Bit n set: accesses of `1 << n` bytes are supported (sbaccess8 .. sbaccess128; only 8/16/32/64 bits are executed here).
    pub access_mask: u32,
    /// Ticks one bus access takes (sbbusy is high meanwhile).
    pub latency: u32,
}

#[derive(Clone, Debug)]
pub struct DmCfg {
    pub nharts: u32,
    /// HARTSELLEN: implemented bits of hartsel (0..=20).
    pub hartsellen: u32,
    pub datacount: u32,
    pub progbufsize: u32,
    pub impebreak: bool,
    /// Hart array mask register (hasel / hawindow) implemented.
    pub hawindow: bool,
    pub hasresethaltreq: bool,
    /// hartreset implemented.
    pub hartreset: bool,
    /// Authentication: the key that unlocks the DM (defined here: a write of the key to authdata).
    pub auth_key: Option<u32>,
    /// Access Register supports CSRs, aarpostincrement, postexec; Quick Access; Access Memory; abstractauto.
    pub abstract_csr: bool,
    pub abstract_postincrement: bool,
    pub quick_access: bool,
    pub abstract_mem: bool,
    pub abstractauto: bool,
    pub sb: Option<SbCfg>,
    /// Ticks an abstract command takes before its transfer happens.
    pub cmd_latency: u32,
    pub confstrptr: Option<u64>,
    pub nextdm: u32,
    pub mem_size: usize,
    /// Harts that exist but are unavailable (spec 3.4).
    pub unavailable: Vec<u32>,
    /// DMI addresses in `[lo, hi)` answer with a DMI error (dmistat 2). Defined here (the spec has no case for it).
    pub error_range: Option<(u32, u32)>,
    pub fault: Fault,
}

impl DmCfg {
    /// The reference configuration used by the tests and the SV comparison: 2 harts, 16 selectable, hart array mask, halt-on-reset,
    /// hart reset, 2 data registers, 4-word program buffer, every abstract command, 32-bit system bus.
    pub fn reference() -> DmCfg {
        DmCfg {
            nharts: 2,
            hartsellen: 4,
            datacount: 2,
            progbufsize: 4,
            impebreak: false,
            hawindow: true,
            hasresethaltreq: true,
            hartreset: true,
            auth_key: None,
            abstract_csr: true,
            abstract_postincrement: true,
            quick_access: true,
            abstract_mem: true,
            abstractauto: true,
            sb: Some(SbCfg { sbasize: 32, access_mask: 0b0_0111, latency: 2 }),
            cmd_latency: 2,
            confstrptr: None,
            nextdm: 0,
            mem_size: 0x4000,
            unavailable: Vec::new(),
            error_range: None,
            fault: Fault::None,
        }
    }
}

/// Where the data registers are shadowed in the hart's memory map (hartinfo.dataaddr = 0xfc0 sign-extended; defined here).
pub const DATA_WINDOW: u32 = 0xffff_ffc0;
pub const HARTINFO_DATAADDR: u32 = 0xfc0;

/// A snapshot of DM internals taken at a DMI access (the white-box probe of the checker).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Probe {
    pub cmd_busy: bool,
    /// Number of abstract commands started so far.
    pub cmd_starts: u64,
    pub sb_busy: bool,
    /// Number of system bus accesses performed so far.
    pub sb_accesses: u64,
    pub cmderr: u32,
    pub sberror: u32,
    pub sbbusyerror: bool,
    pub sbaddr: u64,
    /// Bit h: hart h halted / has resume ack / has havereset / exists and is available.
    pub halted: u64,
    pub resumeack: u64,
    pub havereset: u64,
    pub available: u64,
    /// Bit h: hart h exists (is not "nonexistent").
    pub exists: u64,
    /// The selection: hartsel, hasel and the hart array mask (first 64 harts).
    pub hartsel: u32,
    pub hasel: bool,
    pub hamask: u64,
    pub dmactive: bool,
    pub authenticated: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DmiEv {
    pub t: Ps,
    pub write: bool,
    pub addr: u32,
    pub wdata: u32,
    pub rdata: u32,
    pub pre: Probe,
    pub post: Probe,
}

/// Why a hart entered Debug Mode (what the model knows; spec 4.8.1 `cause` is what it reports).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reason {
    HaltReq,
    Ebreak,
    Step,
    ResetHalt,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Event {
    Dmi(DmiEv),
    /// A system bus access performed by the DM (`ok` false: the bus answered with an error).
    SbBus { t: Ps, write: bool, addr: u64, size: u32, data: u64, ok: bool },
    /// A hart entered Debug Mode: `pc` is the address of the next instruction (of the ebreak for Ebreak) when it did.
    Halt { t: Ps, hart: u32, reason: Reason, cause: u32, dcsr: u32, dpc: u32, pc: u32, instret: u64 },
    /// A hart left Debug Mode: `dpc` is the value at the resume request, `pc` the program counter after it.
    Resume { t: Ps, hart: u32, dpc: u32, pc: u32, step: bool, instret: u64 },
    /// A hart was reset.
    HartReset { t: Ps, hart: u32 },
}

#[derive(Clone, Debug)]
pub struct Slot {
    pub hart: Hart,
    pub haltreq: bool,
    pub resumeack: bool,
    pub havereset: bool,
    pub resethaltreq: bool,
    pub in_reset: bool,
    pub unavailable: bool,
    resume_wait: u32,
    stepping: bool,
    was_halted: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Phase {
    Xfer,
    Prog,
    QuickHalt,
    QuickProg,
}

#[derive(Clone, Copy, Debug)]
struct Exec {
    cmd: u32,
    phase: Phase,
    wait: u32,
    pb: u32,
    hart: usize,
    steps: u32,
}

#[derive(Clone, Copy, Debug)]
struct SbOp {
    write: bool,
    wait: u32,
    /// Increment the address when the access succeeded.
    inc: bool,
}

struct HartBus<'a> {
    mem: &'a mut Mem,
    data: &'a mut [u32; 12],
    datacount: u32,
    debug: bool,
}

impl Bus for HartBus<'_> {
    fn load(&mut self, a: u32, n: u32) -> Result<u32, u32> {
        if self.debug && a >= DATA_WINDOW && a < DATA_WINDOW + 4 * self.datacount {
            return Ok(self.data[((a - DATA_WINDOW) / 4) as usize]);
        }
        self.mem.read(a, n).ok_or(exc::LOAD_FAULT)
    }
    fn store(&mut self, a: u32, n: u32, v: u32) -> Result<(), u32> {
        if self.debug && a >= DATA_WINDOW && a < DATA_WINDOW + 4 * self.datacount {
            self.data[((a - DATA_WINDOW) / 4) as usize] = v;
            return Ok(());
        }
        if self.mem.write(a, n, v) { Ok(()) } else { Err(exc::STORE_FAULT) }
    }
}

#[derive(Debug)]
pub struct DebugModule {
    pub cfg: DmCfg,
    pub slots: Vec<Slot>,
    pub mem: Mem,
    pub events: Vec<Event>,
    pub now: Ps,
    dmactive: bool,
    ctl: DmControl,
    hawindowsel: u32,
    hamask: Vec<u32>,
    pub data: [u32; 12],
    pub progbuf: [u32; 16],
    abstractauto: u32,
    pub cmderr: u32,
    last_cmd: u32,
    busy: Option<Exec>,
    pub cmd_starts: u64,
    // system bus
    sb_readonaddr: bool,
    sb_access: u32,
    sb_autoinc: bool,
    sb_readondata: bool,
    pub sberror: u32,
    pub sbbusyerror: bool,
    pub sbaddr: [u32; 4],
    sbdata: [u32; 4],
    sb_op: Option<SbOp>,
    pub sb_accesses: u64,
    // authentication
    authenticated: bool,
    auth_cnt: u32,
    auth_pending: bool,
    hartreset_set: Vec<usize>,
}

impl DebugModule {
    pub fn new(cfg: DmCfg) -> DebugModule {
        assert!(cfg.hartsellen <= 20 && (1..=12).contains(&cfg.datacount) && cfg.progbufsize <= 16);
        let mut mem = Mem::new(MEM_BASE, cfg.mem_size);
        mem.base = MEM_BASE;
        let slots = (0..cfg.nharts)
            .map(|i| Slot {
                hart: Hart::new(i, MEM_BASE),
                haltreq: false,
                resumeack: false,
                havereset: false,
                resethaltreq: false,
                in_reset: false,
                unavailable: cfg.unavailable.contains(&i),
                resume_wait: 0,
                stepping: false,
                was_halted: false,
            })
            .collect();
        let words = (cfg.nharts as usize).div_ceil(32).max(1);
        let sb_access = if cfg.sb.is_some() { 2 } else { 0 };
        DebugModule {
            authenticated: cfg.auth_key.is_none(),
            cfg,
            slots,
            mem,
            events: Vec::new(),
            now: 0,
            dmactive: false,
            ctl: DmControl::default(),
            hawindowsel: 0,
            hamask: vec![0; words],
            data: [0; 12],
            progbuf: [0; 16],
            abstractauto: 0,
            cmderr: 0,
            last_cmd: 0,
            busy: None,
            cmd_starts: 0,
            sb_readonaddr: false,
            sb_access,
            sb_autoinc: false,
            sb_readondata: false,
            sberror: 0,
            sbbusyerror: false,
            sbaddr: [0; 4],
            sbdata: [0; 4],
            sb_op: None,
            sb_accesses: 0,
            auth_cnt: 0,
            auth_pending: false,
            hartreset_set: Vec::new(),
        }
    }

    fn f(&self, x: Fault) -> bool {
        self.cfg.fault == x
    }

    pub fn probe(&self) -> Probe {
        let mut p = Probe {
            cmd_busy: self.busy.is_some(),
            cmd_starts: self.cmd_starts,
            sb_busy: self.sb_op.is_some(),
            sb_accesses: self.sb_accesses,
            cmderr: self.cmderr,
            sberror: self.sberror,
            sbbusyerror: self.sbbusyerror,
            sbaddr: u64::from(self.sbaddr[0]) | u64::from(self.sbaddr[1]) << 32,
            dmactive: self.dmactive,
            authenticated: self.authenticated,
            hartsel: self.ctl.hartsel,
            hasel: self.ctl.hasel,
            ..Probe::default()
        };
        for (w, m) in self.hamask.iter().enumerate().take(2) {
            p.hamask |= u64::from(*m) << (32 * w);
        }
        for (i, s) in self.slots.iter().enumerate().take(64) {
            p.halted |= u64::from(s.hart.halted && !s.in_reset) << i;
            p.resumeack |= u64::from(s.resumeack) << i;
            p.havereset |= u64::from(s.havereset) << i;
            p.available |= u64::from(!s.in_reset && !s.unavailable) << i;
            p.exists |= 1 << i;
        }
        p
    }

    fn hartsel_mask(&self) -> u32 {
        if self.cfg.hartsellen == 0 { 0 } else { (1u32 << self.cfg.hartsellen) - 1 }
    }

    /// The currently selected harts (hartsel, plus the hart array mask when hasel is set), including non-existent indexes.
    pub fn selected(&self) -> Vec<usize> {
        let mut v = vec![self.ctl.hartsel as usize];
        if self.ctl.hasel && self.cfg.hawindow {
            for (w, m) in self.hamask.iter().enumerate() {
                for b in 0..32 {
                    let h = w * 32 + b;
                    if m >> b & 1 != 0 && !v.contains(&h) {
                        v.push(h);
                    }
                }
            }
        }
        v
    }

    fn set_cmderr(&mut self, e: u32) {
        if self.cmderr == 0 || self.f(Fault::CmderrOverwrite) {
            self.cmderr = e;
        }
    }

    // ------------------------------------------------------------------------------------------------------- DMI registers

    fn status(&self) -> u32 {
        let sel = self.selected();
        let n = self.cfg.nharts as usize;
        let st = |h: usize| -> u8 {
            // 0 nonexistent, 1 unavailable, 2 halted, 3 running
            if h >= n {
                0
            } else if self.slots[h].in_reset || self.slots[h].unavailable {
                1
            } else if self.slots[h].hart.halted {
                2
            } else {
                3
            }
        };
        let any = |s: u8| sel.iter().any(|&h| st(h) == s);
        let all = |s: u8| sel.iter().all(|&h| st(h) == s);
        let ex: Vec<usize> = sel.iter().copied().filter(|&h| h < n).collect();
        let anyhr = ex.iter().any(|&h| self.slots[h].havereset);
        let allhr = !ex.is_empty() && ex.iter().all(|&h| self.slots[h].havereset);
        let anyra = ex.iter().any(|&h| self.slots[h].resumeack);
        let allra = !ex.is_empty() && ex.iter().all(|&h| self.slots[h].resumeack);
        let b = |c: bool, bit: u32| u32::from(c) << bit;
        let impebreak = if self.f(Fault::ImpebreakWrong) { false } else { self.cfg.impebreak || self.cfg.progbufsize == 1 };
        let mut v = b(impebreak, 22)
            | b(allhr, 19)
            | b(anyhr, 18)
            | b(allra && !self.f(Fault::NoResumeack), 17)
            | b(anyra && !self.f(Fault::NoResumeack), 16)
            | b(all(0), 15)
            | b(any(0), 14)
            | b(all(1), 13)
            | b(any(1), 12)
            | b(all(3), 11)
            | b(any(3), 10)
            | b(all(2), 9)
            | b(any(2), 8)
            | b(self.authenticated, 7)
            | b(self.auth_cnt > 0, 6)
            | b(self.cfg.hasresethaltreq, 5)
            | b(self.cfg.confstrptr.is_some(), 4)
            | if self.f(Fault::VersionZero) { 0 } else { 2 };
        if self.f(Fault::AllWithoutAny) {
            v &= !(1 << 8);
        }
        if self.f(Fault::StatusWrong) {
            v = (v & !(0b11 << 10 | 0b11 << 8)) | b(all(2), 11) | b(any(2), 10);
        }
        if self.f(Fault::ReservedBit) {
            v |= 1 << 21;
        }
        if !self.authenticated {
            v &= 1 << 7 | 1 << 6 | 0xf;
        }
        v
    }

    fn haltsum(&self, level: u32) -> u32 {
        let n = self.cfg.nharts;
        let thr = [0u32, 32, 1024, 32768][level as usize];
        if level > 0 && n <= thr {
            return 0;
        }
        let hs = self.ctl.hartsel;
        let halted = |h: u32| h < n && self.slots[h as usize].hart.halted && !self.slots[h as usize].in_reset;
        let mut out = 0u32;
        for bit in 0..32u32 {
            let (lo, cnt) = match level {
                0 => (((hs >> 5) << 5) + bit, 1),
                1 => (((hs >> 10) << 10) + bit * 32, 32),
                2 => (((hs >> 15) << 15) + bit * 1024, 1024),
                _ => (bit * 32768, 32768),
            };
            let mut any = false;
            let mut h = lo;
            while h < lo + cnt && h < n {
                if halted(h) {
                    any = true;
                    break;
                }
                h += 1;
            }
            out |= u32::from(any) << bit;
        }
        if self.f(Fault::HaltsumWrong) && level == 0 {
            out = !out;
        }
        out
    }

    fn sbcs(&self) -> u32 {
        let Some(sb) = &self.cfg.sb else { return 0 };
        (if self.f(Fault::SbVersionWrong) { 5 } else { 1 }) << 29
            | u32::from(self.sbbusyerror) << 22
            | u32::from(self.sb_op.is_some()) << 21
            | u32::from(self.sb_readonaddr) << 20
            | self.sb_access << 17
            | u32::from(self.sb_autoinc) << 16
            | u32::from(self.sb_readondata) << 15
            | self.sberror << 12
            | sb.sbasize << 5
            | (sb.access_mask & 0x1f)
    }

    fn data_idx(&self, a: u32) -> Option<usize> {
        let i = (a - addr::DATA0) as usize;
        (i < self.cfg.datacount as usize).then_some(i)
    }

    fn autoexec(&mut self, bit: u32) {
        if self.cfg.abstractauto && self.abstractauto >> bit & 1 != 0 && !(bit == 0 && self.f(Fault::AutoexecIgnored)) {
            let c = self.last_cmd;
            self.start_command(c);
        }
    }

    fn busy_touch(&mut self) -> bool {
        if self.busy.is_some() {
            if !self.f(Fault::NoBusyError) {
                self.set_cmderr(cmderr::BUSY);
            }
            true
        } else {
            false
        }
    }

    fn read_inner(&mut self, a: u32) -> u32 {
        if !self.authenticated {
            return match a {
                addr::DMSTATUS => self.status(),
                addr::DMCONTROL => u32::from(self.dmactive),
                addr::DATA0 if self.f(Fault::AuthLeak) => self.data[0] | 0xa5a5,
                _ => 0,
            };
        }
        match a {
            addr::DATA0..=addr::DATA11 => {
                let Some(i) = self.data_idx(a) else { return 0 };
                if self.busy_touch() {
                    return self.data[i];
                }
                let v = self.data[i];
                self.autoexec(i as u32);
                v
            }
            addr::DMCONTROL => {
                let mut c = self.ctl;
                if self.f(Fault::HartselNotMasked) {
                    c.hartsel |= 0x8_0000;
                }
                let mut v = DmControl { haltreq: false, resumereq: false, ackhavereset: false, setresethaltreq: false, clrresethaltreq: false, ..c }.pack();
                if self.f(Fault::WoReadback) {
                    v |= u32::from(self.slots.get(self.ctl.hartsel as usize).is_some_and(|s| s.haltreq)) << 31;
                }
                v
            }
            addr::DMSTATUS => self.status(),
            addr::HARTINFO => (2 << 20) | (1 << 16) | (self.cfg.datacount << 12) | HARTINFO_DATAADDR,
            addr::HALTSUM0 => self.haltsum(0),
            addr::HALTSUM1 => self.haltsum(1),
            addr::HALTSUM2 => self.haltsum(2),
            addr::HALTSUM3 => self.haltsum(3),
            addr::HAWINDOWSEL if self.cfg.hawindow => self.hawindowsel,
            addr::HAWINDOW if self.cfg.hawindow => {
                let w = self.hamask.get(self.hawindowsel as usize).copied().unwrap_or(0);
                if self.f(Fault::HawindowJunk) { w | 0x8000_0000 } else { w }
            }
            addr::ABSTRACTCS => {
                let dc = if self.f(Fault::DatacountBad) { 13 } else { self.cfg.datacount };
                self.cfg.progbufsize << 24 | u32::from(self.busy.is_some()) << 12 | self.cmderr << 8 | dc
            }
            addr::ABSTRACTAUTO => self.abstractauto,
            addr::CONFSTRPTR0..=addr::CONFSTRPTR3 => match self.cfg.confstrptr {
                Some(p) => (p >> (32 * (a - addr::CONFSTRPTR0))) as u32,
                None => 0,
            },
            addr::NEXTDM => self.cfg.nextdm,
            addr::PROGBUF0..=addr::PROGBUF15 => {
                let i = (a - addr::PROGBUF0) as usize;
                if i >= self.cfg.progbufsize as usize {
                    return 0;
                }
                if self.busy_touch() {
                    return self.progbuf[i];
                }
                let v = self.progbuf[i];
                self.autoexec(16 + i as u32);
                v
            }
            addr::AUTHDATA => 0,
            addr::SBCS => {
                let v = self.sbcs();
                if self.f(Fault::SbErrorNotSticky) && self.sberror != 0 {
                    self.sberror = 0;
                }
                v
            }
            addr::SBADDRESS0..=addr::SBADDRESS2 | addr::SBADDRESS3 => self.sb_addr_read(a),
            addr::SBDATA0 => self.sbdata0_read(),
            addr::SBDATA1..=addr::SBDATA3 => {
                let i = (a - addr::SBDATA0) as usize;
                if self.cfg.sb.is_none() {
                    return 0;
                }
                if self.sb_op.is_some() {
                    self.sbbusyerror = true;
                }
                self.sbdata[i]
            }
            _ => {
                if self.f(Fault::UnimplementedJunk) && a == 0x7f {
                    0xdead
                } else {
                    0
                }
            }
        }
    }

    fn sb_addr_read(&self, a: u32) -> u32 {
        let Some(sb) = &self.cfg.sb else { return 0 };
        let i = match a {
            addr::SBADDRESS0 => 0,
            addr::SBADDRESS1 => 1,
            addr::SBADDRESS2 => 2,
            _ => 3,
        };
        if sb.sbasize <= 32 * i { 0 } else { self.sbaddr[i as usize] }
    }

    fn sb_size_ok(&self) -> bool {
        let Some(sb) = &self.cfg.sb else { return false };
        self.sb_access < 5 && sb.access_mask >> self.sb_access & 1 != 0
    }

    fn sbdata0_read(&mut self) -> u32 {
        if self.cfg.sb.is_none() {
            return 0;
        }
        if self.sb_op.is_some() {
            if !self.f(Fault::SbBusyNoError) {
                self.sbbusyerror = true;
            }
            return self.sbdata[0];
        }
        let v = self.sbdata[0];
        if self.sberror != 0 || self.sbbusyerror {
            return v;
        }
        if self.sb_readondata && !self.f(Fault::SbReadOnDataOff) {
            self.sb_start(false, self.sb_autoinc);
        }
        v
    }

    /// Start a bus access of the programmed size (spec 3.12.23: the size check happens when the access starts).
    fn sb_start(&mut self, write: bool, inc: bool) {
        let lat = self.cfg.sb.as_ref().map_or(0, |s| s.latency);
        if !self.sb_size_ok() && !(self.f(Fault::SbUnsupportedPerformed) && self.sb_access == 4) {
            self.sberror = sberror::SIZE;
            return;
        }
        self.sb_op = Some(SbOp { write, wait: lat, inc });
        if lat == 0 {
            self.sb_complete();
        }
    }

    fn sb_complete(&mut self) {
        let Some(op) = self.sb_op.take() else { return };
        let size = 1u32 << self.sb_access.min(3);
        let a = u64::from(self.sbaddr[0]) | u64::from(self.sbaddr[1]) << 32;
        let (a_eff, n) = if op.write && self.f(Fault::SbWriteWrongAddr) { (a + 4, size) } else { (a, size) };
        let mut ok = true;
        if !a_eff.is_multiple_of(u64::from(n)) {
            self.sberror = sberror::ALIGNMENT;
            ok = false;
        } else if op.write {
            let v = u64::from(self.sbdata[0]) | u64::from(self.sbdata[1]) << 32;
            let w = (v & if n >= 8 { u64::MAX } else { (1u64 << (8 * n)) - 1 }) as u32;
            let lo = self.mem.write(a_eff as u32, n.min(4), w);
            let hi = if n == 8 { self.mem.write(a_eff as u32 + 4, 4, self.sbdata[1]) } else { true };
            if !(lo && hi) {
                self.sberror = sberror::BAD_ADDRESS;
                ok = false;
            }
            let data = u64::from(self.sbdata[0]) | u64::from(self.sbdata[1]) << 32;
            self.events.push(Event::SbBus { t: self.now, write: true, addr: a_eff, size: n, data, ok });
        } else {
            match self.mem.read(a as u32, n.min(4)) {
                Some(v) => {
                    self.sbdata[0] = v;
                    let hi = if n == 8 { self.mem.read(a as u32 + 4, 4) } else { Some(0) };
                    match hi {
                        Some(h) => self.sbdata[1] = h,
                        None => {
                            self.sberror = sberror::BAD_ADDRESS;
                            ok = false;
                        }
                    }
                }
                None => {
                    self.sberror = sberror::BAD_ADDRESS;
                    ok = false;
                }
            }
            let data = u64::from(self.sbdata[0]) | u64::from(self.sbdata[1]) << 32;
            self.events.push(Event::SbBus { t: self.now, write: false, addr: a, size: n, data, ok });
        }
        self.sb_accesses += 1;
        if ok && op.inc && !self.f(Fault::SbNoAutoincrement) {
            let na = a + u64::from(n);
            self.sbaddr[0] = na as u32;
            self.sbaddr[1] = (na >> 32) as u32;
        }
    }

    fn write_inner(&mut self, a: u32, v: u32) {
        if !self.authenticated {
            match a {
                addr::DMCONTROL => self.write_dmcontrol(v),
                addr::AUTHDATA => self.write_authdata(v),
                _ => {}
            }
            return;
        }
        if !self.dmactive && a != addr::DMCONTROL && a != addr::AUTHDATA {
            return;
        }
        match a {
            addr::DATA0..=addr::DATA11 => {
                let Some(i) = self.data_idx(a) else { return };
                if self.busy_touch() {
                    return;
                }
                if !(i == 0 && self.f(Fault::DataLost)) {
                    self.data[i] = v;
                }
                self.autoexec(i as u32);
            }
            addr::DMCONTROL => self.write_dmcontrol(v),
            addr::HAWINDOWSEL if self.cfg.hawindow => {
                let words = self.hamask.len() as u32;
                let m = words.next_power_of_two() - 1;
                self.hawindowsel = (v & 0x7fff) & m;
                if self.hawindowsel >= words {
                    self.hawindowsel = 0;
                }
            }
            addr::HAWINDOW if self.cfg.hawindow => {
                let w = self.hawindowsel as usize;
                if w < self.hamask.len() {
                    let valid = if w + 1 == self.hamask.len() && !self.cfg.nharts.is_multiple_of(32) { (1u32 << (self.cfg.nharts % 32)) - 1 } else { u32::MAX };
                    self.hamask[w] = v & valid;
                }
            }
            addr::ABSTRACTCS => {
                if self.busy.is_some() {
                    self.set_cmderr(cmderr::BUSY);
                } else if self.f(Fault::CmderrNotW1c) {
                    self.cmderr = v >> 8 & 7;
                } else {
                    self.cmderr &= !(v >> 8 & 7);
                }
            }
            addr::COMMAND => {
                if self.busy_touch() {
                    return;
                }
                self.start_command(v);
            }
            addr::ABSTRACTAUTO => {
                if self.busy_touch() {
                    return;
                }
                if self.cfg.abstractauto {
                    let dm = (1u32 << self.cfg.datacount) - 1;
                    let pm = if self.cfg.progbufsize == 0 { 0 } else { ((1u32 << self.cfg.progbufsize) - 1) << 16 };
                    self.abstractauto = v & (dm | pm);
                }
            }
            addr::PROGBUF0..=addr::PROGBUF15 => {
                let i = (a - addr::PROGBUF0) as usize;
                if i >= self.cfg.progbufsize as usize {
                    return;
                }
                if self.busy_touch() {
                    return;
                }
                self.progbuf[i] = v;
                self.autoexec(16 + i as u32);
            }
            addr::AUTHDATA => self.write_authdata(v),
            addr::SBCS => {
                if self.cfg.sb.is_none() || self.sb_op.is_some() {
                    return;
                }
                self.sb_readonaddr = v >> 20 & 1 != 0;
                self.sb_access = v >> 17 & 7;
                self.sb_autoinc = v >> 16 & 1 != 0;
                self.sb_readondata = v >> 15 & 1 != 0;
                if v >> 22 & 1 != 0 {
                    self.sbbusyerror = false;
                }
                self.sberror &= !(v >> 12 & 7);
            }
            addr::SBADDRESS0 | addr::SBADDRESS1 | addr::SBADDRESS2 | addr::SBADDRESS3 => {
                let Some(sb) = self.cfg.sb.clone() else { return };
                let i = match a {
                    addr::SBADDRESS0 => 0usize,
                    addr::SBADDRESS1 => 1,
                    addr::SBADDRESS2 => 2,
                    _ => 3,
                };
                if sb.sbasize <= 32 * i as u32 {
                    return;
                }
                if self.sb_op.is_some() {
                    if !self.f(Fault::SbBusyNoError) {
                        self.sbbusyerror = true;
                    }
                    return;
                }
                self.sbaddr[i] = v;
                if i == 0 && self.sberror == 0 && !self.sbbusyerror && self.sb_readonaddr && !self.f(Fault::SbReadOnAddrOff) {
                    self.sb_start(false, self.sb_autoinc);
                }
            }
            addr::SBDATA0 => {
                if self.cfg.sb.is_none() {
                    return;
                }
                if self.sb_op.is_some() {
                    if !self.f(Fault::SbBusyNoError) {
                        self.sbbusyerror = true;
                    }
                    return;
                }
                if (self.sberror != 0 || self.sbbusyerror) && !self.f(Fault::SbIgnoresError) {
                    return;
                }
                self.sbdata[0] = v;
                self.sb_start(true, self.sb_autoinc);
            }
            addr::SBDATA1..=addr::SBDATA3 => {
                if self.cfg.sb.is_none() {
                    return;
                }
                if self.sb_op.is_some() {
                    self.sbbusyerror = true;
                    return;
                }
                self.sbdata[(a - addr::SBDATA0) as usize] = v;
            }
            _ => {}
        }
    }

    fn write_authdata(&mut self, v: u32) {
        if self.auth_cnt == 0
            && let Some(k) = self.cfg.auth_key
        {
            self.auth_cnt = 4;
            self.auth_pending = v == k;
        }
    }

    // --------------------------------------------------------------------------------------------------------- dmcontrol

    fn reset_dm(&mut self) {
        self.dmactive = false;
        self.ctl = DmControl::default();
        for s in &mut self.slots {
            s.haltreq = false;
            s.resethaltreq = false;
        }
        self.hawindowsel = 0;
        self.hamask.iter_mut().for_each(|m| *m = 0);
        if !self.f(Fault::DmactiveNoReset) {
            self.data = [0; 12];
            self.cmderr = 0;
        }
        self.progbuf = [0; 16];
        self.abstractauto = 0;
        self.last_cmd = 0;
        self.busy = None;
        self.sb_readonaddr = false;
        self.sb_access = if self.cfg.sb.is_some() { 2 } else { 0 };
        self.sb_autoinc = false;
        self.sb_readondata = false;
        self.sberror = 0;
        self.sbbusyerror = false;
        self.sbaddr = [0; 4];
        self.sbdata = [0; 4];
        self.sb_op = None;
        self.authenticated = self.cfg.auth_key.is_none();
        self.auth_cnt = 0;
        self.auth_pending = false;
        for h in std::mem::take(&mut self.hartreset_set) {
            self.leave_reset(h);
        }
        if self.ctl.ndmreset {
            self.ctl.ndmreset = false;
        }
        for h in 0..self.slots.len() {
            if self.slots[h].in_reset {
                self.leave_reset(h);
            }
        }
    }

    fn enter_reset(&mut self, h: usize) {
        let Some(s) = self.slots.get_mut(h) else { return };
        if s.in_reset {
            return;
        }
        s.was_halted = s.hart.halted;
        s.in_reset = true;
        s.resumeack = false;
        s.stepping = false;
        if !self.f(Fault::NoHavereset) {
            self.slots[h].havereset = true;
        }
        self.events.push(Event::HartReset { t: self.now, hart: h as u32 });
    }

    fn leave_reset(&mut self, h: usize) {
        let was_halted = self.slots[h].was_halted;
        self.slots[h].in_reset = false;
        let keep_cause = self.slots[h].hart.dcsr;
        self.slots[h].hart.reset();
        let s = &mut self.slots[h];
        if s.haltreq || (s.resethaltreq && self.cfg.fault != Fault::NoResetHalt) || was_halted {
            let rhr = s.resethaltreq && self.cfg.fault != Fault::NoResetHalt;
            let reason = if rhr { Reason::ResetHalt } else { Reason::HaltReq };
            let why = if rhr { cause::RESETHALTREQ } else if was_halted { (keep_cause >> 6) & 7 } else { cause::HALTREQ };
            let pc = s.hart.pc;
            s.hart.enter_debug(why, pc);
            let (dcsr, dpc, instret) = (s.hart.dcsr, s.hart.dpc, s.hart.instret);
            self.events.push(Event::Halt { t: self.now, hart: h as u32, reason, cause: why, dcsr, dpc, pc, instret });
        }
    }

    fn write_dmcontrol(&mut self, v: u32) {
        let w = DmControl::unpack(v);
        if !w.dmactive {
            self.reset_dm();
            return;
        }
        let was_active = self.dmactive;
        self.dmactive = true;
        if !self.authenticated {
            return;
        }
        let _ = was_active;
        let mask = self.hartsel_mask();
        self.ctl.hartsel = w.hartsel & mask;
        self.ctl.hasel = w.hasel && self.cfg.hawindow;
        let sel = self.selected();
        let n = self.slots.len();
        for &h in &sel {
            if h < n {
                if !self.f(Fault::NoHalt) {
                    self.slots[h].haltreq = w.haltreq;
                }
                if w.ackhavereset && !self.f(Fault::AckIgnored) {
                    self.slots[h].havereset = false;
                }
                if self.cfg.hasresethaltreq {
                    if w.clrresethaltreq {
                        self.slots[h].resethaltreq = false;
                    } else if w.setresethaltreq {
                        self.slots[h].resethaltreq = true;
                    }
                }
            }
        }
        if w.resumereq && (!w.haltreq || self.f(Fault::ResumeWithHaltreq)) {
            for &h in &sel {
                if h < n && !self.slots[h].in_reset {
                    self.slots[h].resumeack = false;
                    if self.slots[h].hart.halted && !self.f(Fault::ResumeIgnored) {
                        self.slots[h].resume_wait = 1;
                    }
                }
            }
        }
        // hartreset: R/W level; reset the harts selected when it rises, release them when it falls
        if self.cfg.hartreset {
            if w.hartreset && !self.ctl.hartreset {
                self.hartreset_set = sel.iter().copied().filter(|&h| h < n).collect();
                for h in self.hartreset_set.clone() {
                    self.enter_reset(h);
                }
            } else if !w.hartreset && self.ctl.hartreset {
                for h in std::mem::take(&mut self.hartreset_set) {
                    if self.slots[h].in_reset {
                        self.leave_reset(h);
                    }
                }
            }
            self.ctl.hartreset = w.hartreset;
        }
        if w.ndmreset && !self.ctl.ndmreset {
            for h in 0..n {
                self.enter_reset(h);
            }
        } else if !w.ndmreset && self.ctl.ndmreset {
            for h in 0..n {
                if self.slots[h].in_reset && !self.hartreset_set.contains(&h) {
                    self.leave_reset(h);
                }
            }
        }
        self.ctl.ndmreset = w.ndmreset;
    }

    // ------------------------------------------------------------------------------------------------------ abstract commands

    fn start_command(&mut self, cmd: u32) {
        if self.cmderr != 0 && self.f(Fault::CmderrOverwrite) {
            // the defect: a failing command overwrites the old error (valid commands are still inhibited)
            if let Some(e) = self.check_command(cmd, self.ctl.hartsel as usize) {
                self.cmderr = e;
            }
            return;
        }
        if self.cmderr != 0 && !self.f(Fault::CmdWhileCmderr) {
            return;
        }
        if self.busy.is_some() {
            self.set_cmderr(cmderr::BUSY);
            return;
        }
        self.last_cmd = cmd;
        let sel = self.ctl.hartsel as usize;
        if let Some(e) = self.check_command(cmd, sel) {
            self.set_cmderr(e);
            return;
        }
        self.cmd_starts += 1;
        let phase = if cmd >> 24 == 1 { Phase::QuickHalt } else { Phase::Xfer };
        self.busy = Some(Exec { cmd, phase, wait: self.cfg.cmd_latency, pb: 0, hart: sel, steps: 0 });
        if self.cfg.cmd_latency == 0 {
            self.step_cmd();
        }
    }

    fn hart_state_err(&self, sel: usize, need_halted: bool) -> Option<u32> {
        match self.slots.get(sel) {
            None => Some(cmderr::HALT_RESUME),
            Some(s) if s.in_reset || s.unavailable => Some(cmderr::HALT_RESUME),
            Some(s) if need_halted && !s.hart.halted => Some(cmderr::HALT_RESUME),
            Some(s) if !need_halted && s.hart.halted => Some(cmderr::HALT_RESUME),
            _ => None,
        }
    }

    fn check_command(&self, cmd: u32, sel: usize) -> Option<u32> {
        match cmd >> 24 {
            0 => {
                let (size, post, postexec, transfer) = (cmd >> 20 & 7, cmd >> 19 & 1 != 0, cmd >> 18 & 1 != 0, cmd >> 17 & 1 != 0);
                let regno = cmd & 0xffff;
                if cmd >> 23 & 1 != 0 {
                    return Some(cmderr::NOT_SUPPORTED);
                }
                if postexec && self.cfg.progbufsize == 0 {
                    return Some(cmderr::NOT_SUPPORTED);
                }
                if post && !self.cfg.abstract_postincrement {
                    return Some(cmderr::NOT_SUPPORTED);
                }
                if transfer {
                    if size != 2 && !(self.f(Fault::BadAarsizeOk) && size == 5) {
                        return Some(cmderr::NOT_SUPPORTED);
                    }
                    if regno < 0x1000 && !self.cfg.abstract_csr {
                        return Some(cmderr::NOT_SUPPORTED);
                    }
                }
                self.hart_state_err(sel, true).or_else(|| {
                    if !transfer {
                        return None;
                    }
                    match regno {
                        0..=0xfff => (!self.slots[sel].hart.csr_exists(regno as u16)).then_some(cmderr::EXCEPTION),
                        0x1000..=0x101f => None,
                        _ if self.f(Fault::BadRegnoOk) && (0x1040..=0xbfff).contains(&regno) => None,
                        _ => Some(cmderr::EXCEPTION),
                    }
                })
            }
            1 => {
                if !self.cfg.quick_access || self.cfg.progbufsize == 0 {
                    return Some(cmderr::NOT_SUPPORTED);
                }
                self.hart_state_err(sel, false)
            }
            2 => {
                if !self.cfg.abstract_mem || cmd >> 23 & 1 != 0 || cmd >> 20 & 7 > 2 {
                    return Some(cmderr::NOT_SUPPORTED);
                }
                self.hart_state_err(sel, true).map(|_| cmderr::HALT_RESUME)
            }
            7 if self.f(Fault::UnsupportedCmdOk) => None,
            _ => Some(cmderr::NOT_SUPPORTED),
        }
    }

    fn finish_cmd(&mut self, err: Option<u32>) {
        self.busy = None;
        if let Some(e) = err {
            self.set_cmderr(e);
        }
    }

    fn step_cmd(&mut self) {
        let Some(mut e) = self.busy else { return };
        if self.f(Fault::StuckBusy) {
            return;
        }
        let h = e.hart;
        match e.phase {
            Phase::Xfer => {
                let cmd = e.cmd;
                if cmd >> 24 == 7 {
                    self.finish_cmd(None);
                    return;
                }
                if cmd >> 24 == 2 {
                    let r = self.abstract_mem(cmd);
                    self.finish_cmd(r.err());
                    return;
                }
                let (post, postexec, transfer, write, regno) = (cmd >> 19 & 1 != 0, cmd >> 18 & 1 != 0, cmd >> 17 & 1 != 0, cmd >> 16 & 1 != 0, cmd & 0xffff);
                if transfer {
                    let hart = &mut self.slots[h].hart;
                    match regno {
                        0..=0xfff => {
                            if write {
                                hart.csr_write(regno as u16, self.data[0]);
                            } else {
                                self.data[0] = hart.csr_read(regno as u16).unwrap_or(0);
                            }
                        }
                        0x1000..=0x101f => {
                            let r = (regno - 0x1000) as usize;
                            if write {
                                if r != 0 {
                                    hart.x[r] = self.data[0];
                                }
                            } else {
                                self.data[0] = hart.x[r];
                            }
                        }
                        _ => {}
                    }
                }
                if post {
                    let nr = (regno + 1) & 0xffff;
                    self.last_cmd = self.last_cmd & !0xffff | nr;
                }
                if postexec {
                    e.phase = Phase::Prog;
                    e.pb = 0;
                    self.busy = Some(e);
                } else {
                    self.finish_cmd(None);
                }
            }
            Phase::QuickHalt => {
                let s = &mut self.slots[h];
                let pc = s.hart.pc;
                s.hart.enter_debug(cause::HALTREQ, pc);
                e.phase = Phase::QuickProg;
                e.pb = 0;
                self.busy = Some(e);
            }
            Phase::Prog | Phase::QuickProg => {
                e.steps += 1;
                let size = self.cfg.progbufsize;
                let inst = if e.pb < size {
                    Some(self.progbuf[e.pb as usize])
                } else if e.pb == size && (self.cfg.impebreak || size == 1) {
                    Some(0x0010_0073)
                } else {
                    None
                };
                let r = match inst {
                    None => Err(exc::ILLEGAL),
                    Some(i) => {
                        let mut bus = HartBus { mem: &mut self.mem, data: &mut self.data, datacount: self.cfg.datacount, debug: true };
                        self.slots[h].hart.exec(i, e.pb * 4, &mut bus, true)
                    }
                };
                let quick = e.phase == Phase::QuickProg;
                let end = |dm: &mut DebugModule, err: Option<u32>| {
                    if quick {
                        let s = &mut dm.slots[h];
                        s.hart.halted = false;
                        s.hart.pc = s.hart.dpc;
                    }
                    dm.finish_cmd(err);
                };
                match r {
                    Ok(Flow::Ebreak) => end(self, None),
                    Ok(Flow::Next(p)) if p % 4 == 0 && p / 4 <= size && e.steps < 4096 => {
                        e.pb = p / 4;
                        self.busy = Some(e);
                    }
                    Ok(Flow::Next(_)) => end(self, Some(cmderr::EXCEPTION)),
                    Err(_) => end(self, Some(cmderr::EXCEPTION)),
                }
            }
        }
    }

    fn abstract_mem(&mut self, cmd: u32) -> Result<(), u32> {
        let (size, post, write) = (cmd >> 20 & 7, cmd >> 19 & 1 != 0, cmd >> 16 & 1 != 0);
        let n = 1u32 << size;
        let a = self.data[1];
        if !a.is_multiple_of(n) {
            return Err(cmderr::BUS);
        }
        if write {
            if !self.mem.write(a, n, self.data[0]) {
                return Err(cmderr::BUS);
            }
        } else {
            self.data[0] = self.mem.read(a, n).ok_or(cmderr::BUS)?;
        }
        if post {
            self.data[1] = a.wrapping_add(n);
        }
        Ok(())
    }

    // ------------------------------------------------------------------------------------------------------------- clock

    fn halt_hart(&mut self, h: usize, reason: Reason, why: u32) {
        let s = &mut self.slots[h];
        let pc = s.hart.pc;
        let dpc = if self.cfg.fault == Fault::DpcWrong && reason == Reason::HaltReq { pc.wrapping_add(4) } else { pc };
        let why = if self.cfg.fault == Fault::WrongCause && reason == Reason::HaltReq { cause::TRIGGER } else { why };
        s.hart.enter_debug(why, dpc);
        if self.cfg.fault == Fault::XdebugverWrong {
            s.hart.dcsr &= 0x0fff_ffff;
        }
        s.stepping = false;
        let (dcsr, dpc, instret) = (s.hart.dcsr, s.hart.dpc, s.hart.instret);
        self.events.push(Event::Halt { t: self.now, hart: h as u32, reason, cause: why, dcsr, dpc, pc, instret });
    }

    fn resume_hart(&mut self, h: usize) {
        let fault = self.f(Fault::ResumePcWrong);
        let s = &mut self.slots[h];
        let dpc = s.hart.dpc;
        s.hart.halted = false;
        s.hart.pc = if fault { dpc.wrapping_add(4) } else { dpc };
        s.resumeack = true;
        s.stepping = s.hart.dcsr & crate::regs::Dcsr::STEP != 0;
        let (pc, step, instret) = (s.hart.pc, s.stepping, s.hart.instret);
        self.events.push(Event::Resume { t: self.now, hart: h as u32, dpc, pc, step, instret });
    }

    fn run_hart(&mut self, h: usize) {
        let ebreak_extra = self.f(Fault::StepTwo);
        let datacount = self.cfg.datacount;
        for round in 0..1 + usize::from(ebreak_extra && self.slots[h].stepping) {
            let s = &mut self.slots[h];
            if s.hart.halted {
                return;
            }
            let pc = s.hart.pc;
            let fetched = self.mem.read(pc, 4);
            let r = match fetched {
                Some(i) => {
                    let mut bus = HartBus { mem: &mut self.mem, data: &mut self.data, datacount, debug: false };
                    s.hart.exec(i, pc, &mut bus, false)
                }
                None => Err(1),
            };
            let stepping = s.stepping;
            let mut entered = false;
            match r {
                Ok(Flow::Next(p)) => {
                    s.hart.pc = p;
                    s.hart.instret += 1;
                }
                Ok(Flow::Ebreak) => {
                    if s.hart.dcsr & crate::regs::Dcsr::EBREAKM != 0 {
                        self.halt_hart(h, Reason::Ebreak, cause::EBREAK);
                        entered = true;
                    } else {
                        s.hart.trap(exc::BREAKPOINT, pc);
                        s.hart.instret += 1;
                    }
                }
                Err(c) => {
                    s.hart.trap(c, pc);
                    s.hart.instret += 1;
                }
            }
            if entered {
                return;
            }
            if stepping && (round == usize::from(ebreak_extra)) {
                self.halt_hart(h, Reason::Step, cause::STEP);
                return;
            }
        }
    }
}

impl Dmi for DebugModule {
    fn dmi_read(&mut self, a: u32) -> Result<u32, ()> {
        if self.cfg.error_range.is_some_and(|(lo, hi)| (lo..hi).contains(&a)) {
            return Err(());
        }
        let pre = self.probe();
        let v = self.read_inner(a);
        let post = self.probe();
        self.events.push(Event::Dmi(DmiEv { t: self.now, write: false, addr: a, wdata: 0, rdata: v, pre, post }));
        Ok(v)
    }

    fn dmi_write(&mut self, a: u32, v: u32) -> Result<(), ()> {
        if self.cfg.error_range.is_some_and(|(lo, hi)| (lo..hi).contains(&a)) {
            return Err(());
        }
        let pre = self.probe();
        self.write_inner(a, v);
        let post = self.probe();
        self.events.push(Event::Dmi(DmiEv { t: self.now, write: true, addr: a, wdata: v, rdata: 0, pre, post }));
        Ok(())
    }

    fn tick(&mut self, t: Ps) {
        self.now = t;
        if self.auth_cnt > 0 {
            self.auth_cnt -= 1;
            if self.auth_cnt == 0 && self.auth_pending {
                self.authenticated = true;
                self.auth_pending = false;
            }
        }
        for h in 0..self.slots.len() {
            let s = &mut self.slots[h];
            if s.in_reset || s.unavailable {
                continue;
            }
            if s.hart.halted {
                if s.resume_wait > 0 {
                    s.resume_wait -= 1;
                    if s.resume_wait == 0 {
                        self.resume_hart(h);
                    }
                }
            } else if s.haltreq {
                self.halt_hart(h, Reason::HaltReq, cause::HALTREQ);
            } else {
                self.run_hart(h);
            }
        }
        match &mut self.busy {
            Some(e) if e.wait > 0 => e.wait -= 1,
            Some(_) => self.step_cmd(),
            None => {}
        }
        match &mut self.sb_op {
            Some(o) if o.wait > 0 => {
                o.wait -= 1;
                if o.wait == 0 {
                    self.sb_complete();
                }
            }
            _ => {}
        }
    }
}
