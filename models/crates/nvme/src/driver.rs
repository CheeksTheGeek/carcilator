// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! An NVMe driver written the way system software follows Base 2.1 chapter 3 and the Transport 1.3: controller initialisation, Admin
//! queue, Identify, queue creation, PRP / SGL data transfers, I/O, shutdown. It talks to a [`HostIf`] (BAR 32-bit accesses, host
//! memory, interrupts, time): the same program runs on the in-process model (`sim`) and as a Carcilator PCIe host program.
//! [`DrvFault`] makes it break exactly one rule of `checker::Rule`.

use crate::cmd::*;
use crate::mem::HostIf;
use crate::regs::*;

/// A driver defect (each breaks exactly one rule of `checker::Rule`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub enum DrvFault {
    #[default]
    None,
    EnableBeforeAq,
    AqaWhileEnabled,
    AqaTooSmall,
    AsqMisaligned,
    AcqMisaligned,
    MpsAboveMax,
    MpsWhileEnabled,
    NoQesBeforeQueues,
    EnableWhileReady,
    DoorbellBeforeReady,
    StrayDoorbell,
    ShnWithoutDeletes,
    SubmitAfterShn,
    ReadDoorbell,
    SqTailTooBig,
    SqOverflow,
    CqHeadTooBig,
    CqHeadAhead,
    DoorbellNoQueue,
    CidReused,
    PsdtBad,
    SqBeforeCq,
    CqDeleteBeforeSq,
    QsizeOverMqes,
    QsizeZero,
    QidZero,
    QidDuplicate,
    QidTooBig,
    QueueBaseMisaligned,
    SetNumQueuesLate,
    PcClearedCqr,
    IvTooBig,
    Prp1Unaligned,
    Prp2Offset,
    PrpListUnaligned,
    PrpListEntryOffset,
    XferTooBig,
    SglSegmentNotLast,
    SglLastHasSegment,
    SglSegLenOdd,
    SglKeyed,
    SglTooShort,
    SglByteAligned,
    Prp2Missing,
    NumQueues65535,
    LogOffsetUnaligned,
    AerOverLimit,
    FormatBadLbaf,
    IdentifyNsZero,
    SetFeaturesSv,
    UnknownFid,
    UnknownLid,
    LbaBeyond,
    NsidInactive,
    DsmBeyond,
    UnsupportedIoOpcode,
    IntmsInMsix,
    MsixLateProgram,
    QueueListEntryOffset,
    QueueListShort,
    PmrAccessEarly,
    CmbCqUnsupported,
    CmbListInHostQueue,
}

impl DrvFault {
    pub const ALL: &'static [DrvFault] = &[
        DrvFault::EnableBeforeAq,
        DrvFault::AqaWhileEnabled,
        DrvFault::AqaTooSmall,
        DrvFault::AsqMisaligned,
        DrvFault::AcqMisaligned,
        DrvFault::MpsAboveMax,
        DrvFault::MpsWhileEnabled,
        DrvFault::NoQesBeforeQueues,
        DrvFault::EnableWhileReady,
        DrvFault::DoorbellBeforeReady,
        DrvFault::StrayDoorbell,
        DrvFault::ShnWithoutDeletes,
        DrvFault::SubmitAfterShn,
        DrvFault::ReadDoorbell,
        DrvFault::SqTailTooBig,
        DrvFault::SqOverflow,
        DrvFault::CqHeadTooBig,
        DrvFault::CqHeadAhead,
        DrvFault::DoorbellNoQueue,
        DrvFault::CidReused,
        DrvFault::PsdtBad,
        DrvFault::SqBeforeCq,
        DrvFault::CqDeleteBeforeSq,
        DrvFault::QsizeOverMqes,
        DrvFault::QsizeZero,
        DrvFault::QidZero,
        DrvFault::QidDuplicate,
        DrvFault::QidTooBig,
        DrvFault::QueueBaseMisaligned,
        DrvFault::SetNumQueuesLate,
        DrvFault::PcClearedCqr,
        DrvFault::IvTooBig,
        DrvFault::Prp1Unaligned,
        DrvFault::Prp2Offset,
        DrvFault::PrpListUnaligned,
        DrvFault::PrpListEntryOffset,
        DrvFault::XferTooBig,
        DrvFault::SglSegmentNotLast,
        DrvFault::SglLastHasSegment,
        DrvFault::SglSegLenOdd,
        DrvFault::SglKeyed,
        DrvFault::SglTooShort,
        DrvFault::SglByteAligned,
        DrvFault::Prp2Missing,
        DrvFault::NumQueues65535,
        DrvFault::LogOffsetUnaligned,
        DrvFault::AerOverLimit,
        DrvFault::FormatBadLbaf,
        DrvFault::IdentifyNsZero,
        DrvFault::SetFeaturesSv,
        DrvFault::UnknownFid,
        DrvFault::UnknownLid,
        DrvFault::LbaBeyond,
        DrvFault::NsidInactive,
        DrvFault::DsmBeyond,
        DrvFault::UnsupportedIoOpcode,
        DrvFault::IntmsInMsix,
        DrvFault::MsixLateProgram,
        DrvFault::QueueListEntryOffset,
        DrvFault::QueueListShort,
        DrvFault::PmrAccessEarly,
        DrvFault::CmbCqUnsupported,
        DrvFault::CmbListInHostQueue,
    ];
    pub fn parse(s: &str) -> Option<DrvFault> {
        if s == "None" {
            return Some(DrvFault::None);
        }
        DrvFault::ALL.iter().copied().find(|f| format!("{f:?}") == s)
    }
}

