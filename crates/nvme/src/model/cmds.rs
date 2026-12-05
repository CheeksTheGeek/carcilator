// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Identify, Get Log Page and the NVM command set of the behavioural controller.

use super::*;

fn put_str(b: &mut [u8], off: usize, len: usize, s: &str) {
    for i in 0..len {
        b[off + i] = *s.as_bytes().get(i).unwrap_or(&b' ');
    }
}

impl Ctrl {
    /// Identify Controller (Base 2.1 Figure 312) with the NVM command set fields.
    pub(super) fn identify_controller(&self) -> Vec<u8> {
        let mut b = vec![0u8; 4096];
        b[0..2].copy_from_slice(&0x1d1du16.to_le_bytes());
        b[2..4].copy_from_slice(&0x1d1du16.to_le_bytes());
        put_str(&mut b, 4, 20, "CARC0001");
        put_str(&mut b, 24, 40, "Carcilator NVMe model");
        put_str(&mut b, 64, 8, "1.0");
        b[72] = 6; // RAB
        b[77] = self.cfg.mdts;
        b[80..84].copy_from_slice(&0x0002_0100u32.to_le_bytes()); // VER 2.1.0
        b[256..258].copy_from_slice(&0x0002u16.to_le_bytes()); // OACS: Format NVM
        b[111] = if self.fault == ModelFault::CntrlTypeNotReported { 0 } else { 1 }; // CNTRLTYPE: I/O controller
        b[258] = 3; // ACL (0's based: four Abort commands)
        b[259] = 3; // AERL (0's based: four outstanding AERs)
        b[260] = 0x02; // FRMW: one firmware slot
        b[261] = 0x04; // LPA: Get Log Page offset and extended number of dwords
        b[262] = 63; // ELPE (0's based: 64 error log entries)
        b[263] = 0; // NPSS: one power state
        b[266..268].copy_from_slice(&0x0157u16.to_le_bytes()); // WCTEMP
        b[268..270].copy_from_slice(&0x0166u16.to_le_bytes()); // CCTEMP
        if self.fault == ModelFault::IdentifyBadEntrySize {
            b[512] = 0x76;
            b[513] = 0x55;
        } else {
            b[512] = 0x66; // SQES: required and maximum 2^6
            b[513] = 0x44; // CQES: required and maximum 2^4
        }
        b[516..520].copy_from_slice(&self.cfg.nn.to_le_bytes());
        b[520..522].copy_from_slice(&0x000du16.to_le_bytes()); // ONCS: Compare, Dataset Management, Write Zeroes
        b[525] = 1; // VWC present
        b[536..540].copy_from_slice(&(0x0001_0000u32 | 0x0004_0000 | 0x2).to_le_bytes()); // SGLS: dword aligned, bit bucket, length larger than data
        put_str(&mut b, 768, 256, "nqn.2026-12.io.carc:nvme-model");
        b
    }

    pub(super) fn identify_ns(&self, nsid: u32) -> Vec<u8> {
        let mut b = vec![0u8; 4096];
        if nsid != 1 {
            return b;
        }
        let ns = &self.ns[0];
        b[0..8].copy_from_slice(&ns.nsze.to_le_bytes());
        b[8..16].copy_from_slice(&ns.nsze.to_le_bytes());
        b[16..24].copy_from_slice(&ns.nsze.to_le_bytes());
        b[25] = (LBAF_DS.len() - 1) as u8; // NLBAF (0's based)
        b[26] = ns.fmt; // FLBAS
        b[33] = 1; // DLFEAT: deallocated or unwritten blocks read as zeroes
        b[120..128].copy_from_slice(&0x0000_c0de_0000_0001u64.to_le_bytes()); // EUI64
        for (i, &ds) in LBAF_DS.iter().enumerate() {
            b[128 + 4 * i + 2] = ds;
        }
        b
    }

    pub(super) fn active_ns_list(&self, after: u32) -> Vec<u8> {
        let mut b = vec![0u8; 4096];
        if after < 1 {
            b[0..4].copy_from_slice(&1u32.to_le_bytes());
        }
        b
    }

