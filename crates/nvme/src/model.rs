// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The behavioural NVMe controller: properties (Base 2.1 3.1.4), enable / reset / shutdown (3.5, 3.6, 3.7), queues (3.3), PRP / SGL
//! data transfers (4.3), the Admin command set (chapter 5) and the NVM command set (NVM Command Set 1.1 chapter 3), MSI / MSI-X / pin
//! interrupts with coalescing (Transport 1.3 3.5). One async engine ([`Ctrl::run`]) over a [`Dma`] port: every await completes at once
//! in unit tests and stays pending over the bus pins in the Carcilator foreign module.

use crate::cmd::*;
use crate::mem::{Dma, yield_now};
use crate::regs::*;
use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap, VecDeque};
use std::rc::Rc;

/// How the host receives interrupts (Transport 1.3 3.5).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum IntrMode {
    Pin,
    Msi,
    Msix,
}

#[derive(Clone, Debug)]
pub struct NvmeCfg {
    pub mqes: u16,
    pub dstrd: u8,
    pub to: u8,
    pub mpsmin: u8,
    pub mpsmax: u8,
    pub cqr: bool,
    /// Interrupt vectors the host has allocated (MSI / MSI-X): Create I/O Completion Queue accepts IV below this.
    pub nvec: u16,
    /// Namespace 1 size in logical blocks of the current format.
    pub nsze: u64,
    pub rdy_clks: u32,
    pub shutdown_clks: u32,
    /// Maximum Data Transfer Size (Figure 312 MDTS, in units of the minimum page size).
    pub mdts: u8,
    /// I/O queue pairs the controller offers (1-based).
    pub max_ioq: u16,
    pub intr: IntrMode,
    pub nn: u32,
    /// The MSI-X Table and PBA live in BAR 0 at `MSIX_TABLE` / `MSIX_PBA` and the controller sends its own messages from them
    /// (defined here: the xdma AXI Bridge has no MSI-X table, the user logic owns it).
    pub msix_table: bool,
}

impl Default for NvmeCfg {
    fn default() -> NvmeCfg {
        NvmeCfg { mqes: 63, dstrd: 1, to: 1, mpsmin: 0, mpsmax: 4, cqr: true, nvec: 4, nsze: 2048, rdy_clks: 40, shutdown_clks: 30, mdts: 3, max_ioq: 4, intr: IntrMode::Msix, nn: 2, msix_table: false }
    }
}

/// A controller defect (each breaks exactly one rule of `checker::Rule` towards the driver).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub enum ModelFault {
    #[default]
    None,
    /// CSTS.RDY rises later than the CAP.TO window after CC.EN is set.
    RdyLate,
    /// CSTS.RDY falls later than the CAP.TO window after CC.EN is cleared.
    RdyClearLate,
    /// CSTS.SHST never reaches 10b within the window after CC.SHN is written.
    ShutdownLate,
    /// AQA reads 0 after a Controller Reset (the reset clears the Admin Queue properties).
    ResetClearsAq,
    /// CAP reserved bit 62 reads 1.
    CapReserved,
    /// VS reads a version the specification does not define.
    BadVersion,
    /// A completion queue entry is posted with a Phase Tag equal to the previous pass.
    PhaseNotInverted,
    /// The SQ Identifier of a completion is wrong.
    WrongSqid,
    /// The Command Identifier of a completion names no outstanding command.
    UnknownCid,
    /// SQ Head Pointer beyond the queue.
    SqhdBeyond,
    /// A status the specification does not define.
    StatusBogus,
    /// Completion queue entry Dword 1 (reserved) is not zero.
    Dw1Nonzero,
    /// A Read returns data other than what was written.
    ReadWrongData,
    /// A Compare reports the wrong result.
    CompareWrong,
    /// A command inside the namespace is rejected with LBA Out of Range (the last block).
    RangeOffByOne,
    /// An interrupt for a vector no completion queue with unacknowledged entries uses.
    SpuriousIrq,
    /// An interrupt on a vector the host masked (INTMS).
    IgnoreMask,
    /// An interrupt for a completion queue created with interrupts disabled (IEN = 0).
    IrqWhenDisabled,
    /// Coalesced entries never raise an interrupt when the threshold is not reached (the Aggregation Time is ignored).
    NoCoalesceTimer,
    /// The wrong status for an invalid command (a wrong code where the specification names one).
    WrongStatusInvalid,
    /// Identify Controller: SQES / CQES do not name 64 / 16 byte entries.
    IdentifyBadEntrySize,
    /// Set Features Number of Queues allocates more queues than the controller reported it can.
    NumQueuesMore,
    /// Get Log Page SMART: Host Read Commands reads 0.
    SmartCounters,
    /// A Create I/O queue command that must fail succeeds (QID 0 / duplicate / too many).
    QidNotChecked,
    /// The Asynchronous Event Request completion has a reserved event type.
    AerBadType,
    /// A message is sent for an MSI-X vector whose table mask bit is set.
    MsixMaskIgnored,
    /// The PBA bit of a vector whose message is held back by its mask bit stays 0.
    MsixPbaNotSet,
    /// A held message is lost when its vector is unmasked.
    MsixUnmaskLost,
    /// The controller fetches the entries of a non-contiguous Submission Queue as if the queue were contiguous (it ignores the PRP List
    /// after the first page).
    QueueListIgnored,
}

impl ModelFault {
    pub const ALL: &'static [ModelFault] = &[
        ModelFault::RdyLate,
        ModelFault::RdyClearLate,
        ModelFault::ShutdownLate,
        ModelFault::ResetClearsAq,
        ModelFault::CapReserved,
        ModelFault::BadVersion,
        ModelFault::PhaseNotInverted,
        ModelFault::WrongSqid,
        ModelFault::UnknownCid,
        ModelFault::SqhdBeyond,
        ModelFault::StatusBogus,
        ModelFault::Dw1Nonzero,
        ModelFault::ReadWrongData,
        ModelFault::CompareWrong,
        ModelFault::RangeOffByOne,
        ModelFault::SpuriousIrq,
        ModelFault::IgnoreMask,
        ModelFault::IrqWhenDisabled,
        ModelFault::NoCoalesceTimer,
        ModelFault::WrongStatusInvalid,
        ModelFault::IdentifyBadEntrySize,
        ModelFault::NumQueuesMore,
        ModelFault::SmartCounters,
        ModelFault::QidNotChecked,
        ModelFault::AerBadType,
        ModelFault::MsixMaskIgnored,
        ModelFault::MsixPbaNotSet,
        ModelFault::MsixUnmaskLost,
        ModelFault::QueueListIgnored,
    ];
    pub fn parse(s: &str) -> Option<ModelFault> {
        if s == "None" {
            return Some(ModelFault::None);
        }
        ModelFault::ALL.iter().copied().find(|f| format!("{f:?}") == s)
    }
}