/// How the data of a command is described.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Dptr {
    /// PRP entries (a list when needed).
    Prp,
    /// SGL with `n` data block descriptors spread over segments (n = 1: the descriptor in the command itself); a Bit Bucket when asked.
    Sgl { blocks: usize, bucket: bool },
}

/// Counters of what ran (a counter of 0 would mean a feature never ran).
#[derive(Clone, Debug, Default)]
pub struct Stats {
    pub admin: u64,
    pub io: u64,
    pub reads: u64,
    pub writes: u64,
    pub compares: u64,
    pub compare_fail: u64,
    pub zeroes: u64,
    pub dsm: u64,
    pub flushes: u64,
    pub prp_lists: u64,
    pub sgls: u64,
    pub buckets: u64,
    pub negatives: u64,
    pub queues: u64,
    pub aers: u64,
    pub aborts: u64,
    pub formats: u64,
    pub irqs: u64,
    pub resets: u64,
    pub shutdowns: u64,
    pub logs: u64,
    pub features: u64,
    pub msix_masks: u64,
    pub nc_queues: u64,
    pub cmb_cmds: u64,
    pub pmr_checks: u64,
}

struct Q {
    qid: u16,
    sq_base: u64,
    cq_base: u64,
    sq_size: u16,
    cq_size: u16,
    sq_tail: u16,
    sq_head: u16,
    cq_head: u16,
    phase: bool,
    outstanding: Vec<u16>,
    iv: u16,
    /// The pages of a non-contiguous queue (empty: physically contiguous at `sq_base` / `cq_base`).
    sq_pages: Vec<u64>,
    cq_pages: Vec<u64>,
}

pub struct NvmeDriver<H: HostIf> {
    pub h: H,
    pub fault: DrvFault,
    pub use_irq: bool,
    pub stats: Stats,
    arena: u64,
    pub cap: Cap,
    pub page: u64,
    qs: Vec<Q>,
    next_cid: u16,
    fired: bool,
    done: Vec<(u16, u16, Cqe)>,
    /// Maximum Data Transfer Size in bytes (0 = none), namespace blocks and size from Identify.
    pub mdts_bytes: u64,
    pub nsze: u64,
    pub lbads: u8,
    pub nn: u32,
    pub aerl: u8,
    pub oncs: u16,
    pub nq_alloc: (u16, u16),
    pub poll_limit: u64,
    pub shn_started: bool,
    mps: u32,
    /// The defect the action under way builds (see `inj_is`).
    pub inj: DrvFault,
    /// Hold back the Completion Queue Head doorbell writes (the completions stay unacknowledged).
    pub defer_cq_db: bool,
    /// The session runs the subset the SV reference controller implements.
    pub minimal: bool,
    /// Interrupt vectors the host has allocated.
    pub vectors: u16,
    /// The controller keeps the MSI-X Table in BAR 0: the driver programs it (message address / data per vector).
    pub msix_table: bool,
    /// The enabled CMB: (controller base address, size in bytes, next free offset) and CMBSZ.
    pub cmb: Option<(u64, u64, u64)>,
    pub cmbsz: u32,
    /// The size of BAR 2, the Persistent Memory Region (the host knows it from the BAR; 64 KiB unless the caller sets it).
    pub pmr_bytes: u64,
    rng: u64,
    last_bucket: Option<(usize, usize)>,
    pub exp: ops::Expect,
}