    pub(super) fn ns_descriptors(&self, nsid: u32) -> Option<Vec<u8>> {
        if nsid != 1 {
            return None;
        }
        let mut b = vec![0u8; 4096];
        b[0] = 1; // NIDT: IEEE EUI-64
        b[1] = 8; // NIDL
        b[4..12].copy_from_slice(&0x0000_c0de_0000_0001u64.to_le_bytes());
        Some(b)
    }

    pub(super) async fn identify<D: Dma>(rc: &Rc<RefCell<Ctrl>>, dma: &mut D, sqe: &Sqe) -> Status {
        let cns = (sqe.cdw10 & 0xff) as u8;
        let csi = (sqe.cdw11 >> 24) as u8;
        let nsid = sqe.nsid;
        let data = {
            let c = rc.borrow();
            match cns {
                0x00 => {
                    if nsid == 0 || nsid > c.cfg.nn && nsid != 0xffff_ffff {
                        return Status::INVALID_NS_OR_FORMAT;
                    }
                    c.identify_ns(nsid)
                }
                0x01 => c.identify_controller(),
                0x02 | 0x10 => {
                    if nsid >= 0xffff_fffe {
                        return Status::INVALID_FIELD;
                    }
                    c.active_ns_list(nsid)
                }
                0x03 => match c.ns_descriptors(nsid) {
                    Some(d) => d,
                    None => return Status::INVALID_NS_OR_FORMAT,
                },
                0x05 | 0x11 if cns == 0x11 || csi == 0 => {
                    if nsid == 0 || nsid > c.cfg.nn {
                        return Status::INVALID_NS_OR_FORMAT;
                    }
                    if cns == 0x11 { c.identify_ns(nsid) } else { vec![0u8; 4096] }
                }
                0x06 if csi == 0 => vec![0u8; 4096],
                0x08 => {
                    if nsid == 0 || nsid > c.cfg.nn && nsid != 0xffff_ffff || c.fault == ModelFault::IndependentRejected {
                        return Status::INVALID_NS_OR_FORMAT;
                    }
                    let mut b = vec![0u8; 4096];
                    if c.fault == ModelFault::IndependentReserved {
                        b[0] |= 0x04;
                    }
                    b
                }
                0x07 if csi == 0 => {
                    if nsid >= 0xffff_fffe {
                        return Status::INVALID_FIELD;
                    }
                    c.active_ns_list(nsid)
                }
                0x12 | 0x13 => {
                    let mut b = vec![0u8; 4096];
                    b[0..2].copy_from_slice(&1u16.to_le_bytes());
                    b
                }
                _ => return Status::INVALID_FIELD,
            }
        };
        Ctrl::to_host(rc, dma, sqe, &data).await
    }

