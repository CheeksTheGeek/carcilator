// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The Admin and I/O commands of the driver.

use super::*;
use std::collections::BTreeMap;

/// One I/O request of a batch.
#[derive(Clone, Debug)]
pub enum IoKind {
    Write(Vec<u8>),
    Read,
    Compare(Vec<u8>),
    Zeroes,
    Flush,
    /// Flush with NSID FFFFFFFFh (all namespaces; the controller says whether it supports it in VWC.FB).
    FlushAll,
    Dsm { ranges: Vec<(u64, u32)>, deallocate: bool },
}

#[derive(Clone, Debug)]
pub struct IoReq {
    pub kind: IoKind,
    pub slba: u64,
    pub nlb: u32,
    pub how: Dptr,
    /// Offset of the data buffer within its memory page.
    pub page_off: u64,
}

impl IoReq {
    pub fn new(kind: IoKind, slba: u64, nlb: u32) -> IoReq {
        IoReq { kind, slba, nlb, how: Dptr::Prp, page_off: 0 }
    }
}

/// What the driver keeps of the namespace to verify reads.
#[derive(Default)]
pub struct Expect {
    pub blocks: BTreeMap<u64, Vec<u8>>,
}

impl<H: HostIf> NvmeDriver<H> {
    /// A pseudo random number (xorshift64*, seeded by `seed_rng`).
    pub fn rnd(&mut self) -> u64 {
        let mut x = self.rng;
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        self.rng = x;
        x.wrapping_mul(0x2545_f491_4f6c_dd1d)
    }

    pub fn seed_rng(&mut self, seed: u64) {
        self.rng = seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1;
    }

    pub fn pattern(&mut self, n: usize) -> Vec<u8> {
        let mut v = vec![0u8; n];
        let mut x = self.rnd();
        for b in v.iter_mut() {
            x = x.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            *b = (x >> 33) as u8;
        }
        v
    }

    // ------------------------------------------------------------------------------------------------------------------------------
    // Admin commands (Base chapter 5)
    // ------------------------------------------------------------------------------------------------------------------------------

    pub async fn identify(&mut self, cns: u8, nsid: u32) -> R<(Cqe, Vec<u8>)> {
        let buf = self.alloc(4096, 4096);
        self.h.mwrite(buf, &vec![0xa5u8; 4096]);
        let mut s = Sqe::new(aop::IDENTIFY, 0, nsid);
        s.cdw10 = cns as u32;
        s.prp1 = buf;
        let e = self.cmd(0, s).await?;
        self.h.sync_in(buf, 4096).await;
        let d = if e.status() == Status::SUCCESS { self.h.mread(buf, 4096) } else { Vec::new() };
        Ok((e, d))
    }

    /// Identify Controller, the active namespace list and Identify Namespace of the first namespace (Base 3.5.1 step 7, 8).
    pub async fn identify_all(&mut self) -> R<()> {
        let (e, d) = self.identify(1, 0).await?;
        if e.status() != Status::SUCCESS {
            return Err(format!("Identify Controller: {:?}", e.status()));
        }
        let mdts = d[77];
        self.mdts_bytes = if mdts == 0 { 0 } else { (4096u64 << self.cap.mpsmin) << mdts };
        self.nn = u32::from_le_bytes(d[516..520].try_into().unwrap());
        self.aerl = d[259];
        self.oncs = u16::from_le_bytes(d[520..522].try_into().unwrap());
        let (e, d) = self.identify(2, 0).await?;
        if e.status() != Status::SUCCESS {
            return Err(format!("Identify active namespace list: {:?}", e.status()));
        }
        let first = u32::from_le_bytes(d[0..4].try_into().unwrap());
        if first == 0 {
            return Err("no active namespace".into());
        }
        let (e, d) = self.identify(0, first).await?;
        if e.status() != Status::SUCCESS {
            return Err(format!("Identify Namespace: {:?}", e.status()));
        }
        self.nsze = u64::from_le_bytes(d[0..8].try_into().unwrap());
        let flbas = (d[26] & 0xf) as usize;
        self.lbads = d[128 + 4 * flbas + 2];
        Ok(())
    }

    pub async fn set_features(&mut self, fid: u8, v: u32) -> R<Cqe> {
        let mut s = Sqe::new(aop::SET_FEATURES, 0, 0);
        s.cdw10 = fid as u32;
        s.cdw11 = v;
        self.stats.features += 1;
        self.cmd(0, s).await
    }