pub type R<T> = Result<T, String>;

/// The address of entry `idx` of a queue: contiguous at `base`, or the page of a non-contiguous queue's list.
fn q_addr(base: u64, pages: &[u64], page: u64, idx: u64, ent: u64) -> u64 {
    if pages.is_empty() { base + idx * ent } else { pages[(idx * ent / page) as usize] + idx * ent % page }
}

impl<H: HostIf> NvmeDriver<H> {
    pub fn new(h: H, arena: u64) -> NvmeDriver<H> {
        NvmeDriver {
            h,
            fault: DrvFault::None,
            use_irq: false,
            stats: Stats::default(),
            arena,
            cap: Cap::decode(0),
            page: 4096,
            qs: Vec::new(),
            next_cid: 1,
            fired: false,
            done: Vec::new(),
            mdts_bytes: 0,
            nsze: 0,
            lbads: 9,
            nn: 0,
            aerl: 0,
            oncs: 0,
            nq_alloc: (0, 0),
            poll_limit: 60_000,
            shn_started: false,
            mps: 0,
            inj: DrvFault::None,
            defer_cq_db: false,
            minimal: false,
            vectors: 4,
            msix_table: false,
            cmb: None,
            cmbsz: 0,
            pmr_bytes: 64 * 1024,
            rng: 1,
            last_bucket: None,
            exp: ops::Expect::default(),
        }
    }

    /// The register-bus offset of the first byte of the Persistent Memory Region.
    pub fn pmr_base(&self) -> u64 {
        bar2_base(self.pmr_bytes)
    }

    pub fn alloc(&mut self, len: u64, align: u64) -> u64 {
        let a = self.arena.div_ceil(align) * align;
        self.arena = a + len.max(1);
        a
    }

    fn is(&self, f: DrvFault) -> bool {
        self.fault == f
    }

    /// Is the data pointer / queue defect `f` being built right now (set by the action that performs it)?
    fn inj_is(&self, f: DrvFault) -> bool {
        self.inj == f
    }

    /// Fire a once-only defect: true the first time it is asked for while it is the injected one.
    fn once(&mut self, f: DrvFault) -> bool {
        if self.fault == f && !self.fired {
            self.fired = true;
            true
        } else {
            false
        }
    }

    pub async fn r32(&mut self, off: u64) -> R<u32> {
        self.h.r32(off).await
    }
    pub async fn w32(&mut self, off: u64, v: u32) -> R<()> {
        self.h.w32(off, v).await
    }

    // ------------------------------------------------------------------------------------------------------------------------------
    // controller enable, reset, shutdown (Base 3.5, 3.6, 3.7)
    // ------------------------------------------------------------------------------------------------------------------------------

    fn window(&self) -> u64 {
        self.cap.to.max(1) as u64 * TO_UNIT_CLKS
    }

    pub async fn read_cap(&mut self) -> R<()> {
        let lo = self.r32(CAP).await? as u64;
        let hi = self.r32(CAP + 4).await? as u64;
        self.cap = Cap::decode(hi << 32 | lo);
        let _vs = self.r32(VS).await?;
        Ok(())
    }

    /// Wait for CSTS.RDY to take the value `want`, giving up after twenty CAP.TO windows (the controller is then broken).
    pub async fn wait_rdy(&mut self, want: bool) -> R<()> {
        let limit = 20 * self.window();
        let mut waited = 0u64;
        loop {
            let v = self.r32(CSTS).await?;
            if (v & csts::RDY != 0) == want {
                return Ok(());
            }
            if waited > limit {
                return Err(format!("controller never made CSTS.RDY {} (gave up after {waited} clocks)", u8::from(want)));
            }
            self.h.wait(64).await;
            waited += 64;
        }
    }

    pub async fn wait_shst(&mut self, want: u32) -> R<()> {
        let limit = 20 * self.window();
        let mut waited = 0u64;
        loop {
            let v = self.r32(CSTS).await?;
            if csts::shst(v) == want {
                return Ok(());
            }
            if waited > limit {
                return Err(format!("controller never reached CSTS.SHST {want} (gave up after {waited} clocks)"));
            }
            self.h.wait(64).await;
            waited += 64;
        }
    }

