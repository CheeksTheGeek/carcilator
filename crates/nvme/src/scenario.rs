// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The session both the tests and the Carcilator run execute: controller initialisation, Identify, features, queue creation, a
//! data-checked I/O workload (PRP lists, SGLs, Compare, Write Zeroes, Dataset Management, Flush), the deliberately invalid commands
//! whose status codes the checker verifies, asynchronous events, log pages, interrupts, Format NVM, shutdown and reset.

use crate::cmd::*;
use crate::driver::ops::{IoKind, IoReq};
use crate::driver::{DrvFault as F, Dptr, NvmeDriver, R, Stats};
use crate::mem::HostIf;
use crate::regs::*;

/// Controller addresses the driver gives the CMB and the PMR (defined here: outside the host memory arena, inside the 256 MiB AXI window of the bridge so that a transfer with CMSE = 0 reaches host memory).
const CMB_CBA: u64 = 0x0800_0000;
const PMR_CBA: u64 = 0x0900_0000;
/// Clocks the host waits for a notice the controller must not send yet (defined here: well above the 3 clocks the model needs).
const NOTICE_SETTLE_CLKS: u64 = 256;

#[derive(Clone, Copy, Debug)]
pub struct Opts {
    pub seed: u64,
    pub irq: bool,
    /// Interrupt vectors available (the model's `nvec`); with MSI the bridge offers one.
    pub vectors: u16,
    /// Rounds of I/O per queue.
    pub rounds: usize,
    /// The model has the test hook at BAR 0xF00 (Namespace Attribute Changed event).
    pub hook: bool,
    /// Run the aggregation (coalescing) test: needs several MSI-X vectors.
    pub coalescing: bool,
    /// Run the INTMS mask test: needs MSI (not MSI-X).
    pub intms: bool,
    /// Controller allows deliberately invalid commands (always true except for a minimal controller).
    pub negatives: bool,
    /// Only the Admin queue and one I/O queue pair (the SV reference controller subset).
    pub minimal: bool,
    /// The controller keeps the MSI-X Table in BAR 0 (`NvmeCfg::msix_table`): the driver programs it and runs the mask test.
    pub msix_table: bool,
    /// One extra I/O queue pair of non-contiguous queues (PC = 0, needs CAP.CQR = 0 and MQES of 511) with traffic over its page boundaries.
    pub noncontig: bool,
    /// The controller has a Controller Memory Buffer (`NvmeCfg::cmb_kib`): queues, PRP Lists and data in it, and a Persistent Memory
    /// Region (`pmr_kib`): readiness, readback across reset and power cycle, data buffers in it.
    pub cmb: bool,
    pub pmr: bool,
}

impl Default for Opts {
    fn default() -> Opts {
        Opts { seed: 1, irq: false, vectors: 4, rounds: 3, hook: true, coalescing: false, intms: false, negatives: true, minimal: false, msix_table: false, noncontig: false, cmb: false, pmr: false }
    }
}

impl<H: HostIf> NvmeDriver<H> {
    fn ioq_params(&self, o: &Opts, qid: u16) -> (u16, bool) {
        if o.vectors <= 1 {
            (0, true)
        } else if qid == 2 {
            (2, false)
        } else {
            (qid % o.vectors.min(3), true)
        }
    }

    /// Random disjoint regions of up to `max` blocks (and never more than one MDTS).
    fn regions(&mut self, n: usize, max: u64) -> Vec<(u64, u32)> {
        let lbs = 1u64 << self.lbads;
        let region = if self.mdts_bytes == 0 { 64 } else { (self.mdts_bytes / lbs).min(64) }.max(1);
        let slots = (self.nsze / region).max(2);
        let n = n.min(slots as usize - 1);
        let mut used: Vec<u64> = Vec::new();
        let mut out = Vec::new();
        while out.len() < n {
            let r = self.rnd() % (slots - 1);
            if used.contains(&r) {
                continue;
            }
            used.push(r);
            let nlb = 1 + self.rnd() % max.min(region);
            let off = self.rnd() % (region - nlb + 1);
            out.push((r * region + off, nlb as u32));
        }
        out
    }

    fn pick_how(&mut self) -> Dptr {
        if self.minimal {
            return Dptr::Prp;
        }
        match self.rnd() % 5 {
            0 | 1 => Dptr::Prp,
            2 => Dptr::Sgl { blocks: 1, bucket: false },
            3 => Dptr::Sgl { blocks: 2 + (self.rnd() % 4) as usize, bucket: false },
            _ => Dptr::Sgl { blocks: 3, bucket: true },
        }
    }

