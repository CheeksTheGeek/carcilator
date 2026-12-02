// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The Host Interface Adapter Layer (USB4 Chapter 12): Transmit and Receive Descriptor Rings in host memory (Tables 12-6, 12-7, 12-8), Raw Mode and Frame Mode (segmentation into
//! Start / Middle / End of Frame Tunneled Packets with the Frame CRC), the End-to-End credit based flow control with E2E Credit Grant and Credit Sync Packets (12.2). Descriptor DWs
//! are as stored in host memory (little endian), data bytes map big endian into the payload DWs (12.1.1).

use crate::codec;
use crate::tlp::Tlp;
use std::collections::BTreeMap;

pub const PDF_E2E: u8 = 0xf;
/// The E2E credit counters are 13 bit (modulo 8192) (Table 12-3).
pub const E2E_MOD: u32 = 8192;

/// Sparse host memory.
#[derive(Clone, Debug, Default)]
pub struct HostMem(pub BTreeMap<u64, u8>);

impl HostMem {
    pub fn write(&mut self, a: u64, d: &[u8]) {
        for (i, b) in d.iter().enumerate() {
            self.0.insert(a + i as u64, *b);
        }
    }

    pub fn read(&self, a: u64, n: usize) -> Vec<u8> {
        (0..n).map(|i| self.0.get(&(a + i as u64)).copied().unwrap_or(0)).collect()
    }

    pub fn read_dw(&self, a: u64) -> u32 {
        let b = self.read(a, 4);
        u32::from_le_bytes([b[0], b[1], b[2], b[3]])
    }

    pub fn write_dw(&mut self, a: u64, v: u32) {
        self.write(a, &v.to_le_bytes());
    }
}

/// A Transmit Descriptor (Table 12-6).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TxDesc {
    pub addr: u64,
    pub len: u16,
    pub eof_pdf: u8,
    pub sof_pdf: u8,
    pub dd: bool,
    pub rs: bool,
    pub ie: bool,
    pub offset: u8,
}

impl TxDesc {
    pub fn dws(&self) -> [u32; 4] {
        [self.addr as u32, (self.addr >> 32) as u32, (self.len as u32 & 0xfff) | ((self.eof_pdf as u32 & 0xf) << 12) | ((self.sof_pdf as u32 & 0xf) << 16) | ((self.dd as u32) << 21) | ((self.rs as u32) << 22) | ((self.ie as u32) << 23) | ((self.offset as u32) << 24), 0]
    }

    pub fn from_dws(d: [u32; 4]) -> TxDesc {
        TxDesc { addr: d[0] as u64 | ((d[1] as u64) << 32), len: (d[2] & 0xfff) as u16, eof_pdf: ((d[2] >> 12) & 0xf) as u8, sof_pdf: ((d[2] >> 16) & 0xf) as u8, dd: (d[2] >> 21) & 1 == 1, rs: (d[2] >> 22) & 1 == 1, ie: (d[2] >> 23) & 1 == 1, offset: (d[2] >> 24) as u8 }
    }

    /// Bytes this descriptor sends: Data Length 0 means 4096 (Table 12-6).
    pub fn bytes(&self) -> usize {
        if self.len == 0 { 4096 } else { self.len as usize }
    }
}

/// A Receive Descriptor as posted by the Host and written back by the Host Interface (Tables 12-7, 12-8).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RxDesc {
    pub addr: u64,
    pub len: u16,
    pub eof_pdf: u8,
    pub sof_pdf: u8,
    pub crc_err: bool,
    pub dd: bool,
    pub bo: bool,
    pub ie: bool,
    pub rs: bool,
    pub offset: u8,
}

impl RxDesc {
    pub fn posted(addr: u64, offset: u8) -> RxDesc {
        RxDesc { addr, rs: true, ie: true, offset, ..Default::default() }
    }

    pub fn dws(&self) -> [u32; 4] {
        [self.addr as u32, (self.addr >> 32) as u32, (self.len as u32 & 0xfff) | ((self.eof_pdf as u32 & 0xf) << 12) | ((self.sof_pdf as u32 & 0xf) << 16) | ((self.crc_err as u32) << 20) | ((self.dd as u32) << 21) | (((self.bo | self.rs) as u32) << 22) | ((self.ie as u32) << 23) | ((self.offset as u32) << 24), 0]
    }
}