    fn cc_value(&self, en: bool) -> u32 {
        let mps = if self.is(DrvFault::MpsAboveMax) { self.cap.mpsmax as u32 + 1 } else { self.mps.max(self.cap.mpsmin as u32) };
        let (sq, cq) = if self.is(DrvFault::NoQesBeforeQueues) { (0, 0) } else { (SQES_LOG2 as u32, CQES_LOG2 as u32) };
        cc::build(en, 0, mps, 0, 0, sq, cq)
    }

    /// Initialise the controller: Base 3.5.1 steps 1 - 6. Allocates and programs the Admin queues of `entries` entries.
    pub async fn bring_up(&mut self, entries: u16) -> R<()> {
        self.read_cap().await?;
        self.mps = self.cap.mpsmin as u32;
        self.page = 4096u64 << cc::mps(self.cc_value(false));
        // 1. wait for any previous reset to complete (CSTS.RDY = 0)
        let ccv = self.r32(CC).await?;
        if ccv & cc::EN != 0 {
            self.w32(CC, ccv & !cc::EN).await?;
        }
        self.wait_rdy(false).await?;
        // 2. configure the Admin queues (128 KiB aligned: aligned for every legal memory page size)
        let sq_base = self.alloc(entries as u64 * 64, 1 << 17);
        let cq_base = self.alloc(entries as u64 * 16, 1 << 17);
        let aqa = if self.is(DrvFault::AqaTooSmall) { entries as u32 - 1 } else { (entries as u32 - 1) << 16 | (entries as u32 - 1) };
        self.w32(AQA, aqa).await?;
        let asq = if self.is(DrvFault::AsqMisaligned) { sq_base | 0x40 } else { sq_base };
        self.w32(ASQ, asq as u32).await?;
        self.w32(ASQ + 4, (asq >> 32) as u32).await?;
        if !self.is(DrvFault::EnableBeforeAq) {
            let acq = if self.is(DrvFault::AcqMisaligned) { cq_base | 0x40 } else { cq_base };
            self.w32(ACQ, acq as u32).await?;
            self.w32(ACQ + 4, (acq >> 32) as u32).await?;
        }
        self.qs.clear();
        self.qs.push(Q { qid: 0, sq_base, cq_base, sq_size: entries, cq_size: entries, sq_tail: 0, sq_head: 0, cq_head: 0, phase: true, outstanding: Vec::new(), iv: 0, sq_pages: Vec::new(), cq_pages: Vec::new() });
        self.done.clear();
        // 3. - 5. command set, arbitration, page size, enable
        let v = self.cc_value(true);
        self.w32(CC, v).await?;
        if self.is(DrvFault::AqaWhileEnabled) {
            self.w32(AQA, aqa).await?;
        }
        if self.is(DrvFault::MpsWhileEnabled) {
            self.w32(CC, v ^ (1 << 7)).await?;
            self.w32(CC, v).await?;
        }
        if self.is(DrvFault::DoorbellBeforeReady) {
            // an Identify queued and submitted before CSTS.RDY is 1
            let mut s = Sqe::new(aop::IDENTIFY, 0xf00, 0);
            s.cdw10 = 1;
            let buf = self.alloc(4096, 4096);
            s.prp1 = buf;
            self.put_sqe(0, s);
            self.w32(sq_tail_db(0, self.cap.dstrd), 1).await?;
            self.qs[0].sq_tail = 1;
            self.qs[0].outstanding.push(0xf00);
        }
        // 6. wait for RDY
        self.wait_rdy(true).await?;
        if self.is(DrvFault::StrayDoorbell) && self.cap.dstrd > 0 {
            self.w32(DOORBELLS + 4, 0).await?;
        }
        if self.is(DrvFault::ReadDoorbell) {
            let _ = self.r32(sq_tail_db(0, self.cap.dstrd)).await?;
        }
        // a Controller Reset leaves AQA, ASQ and ACQ alone: read them back
        let (a, s, c) = (self.r32(AQA).await?, self.r32(ASQ).await?, self.r32(ACQ).await?);
        if a != aqa || (s as u64) != (asq & 0xffff_f000) || (c as u64) != (cq_base & 0xffff_f000) && !self.is(DrvFault::EnableBeforeAq) {
            return Err(format!("Admin queue properties read back AQA {a:#x} ASQ {s:#x} ACQ {c:#x}"));
        }
        if self.is(DrvFault::DoorbellBeforeReady) {
            let cqe = self.wait_cids(0, &[0xf00]).await?;
            let _ = cqe;
        }
        Ok(())
    }

