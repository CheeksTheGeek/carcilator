// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The DMA's requester: memory reads and writes toward the host over the endpoint's RQ interface, completions back on RC.
//! One FIFO of RQ beats (reads, writes, in program order: posted data stays ahead of what the engine queues after it).

use pcie4_axis::{rq_descriptor_from_tlp, Beat, RcDesc, RcItem, RqItem, RqPacker};
use std::collections::{HashMap, VecDeque};

/// Tags the requester uses (client tags; the core's table is keyed by them).
const TAGS: u8 = 32;
/// RQ beats queued at most before callers must wait.
const TX_BEATS: usize = 48;

pub struct RdResult {
    pub data: Vec<u8>,
    /// Completion with a non-success status or an error code (the read did not return data).
    pub err: bool,
    /// The completion's Completion Status code (0 Successful, 1 UR, 2 CRS, 4 CA) of the terminating completion.
    pub status: u8,
    /// A completion of the read had EP set (error code 0001).
    pub poisoned: bool,
    /// The request ended in a completion timeout (error code 1001).
    pub timeout: bool,
}

struct Pend {
    handle: u64,
    len: usize,
    buf: Vec<u8>,
    err: bool,
    status: u8,
    poisoned: bool,
    timeout: bool,
}

pub struct Requester {
    pk: RqPacker,
    /// RQ beats in order; the front is what is presented (or next to be).
    pub tx: VecDeque<Beat>,
    rd_q: VecDeque<(u64, u64, usize)>,
    pend: HashMap<u8, Pend>,
    done: HashMap<u64, RdResult>,
    next_handle: u64,
    free: Vec<u8>,
    pub mps: usize,
    pub mrrs: usize,
    pub reads: u64,
    pub writes: u64,
    /// Completions that matched no outstanding request (error code 0110, or a tag with no read pending): counted, not an error, when `tolerate_unexpected`.
    pub unexpected: u64,
    pub tolerate_unexpected: bool,
}

fn byte_enables(addr: u64, len: usize) -> (usize, u8, u8) {
    let start = addr & !3;
    let end = (addr + len as u64 + 3) & !3;
    let ndw = ((end - start) / 4) as usize;
    let fbe = (0xfu8 << (addr & 3)) & 0xf;
    let lbe = 0xfu8 >> (end - (addr + len as u64)) as u8;
    if ndw == 1 { (1, fbe & lbe, 0) } else { (ndw, fbe, lbe) }
}

impl Requester {
    pub fn new(pk: RqPacker) -> Self {
        Requester {
            pk,
            tx: VecDeque::new(),
            rd_q: VecDeque::new(),
            pend: HashMap::new(),
            done: HashMap::new(),
            next_handle: 1,
            free: (0..TAGS).rev().collect(),
            mps: 128,
            mrrs: 128,
            reads: 0,
            writes: 0,
            unexpected: 0,
            tolerate_unexpected: false,
        }
    }

    /// The core's `cfg_max_payload` / `cfg_max_read_req` codes (0 = 128 B ... 5 = 4096 B).
    pub fn set_limits(&mut self, mps_code: u8, mrrs_code: u8) {
        self.mps = 128usize << mps_code.min(5);
        self.mrrs = 128usize << mrrs_code.min(5);
    }

    pub fn tx_room(&self) -> bool {
        self.tx.len() < TX_BEATS
    }

    /// Outstanding or queued reads (for the engines' flow control).
    pub fn reads_open(&self) -> usize {
        self.rd_q.len() + self.pend.len()
    }

    pub fn idle(&self) -> bool {
        self.tx.is_empty() && self.rd_q.is_empty() && self.pend.is_empty()
    }

    /// Queue a read of `len` bytes at DW-aligned `addr` (`len` a multiple of 4, inside one 4 KB page, <= MRRS: use
    /// [`Self::plan_read`]); the data comes back whole, completions reassembled.
    pub fn read(&mut self, addr: u64, len: usize) -> u64 {
        assert!(addr & 3 == 0 && len.is_multiple_of(4) && len > 0, "requester read: DW-aligned whole DWs only");
        let h = self.next_handle;
        self.next_handle += 1;
        self.rd_q.push_back((h, addr, len));
        h
    }

    /// For up to `remaining` bytes starting at byte address `addr`: the DW-aligned read to issue `(aligned addr, span, skip, take)`:
    /// `take` useful bytes after `skip` leading ones, `span` bytes requested (<= MRRS, inside one 4 KB page).
    pub fn plan_read(&self, addr: u64, remaining: u64) -> (u64, usize, usize, usize) {
        let skip = (addr & 3) as usize;
        let start = addr & !3;
        let room = self.mrrs.min(4096 - (start & 4095) as usize);
        let take = (remaining.min((room - skip) as u64)) as usize;
        let span = (skip + take).div_ceil(4) * 4;
        (start, span, skip, take)
    }