    pub async fn get_features(&mut self, fid: u8, sel: u32, cdw11: u32) -> R<Cqe> {
        let mut s = Sqe::new(aop::GET_FEATURES, 0, 0);
        s.cdw10 = fid as u32 | sel << 8;
        s.cdw11 = cdw11;
        self.stats.features += 1;
        self.cmd(0, s).await
    }

    /// Set Features Number of Queues (Base 5.1.25.2.1) and record what the controller allocated.
    pub async fn set_num_queues(&mut self, n: u16) -> R<()> {
        let e = self.set_features(fid::NUM_QUEUES, (n as u32 - 1) | (n as u32 - 1) << 16).await?;
        if e.status() != Status::SUCCESS {
            return Err(format!("Set Features Number of Queues: {:?}", e.status()));
        }
        self.nq_alloc = (e.dw0 as u16 + 1, (e.dw0 >> 16) as u16 + 1);
        Ok(())
    }

    /// Program the MSI-X Table of every vector (address, data) and unmask it (Transport 1.4 3.5).
    pub async fn program_msix(&mut self) -> R<()> {
        for v in 0..self.vectors as u64 {
            let b = MSIX_TABLE + 16 * v;
            self.w32(b, MSIX_ADDR as u32).await?;
            self.w32(b + 4, (MSIX_ADDR >> 32) as u32).await?;
            self.w32(b + 8, MSIX_DATA + v as u32).await?;
            self.w32(b + 12, 0).await?;
        }
        Ok(())
    }

    /// A PRP List describing `pages` (chained over list pages when they do not fit one), returns the pointer of the first list page.
    fn build_list(&mut self, pages: &[u64]) -> u64 {
        let per = (self.page / 8) as usize;
        let first = self.alloc(self.page, self.page);
        let (mut cur, mut i) = (first, 0);
        while i < pages.len() {
            let more = pages.len() - i > per;
            let take = if more { per - 1 } else { pages.len() - i };
            let mut raw = Vec::new();
            for e in &pages[i..i + take] {
                raw.extend_from_slice(&e.to_le_bytes());
            }
            i += take;
            if more {
                let next = self.alloc(self.page, self.page);
                raw.extend_from_slice(&next.to_le_bytes());
                self.h.mwrite(cur, &raw);
                cur = next;
            } else {
                self.h.mwrite(cur, &raw);
            }
        }
        first
    }

    /// The pages of a non-contiguous queue of `bytes` bytes: separate pages with a spare page between neighbours, and the PRP List.
    fn nc_queue(&mut self, bytes: u64) -> (Vec<u64>, u64) {
        let n = bytes.div_ceil(self.page) as usize;
        let mut pages: Vec<u64> = (0..n)
            .map(|_| {
                let a = self.alloc(self.page, self.page);
                self.alloc(self.page, self.page);
                a
            })
            .collect();
        let mut listed = pages.clone();
        if n > 1 && self.fault == DrvFault::QueueListEntryOffset {
            listed[1] += 0x10;
        }
        if n > 1 && self.fault == DrvFault::QueueListShort {
            *listed.last_mut().unwrap() = 0;
            pages.pop();
        }
        (pages, self.build_list(&listed))
    }

    /// Create an I/O queue pair of non-contiguous queues (PC = 0, CAP.CQR = 0): the submission queue has `sq_entries`, the completion
    /// queue `cq_entries` entries, each queue spread over separate pages named by a PRP List (Base 2.4 Figures 573, 576).
    pub async fn create_nc_pair(&mut self, qid: u16, sq_entries: u16, cq_entries: u16, iv: u16, ien: bool) -> R<()> {
        let (cq_pages, cq_list) = self.nc_queue(cq_entries as u64 * 16);
        let (sq_pages, sq_list) = self.nc_queue(sq_entries as u64 * 64);
        let mut s = Sqe::new(aop::CREATE_IOCQ, 0, 0);
        s.prp1 = cq_list;
        s.cdw10 = qid as u32 | (cq_entries as u32 - 1) << 16;
        s.cdw11 = (ien as u32) << 1 | (iv as u32) << 16;
        let e = self.cmd(0, s).await?;
        if e.status() != Status::SUCCESS {
            return Err(format!("Create non-contiguous I/O Completion Queue {qid}: {:?}", e.status()));
        }
        let mut s = Sqe::new(aop::CREATE_IOSQ, 0, 0);
        s.prp1 = sq_list;
        s.cdw10 = qid as u32 | (sq_entries as u32 - 1) << 16;
        s.cdw11 = (qid as u32) << 16;
        let e = self.cmd(0, s).await?;
        if e.status() != Status::SUCCESS {
            return Err(format!("Create non-contiguous I/O Submission Queue {qid}: {:?}", e.status()));
        }
        let (sq_base, cq_base) = (sq_pages[0], cq_pages[0]);
        self.qs.push(Q { qid, sq_base, cq_base, sq_size: sq_entries, cq_size: cq_entries, sq_tail: 0, sq_head: 0, cq_head: 0, phase: true, outstanding: Vec::new(), iv, sq_pages, cq_pages });
        self.stats.queues += 1;
        self.stats.nc_queues += 1;
        Ok(())
    }