    /// Controller Reset: CC.EN = 0 and wait for CSTS.RDY = 0 (Base 3.7.2).
    pub async fn disable(&mut self) -> R<()> {
        let ccv = self.r32(CC).await?;
        self.w32(CC, ccv & !cc::EN).await?;
        self.wait_rdy(false).await?;
        self.stats.resets += 1;
        self.qs.truncate(1);
        Ok(())
    }

    /// Reset and enable again without re-programming the Admin queue properties (they survive a Controller Reset).
    pub async fn reset_and_enable(&mut self) -> R<()> {
        let ccv = self.r32(CC).await?;
        self.w32(CC, ccv & !cc::EN).await?;
        if !self.is(DrvFault::EnableWhileReady) {
            self.wait_rdy(false).await?;
        }
        self.stats.resets += 1;
        let (sq_base, cq_base, entries) = (self.qs[0].sq_base, self.qs[0].cq_base, self.qs[0].sq_size);
        self.qs.clear();
        self.qs.push(Q { qid: 0, sq_base, cq_base, sq_size: entries, cq_size: entries, sq_tail: 0, sq_head: 0, cq_head: 0, phase: true, outstanding: Vec::new(), iv: 0, sq_pages: Vec::new(), cq_pages: Vec::new() });
        self.done.clear();
        // the Completion Queue memory still holds the previous run's entries: clear it so the phase tags start again
        self.h.mwrite(cq_base, &vec![0u8; entries as usize * 16]);
        let v = self.cc_value(true);
        self.w32(CC, v).await?;
        self.wait_rdy(true).await?;
        let (a, s, c) = (self.r32(AQA).await?, self.r32(ASQ).await?, self.r32(ACQ).await?);
        if a != (entries as u32 - 1) << 16 | (entries as u32 - 1) || (s as u64) != (sq_base & 0xffff_f000) || (c as u64) != (cq_base & 0xffff_f000) {
            return Err(format!("Admin queue properties after reset: AQA {a:#x} ASQ {s:#x} ACQ {c:#x}"));
        }
        Ok(())
    }

    /// Normal (`abrupt` false) or abrupt shutdown: Base 3.6.1.
    pub async fn shutdown(&mut self, abrupt: bool) -> R<()> {
        let abrupt = abrupt || self.is(DrvFault::SubmitAfterShn);
        if !abrupt && !self.is(DrvFault::ShnWithoutDeletes) {
            self.delete_all_io_queues().await?;
        }
        let ccv = self.r32(CC).await?;
        let shn = if abrupt { 2 } else { 1 };
        self.w32(CC, ccv & !(3 << 14) | shn << 14).await?;
        self.shn_started = true;
        if self.is(DrvFault::SubmitAfterShn) && self.qs.len() > 1 {
            // a Read submitted after the shutdown notification
            let bytes = 1u64 << self.lbads;
            let buf = self.alloc(bytes, 4096);
            let mut s = Sqe::new(nop::READ, self.cid(), 1);
            s.prp1 = buf;
            self.put_sqe(1, s);
            let qid = self.qs[1].qid;
            self.qs[1].sq_tail = (self.qs[1].sq_tail + 1) % self.qs[1].sq_size;
            let t = self.qs[1].sq_tail as u32;
            self.w32(sq_tail_db(qid, self.cap.dstrd), t).await?;
        }
        self.wait_shst(2).await?;
        self.stats.shutdowns += 1;
        Ok(())
    }

    // ------------------------------------------------------------------------------------------------------------------------------
    // queues and commands
    // ------------------------------------------------------------------------------------------------------------------------------

    pub fn cid(&mut self) -> u16 {
        let c = self.next_cid;
        self.next_cid = if self.next_cid >= 0xefff { 1 } else { self.next_cid + 1 };
        c
    }

    fn put_sqe(&mut self, qi: usize, s: Sqe) {
        let q = &self.qs[qi];
        let addr = q_addr(q.sq_base, &q.sq_pages, self.page, q.sq_tail as u64, 64);
        self.h.mwrite(addr, &s.to_bytes());
    }