    /// Fill the Submission Queue: `entries - 1` single-block reads are legal at once (one more is a Full Queue overflow, Base 3.3.1.5).
    async fn deep_batch(&mut self, qi: usize) -> R<()> {
        let size = self.sq_entries(qi) as usize;
        let n = size - 1 + usize::from(self.fault == F::SqOverflow);
        let mut cids = Vec::new();
        for i in 0..n {
            let (s, _, _) = self.build_io(&IoReq::new(IoKind::Read, (i as u64 * 8) % self.nsze, 1));
            self.last_bucket_clear();
            cids.push(self.submit(qi, s, true).await?);
            self.stats.io += 1;
        }
        self.wait_cids(qi, &cids).await?;
        Ok(())
    }

    /// The I/O workload of one queue.
    async fn workload(&mut self, qi: usize, rounds: usize) -> R<()> {
        let lbs = 1usize << self.lbads;
        let mut first = true;
        for _ in 0..rounds {
            let regs = self.regions(5, 24);
            if regs.len() < 4 {
                return Err("namespace too small for the workload".into());
            }
            let mut writes = Vec::new();
            for &(slba, nlb) in &regs {
                let d = self.pattern(nlb as usize * lbs);
                let mut r = IoReq::new(IoKind::Write(d), slba, nlb);
                r.how = self.pick_how();
                r.page_off = [0, 512, 0xe00][(self.rnd() % 3) as usize];
                if matches!(r.how, Dptr::Sgl { bucket: true, .. }) {
                    r.how = Dptr::Sgl { blocks: 3, bucket: false };
                }
                writes.push(r);
            }
            self.io_batch(qi, &writes).await?;
            if first {
                first = false;
                // the last logical block and a transfer that ends exactly at the end of the namespace
                let last = self.nsze - 1;
                let d = self.pattern(lbs);
                self.io_batch(qi, &[IoReq::new(IoKind::Write(d), last, 1)]).await?;
                let n = 8u32;
                let d = self.pattern(n as usize * lbs);
                self.io_batch(qi, &[IoReq::new(IoKind::Write(d), self.nsze - n as u64, n)]).await?;
                self.io_batch(qi, &[IoReq::new(IoKind::Read, last, 1), IoReq::new(IoKind::Read, self.nsze - n as u64, n)]).await?;
            }
            let mut reads = Vec::new();
            for &(slba, nlb) in &regs {
                let mut r = IoReq::new(IoKind::Read, slba, nlb);
                r.how = self.pick_how();
                r.page_off = [0, 512, 0xe00][(self.rnd() % 3) as usize];
                reads.push(r);
            }
            self.io_batch(qi, &reads).await?;
            // Compare: equal data succeeds, different data fails with Compare Failure
            let (slba, nlb) = regs[0];
            let same: Vec<u8> = (0..nlb as u64).flat_map(|i| self.exp.blocks.get(&(slba + i)).cloned().unwrap_or_else(|| vec![0; lbs])).collect();
            self.io_batch(qi, &[IoReq::new(IoKind::Compare(same.clone()), slba, nlb)]).await?;
            let mut diff = same;
            diff[lbs / 2] ^= 0x5a;
            let e = self.io_one(qi, &IoReq::new(IoKind::Compare(diff), slba, nlb)).await?;
            if e.status() != Status::COMPARE_FAILURE {
                return Err(format!("Compare of different data completed with {:?}", e.status()));
            }
            self.stats.compare_fail += 1;
            // Write Zeroes, Dataset Management (deallocate; not in the SV reference subset), Flush, then read back the zeroes
            let (z, zn) = regs[1];
            let (dm, dn) = regs[2];
            let mut batch = vec![IoReq::new(IoKind::Zeroes, z, zn)];
            let mut back = vec![IoReq::new(IoKind::Read, z, zn)];
            if !self.minimal {
                batch.push(IoReq::new(IoKind::Dsm { ranges: vec![(dm, dn), (regs[3].0, regs[3].1)], deallocate: true }, 0, 0));
                back.push(IoReq::new(IoKind::Read, dm, dn));
                back.push(IoReq::new(IoKind::Read, regs[3].0, regs[3].1));
            }
            batch.push(IoReq::new(IoKind::Flush, 0, 0));
            self.io_batch(qi, &batch).await?;
            self.io_batch(qi, &back).await?;
        }
        Ok(())
    }

    // ------------------------------------------------------------------------------------------------------------------------------
    // deliberately invalid commands (the checker verifies the status code of each)
    // ------------------------------------------------------------------------------------------------------------------------------