    /// Run `n` single-block Reads through queue index `qi` in batches (the queue wraps over its pages), checking each completes.
    pub async fn nc_traffic(&mut self, qi: usize, n: usize) -> R<()> {
        let mut left = n;
        while left > 0 {
            let k = left.min(16);
            let reqs: Vec<IoReq> = (0..k).map(|i| IoReq::new(IoKind::Read, ((n - left + i) % 64) as u64, 1)).collect();
            self.io_batch(qi, &reqs).await?;
            left -= k;
        }
        Ok(())
    }

    // ------------------------------------------------------------------------------------------------------------------------
    // Controller Memory Buffer and Persistent Memory Region (Base 2.4 3.1.4, 8.2.1, 8.2.5)
    // ------------------------------------------------------------------------------------------------------------------------

    /// Enable the CMB at controller address `cba` (CMBMSC: CRE, then CMSE) and read CMBLOC, CMBSZ and CMBSTS. False: no CMB.
    pub async fn cmb_setup(&mut self, cba: u64) -> R<bool> {
        if !self.cap.cmbs {
            return Ok(false);
        }
        // CMBLOC and CMBSZ read 0 while CMBMSC.CRE is 0
        let _ = (self.r32(CMBLOC).await?, self.r32(CMBSZ).await?);
        self.w32(CMBMSC + 4, (cba >> 32) as u32).await?;
        self.w32(CMBMSC, cba as u32 | 1).await?;
        let loc = self.r32(CMBLOC).await?;
        let sz = self.r32(CMBSZ).await?;
        self.cmbsz = sz;
        let size = (sz >> 12) as u64 * 4096;
        if size == 0 || loc >> 12 << 12 != CMB_OFST as u32 {
            return Err(format!("CMB: CMBLOC {loc:#x} CMBSZ {sz:#x}"));
        }
        self.w32(CMBMSC, cba as u32 | 3).await?;
        let sts = self.r32(CMBSTS).await?;
        if sts & 1 != 0 {
            return Err(format!("CMB: CMBSTS {sts:#x} after enabling the controller memory space"));
        }
        // the first 4 KiB of the CMB are the scratch area of the register-level readback test (defined here)
        self.h.cmb_window(cba, CMB_OFST, size);
        self.cmb = Some((cba, size, 4096));
        for k in 0..16u64 {
            self.w32(CMB_OFST + 4 * k, 0xc3b0_0000 | k as u32).await?;
        }
        for k in 0..16u64 {
            let v = self.r32(CMB_OFST + 4 * k).await?;
            if v != 0xc3b0_0000 | k as u32 {
                return Err(format!("CMB scratch dword {k} reads {v:#x}"));
            }
        }
        Ok(true)
    }

    /// With the controller memory space disabled (CMBMSC.CMSE = 0) an address inside the CMB range is host memory: a Write and a Read whose
    /// data buffer has such an address must move the data through host memory (Base 2.4 8.2.1, Figure 52 CMSE), then the space is enabled again.
    pub async fn cmb_cmse_test(&mut self, qi: usize) -> R<()> {
        let Some((cba, size, next)) = self.cmb else { return Ok(()) };
        self.w32(CMBMSC, cba as u32 | 1).await?;
        self.h.cmb_window(cba, CMB_OFST, 0);
        let lbs = 1usize << self.lbads;
        let buf = cba + 0x3000;
        let pattern: Vec<u8> = (0..lbs).map(|i| (i * 11 + 3) as u8).collect();
        self.h.mwrite(buf, &pattern);
        let mut s = Sqe::new(nop::WRITE, 0, 1);
        s.cdw10 = 300;
        s.prp1 = buf;
        let e = self.cmd(qi, s).await?;
        if e.status() != Status::SUCCESS {
            return Err(format!("Write with a CMB-range address and CMSE = 0: {:?}", e.status()));
        }
        self.h.mwrite(buf, &vec![0u8; lbs]);
        let mut s = Sqe::new(nop::READ, 0, 1);
        s.cdw10 = 300;
        s.prp1 = buf;
        let e = self.cmd(qi, s).await?;
        if e.status() != Status::SUCCESS {
            return Err(format!("Read with a CMB-range address and CMSE = 0: {:?}", e.status()));
        }
        let got = self.h.mread(buf, lbs);
        self.w32(CMBMSC, cba as u32 | 3).await?;
        self.h.cmb_window(cba, CMB_OFST, size);
        self.cmb = Some((cba, size, next));
        if got != pattern {
            return Err("data of a CMSE = 0 transfer differs".into());
        }
        Ok(())
    }