/// E2E Credit Grant (`cs` false) / Credit Sync (`cs` true) packet for HopID `hop` (Tables 12-2..12-5): header Length 4, PDF Fh; payload ECC, Credits (13 bit) in 20:8, CS in bit 31.
pub fn e2e_packet(hop: u8, credits: u32, cs: bool) -> Tlp {
    let w = codec::with_ecc(((credits % E2E_MOD) << 8) | ((cs as u32) << 31));
    Tlp::tunneled(PDF_E2E, hop, &w.to_le_bytes())
}

/// Parse an E2E packet: (credits, cs); `None` for a wrong format, ECC (single-bit errors are corrected) or reserved bits.
pub fn parse_e2e(p: &Tlp) -> Option<(u32, bool)> {
    if p.pdf != PDF_E2E || p.supp || p.payload.len() != 4 {
        return None;
    }
    let w = u32::from_le_bytes([p.payload[0], p.payload[1], p.payload[2], p.payload[3]]);
    match codec::fix_ecc(w) {
        codec::Fix::Clean(w) | codec::Fix::Corrected(w, _) => ((w >> 21) & 0x3ff == 0).then_some(((w >> 8) & 0x1fff, w >> 31 == 1)),
        codec::Fix::Bad => None,
    }
}

/// The Frame CRC field bytes as they sit in the End of Frame payload: bits 7:0 of the CRC in bits 31:24 of the field (12.3.2.1), i.e. big endian bytes of the CRC.
pub fn frame_crc_bytes(frame: &[u8]) -> [u8; 4] {
    let mut f = frame.to_vec();
    while !f.len().is_multiple_of(4) {
        f.push(0);
    }
    codec::crc32c(&f).to_be_bytes()
}

/// A payload byte order: data bytes map big endian into DWs (12.1.1), the payload bytes of the packet are those DWs little endian.
pub fn to_payload(buf: &[u8]) -> Vec<u8> {
    let mut v = vec![];
    for c in buf.chunks(4) {
        let mut b = [0u8; 4];
        b[..c.len()].copy_from_slice(c);
        v.extend_from_slice(&[b[3], b[2], b[1], b[0]]);
    }
    v
}

/// The reverse of `to_payload`.
pub fn from_payload(p: &[u8]) -> Vec<u8> {
    to_payload(p)
}

/// One Transmit Descriptor Ring of the Host Interface.
#[derive(Clone, Debug, Default)]
pub struct TxRing {
    pub enabled: bool,
    pub raw: bool,
    pub hop: u8,
    pub base: u64,
    pub size: u16,
    pub prod: u16,
    pub cons: u16,
    pub e2e: bool,
    pub consumed: u32,
    pub limit: u32,
    /// Largest payload of a packet in bytes (Frame Mode segment size; "defined here": 256).
    pub max_payload: usize,
    pub irqs: u32,
}

/// One Receive Descriptor Ring.
#[derive(Clone, Debug, Default)]
pub struct RxRing {
    pub enabled: bool,
    pub raw: bool,
    pub hop: u8,
    pub base: u64,
    pub size: u16,
    pub prod: u16,
    pub cons: u16,
    pub e2e: bool,
    pub tx_e2e_hop: u8,
    /// Bit n set: a packet with PDF n is a Start / End of Frame (Receive Ring registers of 12.6.3.3; PDF 0 is always a Middle of Frame).
    pub sof_mask: u16,
    pub eof_mask: u16,
    pub buf_size: u16,
    pub allocated: u32,
    pub received: u32,
    pub irqs: u32,
    pub frame: Vec<u8>,
    pub in_frame: bool,
    pub sof_pdf: u8,
    pub drops: u32,
}

/// The Host Interface Adapter Layer: host memory and its rings.
#[derive(Clone, Debug, Default)]
pub struct Nhi {
    pub mem: HostMem,
    pub tx: Vec<TxRing>,
    pub rx: Vec<RxRing>,
}

impl Nhi {
    pub fn new(rings: usize) -> Nhi {
        Nhi { mem: HostMem::default(), tx: vec![TxRing { max_payload: 256, ..Default::default() }; rings], rx: vec![RxRing::default(); rings] }
    }

    fn tx_desc(&self, r: usize, i: u16) -> TxDesc {
        let a = self.tx[r].base + 16 * i as u64;
        TxDesc::from_dws([self.mem.read_dw(a), self.mem.read_dw(a + 4), self.mem.read_dw(a + 8), self.mem.read_dw(a + 12)])
    }