    pub fn max_write(&self, addr: u64) -> usize {
        let page = 4096 - (addr & 4095) as usize;
        (self.mps - (addr & 3) as usize).min(page)
    }

    pub fn take(&mut self, h: u64) -> Option<RdResult> {
        self.done.remove(&h)
    }

    pub fn ready(&self, h: u64) -> bool {
        self.done.contains_key(&h)
    }

    /// Queue a posted write of `data` at `addr` (split at MPS and 4 KB pages).
    pub fn write(&mut self, addr: u64, data: &[u8]) {
        let mut a = addr;
        let mut rest = data;
        while !rest.is_empty() {
            let n = self.max_write(a).min(rest.len());
            self.write_tlp(a, &rest[..n]);
            a += n as u64;
            rest = &rest[n..];
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn hdr(&self, fmt64: bool, write: bool, dws: usize, tag: u8, fbe: u8, lbe: u8, addr: u64) -> Vec<u32> {
        let dw0 = ((u32::from(write) << 1 | u32::from(fmt64)) << 29) & 0xe000_0000 | (dws as u32 & 0x3ff);
        let dw1 = u32::from(tag) << 8 | u32::from(lbe) << 4 | u32::from(fbe);
        if fmt64 { vec![dw0, dw1, (addr >> 32) as u32, addr as u32 & !3] } else { vec![dw0, dw1, addr as u32 & !3] }
    }

    fn write_tlp(&mut self, addr: u64, data: &[u8]) {
        let (ndw, fbe, lbe) = byte_enables(addr, data.len());
        let mut bytes = vec![0u8; ndw * 4];
        bytes[(addr & 3) as usize..(addr & 3) as usize + data.len()].copy_from_slice(data);
        let payload: Vec<u32> = bytes.chunks(4).map(|c| u32::from_le_bytes([c[0], c[1], c[2], c[3]])).collect();
        let h = self.hdr(addr >> 32 != 0, true, ndw, 0, fbe, lbe, addr);
        let desc = rq_descriptor_from_tlp(&h, false, false).expect("MWr descriptor");
        let beats = self.pk.pack(&RqItem { desc, payload, first_be: fbe, last_be: lbe, ..Default::default() }).expect("MWr beats");
        self.tx.extend(beats);
        self.writes += 1;
    }

    /// Turn queued reads into MRd TLPs while tags and queue room allow.
    pub fn pump(&mut self) {
        while self.tx_room() && !self.free.is_empty() {
            let Some((h, addr, len)) = self.rd_q.pop_front() else { break };
            let tag = self.free.pop().expect("a free tag");
            let (ndw, fbe, lbe) = byte_enables(addr, len);
            let hd = self.hdr(addr >> 32 != 0, false, ndw, tag, fbe, lbe, addr);
            let desc = rq_descriptor_from_tlp(&hd, false, false).expect("MRd descriptor");
            let beats = self.pk.pack(&RqItem { desc, payload: vec![], first_be: fbe, last_be: lbe, ..Default::default() }).expect("MRd beats");
            self.tx.extend(beats);
            self.pend.insert(tag, Pend { handle: h, len, buf: Vec::new(), err: false, status: 0, poisoned: false, timeout: false });
            self.reads += 1;
            // the first byte's offset within its DW is the engine's to skip: the data returns DW aligned
            let _ = lbe;
        }
    }

    /// An RC completion TLP (descriptor + payload DWs) arrived.
    pub fn completion(&mut self, it: &RcItem) -> Result<(), String> {
        let d = RcDesc::unpack(&it.desc);
        let Some(p) = self.pend.get_mut(&d.tag) else {
            if self.tolerate_unexpected {
                self.unexpected += 1;
                return Ok(());
            }
            return Err(format!("xdma: completion for tag {:#x} with no read outstanding", d.tag));
        };
        if d.error_code != 0 || d.status != 0 {
            p.err = true;
            p.status = d.status;
            p.poisoned |= d.error_code == 1 || d.poisoned;
            p.timeout |= d.error_code == 9;
        } else {
            let n = usize::from(d.dword_count) * 4;
            let bytes: Vec<u8> = it.payload.iter().flat_map(|w| w.to_le_bytes()).collect();
            p.buf.extend_from_slice(&bytes[..n.min(bytes.len())]);
        }
        if d.request_completed || p.err {
            let p = self.pend.remove(&d.tag).expect("pending read");
            self.free.push(d.tag);
            let mut data = p.buf;
            let err = p.err || data.len() < p.len;
            data.resize(p.len, 0);
            self.done.insert(p.handle, RdResult { data, err, status: p.status, poisoned: p.poisoned, timeout: p.timeout });
        }
        Ok(())
    }
}