    fn create_cq_cmd(&self, qid: u16, qsize0: u16, pc: bool, ien: bool, iv: u16, prp1: u64) -> Sqe {
        let mut s = Sqe::new(aop::CREATE_IOCQ, 0, 0);
        s.prp1 = prp1;
        s.cdw10 = qid as u32 | (qsize0 as u32) << 16;
        s.cdw11 = pc as u32 | (ien as u32) << 1 | (iv as u32) << 16;
        s
    }

    /// The deliberately invalid Create I/O queue commands, with `qid` the next identifier to be created (valid and unused).
    async fn negative_create(&mut self, qid: u16) -> R<()> {
        let spare = self.alloc(4096, 4096);
        let mqes = self.cap.mqes;
        // Invalid Queue Size: 0 entries, more than CAP.MQES + 1
        let s = self.create_cq_cmd(qid, 0, true, true, 0, spare);
        self.neg(F::QsizeZero, 0, s).await?;
        let s = self.create_cq_cmd(qid, mqes + 1, true, true, 0, spare);
        self.neg(F::QsizeOverMqes, 0, s).await?;
        // Invalid Queue Identifier: 0, in use, above the allocated count
        let s = self.create_cq_cmd(0, 7, true, true, 0, spare);
        self.neg(F::QidZero, 0, s).await?;
        if qid > 1 {
            let s = self.create_cq_cmd(1, 7, true, true, 0, spare);
            self.neg(F::QidDuplicate, 0, s).await?;
        }
        let big = self.nq_alloc.1 + 1;
        let s = self.create_cq_cmd(big, 7, true, true, 0, spare);
        self.neg(F::QidTooBig, 0, s).await?;
        // PRP Offset Invalid, Invalid Field (PC cleared with CAP.CQR), Invalid Interrupt Vector
        let s = self.create_cq_cmd(qid, 7, true, true, 0, spare + 0x40);
        self.neg(F::QueueBaseMisaligned, 0, s).await?;
        if self.cap.cqr {
            let s = self.create_cq_cmd(qid, 7, false, true, 0, spare);
            self.neg(F::PcClearedCqr, 0, s).await?;
        }
        let s = self.create_cq_cmd(qid, 7, true, true, self.vectors, spare);
        self.neg(F::IvTooBig, 0, s).await?;
        // Completion Queue Invalid: a Submission Queue for a completion queue that does not exist
        let mut s = Sqe::new(aop::CREATE_IOSQ, 0, 0);
        s.prp1 = spare;
        s.cdw10 = qid as u32 | 7 << 16;
        s.cdw11 = 1 | (qid as u32) << 16;
        self.neg(F::SqBeforeCq, 0, s).await?;
        Ok(())
    }

    async fn negative_admin(&mut self) -> R<()> {
        let spare = self.alloc(4096, 4096);
        // Invalid Queue Deletion: the completion queue of I/O queue 1 still has its Submission Queue
        let mut s = Sqe::new(aop::DELETE_IOCQ, 0, 0);
        s.cdw10 = 1;
        self.neg(F::CqDeleteBeforeSq, 0, s).await?;
        // Command Sequence Error: Number of Queues after queues exist; Invalid Field: 65535
        let mut s = Sqe::new(aop::SET_FEATURES, 0, 0);
        s.cdw10 = fid::NUM_QUEUES as u32;
        s.cdw11 = 1 | 1 << 16;
        self.neg(F::SetNumQueuesLate, 0, s).await?;
        let full = !self.minimal;
        // Format NVM with an LBA format the namespace lacks
        if full {
        let mut s = Sqe::new(aop::FORMAT_NVM, 0, 1);
        s.cdw10 = 9;
        self.neg(F::FormatBadLbaf, 0, s).await?;
        }
        // Identify Namespace of NSID 0
        let mut s = Sqe::new(aop::IDENTIFY, 0, 0);
        s.cdw10 = 0;
        s.prp1 = spare;
        self.neg(F::IdentifyNsZero, 0, s).await?;
        // Set Features: SV on a feature that cannot be saved; an undefined Feature Identifier
        let mut s = Sqe::new(aop::SET_FEATURES, 0, 0);
        s.cdw10 = fid::VOLATILE_WC as u32 | 1 << 31;
        s.cdw11 = 1;
        self.neg(F::SetFeaturesSv, 0, s).await?;
        let mut s = Sqe::new(aop::GET_FEATURES, 0, 0);
        s.cdw10 = 0x30;
        self.neg(F::UnknownFid, 0, s).await?;
        // Get Log Page: an undefined log page; an offset that is not dword aligned
        if full {
        let mut s = Sqe::new(aop::GET_LOG_PAGE, 0, 0xffff_ffff);
        s.cdw10 = 0x77 | 15 << 16;
        s.prp1 = spare;
        self.neg(F::UnknownLid, 0, s).await?;
        let mut s = Sqe::new(aop::GET_LOG_PAGE, 0, 0xffff_ffff);
        s.cdw10 = lid::SMART as u32 | 15 << 16;
        s.cdw12 = 2;
        s.prp1 = spare;
        self.neg(F::LogOffsetUnaligned, 0, s).await?;
        }
        // Asynchronous Event Request limit: AERL + 1 requests outstanding, the next one is refused
        if full {
        let mut held = Vec::new();
        for _ in 0..=self.aerl {
            held.push(self.aer().await?);
        }
        let extra = Sqe::new(aop::ASYNC_EVENT, 0, 0);
        let e = self.neg(F::AerOverLimit, 0, extra).await?;
        let _ = e;
        for c in held {
            let a = self.abort(0, c).await?;
            if a.status() != Status::SUCCESS || a.dw0 & 1 != 0 {
                return Err(format!("Abort of the Asynchronous Event Request {c:#x}: {:?} dword 0 {:#x}", a.status(), a.dw0));
            }
            let r = self.wait_admin(c).await?;
            if r.status() != Status::ABORT_BY_REQUEST {
                return Err(format!("aborted Asynchronous Event Request completed with {:?}", r.status()));
            }
        }
        }
        Ok(())
    }