#[derive(Clone, Debug)]
struct Sq {
    pages: Vec<u64>,
    contig: bool,
    size: u16,
    cqid: u16,
    head: u16,
    tail: u16,
    aborted_deleted: bool,
}

#[derive(Clone, Debug)]
struct Cq {
    pages: Vec<u64>,
    contig: bool,
    size: u16,
    tail: u16,
    head: u16,
    phase: bool,
    ien: bool,
    iv: u16,
    /// Entries posted since the last interrupt on this queue's vector (coalescing).
    agg: u32,
}

#[derive(Clone, Debug)]
struct Features {
    arbitration: u32,
    power: u32,
    temp_th: u32,
    err_rec: u32,
    vwc: u32,
    irq_coal: u32,
    /// Coalescing disable (CD) per vector.
    irq_cd: HashMap<u16, bool>,
    write_atom: u32,
    aec: u32,
    nsq: u16,
    ncq: u16,
    nq_set: bool,
}

impl Features {
    fn new(cfg: &NvmeCfg) -> Features {
        Features { arbitration: 0, power: 0, temp_th: 0x0157, err_rec: 0, vwc: 1, irq_coal: 0, irq_cd: HashMap::new(), write_atom: 0, aec: 0, nsq: cfg.max_ioq - 1, ncq: cfg.max_ioq - 1, nq_set: false }
    }
}

#[derive(Clone, Debug)]
struct Ns {
    /// Block size as a power of two, and the capacity in blocks of the current format.
    lbads: u8,
    nsze: u64,
    /// LBA format index in use.
    fmt: u8,
    blocks: BTreeMap<u64, Vec<u8>>,
}

pub const LBAF_DS: [u8; 2] = [9, 12];

impl Ns {
    fn block(&self, lba: u64) -> Vec<u8> {
        self.blocks.get(&lba).cloned().unwrap_or_else(|| vec![0; 1 << self.lbads])
    }
}

/// An in-flight Asynchronous Event Request.
#[derive(Clone, Copy, Debug)]
struct Aer {
    sq: u16,
    cid: u16,
}

mod cmds;

pub struct Ctrl {
    pub cfg: NvmeCfg,
    pub fault: ModelFault,
    now: u64,
    cc: u32,
    rdy: bool,
    shst: u32,
    aqa: u32,
    asq: u64,
    acq: u64,
    intms: u32,
    rdy_at: Option<(u64, bool)>,
    shn_at: Option<u64>,
    sqs: BTreeMap<u16, Sq>,
    cqs: BTreeMap<u16, Cq>,
    rr: u16,
    feat: Features,
    ns: Vec<Ns>,
    /// Interrupt messages to deliver (vector numbers); the foreign wrapper / test pops them.
    pub irq: VecDeque<u16>,
    /// Pin-based interrupt wire level (IS register non-zero).
    pub wire: bool,
    is: u32,
    timers: HashMap<u16, u64>,
    aers: VecDeque<Aer>,
    aer_events: VecDeque<u32>,
    err_log: Vec<[u8; 64]>,
    err_count: u64,
    reads: u64,
    writes: u64,
    cmds: u64,
    pub completions: u64,
    outstanding_aborts: u32,
    aborted: VecDeque<(Aer, u16)>,
    /// Test hook state: BAR offsets 0xf00 + 4 * code.
    hooks: [u32; 4],
    /// MSI-X Table entries (address low, address high, data, vector control) and the Pending Bit Array (`cfg.msix_table`).
    msix_tbl: Vec<[u32; 4]>,
    msix_pba: u64,
    /// Vectors whose message is held back by a mask bit (the PBA bit unless a defect hides it).
    msix_held: u64,
}

impl Ctrl {
    pub fn new(cfg: NvmeCfg) -> Ctrl {
        let nvec = if cfg.msix_table { cfg.nvec as usize } else { 0 };
        let ns1 = Ns { lbads: LBAF_DS[0], nsze: cfg.nsze, fmt: 0, blocks: BTreeMap::new() };
        let feat = Features::new(&cfg);
        Ctrl {
            cfg,
            fault: ModelFault::None,
            now: 0,
            cc: 0,
            rdy: false,
            shst: 0,
            aqa: 0,
            asq: 0,
            acq: 0,
            intms: 0,
            rdy_at: None,
            shn_at: None,
            sqs: BTreeMap::new(),
            cqs: BTreeMap::new(),
            rr: 0,
            feat,
            ns: vec![ns1],
            irq: VecDeque::new(),
            wire: false,
            is: 0,
            timers: HashMap::new(),
            aers: VecDeque::new(),
            aer_events: VecDeque::new(),
            err_log: Vec::new(),
            err_count: 0,
            reads: 0,
            writes: 0,
            cmds: 0,
            completions: 0,
            outstanding_aborts: 0,
            aborted: VecDeque::new(),
            hooks: [0; 4],
            msix_tbl: vec![[0, 0, 0, 1]; nvec],
            msix_pba: 0,
            msix_held: 0,
        }
    }

    /// The message of MSI-X vector `v` (address, data) as the host programmed it; `None` when the entry was never programmed.
    pub fn msix_message(&self, v: u16) -> Option<(u64, u32)> {
        let e = self.msix_tbl.get(v as usize)?;
        let a = u64::from(e[1]) << 32 | u64::from(e[0]);
        (a != 0).then_some((a, e[2]))
    }

    fn msix_slot(&self, off: u64) -> Option<(usize, usize)> {
        if !self.cfg.msix_table || off < MSIX_TABLE || off >= MSIX_TABLE + 16 * self.msix_tbl.len() as u64 {
            return None;
        }
        Some((((off - MSIX_TABLE) / 16) as usize, (((off - MSIX_TABLE) % 16) / 4) as usize))
    }

