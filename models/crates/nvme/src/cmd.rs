// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Submission and completion queue entries (NVMe Base 2.1 4.1, 4.2) and the data pointer layouts (4.3): PRP entries and lists, SGL
//! descriptors. The walkers are generic over a memory reader so the behavioural controller (DMA) and the rule checker (shadow memory)
//! share one implementation.

use crate::regs::*;

/// Submission queue entry (Base 2.1 Figure 91): the 64 bytes of a command.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct Sqe {
    pub opc: u8,
    pub fuse: u8,
    pub psdt: u8,
    pub cid: u16,
    pub nsid: u32,
    pub cdw2: u32,
    pub cdw3: u32,
    pub mptr: u64,
    pub prp1: u64,
    pub prp2: u64,
    pub cdw10: u32,
    pub cdw11: u32,
    pub cdw12: u32,
    pub cdw13: u32,
    pub cdw14: u32,
    pub cdw15: u32,
}

impl Sqe {
    pub fn new(opc: u8, cid: u16, nsid: u32) -> Sqe {
        Sqe { opc, cid, nsid, ..Sqe::default() }
    }
    pub fn to_bytes(&self) -> [u8; 64] {
        let mut b = [0u8; 64];
        let dw0 = self.opc as u32 | (self.fuse as u32 & 3) << 8 | (self.psdt as u32 & 3) << 14 | (self.cid as u32) << 16;
        b[0..4].copy_from_slice(&dw0.to_le_bytes());
        b[4..8].copy_from_slice(&self.nsid.to_le_bytes());
        b[8..12].copy_from_slice(&self.cdw2.to_le_bytes());
        b[12..16].copy_from_slice(&self.cdw3.to_le_bytes());
        b[16..24].copy_from_slice(&self.mptr.to_le_bytes());
        b[24..32].copy_from_slice(&self.prp1.to_le_bytes());
        b[32..40].copy_from_slice(&self.prp2.to_le_bytes());
        for (i, d) in [self.cdw10, self.cdw11, self.cdw12, self.cdw13, self.cdw14, self.cdw15].iter().enumerate() {
            b[40 + 4 * i..44 + 4 * i].copy_from_slice(&d.to_le_bytes());
        }
        b
    }
    pub fn from_bytes(b: &[u8]) -> Sqe {
        let d = |i: usize| u32::from_le_bytes(b[4 * i..4 * i + 4].try_into().unwrap());
        let q = |i: usize| u64::from_le_bytes(b[i..i + 8].try_into().unwrap());
        let dw0 = d(0);
        Sqe {
            opc: dw0 as u8,
            fuse: (dw0 >> 8 & 3) as u8,
            psdt: (dw0 >> 14 & 3) as u8,
            cid: (dw0 >> 16) as u16,
            nsid: d(1),
            cdw2: d(2),
            cdw3: d(3),
            mptr: q(16),
            prp1: q(24),
            prp2: q(32),
            cdw10: d(10),
            cdw11: d(11),
            cdw12: d(12),
            cdw13: d(13),
            cdw14: d(14),
            cdw15: d(15),
        }
    }
    /// The Data Pointer as the 16 bytes PRP1 / PRP2 or an SGL descriptor occupy.
    pub fn dptr(&self) -> [u8; 16] {
        let mut d = [0u8; 16];
        d[0..8].copy_from_slice(&self.prp1.to_le_bytes());
        d[8..16].copy_from_slice(&self.prp2.to_le_bytes());
        d
    }
    /// Does the command describe its data with SGLs (PSDT 01b or 10b, Base 2.1 Figure 92)?
    pub fn uses_sgl(&self) -> bool {
        self.psdt == 1 || self.psdt == 2
    }
}

/// Completion queue entry (Base 2.1 Figure 94).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct Cqe {
    pub dw0: u32,
    pub dw1: u32,
    pub sqhd: u16,
    pub sqid: u16,
    pub cid: u16,
    pub phase: bool,
    pub status: Option<Status>,
}

impl Cqe {
    pub fn to_bytes(&self) -> [u8; 16] {
        let mut b = [0u8; 16];
        b[0..4].copy_from_slice(&self.dw0.to_le_bytes());
        b[4..8].copy_from_slice(&self.dw1.to_le_bytes());
        b[8..10].copy_from_slice(&self.sqhd.to_le_bytes());
        b[10..12].copy_from_slice(&self.sqid.to_le_bytes());
        let sf = self.status.unwrap_or(Status::SUCCESS).field();
        let dw3 = self.cid as u32 | (self.phase as u32) << 16 | sf << 17;
        b[12..16].copy_from_slice(&dw3.to_le_bytes());
        b
    }
    pub fn from_bytes(b: &[u8]) -> Cqe {
        let d = |i: usize| u32::from_le_bytes(b[4 * i..4 * i + 4].try_into().unwrap());
        let dw3 = d(3);
        Cqe {
            dw0: d(0),
            dw1: d(1),
            sqhd: d(2) as u16,
            sqid: (d(2) >> 16) as u16,
            cid: dw3 as u16,
            phase: dw3 >> 16 & 1 != 0,
            status: Some(Status::from_field(dw3 >> 17)),
        }
    }
    pub fn status(&self) -> Status {
        self.status.unwrap_or(Status::SUCCESS)
    }
}