    /// Host side: post a Transmit Descriptor at the Producer Index and advance it.
    pub fn post_tx(&mut self, r: usize, d: TxDesc) {
        let ring = &self.tx[r];
        let a = ring.base + 16 * ring.prod as u64;
        for (i, w) in d.dws().iter().enumerate() {
            self.mem.write_dw(a + 4 * i as u64, *w);
        }
        let ring = &mut self.tx[r];
        ring.prod = (ring.prod + 1) % ring.size;
    }

    /// Host side: post a Receive Descriptor.
    pub fn post_rx(&mut self, r: usize, d: RxDesc) {
        let ring = &self.rx[r];
        let a = ring.base + 16 * ring.prod as u64;
        for (i, w) in d.dws().iter().enumerate() {
            self.mem.write_dw(a + 4 * i as u64, *w);
        }
        let ring = &mut self.rx[r];
        ring.prod = (ring.prod + 1) % ring.size;
        ring.allocated = (ring.allocated + 1) % E2E_MOD;
    }

    /// The Host Interface processes Transmit Ring `r`: returns the Tunneled Packets to send (12.3.2). With E2E flow control a packet (Raw) or Frame (Frame Mode) needs a credit.
    pub fn tx_run(&mut self, r: usize) -> Vec<Tlp> {
        let mut out = vec![];
        while self.tx[r].enabled && self.tx[r].cons != self.tx[r].prod {
            let ring = self.tx[r].clone();
            if ring.e2e && (ring.limit.wrapping_sub(ring.consumed).is_multiple_of(E2E_MOD) || ring.limit.wrapping_sub(ring.consumed) % E2E_MOD >= E2E_MOD / 2) {
                break;
            }
            let d = self.tx_desc(r, ring.cons);
            if ring.raw {
                let data = self.mem.read(d.addr + d.offset as u64, d.bytes().saturating_sub(d.offset as usize));
                out.push(Tlp::tunneled(d.eof_pdf, ring.hop, &data));
                self.finish_tx_desc(r, &d, ring.cons);
                self.tx[r].consumed = (self.tx[r].consumed + 1) % E2E_MOD;
                continue;
            }
            // Frame Mode: gather descriptors up to the one with a non-zero EOF PDF
            let mut frame = vec![];
            let mut idx = ring.cons;
            let mut descs = vec![];
            loop {
                if idx == self.tx[r].prod {
                    return out; // the Frame is not complete yet
                }
                let dd = self.tx_desc(r, idx);
                frame.extend(self.mem.read(dd.addr + dd.offset as u64, dd.bytes().saturating_sub(dd.offset as usize)));
                descs.push((idx, dd));
                idx = (idx + 1) % ring.size;
                if dd.eof_pdf != 0 {
                    break;
                }
            }
            let (sof, eof) = (descs[0].1.sof_pdf, descs.last().unwrap().1.eof_pdf);
            let mut body = to_payload(&frame);
            body.extend_from_slice(&frame_crc_bytes(&frame));
            let maxp = ring.max_payload.max(8);
            let n = body.len().div_ceil(maxp);
            for (i, ch) in body.chunks(maxp).enumerate() {
                let pdf = if n == 1 { eof } else if i == 0 { sof } else if i + 1 == n { eof } else { 0 };
                out.push(Tlp::tunneled(pdf, ring.hop, ch));
            }
            for (i, dd) in descs {
                self.finish_tx_desc(r, &dd, i);
            }
            self.tx[r].consumed = (self.tx[r].consumed + 1) % E2E_MOD;
            self.tx[r].cons = idx;
        }
        out
    }

    fn finish_tx_desc(&mut self, r: usize, d: &TxDesc, i: u16) {
        let a = self.tx[r].base + 16 * i as u64;
        if d.rs {
            let mut dd = *d;
            dd.dd = true;
            let w = dd.dws();
            self.mem.write_dw(a + 8, w[2]);
            if d.ie {
                self.tx[r].irqs += 1;
            }
        }
        if self.tx[r].raw {
            self.tx[r].cons = (self.tx[r].cons + 1) % self.tx[r].size;
        }
    }

    /// An E2E Credit Grant / Credit Sync Packet arrived for Transmit Ring `r` (12.2.2.3): a Grant overwrites the limit.
    pub fn e2e_in(&mut self, r: usize, p: &Tlp) {
        if let Some((c, cs)) = parse_e2e(p)
            && !cs
        {
            self.tx[r].limit = c;
        }
    }