    async fn negative_io(&mut self, qi: usize) -> R<()> {
        let lbs = 1u64 << self.lbads;
        let io = |opc: u8, nsid: u32, slba: u64, nlb: u32, buf: u64| {
            let mut s = Sqe::new(opc, 0, nsid);
            s.cdw10 = slba as u32;
            s.cdw11 = (slba >> 32) as u32;
            s.cdw12 = nlb - 1;
            s.prp1 = buf;
            s
        };
        let buf = self.alloc(64 * 1024, 4096);
        // LBA Out of Range, Invalid Namespace or Format, Invalid Opcode, Invalid Field (transfer above MDTS, PSDT 11b)
        let s = io(nop::READ, 1, self.nsze, 1, buf);
        self.neg(F::LbaBeyond, qi, s).await?;
        let s = io(nop::READ, 2, 0, 1, buf);
        self.neg(F::NsidInactive, qi, s).await?;
        let s = io(0x0c, 1, 0, 1, buf);
        self.neg(F::UnsupportedIoOpcode, qi, s).await?;
        if self.mdts_bytes != 0 {
            let n = (self.mdts_bytes / lbs + 1) as u32;
            let mut s = io(nop::READ, 1, 0, n, buf);
            self.set_dptr(&mut s, buf, n as usize * lbs as usize, Dptr::Prp);
            self.neg(F::XferTooBig, qi, s).await?;
        }
        let mut s = io(nop::READ, 1, 0, 1, buf);
        s.psdt = 3;
        self.neg(F::PsdtBad, qi, s).await?;
        if !self.minimal {
        // Dataset Management range beyond the namespace
        let mut raw = Vec::new();
        raw.extend_from_slice(&0u32.to_le_bytes());
        raw.extend_from_slice(&8u32.to_le_bytes());
        raw.extend_from_slice(&(self.nsze - 4).to_le_bytes());
        let b = self.alloc(4096, 4096);
        self.h.mwrite(b, &raw);
        let mut s = Sqe::new(nop::DATASET_MGMT, 0, 1);
        s.cdw11 = 4;
        s.prp1 = b;
        self.neg(F::DsmBeyond, qi, s).await?;
        }
        // data pointer defects: each on a Read of a few pages at a page offset
        let n = 24u32;
        let len = n as usize * lbs as usize;
        let prp_cases = [F::Prp1Unaligned, F::Prp2Offset, F::PrpListEntryOffset];
        for f in prp_cases {
            let mut s = io(nop::READ, 1, 0, if f == F::Prp2Offset { 12 } else { n }, 0);
            let b = self.alloc(len as u64 + 8192, 4096) + 512;
            self.inj = f;
            let l = if f == F::Prp2Offset { 12 * lbs as usize } else { len };
            self.set_dptr(&mut s, b, l, Dptr::Prp);
            self.inj = F::None;
            self.neg(f, qi, s).await?;
        }
        let sgl_cases: &[F] = if self.minimal { &[] } else { &[F::SglSegmentNotLast, F::SglLastHasSegment, F::SglSegLenOdd, F::SglKeyed, F::SglTooShort, F::SglByteAligned] };
        let _unused = [F::SglSegmentNotLast, F::SglLastHasSegment, F::SglSegLenOdd, F::SglKeyed, F::SglTooShort, F::SglByteAligned];
        for &f in sgl_cases {
            let mut s = io(nop::READ, 1, 0, 8, 0);
            let b = self.alloc(8 * lbs + 4096, 4096);
            self.inj = f;
            let blocks = if matches!(f, F::SglSegmentNotLast | F::SglLastHasSegment | F::SglSegLenOdd) { 7 } else { 3 };
            self.set_dptr(&mut s, b, 8 * lbs as usize, Dptr::Sgl { blocks, bucket: false });
            self.inj = F::None;
            self.neg(f, qi, s).await?;
        }
        // defects with no status code in the specification (undefined results) run only as the injected defect
        for f in [F::PrpListUnaligned, F::Prp2Missing] {
            if self.fault == f {
                let mut s = io(nop::READ, 1, 0, n, 0);
                let b = self.alloc(len as u64 + 8192, 4096) + 512;
                self.inj = f;
                self.set_dptr(&mut s, b, len, Dptr::Prp);
                self.inj = F::None;
                self.neg(f, qi, s).await?;
            }
        }
        Ok(())
    }