    pub(super) async fn get_log<D: Dma>(rc: &Rc<RefCell<Ctrl>>, dma: &mut D, sqe: &Sqe) -> Status {
        let lid = sqe.cdw10 as u8;
        let numd = ((sqe.cdw10 >> 16) as u64 | (sqe.cdw11 as u64 & 0xffff) << 16) + 1;
        let lpo = sqe.cdw12 as u64 | (sqe.cdw13 as u64) << 32;
        let ot = sqe.cdw14 >> 23 & 1 != 0;
        let log: Vec<u8> = {
            let c = rc.borrow();
            match lid {
                lid::ERROR => {
                    let mut v = vec![0u8; 64 * 64];
                    for (i, e) in c.err_log.iter().enumerate() {
                        v[64 * i..64 * i + 64].copy_from_slice(e);
                    }
                    v
                }
                lid::SMART => {
                    let mut v = vec![0u8; 512];
                    let temp: u16 = 0x0138;
                    v[1..3].copy_from_slice(&temp.to_le_bytes());
                    v[3] = 100; // available spare
                    v[4] = 10; // available spare threshold
                    v[64..72].copy_from_slice(&(if c.fault == ModelFault::SmartCounters { 0 } else { c.reads }).to_le_bytes());
                    v[80..88].copy_from_slice(&c.writes.to_le_bytes());
                    v[112..120].copy_from_slice(&1u64.to_le_bytes()); // power cycles
                    v[176..184].copy_from_slice(&c.err_count.to_le_bytes());
                    v
                }
                lid::SUPPORTED => {
                    // 1024 dwords, one per log page identifier: bit 0 = supported (Figure 211)
                    let mut v = vec![0u8; 4096];
                    for l in [lid::SUPPORTED, lid::ERROR, lid::SMART, lid::FW_SLOT, lid::CHANGED_NS, lid::CMD_EFFECTS, lid::FEAT_EFFECTS] {
                        if !(c.fault == ModelFault::LogSupportMissing && l == lid::CMD_EFFECTS) {
                            v[4 * l as usize] = 1;
                        }
                    }
                    v
                }
                lid::CHANGED_NS if c.fault != ModelFault::ChangedNsRejected => {
                    let mut v = vec![0u8; 4096];
                    v[0..4].copy_from_slice(&1u32.to_le_bytes()); // namespace 1 changed
                    v
                }
                lid::CMD_EFFECTS => {
                    // 1024 dwords of Admin commands then 1024 of I/O commands (NVM command set): CSUPP bit 0, LBCC bit 1
                    let mut v = vec![0u8; 4096];
                    let mut set = |base: usize, opc: usize, effects: u32| v[4 * (base + opc)..4 * (base + opc) + 4].copy_from_slice(&(1 | effects).to_le_bytes());
                    for opc in [0x00, 0x01, 0x02, 0x04, 0x05, 0x06, 0x08, 0x09, 0x0a, 0x0c] {
                        set(0, opc, 0);
                    }
                    set(0, 0x80, 2);
                    if c.fault != ModelFault::CmdEffectsMissing {
                        set(256, 0x00, 0);
                    }
                    set(256, 0x01, 2);
                    set(256, 0x02, 0);
                    set(256, 0x05, 0);
                    set(256, 0x08, 2);
                    set(256, 0x09, 2);
                    if c.fault == ModelFault::CmdEffectsDirty {
                        // an unsupported command (Admin 0x7c, Doorbell Buffer Config) with a field set
                        v[4 * 0x7c + 2] = 1;
                    }
                    v
                }
                lid::FEAT_EFFECTS => {
                    let mut v = vec![0u8; 4096];
                    for f in [1usize, 2, 4, 5, 6, 7, 8, 9, 0x0a, 0x0b] {
                        if !(c.fault == ModelFault::FeatEffectsMissing && f == 7) {
                            v[4 * f] = 1;
                        }
                    }
                    v
                }
                lid::FW_SLOT => {
                    let mut v = vec![0u8; 512];
                    v[0] = 1; // AFI: slot 1 active
                    put_str(&mut v, 8, 8, "1.0");
                    v
                }
                _ => return Status::INVALID_LOG_PAGE,
            }
        };
        if ot {
            return Status::INVALID_FIELD;
        }
        if lpo > log.len() as u64 {
            return Status::INVALID_FIELD;
        }
        let len = (numd * 4) as usize;
        if len > 1 << 20 {
            return Status::INVALID_FIELD;
        }
        let mut data = vec![0u8; len];
        let start = (lpo & !3) as usize;
        let n = log.len().saturating_sub(start).min(len);
        data[..n].copy_from_slice(&log[start..start + n]);
        Ctrl::to_host(rc, dma, sqe, &data).await
    }

    // --------------------------------------------------------------------------------------------------------------------------
    // NVM command set
    // --------------------------------------------------------------------------------------------------------------------------

    fn lba_check(&self, slba: u64, nlb: u64) -> Result<(), Status> {
        let nsze = self.ns[0].nsze;
        let end = slba.checked_add(nlb);
        let off_by_one = self.fault == ModelFault::RangeOffByOne && end == Some(nsze);
        if end.is_none_or(|e| e > nsze) || off_by_one { Err(Status::LBA_RANGE) } else { Ok(()) }
    }

    fn mdts_bytes(&self) -> Option<u64> {
        if self.cfg.mdts == 0 { None } else { Some((4096u64 << self.cfg.mpsmin) << self.cfg.mdts) }
    }