    /// An MSI-X message for `v` is due: sent, or held back while the vector is masked (Transport 1.4 3.5, MSI-X Based Behavior).
    fn msix_send(&mut self, v: u16) {
        let masked = self.msix_tbl.get(v as usize).is_none_or(|e| e[3] & 1 != 0);
        if !masked || self.fault == ModelFault::MsixMaskIgnored {
            self.irq.push_back(v);
        } else {
            self.msix_held |= 1 << (v % 64);
            if self.fault != ModelFault::MsixPbaNotSet {
                self.msix_pba |= 1 << (v % 64);
            }
        }
    }

    pub fn cap(&self) -> Cap {
        Cap {
            mqes: self.cfg.mqes,
            cqr: self.cfg.cqr,
            ams: 0,
            to: self.cfg.to,
            dstrd: self.cfg.dstrd,
            nssrs: false,
            css: 1,
            mpsmin: self.cfg.mpsmin,
            mpsmax: self.cfg.mpsmax,
            cmbs: false,
            pmrs: false,
            crms: 1,
        }
    }

    fn page(&self) -> u64 {
        1u64 << (12 + cc::mps(self.cc))
    }

    fn enabled(&self) -> bool {
        self.cc & cc::EN != 0
    }

    /// The controller processes commands (RDY set, not shut down).
    fn running(&self) -> bool {
        self.enabled() && self.rdy && self.shst == 0
    }

    // ------------------------------------------------------------------------------------------------------------------------------
    // registers
    // ------------------------------------------------------------------------------------------------------------------------------

    pub fn mmio_read(&mut self, off: u64) -> u32 {
        match off {
            0x00 => self.cap().encode() as u32,
            0x04 => (self.cap().encode() >> 32) as u32 | if self.fault == ModelFault::CapReserved { 1 << 30 } else { 0 },
            VS => {
                if self.fault == ModelFault::BadVersion {
                    0x0003_0507
                } else {
                    0x0002_0100
                }
            }
            INTMS | INTMC => self.intms,
            CC => self.cc,
            CSTS => u32::from(self.rdy) | self.shst << 2,
            AQA => self.aqa,
            ASQ => self.asq as u32,
            0x2c => (self.asq >> 32) as u32,
            ACQ => self.acq as u32,
            0x34 => (self.acq >> 32) as u32,
            o if self.msix_slot(o).is_some() => {
                let (e, d) = self.msix_slot(o).unwrap();
                self.msix_tbl[e][d]
            }
            o if self.cfg.msix_table && (MSIX_PBA..MSIX_PBA + 8 * self.msix_tbl.len().div_ceil(64) as u64).contains(&o) => {
                (self.msix_pba >> (8 * (o - MSIX_PBA))) as u32
            }
            o if o >= DOORBELLS => 0,
            o if (HOOK_BASE..HOOK_BASE + 16).contains(&o) => self.hooks[((o - HOOK_BASE) / 4) as usize],
            _ => 0,
        }
    }

    pub fn mmio_write(&mut self, off: u64, v: u32) {
        match off {
            INTMS => {
                self.intms |= v;
                self.irq_recompute(None);
            }
            INTMC => {
                self.intms &= !v;
                self.irq_recompute(None);
            }
            CC => self.write_cc(v),
            AQA => self.aqa = v & 0x0fff_0fff,
            ASQ => self.asq = (self.asq & !0xffff_ffff) | (v as u64 & !0xfff),
            0x2c => self.asq = (self.asq & 0xffff_ffff) | (v as u64) << 32,
            ACQ => self.acq = (self.acq & !0xffff_ffff) | (v as u64 & !0xfff),
            0x34 => self.acq = (self.acq & 0xffff_ffff) | (v as u64) << 32,
            o if self.msix_slot(o).is_some() => {
                let (e, d) = self.msix_slot(o).unwrap();
                if d == 3 {
                    let was = self.msix_tbl[e][3] & 1 != 0;
                    self.msix_tbl[e][3] = v & 1;
                    let bit = 1u64 << (e % 64);
                    if was && v & 1 == 0 && self.msix_held & bit != 0 {
                        self.msix_held &= !bit;
                        self.msix_pba &= !bit;
                        if self.fault != ModelFault::MsixUnmaskLost {
                            self.irq.push_back(e as u16);
                        }
                    }
                } else {
                    self.msix_tbl[e][d] = if d == 0 { v & !3 } else { v };
                }
            }
            o if self.cfg.msix_table && (MSIX_PBA..MSIX_PBA + 8 * self.msix_tbl.len().div_ceil(64) as u64).contains(&o) => {}
            o if o >= DOORBELLS => self.doorbell(o, v),
            o if (HOOK_BASE..HOOK_BASE + 16).contains(&o) => {
                self.hooks[((o - HOOK_BASE) / 4) as usize] = v;
                if o == HOOK_BASE && v == 1 {
                    // test hook: a Namespace Attribute Changed notice (event type 2, information 0, log page 4)
                    self.aer_events.push_back(0x0004_0002);
                }
            }
            _ => {}
        }
    }

    fn write_cc(&mut self, v: u32) {
        let old = self.cc;
        let v = v & 0x00ff_fff1;
        self.cc = v;
        let (oe, ne) = (old & cc::EN != 0, v & cc::EN != 0);
        if !oe && ne {
            // enable: the Admin queues come into being from AQA / ASQ / ACQ
            self.shst = 0;
            self.shn_at = None;
            let sqs = (self.aqa & 0xfff) as u16 + 1;
            let cqs = (self.aqa >> 16 & 0xfff) as u16 + 1;
            let page = self.page();
            let _ = page;
            self.sqs.clear();
            self.cqs.clear();
            self.sqs.insert(0, Sq { pages: vec![self.asq], contig: true, size: sqs, cqid: 0, head: 0, tail: 0, aborted_deleted: false });
            self.cqs.insert(0, Cq { pages: vec![self.acq], contig: true, size: cqs, tail: 0, head: 0, phase: true, ien: true, iv: 0, agg: 0 });
            let d = if self.fault == ModelFault::RdyLate { 16 * TO_UNIT_CLKS } else { self.cfg.rdy_clks as u64 };
            self.rdy_at = Some((self.now + d, true));
        } else if oe && !ne {
            // Controller Reset (Base 2.1 3.7.2): queues deleted, features back to their defaults, RDY falls once ready to be re-enabled
            self.reset_state();
            let d = if self.fault == ModelFault::RdyClearLate { 16 * TO_UNIT_CLKS } else { self.cfg.rdy_clks as u64 };
            self.rdy_at = Some((self.now + d, false));
            if self.fault == ModelFault::ResetClearsAq {
                self.aqa = 0;
                self.asq = 0;
                self.acq = 0;
            }
        }
        if cc::shn(v) != 0 && ne && cc::shn(old) == 0 && self.shst == 0 {
            self.shst = 1;
            self.shn_at = Some(self.now + if self.fault == ModelFault::ShutdownLate { 16 * TO_UNIT_CLKS } else { self.cfg.shutdown_clks as u64 });
        }
    }