    /// `len` bytes of CMB space, `align` aligned: the controller address.
    pub fn cmb_alloc(&mut self, len: u64, align: u64) -> u64 {
        let (cba, size, next) = self.cmb.expect("cmb_alloc without a CMB");
        let off = next.div_ceil(align) * align;
        assert!(off + len <= size, "CMB exhausted");
        self.cmb = Some((cba, size, off + len));
        cba + off
    }

    /// An I/O queue pair whose Submission Queue (when CMBSZ.SQS) and Completion Queue (when CQS) live in the CMB.
    pub async fn create_cmb_pair(&mut self, qid: u16, entries: u16, iv: u16, ien: bool) -> R<()> {
        let sq_in = self.cmbsz & 1 != 0;
        let cq_in = self.cmbsz & 2 != 0 || self.fault == DrvFault::CmbCqUnsupported;
        let cq_base = if cq_in { self.cmb_alloc(entries as u64 * 16, self.page) } else { self.alloc(entries as u64 * 16, self.page) };
        let sq_base = if sq_in { self.cmb_alloc(entries as u64 * 64, self.page) } else { self.alloc(entries as u64 * 64, self.page) };
        // a Completion Queue starts with every phase tag 0 (Base 4.2.4)
        self.h.mwrite(cq_base, &vec![0u8; entries as usize * 16]);
        let mut s = Sqe::new(aop::CREATE_IOCQ, 0, 0);
        s.prp1 = cq_base;
        s.cdw10 = qid as u32 | (entries as u32 - 1) << 16;
        s.cdw11 = 1 | (ien as u32) << 1 | (iv as u32) << 16;
        let e = self.cmd(0, s).await?;
        if e.status() != Status::SUCCESS {
            return Err(format!("Create I/O Completion Queue {qid} in the CMB: {:?}", e.status()));
        }
        let mut s = Sqe::new(aop::CREATE_IOSQ, 0, 0);
        s.prp1 = sq_base;
        s.cdw10 = qid as u32 | (entries as u32 - 1) << 16;
        s.cdw11 = 1 | (qid as u32) << 16;
        let e = self.cmd(0, s).await?;
        if e.status() != Status::SUCCESS {
            return Err(format!("Create I/O Submission Queue {qid} in the CMB: {:?}", e.status()));
        }
        self.qs.push(Q { qid, sq_base, cq_base, sq_size: entries, cq_size: entries, sq_tail: 0, sq_head: 0, cq_head: 0, phase: true, outstanding: Vec::new(), iv, sq_pages: Vec::new(), cq_pages: Vec::new() });
        self.stats.queues += 1;
        Ok(())
    }