/// A memory reader the walkers fetch PRP lists and SGL segments through.
#[allow(async_fn_in_trait)]
pub trait Rd {
    async fn rd(&mut self, addr: u64, len: usize) -> Vec<u8>;
}

/// One contiguous piece of a data buffer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Seg {
    pub addr: u64,
    pub len: usize,
    /// A bit bucket piece: source data discarded (read) / no effect (write); `addr` is meaningless.
    pub bucket: bool,
}

/// Why a PRP data pointer is invalid (each is a violation by the host: Base 2.1 4.3.1).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum PrpErr {
    /// PRP1 (or the PRP1 of a queue creation) has bits 1:0 set (the offset is dword aligned).
    Prp1Dword,
    /// A second PRP entry (a data page, not a list pointer) has a nonzero offset.
    Prp2Offset,
    /// The PRP List pointer is not qword aligned.
    ListQword,
    /// A PRP entry inside a list has a nonzero offset.
    ListEntryOffset,
    /// PRP2 / list entry is zero where a page is required.
    NullEntry,
}

/// Resolve PRP1 / PRP2 for `len` bytes with memory page size `page` into contiguous segments.
pub async fn prp_segments<R: Rd>(r: &mut R, prp1: u64, prp2: u64, len: usize, page: u64) -> Result<Vec<Seg>, PrpErr> {
    let mut segs = Vec::new();
    if len == 0 {
        return Ok(segs);
    }
    if prp1 & 3 != 0 {
        return Err(PrpErr::Prp1Dword);
    }
    let off = prp1 % page;
    let first = ((page - off) as usize).min(len);
    segs.push(Seg { addr: prp1, len: first, bucket: false });
    let mut rem = len - first;
    if rem == 0 {
        return Ok(segs);
    }
    if rem <= page as usize {
        if prp2 % page != 0 {
            return Err(PrpErr::Prp2Offset);
        }
        if prp2 == 0 {
            return Err(PrpErr::NullEntry);
        }
        segs.push(Seg { addr: prp2, len: rem, bucket: false });
        return Ok(segs);
    }
    // PRP2 is a pointer to a PRP list
    if prp2 & 7 != 0 {
        return Err(PrpErr::ListQword);
    }
    let mut list = prp2;
    while rem > 0 {
        let in_page = ((page - list % page) / 8) as usize;
        let pages_needed = rem.div_ceil(page as usize);
        // the last entry of a full list page points to the next list page
        let take = if pages_needed > in_page { in_page - 1 } else { pages_needed };
        let raw = r.rd(list, 8 * (take + usize::from(pages_needed > in_page))).await;
        for i in 0..take {
            let e = u64::from_le_bytes(raw[8 * i..8 * i + 8].try_into().unwrap());
            if e % page != 0 {
                return Err(PrpErr::ListEntryOffset);
            }
            if e == 0 {
                return Err(PrpErr::NullEntry);
            }
            let n = rem.min(page as usize);
            segs.push(Seg { addr: e, len: n, bucket: false });
            rem -= n;
        }
        if rem > 0 {
            let nxt = u64::from_le_bytes(raw[8 * take..8 * take + 8].try_into().unwrap());
            if nxt % page != 0 {
                return Err(PrpErr::ListEntryOffset);
            }
            if nxt == 0 {
                return Err(PrpErr::NullEntry);
            }
            list = nxt;
        }
    }
    Ok(segs)
}

/// Why an SGL is invalid (Base 2.1 4.3.2).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum SglErr {
    /// A Segment / Last Segment descriptor that is not the last descriptor of its segment.
    SegmentNotLast,
    /// The last segment contains a Segment or Last Segment descriptor.
    LastSegmentHasSegment,
    /// Reserved, unsupported or vendor type, or a nonzero sub type this transport does not define.
    BadType,
    /// A Segment / Last Segment length that is zero or not a multiple of 16.
    SegLength,
    /// Address + length reaches beyond 2^64.
    Overflow,
    /// A Data Block address or length with bits 1:0 set when the controller requires dword alignment.
    DwordAlign,
    /// The Data Block and Bit Bucket lengths do not cover the transfer.
    TooShort,
    /// More Data Block / Bit Bucket descriptors than the controller allows.
    TooMany,
}

pub const SGLDT_DATA: u8 = 0;
pub const SGLDT_BUCKET: u8 = 1;
pub const SGLDT_SEGMENT: u8 = 2;
pub const SGLDT_LAST: u8 = 3;
pub const SGLDT_KEYED: u8 = 4;
pub const SGLDT_TRANSPORT: u8 = 5;

/// Encode one SGL descriptor (Figure 114).
pub fn sgl_desc(dt: u8, addr: u64, len: u32) -> [u8; 16] {
    let mut d = [0u8; 16];
    d[0..8].copy_from_slice(&addr.to_le_bytes());
    d[8..12].copy_from_slice(&len.to_le_bytes());
    d[15] = dt << 4;
    d
}