    fn reset_state(&mut self) {
        self.sqs.clear();
        self.cqs.clear();
        self.feat = Features::new(&self.cfg);
        self.aers.clear();
        self.aer_events.clear();
        self.is = 0;
        self.wire = false;
        self.timers.clear();
        self.irq.clear();
        self.outstanding_aborts = 0;
    }

    /// One controller clock.
    pub fn clock(&mut self) {
        self.now += 1;
        if let Some((t, to)) = self.rdy_at {
            if self.now >= t {
                self.rdy = to;
                self.rdy_at = None;
            }
        }
        if let Some(t) = self.shn_at {
            if self.now >= t {
                self.shst = 2;
                self.shn_at = None;
            }
        }
        // coalescing timers
        let due: Vec<u16> = self.timers.iter().filter(|(_, t)| self.now >= **t).map(|(v, _)| *v).collect();
        for v in due {
            self.timers.remove(&v);
            if self.fault != ModelFault::NoCoalesceTimer {
                self.fire_vector(v);
            }
        }
    }

    fn doorbell(&mut self, off: u64, v: u32) {
        let stride = 4u64 << self.cfg.dstrd;
        let rel = off - DOORBELLS;
        if rel % stride != 0 {
            return;
        }
        let idx = rel / stride;
        let qid = (idx / 2) as u16;
        let val = (v & 0xffff) as u16;
        if idx & 1 == 0 {
            let bad = match self.sqs.get_mut(&qid) {
                None => return,
                Some(q) if val >= q.size => true,
                Some(q) => {
                    q.tail = val;
                    false
                }
            };
            if bad {
                self.invalid_doorbell(qid, true);
            }
        } else {
            let bad = match self.cqs.get_mut(&qid) {
                None => return,
                Some(q) if val >= q.size => true,
                Some(q) => {
                    q.head = val;
                    false
                }
            };
            if bad {
                self.invalid_doorbell(qid, false);
            } else {
                self.irq_recompute(None);
                // the host is processing completions on this vector: restart the aggregation of that vector
                if let Some(cq) = self.cqs.get(&qid) {
                    if cq.tail == cq.head {
                        let iv = cq.iv;
                        self.timers.remove(&iv);
                    }
                }
            }
        }
    }

    /// Invalid Doorbell Write Value (Base 2.1 3.3.1.2): an asynchronous event when an AER is outstanding; an SQ then consumes no more commands.
    fn invalid_doorbell(&mut self, qid: u16, sq: bool) {
        if sq {
            if let Some(q) = self.sqs.get_mut(&qid) {
                q.aborted_deleted = true;
            }
        }
        // event type 0 (Error status), information 0 (Write to Invalid Doorbell Register), log page 1
        self.aer_events.push_back(0x0001_0000);
        self.err_count += 1;
    }

    // ------------------------------------------------------------------------------------------------------------------------------
    // interrupts (Transport 1.3 3.5)
    // ------------------------------------------------------------------------------------------------------------------------------

    fn irq_status(&self) -> u32 {
        let mut s = 0u32;
        for (&id, cq) in &self.cqs {
            let _ = id;
            if cq.ien && cq.tail != cq.head && cq.iv < 32 {
                s |= 1 << cq.iv;
            }
        }
        s & !self.intms
    }

    /// Pin / MSI behaviour: edge-or-level from the IS register (Transport Figure 9).
    fn irq_recompute(&mut self, _why: Option<u16>) {
        if self.cfg.intr == IntrMode::Msix {
            return;
        }
        let new = self.irq_status();
        let old = self.is;
        self.is = new;
        self.wire = new != 0;
        if new == 0 {
            return;
        }
        let added = new & !old;
        let cleared_some = old & !new != 0;
        if self.cfg.intr == IntrMode::Msi && (added != 0 || cleared_some) {
            let v = (new & if added != 0 { added } else { new }).trailing_zeros() as u16;
            self.irq.push_back(v);
        }
    }

    /// Drop the queued messages of vectors INTMS masks (pin / MSI): a masked vector sends nothing (Transport 3.5.1); the pending
    /// status stays in the IS register and a message goes out when the vector is unmasked.
    pub fn irq_prune(&mut self) {
        if self.cfg.intr != IntrMode::Msix && self.fault != ModelFault::IgnoreMask {
            let mask = self.intms;
            self.irq.retain(|&v| v >= 32 || mask >> v & 1 == 0);
        }
    }

    fn deliver(&mut self, v: u16) {
        match self.cfg.intr {
            IntrMode::Msix if self.cfg.msix_table => self.msix_send(v),
            IntrMode::Msix => self.irq.push_back(v),
            _ => {
                // pin / MSI: the message is driven by the IS register (irq_recompute); a masked vector produces nothing
                if self.fault == ModelFault::IgnoreMask && self.intms & (1 << v) != 0 {
                    self.irq.push_back(v);
                }
            }
        }
    }

    fn fire_vector(&mut self, v: u16) {
        for cq in self.cqs.values_mut() {
            if cq.iv == v {
                cq.agg = 0;
            }
        }
        self.deliver(v);
    }