    // ------------------------------------------------------------------------------------------------------------------------------
    // the session
    // ------------------------------------------------------------------------------------------------------------------------------

    /// Controller Memory Buffer: enable, queue pair in the CMB, data and PRP Lists in the CMB, a PRP List in the CMB for a host queue.
    async fn cmb_session(&mut self, o: &Opts, qid: u16) -> R<()> {
        if !self.cmb_setup(CMB_CBA).await? {
            return Err("the controller has no CMB".into());
        }
        if self.cap.pmrs {
            // an invalid controller base address (the CMB range on top of the enabled PMR range): CMBSTS.CBAI reads 1 (Figure 53), then back
            self.w32(PMRMSCU, (PMR_CBA >> 32) as u32).await?;
            self.w32(PMRMSCL, PMR_CBA as u32 | 2).await?;
            self.w32(CMBMSC, PMR_CBA as u32 | 3).await?;
            // (the checker verifies the CBAI value against the rule: NVME-V20)
            let _ = self.r32(CMBSTS).await?;
            self.w32(CMBMSC, CMB_CBA as u32 | 3).await?;
            self.w32(PMRMSCL, 0).await?;
            let _ = self.r32(CMBSTS).await?;
        }
        self.cmb_cmse_test(1).await?;
        let (iv, ien) = self.ioq_params(o, qid);
        let entries = 16u16.min(self.cap.mqes + 1);
        self.create_cmb_pair(qid, entries, iv, ien).await?;
        let qi = self.queue_count() - 1;
        if self.fault == F::CmbCqUnsupported {
            return Ok(());
        }
        self.cmb_traffic(qi).await?;
        if o.negatives && self.cmbsz & 4 != 0 {
            self.cmb_list_negative(1).await?;
        }
        Ok(())
    }