struct SglAcc {
    segs: Vec<Seg>,
    covered: usize,
    ndata: usize,
    len: usize,
    dword_only: bool,
    max_data_desc: usize,
    bucket_ok: bool,
}

impl SglAcc {
    /// Take one Data Block / Bit Bucket descriptor into the buffer.
    fn data(&mut self, e: &[u8]) -> Result<(), SglErr> {
        let t = e[15] >> 4;
        if e[15] & 15 != 0 {
            return Err(SglErr::BadType);
        }
        let addr = u64::from_le_bytes(e[0..8].try_into().unwrap());
        let dlen = u32::from_le_bytes(e[8..12].try_into().unwrap()) as u64;
        if t == SGLDT_DATA {
            if addr.checked_add(dlen).is_none() {
                return Err(SglErr::Overflow);
            }
            if self.dword_only && (addr & 3 != 0 || dlen & 3 != 0) {
                return Err(SglErr::DwordAlign);
            }
        }
        if dlen > 0 || t == SGLDT_BUCKET {
            self.ndata += 1;
            if self.max_data_desc != 0 && self.ndata > self.max_data_desc {
                return Err(SglErr::TooMany);
            }
        }
        // a Bit Bucket in a source buffer (a write) has no effect: it does not count towards the transfer length
        if (t == SGLDT_DATA || self.bucket_ok) && self.covered < self.len {
            let n = (self.len - self.covered).min(dlen as usize);
            self.covered += n;
            if n > 0 {
                self.segs.push(Seg { addr, len: n, bucket: t == SGLDT_BUCKET });
            }
        }
        Ok(())
    }
}

/// Resolve the SGL whose first descriptor is `dptr` for `len` bytes. `max_data_desc` limits the Data Block and Bit Bucket descriptors
/// (MSDBD, 0 = no limit); `bucket_ok` says whether Bit Bucket descriptors are meaningful (a read: the destination buffer).
pub async fn sgl_segments<R: Rd>(r: &mut R, dptr: [u8; 16], len: usize, dword_only: bool, max_data_desc: usize, bucket_ok: bool) -> Result<Vec<Seg>, SglErr> {
    let mut acc = SglAcc { segs: Vec::new(), covered: 0, ndata: 0, len, dword_only, max_data_desc, bucket_ok };
    let mut desc = dptr;
    loop {
        let t = desc[15] >> 4;
        match t {
            SGLDT_DATA | SGLDT_BUCKET => {
                acc.data(&desc)?;
                break;
            }
            SGLDT_SEGMENT | SGLDT_LAST => {
                if desc[15] & 15 != 0 {
                    return Err(SglErr::BadType);
                }
                let addr = u64::from_le_bytes(desc[0..8].try_into().unwrap());
                let dlen = u32::from_le_bytes(desc[8..12].try_into().unwrap()) as u64;
                if dlen == 0 || dlen % 16 != 0 {
                    return Err(SglErr::SegLength);
                }
                if addr.checked_add(dlen).is_none() {
                    return Err(SglErr::Overflow);
                }
                let last_seg = t == SGLDT_LAST;
                let raw = r.rd(addr, dlen as usize).await;
                let n = raw.len() / 16;
                let mut next: Option<[u8; 16]> = None;
                for i in 0..n {
                    let e = &raw[16 * i..16 * i + 16];
                    let et = e[15] >> 4;
                    if et == SGLDT_SEGMENT || et == SGLDT_LAST {
                        if i + 1 != n {
                            return Err(SglErr::SegmentNotLast);
                        }
                        if last_seg {
                            return Err(SglErr::LastSegmentHasSegment);
                        }
                        next = Some(e.try_into().unwrap());
                    } else if et == SGLDT_DATA || et == SGLDT_BUCKET {
                        acc.data(e)?;
                    } else {
                        return Err(SglErr::BadType);
                    }
                }
                match next {
                    Some(d) => desc = d,
                    None => break,
                }
            }
            _ => return Err(SglErr::BadType),
        }
    }
    if acc.covered < len {
        return Err(SglErr::TooShort);
    }
    Ok(acc.segs)
}

/// Map a PRP error to the status code the controller returns (Base 2.1 4.3.1: PRP Offset Invalid).
pub fn prp_status(_e: PrpErr) -> Status {
    Status::PRP_OFFSET_INVALID
}

/// Map an SGL error to the status code (Base 2.1 Figure 102: 0Dh, 0Eh, 0Fh, 11h).
pub fn sgl_status(e: SglErr) -> Status {
    match e {
        SglErr::SegmentNotLast | SglErr::LastSegmentHasSegment | SglErr::SegLength => Status::INVALID_SGL_SEG,
        SglErr::BadType => Status::SGL_TYPE_INVALID,
        SglErr::Overflow | SglErr::TooShort => Status::DATA_SGL_LEN,
        SglErr::DwordAlign => Status::INVALID_FIELD,
        SglErr::TooMany => Status::INVALID_SGL_COUNT,
    }
}