    /// Consume every completion that is posted in queue index `qi` (phase tag match) and ring its Head doorbell once.
    async fn reap(&mut self, qi: usize) -> R<usize> {
        let mut n = 0;
        loop {
            let (addr, phase, size, head) = {
                let q = &self.qs[qi];
                (q_addr(q.cq_base, &q.cq_pages, self.page, q.cq_head as u64, 16), q.phase, q.cq_size, q.cq_head)
            };
            self.h.sync_in(addr, 16).await;
            let raw = self.h.mread(addr, 16);
            let e = Cqe::from_bytes(&raw);
            if e.phase != phase {
                break;
            }
            let _ = head;
            let q = &mut self.qs[qi];
            q.sq_head = e.sqhd;
            q.outstanding.retain(|&c| c != e.cid);
            q.cq_head += 1;
            if q.cq_head == size {
                q.cq_head = 0;
                q.phase = !q.phase;
            }
            let qid = q.qid;
            self.done.push((qid, e.cid, e));
            n += 1;
        }
        if n > 0 && !self.defer_cq_db {
            let (qid, mut head) = (self.qs[qi].qid, self.qs[qi].cq_head as u32);
            let size = self.qs[qi].cq_size as u32;
            if self.once(DrvFault::CqHeadTooBig) {
                head = size;
            }
            if self.once(DrvFault::CqHeadAhead) {
                head = (head + 1) % size;
            }
            self.w32(cq_head_db(qid, self.cap.dstrd), head).await?;
        }
        Ok(n)
    }

    /// Wait until the completions of `cids` (submitted on queue index `qi`) arrived; returns them in the order of `cids`.
    pub async fn wait_cids(&mut self, qi: usize, cids: &[u16]) -> R<Vec<Cqe>> {
        let qid = self.qs[qi].qid;
        let mut waited = 0u64;
        loop {
            self.reap(qi).await?;
            if cids.iter().all(|c| self.done.iter().any(|d| d.0 == qid && d.1 == *c)) {
                break;
            }
            if waited > self.poll_limit {
                return Err(format!("no completion for {cids:x?} on queue {qid} (gave up after {waited} clocks)"));
            }
            if self.use_irq {
                if self.h.wait_irq(32).await {
                    self.stats.irqs += 1;
                }
                waited += 32;
            } else {
                self.h.wait(4).await;
                waited += 4;
            }
        }
        let mut out = Vec::new();
        for c in cids {
            let i = self.done.iter().position(|d| d.0 == qid && d.1 == *c).unwrap();
            out.push(self.done.remove(i).2);
        }
        Ok(out)
    }

    /// Submit without waiting: write the entry (waiting for room first), ring the Tail doorbell when `ring`.
    pub async fn submit(&mut self, qi: usize, mut s: Sqe, ring: bool) -> R<u16> {
        // room: the queue is full when the tail would reach the head the controller reported (Base 3.3.1.5)
        if !self.once_sq_overflow(qi) {
            let mut waited = 0u64;
            loop {
                let q = &self.qs[qi];
                if (q.sq_tail + 1) % q.sq_size != q.sq_head {
                    break;
                }
                if ring_pending(q) {
                    // entries written but not rung: ring them so the controller consumes some
                }
                let (qid, tail) = (q.qid, q.sq_tail as u32);
                self.w32(sq_tail_db(qid, self.cap.dstrd), tail).await?;
                self.reap(qi).await?;
                if (self.qs[qi].sq_tail + 1) % self.qs[qi].sq_size != self.qs[qi].sq_head {
                    break;
                }
                if waited > self.poll_limit {
                    return Err(format!("queue {qid} stayed full (gave up after {waited} clocks)"));
                }
                self.h.wait(4).await;
                waited += 4;
            }
        }
        if s.cid == 0 {
            s.cid = self.cid();
        }
        if self.fault == DrvFault::CidReused && !self.fired && !self.qs[qi].outstanding.is_empty() {
            self.fired = true;
            s.cid = self.qs[qi].outstanding[0];
        }
        let cid = s.cid;
        self.put_sqe(qi, s);
        let q = &mut self.qs[qi];
        q.sq_tail = (q.sq_tail + 1) % q.sq_size;
        q.outstanding.push(cid);
        if ring {
            self.ring_sq(qi).await?;
        }
        Ok(cid)
    }

    fn once_sq_overflow(&mut self, qi: usize) -> bool {
        qi > 0 && self.fault == DrvFault::SqOverflow && {
            let q = &self.qs[qi];
            (q.sq_tail + 1) % q.sq_size == q.sq_head && !self.fired && {
                self.fired = true;
                true
            }
        }
    }