    /// Persistent Memory Region: access before enable (a defect), enable, write + barrier + readback, disable / enable, a data buffer.
    async fn pmr_session(&mut self) -> R<()> {
        if self.fault == F::PmrAccessEarly {
            self.w32(self.pmr_base(), 0x1234_5678).await?;
        }
        // the size of the PMR is the size of BAR 2: every offset below lies inside it, down to a 4 KiB region
        let size = self.pmr_bytes;
        // the elasticity buffer size (PMREBS, checked by NVME-V48); the sustained write throughput is 0 (no information)
        let _ = self.r32(PMREBS).await?;
        self.pmr_enable().await?;
        self.pmr_write_and_check(0, 0x9a00_0000).await?;
        self.pmr_write_and_check(0x100, 0x7700_0000).await?;
        // the first and the last dword of the region
        self.pmr_dword_check(0, 0x5a5a_0001).await?;
        self.pmr_dword_check(size - 4, 0xa5a5_0002).await?;
        // disable / enable: the contents persist
        self.pmr_disable().await?;
        self.pmr_enable().await?;
        self.pmr_check(0x100, 0x7700_0000).await?;
        self.pmr_dword_read(0, 0x5a5a_0001).await?;
        self.pmr_dword_read(size - 4, 0xa5a5_0002).await?;
        self.pmr_write_and_check(0, 0x9a00_0000).await?;
        // a data buffer in the PMR (PMRMSC: CBA, CMSE): Write host data to the namespace, Read it into the PMR, compare through BAR 2;
        // two blocks at 4 KiB, or one block at 2 KiB in a small region, or none when the region is too small (the first 4 KiB and the last dword stay clear)
        self.w32(PMRMSCU, (PMR_CBA >> 32) as u32).await?;
        self.w32(PMRMSCL, PMR_CBA as u32 | 2).await?;
        let lbs = 1usize << self.lbads;
        let Some((blocks, boff)) = [(2usize, 0x1000u64), (1, 0x800)].into_iter().find(|&(b, o)| o + (b * lbs) as u64 <= size - 4) else {
            // no data buffer fits: the power cycle part below still runs
            return self.pmr_power_cycle_check().await;
        };
        let pattern: Vec<u8> = (0..blocks * lbs).map(|i| (i * 13 + 7) as u8).collect();
        let host = self.alloc((blocks * lbs) as u64, self.page);
        self.h.mwrite(host, &pattern);
        let mut s = Sqe::new(nop::WRITE, 0, 1);
        s.cdw10 = 200;
        s.cdw12 = blocks as u32 - 1;
        s.prp1 = host;
        if (blocks * lbs) as u64 > self.page - host % self.page {
            s.prp2 = host + self.page;
        }
        let e = self.cmd(1, s).await?;
        if e.status() != Status::SUCCESS {
            return Err(format!("Write for the PMR test: {:?}", e.status()));
        }
        let mut s = Sqe::new(nop::READ, 0, 1);
        s.cdw10 = 200;
        s.cdw12 = blocks as u32 - 1;
        s.prp1 = PMR_CBA + boff;
        if boff % self.page + (blocks * lbs) as u64 > self.page {
            s.prp2 = (PMR_CBA + boff) / self.page * self.page + self.page;
        }
        let e = self.cmd(1, s).await?;
        if e.status() != Status::SUCCESS {
            return Err(format!("Read into the PMR: {:?}", e.status()));
        }
        for (k, c) in pattern.chunks(4).enumerate() {
            let v = self.r32(self.pmr_base() + boff + 4 * k as u64).await?;
            if v != u32::from_le_bytes(c.try_into().unwrap()) {
                return Err(format!("PMR data buffer dword {k} reads {v:#x}"));
            }
        }
        self.stats.pmr_checks += 1;
        self.pmr_power_cycle_check().await
    }

    /// A power cycle after a write barrier: the PMR keeps its contents, the host re-enables it.
    async fn pmr_power_cycle_check(&mut self) -> R<()> {
        let size = self.pmr_bytes;
        let _ = self.r32(PMRSTS).await?;
        self.h.hook(1, 1).await?;
        self.pmr_enable().await?;
        self.pmr_check(0x100, 0x7700_0000).await?;
        self.pmr_dword_read(size - 4, 0xa5a5_0002).await?;
        Ok(())
    }