    /// A completion was posted to `cqid`.
    fn posted(&mut self, cqid: u16, status: Status) {
        let (ien, iv, size) = match self.cqs.get(&cqid) {
            Some(c) => (c.ien, c.iv, c.size),
            None => return,
        };
        let _ = size;
        if !ien {
            if self.fault == ModelFault::IrqWhenDisabled && cqid != 0 {
                self.irq.push_back(iv);
            }
            self.irq_recompute(None);
            return;
        }
        if self.cfg.intr != IntrMode::Msix {
            self.irq_recompute(None);
            if self.fault == ModelFault::IgnoreMask && self.intms >> iv & 1 != 0 {
                self.irq.push_back(iv);
            }
            if self.fault == ModelFault::SpuriousIrq && cqid != 0 {
                self.irq.push_back(self.cfg.nvec.saturating_sub(1).max(1));
            }
            return;
        }
        // MSI-X: aggregation applies to the I/O queues (not the Admin queue, not errors: Base 2.1 5.1.25.2.2, Transport 3.5)
        let thr = (self.feat.irq_coal & 0xff) + 1;
        let time = self.feat.irq_coal >> 8 & 0xff;
        let cd = self.feat.irq_cd.get(&iv).copied().unwrap_or(false);
        if cqid == 0 || cd || time == 0 || (self.feat.irq_coal & 0xff) == 0 && time == 0 || status != Status::SUCCESS {
            self.fire_vector(iv);
        } else {
            let c = self.cqs.get_mut(&cqid).unwrap();
            c.agg += 1;
            let agg: u32 = self.cqs.values().filter(|c| c.iv == iv).map(|c| c.agg).sum();
            if agg >= thr {
                self.timers.remove(&iv);
                self.fire_vector(iv);
            } else {
                let t = self.now + time as u64 * AGG_UNIT_CLKS;
                self.timers.entry(iv).or_insert(t);
            }
        }
        if self.fault == ModelFault::SpuriousIrq && cqid != 0 {
            self.irq.push_back(self.cfg.nvec.saturating_sub(1).max(1));
        }
    }

    // ------------------------------------------------------------------------------------------------------------------------------
    // queue addressing
    // ------------------------------------------------------------------------------------------------------------------------------

    fn qaddr(pages: &[u64], contig: bool, page: u64, idx: u64, ent: u64) -> u64 {
        let byte = idx * ent;
        if contig { pages[0] + byte } else { pages[(byte / page) as usize] + byte % page }
    }

    /// Pick the next submission queue entry to fetch (round robin over the queues with work); consumes it.
    fn next_job(&mut self) -> Option<(u16, u64, u16)> {
        if !self.running() {
            return None;
        }
        let ids: Vec<u16> = self.sqs.keys().copied().collect();
        let n = ids.len();
        let start = ids.iter().position(|&i| i > self.rr).unwrap_or(0);
        for k in 0..n {
            let id = ids[(start + k) % n];
            let (cqid, head, tail, dead) = {
                let q = &self.sqs[&id];
                (q.cqid, q.head, q.tail, q.aborted_deleted)
            };
            if head == tail || dead {
                continue;
            }
            // Completion Queue flow control (Base 2.1 3.3.1.2.1): do not consume entries whose completion has no room
            if let Some(c) = self.cqs.get(&cqid) {
                if (c.tail + 1) % c.size == c.head {
                    continue;
                }
            }
            let page = self.page();
            let q = self.sqs.get_mut(&id).unwrap();
            let addr = Self::qaddr(&q.pages, q.contig || self.fault == ModelFault::QueueListIgnored, page, head as u64, 64);
            q.head = (head + 1) % q.size;
            self.rr = id;
            return Some((id, addr, q.head));
        }
        None
    }

    /// The engine: fetch commands, execute, post completions.
    pub async fn run<D: Dma>(rc: &Rc<RefCell<Ctrl>>, dma: &mut D) {
        loop {
            yield_now().await;
            let job = rc.borrow_mut().next_job();
            if let Some((sq, addr, head)) = job {
                let mut raw = [0u8; 64];
                dma.read(addr, &mut raw).await;
                let sqe = Sqe::from_bytes(&raw);
                let (status, dw0, hold) = Ctrl::exec(rc, dma, sq, &sqe).await;
                if let Some(h) = hold {
                    // an Asynchronous Event Request stays outstanding
                    rc.borrow_mut().aers.push_back(h);
                } else {
                    Ctrl::complete(rc, dma, sq, head, sqe.cid, dw0, status).await;
                }
                loop {
                    let a = rc.borrow_mut().aborted.pop_front();
                    match a {
                        Some((a, h)) => Ctrl::complete(rc, dma, a.sq, h, a.cid, 0, Status::ABORT_BY_REQUEST).await,
                        None => break,
                    }
                }
            }
            Ctrl::complete_aers(rc, dma).await;
        }
    }

    /// Post any pending asynchronous events against outstanding AER commands.
    async fn complete_aers<D: Dma>(rc: &Rc<RefCell<Ctrl>>, dma: &mut D) {
        loop {
            let next = {
                let mut c = rc.borrow_mut();
                if c.aers.is_empty() || c.aer_events.is_empty() {
                    None
                } else {
                    let a = c.aers.pop_front().unwrap();
                    let mut ev = c.aer_events.pop_front().unwrap();
                    if c.fault == ModelFault::AerBadType {
                        ev = (ev & !7) | 5;
                    }
                    let head = c.sqs.get(&a.sq).map_or(0, |q| q.head);
                    Some((a, ev, head))
                }
            };
            match next {
                Some((a, ev, head)) => Ctrl::complete(rc, dma, a.sq, head, a.cid, ev, Status::SUCCESS).await,
                None => break,
            }
        }
    }

    async fn complete<D: Dma>(rc: &Rc<RefCell<Ctrl>>, dma: &mut D, sq: u16, head: u16, cid: u16, dw0: u32, status: Status) {
        // wait for room in the Completion Queue
        let cqid = rc.borrow().sqs.get(&sq).map_or(0, |q| q.cqid);
        loop {
            {
                let c = rc.borrow();
                match c.cqs.get(&cqid) {
                    None => return,
                    Some(q) if (q.tail + 1) % q.size != q.head => break,
                    _ => {}
                }
                if !c.enabled() {
                    return;
                }
            }
            yield_now().await;
        }
        let (addr, bytes) = {
            let mut c = rc.borrow_mut();
            let page = c.page();
            let f = c.fault;
            let size_sq = c.sqs.get(&sq).map_or(1, |q| q.size);
            let q = c.cqs.get_mut(&cqid).unwrap();
            let addr = Ctrl::qaddr(&q.pages, q.contig, page, q.tail as u64, 16);
            let mut e = Cqe { dw0, dw1: 0, sqhd: head, sqid: sq, cid, phase: q.phase, status: Some(status) };
            match f {
                ModelFault::WrongSqid => e.sqid = sq.wrapping_add(1),
                ModelFault::UnknownCid => e.cid = cid ^ 0x4000,
                ModelFault::SqhdBeyond => e.sqhd = size_sq.wrapping_add(1),
                ModelFault::StatusBogus => e.status = Some(Status::new(0, 0x7f)),
                ModelFault::Dw1Nonzero => e.dw1 = 0xdead_0001,
                ModelFault::PhaseNotInverted if q.tail == 0 && !q.phase => e.phase = true,
                _ => {}
            }
            q.tail += 1;
            if q.tail == q.size {
                q.tail = 0;
                q.phase = !q.phase;
            }
            c.completions += 1;
            (addr, e.to_bytes())
        };
        dma.write(addr, &bytes).await;
        rc.borrow_mut().posted(cqid, status);
    }