    pub(super) async fn io<D: Dma>(rc: &Rc<RefCell<Ctrl>>, dma: &mut D, sqe: &Sqe) -> (Status, u32) {
        let nsid = sqe.nsid;
        match sqe.opc {
            nop::FLUSH => {
                if nsid != 1 && nsid != 0xffff_ffff {
                    return (Status::INVALID_NS_OR_FORMAT, 0);
                }
                return (Status::SUCCESS, 0);
            }
            nop::READ | nop::WRITE | nop::COMPARE | nop::WRITE_ZEROES | nop::DATASET_MGMT => {}
            _ => return (Status::INVALID_OPCODE, 0),
        }
        if nsid != 1 {
            return (Status::INVALID_NS_OR_FORMAT, 0);
        }
        if sqe.opc == nop::DATASET_MGMT {
            return (Ctrl::dsm(rc, dma, sqe).await, 0);
        }
        let slba = sqe.cdw10 as u64 | (sqe.cdw11 as u64) << 32;
        let nlb = (sqe.cdw12 & 0xffff) as u64 + 1;
        let (lbads, bytes) = {
            let c = rc.borrow();
            let ds = c.ns[0].lbads;
            let bytes = nlb << ds;
            if sqe.opc != nop::WRITE_ZEROES && c.mdts_bytes().is_some_and(|m| bytes > m) {
                return (Status::INVALID_FIELD, 0);
            }
            if let Err(e) = c.lba_check(slba, nlb) {
                return (e, 0);
            }
            (ds, bytes as usize)
        };
        match sqe.opc {
            nop::READ => {
                let mut data = Vec::with_capacity(bytes);
                {
                    let c = rc.borrow_mut();
                    for i in 0..nlb {
                        data.extend_from_slice(&c.ns[0].block(slba + i));
                    }
                    if c.fault == ModelFault::ReadWrongData && !data.is_empty() {
                        data[0] ^= 0x10;
                    }
                }
                let st = Ctrl::to_host(rc, dma, sqe, &data).await;
                if st == Status::SUCCESS {
                    rc.borrow_mut().reads += 1;
                }
                (st, 0)
            }
            nop::WRITE => match Ctrl::from_host(rc, dma, sqe, bytes).await {
                Err(e) => (e, 0),
                Ok(data) => {
                    let mut c = rc.borrow_mut();
                    for i in 0..nlb {
                        let blk = data[(i << lbads) as usize..((i + 1) << lbads) as usize].to_vec();
                        c.ns[0].blocks.insert(slba + i, blk);
                    }
                    c.writes += 1;
                    (Status::SUCCESS, 0)
                }
            },
            nop::COMPARE => match Ctrl::from_host(rc, dma, sqe, bytes).await {
                Err(e) => (e, 0),
                Ok(data) => {
                    let c = rc.borrow();
                    let mut eq = true;
                    for i in 0..nlb {
                        eq &= c.ns[0].block(slba + i) == data[(i << lbads) as usize..((i + 1) << lbads) as usize];
                    }
                    if c.fault == ModelFault::CompareWrong {
                        eq = !eq;
                    }
                    drop(c);
                    if eq {
                        rc.borrow_mut().reads += 1;
                    }
                    (if eq { Status::SUCCESS } else { Status::COMPARE_FAILURE }, 0)
                }
            },
            _ => {
                // Write Zeroes (NVM Command Set 1.1 3.3.8): the blocks read as zeroes afterwards; no data is transferred
                let mut c = rc.borrow_mut();
                for i in 0..nlb {
                    c.ns[0].blocks.remove(&(slba + i));
                }
                (Status::SUCCESS, 0)
            }
        }
    }

    async fn dsm<D: Dma>(rc: &Rc<RefCell<Ctrl>>, dma: &mut D, sqe: &Sqe) -> Status {
        let nr = (sqe.cdw10 & 0xff) as usize + 1;
        let ad = sqe.cdw11 >> 2 & 1 != 0;
        let data = match Ctrl::from_host(rc, dma, sqe, nr * 16).await {
            Ok(d) => d,
            Err(e) => return e,
        };
        let mut c = rc.borrow_mut();
        let mut ranges = Vec::new();
        for i in 0..nr {
            let r = &data[16 * i..16 * i + 16];
            let llb = u32::from_le_bytes(r[4..8].try_into().unwrap()) as u64;
            let slba = u64::from_le_bytes(r[8..16].try_into().unwrap());
            if let Err(e) = c.lba_check(slba, llb) {
                return e;
            }
            ranges.push((slba, llb));
        }
        if ad {
            for (s, n) in ranges {
                let keys: Vec<u64> = c.ns[0].blocks.range(s..s.saturating_add(n)).map(|(&k, _)| k).collect();
                for k in keys {
                    c.ns[0].blocks.remove(&k);
                }
            }
        }
        Status::SUCCESS
    }
}