    pub async fn session(&mut self, o: &Opts) -> R<Stats> {
        self.seed_rng(o.seed);
        self.use_irq = o.irq;
        self.vectors = o.vectors;
        self.minimal = o.minimal;
        self.msix_table = o.msix_table;
        let entries = 16u16;
        self.bring_up(entries).await?;
        self.identify_all().await?;
        // the other Identify structures (Base Figure 310)
        let others: &[(u8, u32)] = if o.minimal { &[(3u8, 1u32), (5, 1), (6, 0), (7, 0), (8, 1)] } else { &[(3u8, 1u32), (5, 1), (6, 0), (7, 0), (8, 1), (0x10, 0), (0x11, 1), (0x12, 1), (0x13, 0)] };
        for &(cns, nsid) in others {
            let (e, _) = self.identify(cns, nsid).await?;
            if e.status() != Status::SUCCESS {
                return Err(format!("Identify CNS {cns:#x}: {:?}", e.status()));
            }
        }
        // features
        let feats: &[(u8, u32)] = if o.minimal { &[(fid::TEMP_THRESHOLD, 0x0150), (fid::VOLATILE_WC, 1)] } else { &[(fid::ARBITRATION, 0x0000_0003u32), (fid::POWER_MGMT, 0), (fid::TEMP_THRESHOLD, 0x0150), (fid::ERROR_RECOVERY, 0), (fid::VOLATILE_WC, 1), (fid::WRITE_ATOMICITY, 0), (fid::ASYNC_EVENT_CFG, 0), (fid::IRQ_COALESCING, 0)] };
        for &(f, v) in feats {
            let e = self.set_features(f, v).await?;
            if e.status() != Status::SUCCESS {
                return Err(format!("Set Features {f:#x}: {:?}", e.status()));
            }
            for sel in [0u32, 1, 3] {
                let e = self.get_features(f, sel, 0).await?;
                if e.status() != Status::SUCCESS {
                    return Err(format!("Get Features {f:#x} select {sel}: {:?}", e.status()));
                }
                if sel == 0 && f == fid::TEMP_THRESHOLD && e.dw0 != v {
                    return Err(format!("Get Features temperature threshold returned {:#x}", e.dw0));
                }
            }
        }
        if o.vectors > 1 {
            let e = self.set_features(fid::IRQ_VECTOR_CONFIG, 1).await?;
            if e.status() != Status::SUCCESS {
                return Err(format!("Set Features Interrupt Vector Configuration: {:?}", e.status()));
            }
        }
        // queues
        if o.negatives {
            // Invalid Field: the value 65535 requested, while no I/O queue exists yet
            let mut s = Sqe::new(aop::SET_FEATURES, 0, 0);
            s.cdw10 = fid::NUM_QUEUES as u32;
            s.cdw11 = 0xffff | 0xffff << 16;
            self.neg(F::NumQueues65535, 0, s).await?;
        }
        let nc = o.noncontig && !self.cap.cqr;
        let cmb = o.cmb && self.cap.cmbs;
        self.set_num_queues(if o.minimal { 4 } else { 4 + u16::from(nc) + u16::from(cmb) }).await?;
        if o.msix_table && !(self.fault == F::MsixLateProgram) {
            self.program_msix().await?;
        }
        let pairs = self.nq_alloc.0.min(self.nq_alloc.1).min(8) - u16::from(nc) - u16::from(cmb);
        let entries_io = (self.cap.mqes + 1).min(16);
        for qid in 1..=pairs {
            if qid == pairs && o.negatives {
                self.negative_create(qid).await?;
            }
            let (iv, ien) = self.ioq_params(o, qid);
            self.create_io_pair(qid, entries_io, iv, ien).await?;
        }
        if o.msix_table && (self.fault == F::MsixLateProgram) {
            self.program_msix().await?;
        }
        if self.fault == F::DoorbellNoQueue {
            // a tail doorbell of a submission queue that was never created
            let off = sq_tail_db(pairs + 1, self.cap.dstrd);
            self.w32(off, 1).await?;
        }
        for qi in 1..self.queue_count() {
            self.deep_batch(qi).await?;
        }
        for qi in 1..self.queue_count() {
            self.workload(qi, o.rounds).await?;
        }
        // Flush with NSID FFFFFFFFh: VWC.FB says whether the controller accepts it (NVME-V43)
        self.io_batch(1, &[IoReq::new(IoKind::FlushAll, 0, 0)]).await?;
        if nc {
            let qid = pairs + 1;
            let (iv, ien) = self.ioq_params(o, qid);
            let (sq, cq) = (128.min(self.cap.mqes + 1), 512.min(self.cap.mqes + 1));
            self.create_nc_pair(qid, sq, cq, iv, ien).await?;
            let qi = self.queue_count() - 1;
            // traffic across the page boundaries of both queues (SQ: entry 64, CQ: entry 256); a list that is short or misaligned stays in page 0
            let n = if matches!(self.fault, F::QueueListShort | F::QueueListEntryOffset) { 40 } else { 300 };
            self.nc_traffic(qi, n).await?;
        }
        if cmb {
            self.cmb_session(o, pairs + 1 + u16::from(nc)).await?;
        }
        if o.pmr && self.cap.pmrs {
            self.pmr_session().await?;
        }
        if o.negatives {
            self.negative_admin().await?;
            self.negative_io(1).await?;
        }
        // asynchronous events: a Namespace Attribute Changed notice from the model's test hook, then an aborted request
        if o.hook {
            let c = self.aer().await?;
            // Asynchronous Event Configuration bit 8 is clear (the feature loop set 0): the controller does not send the optional notice
            // (NVME-V34); the host enables it and the notice arrives
            self.h.hook(0, 1).await?;
            self.h.wait(NOTICE_SETTLE_CLKS).await;
            let e = self.set_features(fid::ASYNC_EVENT_CFG, 1 << 8).await?;
            if e.status() != Status::SUCCESS {
                return Err(format!("Set Features Asynchronous Event Configuration: {:?}", e.status()));
            }
            self.h.hook(0, 1).await?;
            let e = self.wait_admin(c).await?;
            if e.status() != Status::SUCCESS || e.dw0 & 7 != 2 {
                return Err(format!("Asynchronous Event Request completed with {:?} dword 0 {:#x}", e.status(), e.dw0));
            }
        }
        // log pages
        if !o.minimal {
        // the mandatory log pages of an I/O controller beyond error / SMART / firmware slot: the Supported Log Pages, Commands Supported
        // and Effects and Feature Identifiers Supported and Effects log pages, and the Changed Attached Namespace List the event above names
        for l in [lid::SUPPORTED, lid::CMD_EFFECTS, lid::FEAT_EFFECTS, lid::CHANGED_NS] {
            let (e, d) = self.get_log(l, 4096, 0).await?;
            if e.status() != Status::SUCCESS || d.len() < 4096 {
                return Err(format!("Get Log Page {l:#x}: {:?}", e.status()));
            }
        }
        let crto = self.r32(CRTO).await?;
        if crto & 0xffff == 0 {
            return Err(format!("CRTO {crto:#x}"));
        }
        let (e, _) = self.get_log(lid::ERROR, 256, 0).await?;
        if e.status() != Status::SUCCESS {
            return Err(format!("Get Log Page error: {:?}", e.status()));
        }
        let (e, _) = self.get_log(lid::FW_SLOT, 512, 0).await?;
        if e.status() != Status::SUCCESS {
            return Err(format!("Get Log Page firmware slot: {:?}", e.status()));
        }
        let (e, smart) = self.get_log(lid::SMART, 512, 0).await?;
        if e.status() != Status::SUCCESS || smart.len() < 512 {
            return Err(format!("Get Log Page SMART: {:?}", e.status()));
        }
        }
        // interrupt tests
        if o.coalescing && o.vectors > 1 {
            let e = self.set_features(fid::IRQ_COALESCING, 7 | 2 << 8).await?;
            if e.status() != Status::SUCCESS {
                return Err(format!("Set Features Interrupt Coalescing: {:?}", e.status()));
            }
            let regs = self.regions(1, 4);
            // the completion is read but not acknowledged: an interrupt is owed within the Aggregation Time
            self.defer_cq_db = true;
            self.io_batch(1, &[IoReq::new(IoKind::Read, regs[0].0, regs[0].1)]).await?;
            self.h.wait(220).await;
            self.defer_cq_db = false;
            self.ack_cq(1).await?;
            let e = self.set_features(fid::IRQ_COALESCING, 0).await?;
            if e.status() != Status::SUCCESS {
                return Err(format!("Set Features Interrupt Coalescing: {:?}", e.status()));
            }
        }
        if o.intms {
            self.intms_test().await?;
        }
        if o.msix_table {
            self.msix_mask_test(1).await?;
        }
        if self.fault == F::IntmsInMsix {
            self.w32(INTMS, 1).await?;
            self.w32(INTMC, 1).await?;
        }
        // Format NVM to the 4 KiB format and back (the namespace is erased)
        if !o.minimal {
            let e = self.format(1).await?;
            if e.status() != Status::SUCCESS {
                return Err(format!("Format NVM: {:?}", e.status()));
            }
            self.exp.blocks.clear();
            self.identify_all().await?;
            if self.lbads != 12 {
                return Err(format!("namespace block size after Format NVM: 2^{}", self.lbads));
            }
            self.workload(1, 1).await?;
            // back to the 512 byte format with NSID FFFFFFFFh (every namespace; FNA.FNVMBS says whether that is supported, NVME-V44)
            let e = self.format_nsid(0xffff_ffff, 0).await?;
            if e.status() != Status::SUCCESS {
                return Err(format!("Format NVM: {:?}", e.status()));
            }
            self.exp.blocks.clear();
            self.identify_all().await?;
            self.workload(1, 1).await?;
        }
        // shutdown, reset, a second life, abrupt shutdown
        self.shutdown(false).await?;
        self.reset_and_enable().await?;
        if o.pmr && self.cap.pmrs {
            // the Persistent Memory Region is not reset by a Controller Reset (Figures 59, 60) and keeps its contents
            self.pmr_check(0x100, 0x7700_0000).await?;
        }
        self.identify_all().await?;
        self.shutdown(true).await?;
        self.disable().await?;
        Ok(self.stats.clone())
    }

    /// INTMS masks the vector of the queue's completion: no interrupt while masked, one when unmasked (MSI / pin).
    async fn intms_test(&mut self) -> R<()> {
        // let the interrupts of the completions so far arrive first
        while self.h.wait_irq(300).await {}
        self.w32(INTMS, 1).await?;
        let regs = self.regions(1, 2);
        let (r, n) = regs[0];
        let (s, _, _) = self.build_io(&IoReq::new(IoKind::Read, r, n));
        let cid = self.submit(1, s, true).await?;
        self.h.wait(3000).await;
        self.w32(INTMC, 1).await?;
        if !self.h.wait_irq(20000).await {
            return Err("no interrupt after INTMC unmasked a vector with a pending completion".into());
        }
        self.wait_cids(1, &[cid]).await?;
        Ok(())
    }
}

/// Run the session on `d` (the entry the tests and the Carcilator host program share).
pub async fn session<H: HostIf>(d: &mut NvmeDriver<H>, o: Opts) -> R<Stats> {
    d.session(&o).await
}