    /// The E2E Credit Grant Packet Receive Ring `r` sends (12.2.2.4).
    pub fn e2e_grant(&self, r: usize) -> Tlp {
        e2e_packet(self.rx[r].tx_e2e_hop, self.rx[r].allocated, false)
    }

    /// The E2E Credit Sync Packet Transmit Ring `r` sends (credits consumed, 12.2.2.3).
    pub fn e2e_sync(&self, r: usize, hop: u8) -> Tlp {
        e2e_packet(hop, self.tx[r].consumed, true)
    }

    /// A Tunneled Packet arrives for a Receive Ring (12.4.2). Returns true when a Receive Descriptor was completed.
    pub fn rx_packet(&mut self, p: &Tlp) -> bool {
        let Some(r) = self.rx.iter().position(|x| x.enabled && x.hop == p.hop) else { return false };
        let raw = self.rx[r].raw;
        if self.rx[r].prod == self.rx[r].cons {
            self.rx[r].drops += 1;
            return false;
        }
        let a = self.rx[r].base + 16 * self.rx[r].cons as u64;
        let dw = [self.mem.read_dw(a), self.mem.read_dw(a + 4), self.mem.read_dw(a + 8), 0];
        let mut d = RxDesc { addr: dw[0] as u64 | ((dw[1] as u64) << 32), rs: (dw[2] >> 22) & 1 == 1, ie: (dw[2] >> 23) & 1 == 1, offset: (dw[2] >> 24) as u8, ..Default::default() };
        if raw {
            let data = &p.payload;
            self.mem.write(d.addr + d.offset as u64, data);
            d.len = (data.len() & 0xfff) as u16;
            d.eof_pdf = p.pdf;
            d.dd = d.rs;
            self.write_back(r, &d);
            return true;
        }
        // Frame Mode (12.4.2.1): a packet is a Middle of Frame (PDF 0), an End of Frame (PDF in the ring's EOF mask) or a Start of Frame (PDF in its SOF mask)
        let ring = &mut self.rx[r];
        let (is_mid, is_end) = (p.pdf == 0, ring.eof_mask >> p.pdf & 1 == 1);
        let is_start = !is_mid && !is_end && ring.sof_mask >> p.pdf & 1 == 1;
        if !is_mid && !is_end && !is_start {
            ring.drops += 1;
            return false;
        }
        let mut crc_err = false;
        if is_start {
            // a Start of Frame after a Start / Middle overwrites the previous packets
            ring.frame.clear();
            ring.in_frame = true;
            ring.sof_pdf = p.pdf;
        } else if !ring.in_frame {
            // a Middle or End packet without a Start: posted on its own with SOF PDF 0 and, for a Middle, the CRC Error bit (12.4.2.1)
            ring.frame.clear();
            ring.sof_pdf = 0;
            crc_err = is_mid;
        }
        ring.frame.extend_from_slice(&p.payload);
        if is_mid || is_start {
            ring.in_frame = true;
            if !crc_err {
                return false;
            }
        }
        // End of Frame (or a lone Middle): complete the Frame
        let n = ring.frame.len();
        let (frame, crc_ok) = if is_end && n >= 4 {
            let body = from_payload(&ring.frame[..n - 4]);
            let ok = ring.frame[n - 4..] == frame_crc_bytes(&body);
            (body, ok)
        } else {
            (from_payload(&ring.frame), false)
        };
        let room = (ring.buf_size as usize).saturating_sub(d.offset as usize);
        d.bo = frame.len() > room;
        let wr = &frame[..frame.len().min(room)];
        d.len = (frame.len() & 0xfff) as u16;
        d.eof_pdf = if is_end { p.pdf } else { 0 };
        d.sof_pdf = ring.sof_pdf;
        d.crc_err = crc_err || !crc_ok;
        d.dd = d.rs;
        ring.in_frame = false;
        ring.frame.clear();
        let wr = wr.to_vec();
        self.mem.write(d.addr + d.offset as u64, &wr);
        self.write_back(r, &d);
        true
    }

    fn write_back(&mut self, r: usize, d: &RxDesc) {
        let a = self.rx[r].base + 16 * self.rx[r].cons as u64;
        let w = d.dws();
        self.mem.write_dw(a + 8, w[2]);
        let ring = &mut self.rx[r];
        ring.cons = (ring.cons + 1) % ring.size;
        ring.received = (ring.received + 1) % E2E_MOD;
        if d.ie {
            ring.irqs += 1;
        }
    }
}