    pub async fn ring_sq(&mut self, qi: usize) -> R<()> {
        let (qid, mut tail) = (self.qs[qi].qid, self.qs[qi].sq_tail as u32);
        if self.once(DrvFault::SqTailTooBig) {
            tail = self.qs[qi].sq_size as u32;
        }
        self.w32(sq_tail_db(qid, self.cap.dstrd), tail).await
    }

    /// Submit one command and wait for its completion.
    pub async fn cmd(&mut self, qi: usize, s: Sqe) -> R<Cqe> {
        let cid = self.submit(qi, s, true).await?;
        if qi == 0 {
            self.stats.admin += 1;
        } else {
            self.stats.io += 1;
        }
        let r = self.wait_cids(qi, &[cid]).await;
        if std::env::var_os("NVME_TRACE").is_some() {
            eprintln!("nvme trace: queue {qi} cid {cid:#x}: {:?}", r.as_ref().map(|e| (e[0].status(), e[0].dw0)));
        }
        Ok(r?.remove(0))
    }

    /// Write the Completion Queue Head doorbell of queue index `qi` (acknowledging what was reaped).
    pub async fn ack_cq(&mut self, qi: usize) -> R<()> {
        let (qid, head) = (self.qs[qi].qid, self.qs[qi].cq_head as u32);
        self.w32(cq_head_db(qid, self.cap.dstrd), head).await
    }

    pub fn queue_count(&self) -> usize {
        self.qs.len()
    }

    pub fn qid_of(&self, qi: usize) -> u16 {
        self.qs[qi].qid
    }

    pub fn sq_entries(&self, qi: usize) -> u16 {
        self.qs[qi].sq_size
    }

    // ------------------------------------------------------------------------------------------------------------------------------
    // data pointers (Base 4.3)
    // ------------------------------------------------------------------------------------------------------------------------------

    /// Describe `len` bytes at `buf` in `s` (PRP1 / PRP2 or SGL) and write the lists / segments into host memory.
    pub fn set_dptr(&mut self, s: &mut Sqe, buf: u64, len: usize, how: Dptr) {
        match how {
            Dptr::Prp => self.set_prp(s, buf, len),
            Dptr::Sgl { blocks, bucket } => self.set_sgl(s, buf, len, blocks, bucket),
        }
    }

    fn set_prp(&mut self, s: &mut Sqe, buf: u64, len: usize) {
        let page = self.page;
        let off = buf % page;
        s.prp1 = buf;
        if self.inj_is(DrvFault::Prp1Unaligned) && len > 0 {
            s.prp1 = buf + 2;
        }
        let first = ((page - off) as usize).min(len);
        let rem = len - first;
        if rem == 0 {
            return;
        }
        let next = buf - off + page;
        if rem <= page as usize {
            s.prp2 = next;
            if self.inj_is(DrvFault::Prp2Offset) {
                s.prp2 = next + 8;
            }
            if self.inj_is(DrvFault::Prp2Missing) {
                s.prp2 = 0;
            }
            return;
        }
        // a PRP list: entries are the following pages; the last entry of a full list page chains to the next list page
        self.stats.prp_lists += 1;
        let pages = rem.div_ceil(page as usize);
        let per = (page / 8) as usize;
        let mut entries: Vec<u64> = (0..pages as u64).map(|i| next + i * page).collect();
        if self.inj_is(DrvFault::PrpListEntryOffset) && entries.len() > 1 {
            entries[1] += 0x10;
        }
        let mut list = self.alloc(page, page);
        s.prp2 = list;
        if self.inj_is(DrvFault::PrpListUnaligned) {
            s.prp2 = list + 4;
        }
        if self.inj_is(DrvFault::Prp2Missing) {
            s.prp2 = 0;
        }
        let mut i = 0;
        while i < entries.len() {
            let left = entries.len() - i;
            let take = if left > per { per - 1 } else { left };
            let mut raw = Vec::new();
            for e in &entries[i..i + take] {
                raw.extend_from_slice(&e.to_le_bytes());
            }
            i += take;
            if i < entries.len() {
                let nxt = self.alloc(page, page);
                raw.extend_from_slice(&nxt.to_le_bytes());
                self.h.mwrite(list, &raw);
                list = nxt;
            } else {
                self.h.mwrite(list, &raw);
            }
        }
    }