    /// Writes and Reads whose data buffers (and, for the three-page transfer, PRP List) are in the CMB, on queue index `qi`.
    pub async fn cmb_traffic(&mut self, qi: usize) -> R<()> {
        let lbs = 1usize << self.lbads;
        let page = self.page as usize;
        for (k, blocks) in [1usize, 2, 3 * page / lbs].into_iter().enumerate() {
            let len = blocks * lbs;
            let slba = 8 + 64 * k as u64;
            let buf = self.cmb_alloc(len as u64, self.page);
            let pattern: Vec<u8> = (0..len).map(|i| (i * 7 + k * 31 + 5) as u8).collect();
            self.h.mwrite(buf, &pattern);
            let mut s = Sqe::new(nop::WRITE, 0, 1);
            s.cdw10 = slba as u32;
            s.cdw12 = blocks as u32 - 1;
            self.set_cmb_prp(&mut s, buf, len);
            let e = self.cmd(qi, s).await?;
            if e.status() != Status::SUCCESS {
                return Err(format!("Write from the CMB ({len} bytes): {:?}", e.status()));
            }
            // clear the buffer, Read the blocks back into it and compare
            self.h.mwrite(buf, &vec![0u8; len]);
            let mut s = Sqe::new(nop::READ, 0, 1);
            s.cdw10 = slba as u32;
            s.cdw12 = blocks as u32 - 1;
            self.set_cmb_prp(&mut s, buf, len);
            let e = self.cmd(qi, s).await?;
            if e.status() != Status::SUCCESS {
                return Err(format!("Read into the CMB ({len} bytes): {:?}", e.status()));
            }
            self.h.sync_in(buf, len).await;
            let got = self.h.mread(buf, len);
            if got != pattern {
                return Err(format!("Read into the CMB ({len} bytes at {buf:#x}): data differs from what was written"));
            }
            self.stats.cmb_cmds += 2;
        }
        Ok(())
    }

    /// PRP1 / PRP2 of `len` bytes at CMB address `buf`, the PRP List (when needed) in the CMB.
    fn set_cmb_prp(&mut self, s: &mut Sqe, buf: u64, len: usize) {
        s.prp1 = buf;
        let page = self.page;
        if len as u64 <= page {
            return;
        }
        if len as u64 <= 2 * page {
            s.prp2 = buf + page;
            return;
        }
        let list = self.cmb_alloc(self.page, self.page);
        let n = (len as u64).div_ceil(page) - 1;
        let raw: Vec<u8> = (1..=n).flat_map(|i| (buf + i * page).to_le_bytes()).collect();
        self.h.mwrite(list, &raw);
        s.prp2 = list;
    }

    /// A command of a host memory queue whose PRP List is in the CMB: Invalid Use of Controller Memory Buffer (12h).
    pub async fn cmb_list_negative(&mut self, qi: usize) -> R<()> {
        let page = self.page as usize;
        let len = 3 * page;
        let host_buf = self.alloc(len as u64, self.page);
        let list = self.cmb_alloc(self.page, self.page);
        let raw: Vec<u8> = (1..3u64).flat_map(|i| (host_buf + i * self.page).to_le_bytes()).collect();
        self.h.mwrite(list, &raw);
        let mut s = Sqe::new(nop::READ, 0, 1);
        s.cdw12 = (len / (1usize << self.lbads)) as u32 - 1;
        s.prp1 = host_buf;
        s.prp2 = list;
        self.neg(DrvFault::CmbListInHostQueue, qi, s).await?;
        Ok(())
    }

    /// Enable the PMR and wait for PMRSTS.NRDY to clear (a poll limit of twenty PMRCAP windows, PMRTO times PMRTU; a poll every 16
    /// clocks, or every 1/256 of the window when that is longer).
    pub async fn pmr_enable(&mut self) -> R<()> {
        let cap = self.r32(PMRCAP).await?;
        let window = pmr_window_clks(cap).max(PMR_TO_UNIT_CLKS);
        let step = (window / 256).max(16);
        self.w32(PMRCTL, 1).await?;
        let mut waited = 0;
        loop {
            let sts = self.r32(PMRSTS).await?;
            if sts >> 8 & 1 == 0 {
                return Ok(());
            }
            if waited > 20 * window {
                return Err(format!("PMRSTS.NRDY stayed set for {waited} clocks"));
            }
            self.h.wait(step).await;
            waited += step;
        }
    }

    pub async fn pmr_disable(&mut self) -> R<()> {
        self.w32(PMRCTL, 0).await?;
        self.h.wait(64).await;
        let sts = self.r32(PMRSTS).await?;
        if sts >> 8 & 1 == 0 {
            return Err("PMRSTS.NRDY clear after PMRCTL.EN was cleared".into());
        }
        Ok(())
    }

    /// Write 16 dwords of pattern `tag` into the PMR (offset `base`), read PMRSTS (a write barrier), read the dwords back.
    pub async fn pmr_write_and_check(&mut self, base: u64, tag: u32) -> R<()> {
        for k in 0..16u64 {
            self.w32(self.pmr_base() + base + 4 * k, tag ^ k as u32).await?;
        }
        let _ = self.r32(PMRSTS).await?;
        self.pmr_check(base, tag).await
    }