    // ------------------------------------------------------------------------------------------------------------------------------
    // data transfers
    // ------------------------------------------------------------------------------------------------------------------------------

    async fn segments<D: Dma>(rc: &Rc<RefCell<Ctrl>>, dma: &mut D, sqe: &Sqe, len: usize, read_dir: bool) -> Result<Vec<Seg>, Status> {
        let page = rc.borrow().page();
        struct R<'a, D: Dma>(&'a mut D);
        impl<D: Dma> Rd for R<'_, D> {
            async fn rd(&mut self, addr: u64, len: usize) -> Vec<u8> {
                let mut v = vec![0u8; len];
                self.0.read(addr, &mut v).await;
                v
            }
        }
        let mut r = R(dma);
        if sqe.uses_sgl() {
            sgl_segments(&mut r, sqe.dptr(), len, true, 0, read_dir).await.map_err(sgl_status)
        } else if sqe.psdt != 0 {
            Err(Status::INVALID_FIELD)
        } else {
            prp_segments(&mut r, sqe.prp1, sqe.prp2, len, page).await.map_err(prp_status)
        }
    }

    /// Controller to host.
    async fn to_host<D: Dma>(rc: &Rc<RefCell<Ctrl>>, dma: &mut D, sqe: &Sqe, data: &[u8]) -> Status {
        let segs = match Ctrl::segments(rc, dma, sqe, data.len(), true).await {
            Ok(s) => s,
            Err(e) => return e,
        };
        let mut off = 0usize;
        for s in segs {
            if !s.bucket {
                dma.write(s.addr, &data[off..off + s.len]).await;
            }
            off += s.len;
        }
        Status::SUCCESS
    }

    /// Host to controller.
    async fn from_host<D: Dma>(rc: &Rc<RefCell<Ctrl>>, dma: &mut D, sqe: &Sqe, len: usize) -> Result<Vec<u8>, Status> {
        let segs = Ctrl::segments(rc, dma, sqe, len, false).await?;
        let mut out = vec![0u8; len];
        let mut off = 0usize;
        for s in segs {
            if !s.bucket {
                dma.read(s.addr, &mut out[off..off + s.len]).await;
                off += s.len;
            }
        }
        Ok(out)
    }

    // ------------------------------------------------------------------------------------------------------------------------------
    // command execution
    // ------------------------------------------------------------------------------------------------------------------------------

    async fn exec<D: Dma>(rc: &Rc<RefCell<Ctrl>>, dma: &mut D, sq: u16, sqe: &Sqe) -> (Status, u32, Option<Aer>) {
        rc.borrow_mut().cmds += 1;
        let (st, dw0, hold) = if sq == 0 { Ctrl::admin(rc, dma, sqe).await } else { let (s, d) = Ctrl::io(rc, dma, sqe).await; (s, d, None) };
        let mut st = st;
        if st != Status::SUCCESS {
            let mut c = rc.borrow_mut();
            c.err_count += 1;
            let mut e = [0u8; 64];
            e[0..8].copy_from_slice(&c.err_count.to_le_bytes());
            e[8..10].copy_from_slice(&sq.to_le_bytes());
            e[10..12].copy_from_slice(&sqe.cid.to_le_bytes());
            e[12..14].copy_from_slice(&((st.field() << 1) as u16).to_le_bytes());
            e[24..28].copy_from_slice(&sqe.nsid.to_le_bytes());
            c.err_log.insert(0, e);
            c.err_log.truncate(64);
            if c.fault == ModelFault::WrongStatusInvalid && st == Status::INVALID_FIELD {
                st = Status::INVALID_OPCODE;
            }
        }
        let hold = hold.map(|_| Aer { sq, cid: sqe.cid });
        (st, dw0, hold)
    }

    async fn admin<D: Dma>(rc: &Rc<RefCell<Ctrl>>, dma: &mut D, sqe: &Sqe) -> (Status, u32, Option<()>) {
        match sqe.opc {
            aop::IDENTIFY => (Ctrl::identify(rc, dma, sqe).await, 0, None),
            aop::CREATE_IOCQ | aop::CREATE_IOSQ => {
                let cq = sqe.opc == aop::CREATE_IOCQ;
                // a non-contiguous queue (PC = 0, CAP.CQR = 0): PRP1 is a PRP List pointer, the list is read from host memory
                let need = rc.borrow().queue_list_need(sqe, cq);
                let list = match need {
                    Some((ptr, n)) => match Ctrl::read_queue_list(rc, dma, ptr, n).await {
                        Ok(l) => Some(l),
                        Err(st) => return (st, 0, None),
                    },
                    None => None,
                };
                let mut c = rc.borrow_mut();
                (if cq { c.create_cq(sqe, list) } else { c.create_sq(sqe, list) }, 0, None)
            }
            aop::DELETE_IOCQ => (rc.borrow_mut().delete_cq(sqe), 0, None),
            aop::DELETE_IOSQ => (rc.borrow_mut().delete_sq(sqe), 0, None),
            aop::SET_FEATURES => {
                let (s, d) = rc.borrow_mut().set_features(sqe);
                (s, d, None)
            }
            aop::GET_FEATURES => {
                let (s, d) = rc.borrow_mut().get_features(sqe);
                (s, d, None)
            }
            aop::GET_LOG_PAGE => (Ctrl::get_log(rc, dma, sqe).await, 0, None),
            aop::ABORT => {
                let (s, d) = rc.borrow_mut().abort(sqe);
                (s, d, None)
            }
            aop::ASYNC_EVENT => {
                let c = rc.borrow();
                // AERL = 3: at most four outstanding (Figure 312)
                if c.aers.len() >= 4 {
                    (Status::AER_LIMIT, 0, None)
                } else {
                    (Status::SUCCESS, 0, Some(()))
                }
            }
            aop::FORMAT_NVM => (rc.borrow_mut().format(sqe), 0, None),
            _ => (Status::INVALID_OPCODE, 0, None),
        }
    }

    /// The PRP List a non-contiguous queue creation has to read: (list pointer, pages of the queue) when PC is cleared, CAP.CQR is
    /// cleared and the fields that come first in the command are valid (Base 2.4 Figures 573, 576: PC; 4.3.1).
    fn queue_list_need(&self, s: &Sqe, cq: bool) -> Option<(u64, u64)> {
        let qsize = (s.cdw10 >> 16) as u64;
        if s.cdw11 & 1 != 0 || self.cfg.cqr || qsize == 0 || qsize > self.cfg.mqes as u64 || s.prp1 % self.page() != 0 {
            return None;
        }
        Some((s.prp1, ((qsize + 1) * if cq { 16 } else { 64 }).div_ceil(self.page())))
    }

    /// Read the `n` page addresses of a queue from the PRP List at `ptr`; the last entry of a full list page points at the next list
    /// page when more pages follow (Base 4.3.1). An entry with a nonzero page offset is PRP Offset Invalid.
    async fn read_queue_list<D: Dma>(rc: &Rc<RefCell<Ctrl>>, dma: &mut D, ptr: u64, n: u64) -> Result<Vec<u64>, Status> {
        let page = rc.borrow().page();
        let per = page / 8;
        let (mut list, mut out) = (ptr, Vec::new());
        while (out.len() as u64) < n {
            let more = n - out.len() as u64 > per;
            let take = if more { per - 1 } else { n - out.len() as u64 };
            let mut raw = vec![0u8; 8 * (take + u64::from(more)) as usize];
            dma.read(list, &mut raw).await;
            let ent = |i: usize| u64::from_le_bytes(raw[8 * i..8 * i + 8].try_into().unwrap());
            for i in 0..take as usize {
                let e = ent(i);
                if e % page != 0 {
                    return Err(Status::PRP_OFFSET_INVALID);
                }
                out.push(e);
            }
            if (out.len() as u64) < n {
                list = ent(take as usize);
                if list % page != 0 {
                    return Err(Status::PRP_OFFSET_INVALID);
                }
            }
        }
        Ok(out)
    }

    fn create_cq(&mut self, s: &Sqe, list: Option<Vec<u64>>) -> Status {
        let qid = s.cdw10 as u16;
        let qsize = (s.cdw10 >> 16) as u16;
        let pc = s.cdw11 & 1 != 0;
        let ien = s.cdw11 >> 1 & 1 != 0;
        let iv = (s.cdw11 >> 16) as u16;
        if self.fault != ModelFault::QidNotChecked && (qid == 0 || qid > self.feat.ncq + 1 || self.cqs.contains_key(&qid)) {
            return Status::INVALID_QID;
        }
        if qid == 0 {
            return Status::INVALID_QID;
        }
        if qsize == 0 || qsize > self.cfg.mqes || cc::iocqes(self.cc) != CQES_LOG2 as u32 {
            return Status::INVALID_QSIZE;
        }
        if iv >= self.cfg.nvec {
            return Status::INVALID_IV;
        }
        if !pc && self.cfg.cqr {
            return Status::INVALID_FIELD;
        }
        let size = qsize + 1;
        let (pages, contig) = match self.queue_pages(s.prp1, pc, list) {
            Ok(p) => p,
            Err(e) => return e,
        };
        if qid > self.cfg.max_ioq {
            return Status::INVALID_QID;
        }
        self.cqs.insert(qid, Cq { pages, contig, size, tail: 0, head: 0, phase: true, ien, iv, agg: 0 });
        Status::SUCCESS
    }

    /// The pages of a queue: PC = 1 is one contiguous region at `prp1`; PC = 0 the pages `read_queue_list` fetched from the PRP List.
    fn queue_pages(&self, prp1: u64, pc: bool, list: Option<Vec<u64>>) -> Result<(Vec<u64>, bool), Status> {
        let page = self.page();
        if prp1 % page != 0 {
            return Err(Status::PRP_OFFSET_INVALID);
        }
        if pc {
            return Ok((vec![prp1], true));
        }
        list.map(|l| (l, false)).ok_or(Status::INVALID_FIELD)
    }

    fn create_sq(&mut self, s: &Sqe, list: Option<Vec<u64>>) -> Status {
        let qid = s.cdw10 as u16;
        let qsize = (s.cdw10 >> 16) as u16;
        let pc = s.cdw11 & 1 != 0;
        let cqid = (s.cdw11 >> 16) as u16;
        if self.fault != ModelFault::QidNotChecked && (qid == 0 || qid > self.feat.nsq + 1 || self.sqs.contains_key(&qid)) {
            return Status::INVALID_QID;
        }
        if qid == 0 {
            return Status::INVALID_QID;
        }
        if cqid == 0 || cqid > self.feat.ncq + 1 {
            return Status::INVALID_QID;
        }
        if !self.cqs.contains_key(&cqid) {
            return Status::CQ_INVALID;
        }
        if qsize == 0 || qsize > self.cfg.mqes || cc::iosqes(self.cc) != SQES_LOG2 as u32 {
            return Status::INVALID_QSIZE;
        }
        if !pc && self.cfg.cqr {
            return Status::INVALID_FIELD;
        }
        let size = qsize + 1;
        let (pages, contig) = match self.queue_pages(s.prp1, pc, list) {
            Ok(p) => p,
            Err(e) => return e,
        };
        if qid > self.cfg.max_ioq {
            return Status::INVALID_QID;
        }
        self.sqs.insert(qid, Sq { pages, contig, size, cqid, head: 0, tail: 0, aborted_deleted: false });
        Status::SUCCESS
    }

    fn delete_cq(&mut self, s: &Sqe) -> Status {
        let qid = s.cdw10 as u16;
        if qid == 0 || !self.cqs.contains_key(&qid) {
            return Status::INVALID_QID;
        }
        if self.sqs.values().any(|q| q.cqid == qid) {
            return Status::INVALID_QDELETION;
        }
        self.cqs.remove(&qid);
        self.irq_recompute(None);
        Status::SUCCESS
    }

    fn delete_sq(&mut self, s: &Sqe) -> Status {
        let qid = s.cdw10 as u16;
        if qid == 0 || !self.sqs.contains_key(&qid) {
            return Status::INVALID_QID;
        }
        self.sqs.remove(&qid);
        Status::SUCCESS
    }

    fn set_features(&mut self, s: &Sqe) -> (Status, u32) {
        let fid = s.cdw10 as u8;
        let sv = s.cdw10 >> 31 & 1 != 0;
        if !matches!(fid, 1 | 2 | 4 | 5 | 6 | 7 | 8 | 9 | 0x0a | 0x0b) {
            return (Status::INVALID_FIELD, 0);
        }
        if sv {
            return (Status::FEATURE_NOT_SAVEABLE, 0);
        }
        let v = s.cdw11;
        match fid {
            fid::ARBITRATION => self.feat.arbitration = v,
            fid::POWER_MGMT => {
                if v & 0x1f != 0 {
                    return (Status::INVALID_FIELD, 0);
                }
                self.feat.power = v;
            }
            fid::TEMP_THRESHOLD => self.feat.temp_th = v & 0x03ff_ffff,
            fid::ERROR_RECOVERY => self.feat.err_rec = v & 0x1ffff,
            fid::VOLATILE_WC => self.feat.vwc = v & 1,
            fid::NUM_QUEUES => {
                if v & 0xffff == 0xffff || v >> 16 == 0xffff {
                    return (Status::INVALID_FIELD, 0);
                }
                if !self.sqs.keys().chain(self.cqs.keys()).all(|&q| q == 0) {
                    return (Status::new(0, 0x0c), 0);
                }
                if !self.feat.nq_set {
                    let max = self.cfg.max_ioq - 1;
                    self.feat.nsq = (v as u16).min(max);
                    self.feat.ncq = ((v >> 16) as u16).min(max);
                    if self.fault == ModelFault::NumQueuesMore {
                        self.feat.nsq = max + 1;
                        self.feat.ncq = max + 1;
                    }
                    self.feat.nq_set = true;
                }
                return (Status::SUCCESS, self.feat.nsq as u32 | (self.feat.ncq as u32) << 16);
            }
            fid::IRQ_COALESCING => self.feat.irq_coal = v & 0xffff,
            fid::IRQ_VECTOR_CONFIG => {
                let iv = v as u16;
                if iv >= self.cfg.nvec {
                    return (Status::INVALID_FIELD, 0);
                }
                self.feat.irq_cd.insert(iv, v >> 16 & 1 != 0);
            }
            fid::WRITE_ATOMICITY => self.feat.write_atom = v & 1,
            fid::ASYNC_EVENT_CFG => self.feat.aec = v,
            _ => {}
        }
        (Status::SUCCESS, 0)
    }

    fn get_features(&mut self, s: &Sqe) -> (Status, u32) {
        let fid = s.cdw10 as u8;
        let sel = s.cdw10 >> 8 & 7;
        if !matches!(fid, 1 | 2 | 4 | 5 | 6 | 7 | 8 | 9 | 0x0a | 0x0b) {
            return (Status::INVALID_FIELD, 0);
        }
        match sel {
            0 => {}
            1 => {
                // default values
                return (Status::SUCCESS, if fid == fid::VOLATILE_WC { 1 } else if fid == fid::TEMP_THRESHOLD { 0x0157 } else if fid == fid::NUM_QUEUES { (self.cfg.max_ioq as u32 - 1) | (self.cfg.max_ioq as u32 - 1) << 16 } else { 0 });
            }
            3 => {
                // supported capabilities: bit 0 saveable, bit 1 namespace specific, bit 2 changeable
                return (Status::SUCCESS, if fid == fid::NUM_QUEUES { 0 } else { 4 });
            }
            _ => return (Status::INVALID_FIELD, 0),
        }
        let d = match fid {
            fid::ARBITRATION => self.feat.arbitration,
            fid::POWER_MGMT => self.feat.power,
            fid::TEMP_THRESHOLD => self.feat.temp_th,
            fid::ERROR_RECOVERY => self.feat.err_rec,
            fid::VOLATILE_WC => self.feat.vwc,
            fid::NUM_QUEUES => self.feat.nsq as u32 | (self.feat.ncq as u32) << 16,
            fid::IRQ_COALESCING => self.feat.irq_coal,
            fid::IRQ_VECTOR_CONFIG => {
                let iv = s.cdw11 as u16;
                if iv >= self.cfg.nvec {
                    return (Status::INVALID_FIELD, 0);
                }
                iv as u32 | (self.feat.irq_cd.get(&iv).copied().unwrap_or(false) as u32) << 16
            }
            fid::WRITE_ATOMICITY => self.feat.write_atom,
            fid::ASYNC_EVENT_CFG => self.feat.aec,
            _ => 0,
        };
        (Status::SUCCESS, d)
    }

    fn abort(&mut self, s: &Sqe) -> (Status, u32) {
        let sqid = s.cdw10 as u16;
        let cid = (s.cdw10 >> 16) as u16;
        if !self.sqs.contains_key(&sqid) {
            return (Status::INVALID_QID, 0);
        }
        // ACL = 3: at most four Abort commands outstanding; commands here complete as they are fetched, so only AER can be outstanding
        if let Some(i) = self.aers.iter().position(|a| a.sq == sqid && a.cid == cid) {
            let a = self.aers.remove(i).unwrap();
            let head = self.sqs.get(&a.sq).map_or(0, |q| q.head);
            // the aborted command completes with Command Abort Requested
            self.aborted.push_back((a, head));
            return (Status::SUCCESS, 0);
        }
        (Status::SUCCESS, 1)
    }

    fn format(&mut self, s: &Sqe) -> Status {
        let nsid = s.nsid;
        let lbaf = (s.cdw10 & 0xf) as u8;
        if nsid != 1 && nsid != 0xffff_ffff {
            return Status::INVALID_NS_OR_FORMAT;
        }
        if lbaf as usize >= LBAF_DS.len() {
            return Status::INVALID_FORMAT;
        }
        let ns = &mut self.ns[0];
        let bytes = ns.nsze << ns.lbads;
        ns.lbads = LBAF_DS[lbaf as usize];
        ns.fmt = lbaf;
        ns.nsze = bytes >> ns.lbads;
        ns.blocks.clear();
        Status::SUCCESS
    }
}