    fn set_sgl(&mut self, s: &mut Sqe, buf: u64, len: usize, blocks: usize, bucket: bool) {
        self.stats.sgls += 1;
        s.psdt = 1;
        // split [buf, buf + len) into `blocks` dword aligned pieces (the last takes the rest)
        let blocks = blocks.max(1);
        let mut descs: Vec<[u8; 16]> = Vec::new();
        let mut at = 0usize;
        let mut bucket_left = bucket;
        let unit = (len / blocks) & !3;
        for i in 0..blocks {
            let n = if i + 1 == blocks { len - at } else { unit };
            if bucket_left && i == 1.min(blocks - 1) && blocks > 1 {
                // discard the source bytes [at, at + n): a Bit Bucket descriptor in the destination buffer
                descs.push(sgl_desc(SGLDT_BUCKET, 0, n as u32));
                self.last_bucket = Some((at, n));
                self.stats.buckets += 1;
                bucket_left = false;
            } else {
                let mut a = buf + at as u64;
                if self.inj_is(DrvFault::SglByteAligned) && i == 0 {
                    a += 1;
                }
                descs.push(sgl_desc(if self.inj_is(DrvFault::SglKeyed) && i == 0 { SGLDT_KEYED } else { SGLDT_DATA }, a, n as u32));
            }
            at += n;
        }
        if self.inj_is(DrvFault::SglTooShort) {
            let mut d = descs[descs.len() - 1];
            let l = u32::from_le_bytes(d[8..12].try_into().unwrap());
            d[8..12].copy_from_slice(&l.saturating_sub(8).to_le_bytes());
            let k = descs.len() - 1;
            descs[k] = d;
        }
        if descs.len() == 1 && !self.inj_is(DrvFault::SglSegmentNotLast) && !self.inj_is(DrvFault::SglLastHasSegment) && !self.inj_is(DrvFault::SglSegLenOdd) {
            s.prp1 = u64::from_le_bytes(descs[0][0..8].try_into().unwrap());
            s.prp2 = u64::from_le_bytes(descs[0][8..16].try_into().unwrap());
            return;
        }
        // chain the descriptors in segments of at most three entries; the last entry of a non-final segment points at the next one
        let mut segs: Vec<Vec<[u8; 16]>> = descs.chunks(3).map(|c| c.to_vec()).collect();
        if self.inj_is(DrvFault::SglSegmentNotLast) && segs[0].len() >= 2 {
            // a Segment descriptor in the middle of a segment: reuse the second slot
            segs[0].insert(0, sgl_desc(SGLDT_DATA, buf, 0));
        }
        let addrs: Vec<u64> = segs.iter().map(|sg| self.alloc((sg.len() as u64 + 1) * 16, 16)).collect();
        let n = segs.len();
        for i in 0..n {
            let mut sg = segs[i].clone();
            let last_is_final = i + 1 == n;
            if !last_is_final {
                let nl = ((segs[i + 1].len() + 1) * 16) as u32;
                let dt = if i + 2 == n && !self.inj_is(DrvFault::SglLastHasSegment) { SGLDT_LAST } else { SGLDT_SEGMENT };
                sg.push(sgl_desc(dt, addrs[i + 1], nl));
            }
            let mut raw = Vec::new();
            for d in &sg {
                raw.extend_from_slice(d);
            }
            if self.inj_is(DrvFault::SglSegmentNotLast) && i == 0 && n > 1 {
                // swap so the Segment descriptor is not last
                let l = sg.len();
                raw.clear();
                for d in sg[l - 1..].iter().chain(sg[..l - 1].iter()) {
                    raw.extend_from_slice(d);
                }
            }
            self.h.mwrite(addrs[i], &raw);
        }
        let first_len = {
            let l = segs[0].len() + usize::from(n > 1);
            l as u32 * 16
        };
        let first_len = if self.inj_is(DrvFault::SglSegLenOdd) { first_len + 4 } else { first_len };
        let mut dt = if n == 1 { SGLDT_LAST } else { SGLDT_SEGMENT };
        if self.inj_is(DrvFault::SglLastHasSegment) && n >= 2 {
            dt = SGLDT_LAST;
        }
        let d = sgl_desc(dt, addrs[0], first_len);
        s.prp1 = u64::from_le_bytes(d[0..8].try_into().unwrap());
        s.prp2 = u64::from_le_bytes(d[8..16].try_into().unwrap());
    }
}

fn ring_pending(_q: &Q) -> bool {
    false
}

pub mod ops;