    pub async fn pmr_check(&mut self, base: u64, tag: u32) -> R<()> {
        for k in 0..16u64 {
            let v = self.r32(self.pmr_base() + base + 4 * k).await?;
            if v != tag ^ k as u32 {
                return Err(format!("PMR offset {:#x} reads {v:#x}, expected {:#x}", base + 4 * k, tag ^ k as u32));
            }
        }
        self.stats.pmr_checks += 1;
        Ok(())
    }

    /// Write the dword at PMR offset `off`, read PMRSTS (a write barrier) and read it back.
    pub async fn pmr_dword_check(&mut self, off: u64, v: u32) -> R<()> {
        self.w32(self.pmr_base() + off, v).await?;
        let _ = self.r32(PMRSTS).await?;
        self.pmr_dword_read(off, v).await
    }

    /// Read the dword at PMR offset `off`: it must be `v`.
    pub async fn pmr_dword_read(&mut self, off: u64, v: u32) -> R<()> {
        let got = self.r32(self.pmr_base() + off).await?;
        if got != v {
            return Err(format!("PMR offset {off:#x} reads {got:#x}, expected {v:#x}"));
        }
        self.stats.pmr_checks += 1;
        Ok(())
    }

    /// Mask the vector of queue index `qi`, complete one command on it, read the PBA, unmask the vector and let the message arrive.
    pub async fn msix_mask_test(&mut self, qi: usize) -> R<()> {
        let v = self.qs[qi].iv as u64;
        let tbl = MSIX_TABLE + 16 * v + 12;
        self.w32(tbl, 1).await?;
        self.io_batch(qi, &[IoReq::new(IoKind::Read, 0, 1)]).await?;
        self.h.wait(MSIX_SETTLE_CLKS).await; // a message still in flight over the link has arrived (or was never sent) before the PBA is read
        let _pba = self.r32(MSIX_PBA + 4 * (v / 32)).await?;
        self.w32(tbl, 0).await?;
        self.h.wait(MSIX_SETTLE_CLKS).await;
        self.stats.msix_masks += 1;
        Ok(())
    }

    /// Create an I/O Completion Queue and an I/O Submission Queue of `entries` entries with the same identifier.
    pub async fn create_io_pair(&mut self, qid: u16, entries: u16, iv: u16, ien: bool) -> R<()> {
        let cq_base = self.alloc(entries as u64 * 16, self.page);
        let sq_base = self.alloc(entries as u64 * 64, self.page);
        let mut s = Sqe::new(aop::CREATE_IOCQ, 0, 0);
        s.prp1 = cq_base;
        s.cdw10 = qid as u32 | (entries as u32 - 1) << 16;
        s.cdw11 = 1 | (ien as u32) << 1 | (iv as u32) << 16;
        let e = self.cmd(0, s).await?;
        if e.status() != Status::SUCCESS {
            return Err(format!("Create I/O Completion Queue {qid}: {:?}", e.status()));
        }
        let mut s = Sqe::new(aop::CREATE_IOSQ, 0, 0);
        s.prp1 = sq_base;
        s.cdw10 = qid as u32 | (entries as u32 - 1) << 16;
        s.cdw11 = 1 | (qid as u32) << 16;
        let e = self.cmd(0, s).await?;
        if e.status() != Status::SUCCESS {
            return Err(format!("Create I/O Submission Queue {qid}: {:?}", e.status()));
        }
        self.qs.push(Q { qid, sq_base, cq_base, sq_size: entries, cq_size: entries, sq_tail: 0, sq_head: 0, cq_head: 0, phase: true, outstanding: Vec::new(), iv, sq_pages: Vec::new(), cq_pages: Vec::new() });
        self.stats.queues += 1;
        Ok(())
    }

    /// Delete the last I/O queue pair (Submission Queue first, then the Completion Queue).
    pub async fn delete_last_io_pair(&mut self) -> R<()> {
        let qid = self.qs.last().map(|q| q.qid).unwrap_or(0);
        if qid == 0 {
            return Ok(());
        }
        let mut s = Sqe::new(aop::DELETE_IOSQ, 0, 0);
        s.cdw10 = qid as u32;
        let e = self.cmd(0, s).await?;
        if e.status() != Status::SUCCESS {
            return Err(format!("Delete I/O Submission Queue {qid}: {:?}", e.status()));
        }
        let mut s = Sqe::new(aop::DELETE_IOCQ, 0, 0);
        s.cdw10 = qid as u32;
        let e = self.cmd(0, s).await?;
        if e.status() != Status::SUCCESS {
            return Err(format!("Delete I/O Completion Queue {qid}: {:?}", e.status()));
        }
        self.qs.pop();
        Ok(())
    }

    pub async fn delete_all_io_queues(&mut self) -> R<()> {
        while self.qs.len() > 1 {
            self.delete_last_io_pair().await?;
        }
        Ok(())
    }

    pub async fn get_log(&mut self, lid: u8, bytes: usize, lpo: u32) -> R<(Cqe, Vec<u8>)> {
        let buf = self.alloc(bytes as u64, 4096);
        let mut s = Sqe::new(aop::GET_LOG_PAGE, 0, 0xffff_ffff);
        s.cdw10 = lid as u32 | ((bytes as u32 / 4 - 1) & 0xffff) << 16;
        s.cdw12 = lpo;
        s.prp1 = buf;
        if bytes > 4096 {
            self.set_dptr(&mut s, buf, bytes, Dptr::Prp);
        }
        self.stats.logs += 1;
        let e = self.cmd(0, s).await?;
        self.h.sync_in(buf, bytes).await;
        let d = if e.status() == Status::SUCCESS { self.h.mread(buf, bytes) } else { Vec::new() };
        Ok((e, d))
    }

    /// Submit an Asynchronous Event Request without waiting for it.
    pub async fn aer(&mut self) -> R<u16> {
        self.stats.aers += 1;
        self.stats.admin += 1;
        self.submit(0, Sqe::new(aop::ASYNC_EVENT, 0, 0), true).await
    }

    pub async fn abort(&mut self, sqid: u16, cid: u16) -> R<Cqe> {
        self.stats.aborts += 1;
        let mut s = Sqe::new(aop::ABORT, 0, 0);
        s.cdw10 = sqid as u32 | (cid as u32) << 16;
        self.cmd(0, s).await
    }

    pub async fn format(&mut self, lbaf: u8) -> R<Cqe> {
        self.format_nsid(1, lbaf).await
    }

    /// Format NVM of namespace `nsid` (FFFFFFFFh: every namespace).
    pub async fn format_nsid(&mut self, nsid: u32, lbaf: u8) -> R<Cqe> {
        let mut s = Sqe::new(aop::FORMAT_NVM, 0, nsid);
        s.cdw10 = lbaf as u32;
        self.stats.formats += 1;
        self.cmd(0, s).await
    }

    pub fn last_bucket_clear(&mut self) {
        self.last_bucket = None;
    }

    /// Wait for the completion of an already submitted admin command.
    pub async fn wait_admin(&mut self, cid: u16) -> R<Cqe> {
        Ok(self.wait_cids(0, &[cid]).await?.remove(0))
    }

    /// A deliberately invalid (or, when `self.fault == f`, an unflagged: rule violating) command: the action `f` builds. The
    /// completion is returned; its status is checked by the checker against what the specification names.
    pub async fn neg(&mut self, f: DrvFault, qi: usize, s: Sqe) -> R<Cqe> {
        self.h.negative(self.fault != f);
        let r = self.cmd(qi, s).await;
        self.h.negative(false);
        self.stats.negatives += 1;
        r
    }

    // ------------------------------------------------------------------------------------------------------------------------------
    // I/O (NVM Command Set chapter 3)
    // ------------------------------------------------------------------------------------------------------------------------------

    /// Build the command of `r` (data buffer allocated and filled) without submitting it.
    pub fn build_io(&mut self, r: &IoReq) -> (Sqe, u64, usize) {
        let lbs = 1usize << self.lbads;
        let mut s = Sqe::new(0, 0, 1);
        let len = r.nlb as usize * lbs;
        let mut buf = 0;
        match &r.kind {
            IoKind::Write(d) | IoKind::Compare(d) => {
                s.opc = if matches!(r.kind, IoKind::Write(_)) { nop::WRITE } else { nop::COMPARE };
                buf = self.alloc(len as u64 + r.page_off + 4096, 4096) + r.page_off;
                self.h.mwrite(buf, d);
            }
            IoKind::Read => {
                s.opc = nop::READ;
                buf = self.alloc(len as u64 + r.page_off + 4096, 4096) + r.page_off;
                self.h.mwrite(buf, &vec![0xeeu8; len]);
            }
            IoKind::Zeroes => s.opc = nop::WRITE_ZEROES,
            IoKind::Flush => s.opc = nop::FLUSH,
            IoKind::FlushAll => {
                s.opc = nop::FLUSH;
                s.nsid = 0xffff_ffff;
            }
            IoKind::Dsm { ranges, deallocate } => {
                s.opc = nop::DATASET_MGMT;
                s.cdw10 = ranges.len() as u32 - 1;
                s.cdw11 = (*deallocate as u32) << 2;
                let mut raw = Vec::new();
                for (slba, n) in ranges {
                    raw.extend_from_slice(&0u32.to_le_bytes());
                    raw.extend_from_slice(&n.to_le_bytes());
                    raw.extend_from_slice(&slba.to_le_bytes());
                }
                let b = self.alloc(raw.len() as u64 + 16, 4096);
                self.h.mwrite(b, &raw);
                let n = raw.len();
                self.set_dptr(&mut s, b, n, Dptr::Prp);
                return (s, b, n);
            }
        }
        if !matches!(r.kind, IoKind::Flush | IoKind::FlushAll | IoKind::Zeroes | IoKind::Dsm { .. }) {
            self.set_dptr(&mut s, buf, len, r.how);
        }
        if !matches!(r.kind, IoKind::Flush | IoKind::FlushAll | IoKind::Dsm { .. }) {
            s.cdw10 = r.slba as u32;
            s.cdw11 = (r.slba >> 32) as u32;
            s.cdw12 = r.nlb.wrapping_sub(1) & 0xffff;
        }
        (s, buf, len)
    }

    /// Submit a batch on queue index `qi` with one doorbell write, wait for all, verify the data of reads against what the driver wrote.
    pub async fn io_batch(&mut self, qi: usize, reqs: &[IoReq]) -> R<Vec<Cqe>> {
        let mut cids = Vec::new();
        let mut bufs = Vec::new();
        for r in reqs {
            let (s, buf, len) = self.build_io(r);
            let bucket = self.last_bucket.take();
            cids.push(self.submit(qi, s, false).await?);
            bufs.push((buf, len, bucket));
            self.stats.io += 1;
        }
        self.ring_sq(qi).await?;
        let cqes = self.wait_cids(qi, &cids).await?;
        let lbs = 1usize << self.lbads;
        for ((r, e), (buf, len, bucket)) in reqs.iter().zip(&cqes).zip(&bufs) {
            let ok = e.status() == Status::SUCCESS;
            if !ok {
                return Err(format!("{:?} slba {} nlb {}: status {:?}", std::mem::discriminant(&r.kind), r.slba, r.nlb, e.status()));
            }
            match &r.kind {
                IoKind::Write(d) => {
                    self.stats.writes += 1;
                    for i in 0..r.nlb as u64 {
                        self.exp.blocks.insert(r.slba + i, d[i as usize * lbs..(i as usize + 1) * lbs].to_vec());
                    }
                }
                IoKind::Read => {
                    self.stats.reads += 1;
                    self.h.sync_in(*buf, *len).await;
                    let got = self.h.mread(*buf, *len);
                    for i in 0..r.nlb as u64 {
                        let want = self.exp.blocks.get(&(r.slba + i)).cloned().unwrap_or_else(|| vec![0; lbs]);
                        let (a, b) = (i as usize * lbs, (i as usize + 1) * lbs);
                        let skip = bucket.is_some_and(|(bs, bl)| a < bs + bl && bs < b);
                        if !skip && got[a..b] != want[..] {
                            return Err(format!("Read of block {} returned wrong data", r.slba + i));
                        }
                    }
                }
                IoKind::Compare(_) => self.stats.compares += 1,
                IoKind::Zeroes => {
                    self.stats.zeroes += 1;
                    for i in 0..r.nlb as u64 {
                        self.exp.blocks.remove(&(r.slba + i));
                    }
                }
                IoKind::Flush | IoKind::FlushAll => self.stats.flushes += 1,
                IoKind::Dsm { ranges, deallocate } => {
                    self.stats.dsm += 1;
                    if *deallocate {
                        for (s, n) in ranges {
                            for i in 0..*n as u64 {
                                self.exp.blocks.remove(&(s + i));
                            }
                        }
                    }
                }
            }
        }
        Ok(cqes)
    }

    /// One I/O command that is expected to complete with an error status (a Compare with different data, ...).
    pub async fn io_one(&mut self, qi: usize, r: &IoReq) -> R<Cqe> {
        let (s, _, _) = self.build_io(r);
        self.last_bucket = None;
        self.cmd(qi, s).await
    }
}
