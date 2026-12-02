// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! PCIe tunneling (USB4 Chapter 11): encapsulation of TLPs, DLLPs, Ordered Sets and out-of-band events into Tunneled Packets (PDF Table 11-1), the TLP Pre-Header with its CHK
//! (Table 11-2), the DLLP Pre-Header 0FACh, DLLP / TLP aggregation (Extended Encapsulation) and segmentation of a TLP over 252 byte payloads. The TLP and DLLP content comes from
//! the PCIe stack of this repository (`pcie4_axis::tlp` for TLP headers); the PCIe link layer CRCs below follow PCIe Base 3.0 (LCRC: CRC-32 04C11DB7h, DLLP: CRC-16 100Bh).

use crate::tlp::Tlp;

pub const PDF_OS: u8 = 1;
pub const PDF_EI: u8 = 2;
pub const PDF_TLP_DLLP: u8 = 3;
pub const PDF_TLP_NEXT: u8 = 4;
pub const PDF_PERST_ACTIVE: u8 = 5;
pub const PDF_PERST_INACTIVE: u8 = 6;
pub const PDF_EDB: u8 = 7;
/// Largest payload of a PDF 3 / 4 packet that carries a TLP in pieces (11.1.1.1.3).
pub const SEG: usize = 252;
/// The DLLP Pre-Header (Figure 11-2).
pub const DLLP_PRE: u16 = 0x0FAC;

/// CHK of a TLP Pre-Header over V[14:0] = {TYPE, LEN} (Table 11-2).
pub fn chk(v: u16) -> u8 {
    let b = |i: u32| ((v >> i) & 1) as u8;
    let c0 = b(14) ^ b(13) ^ b(12) ^ b(10) ^ b(8) ^ b(7) ^ b(4) ^ b(0);
    let c1 = b(12) ^ b(11) ^ b(10) ^ b(9) ^ b(7) ^ b(5) ^ b(4) ^ b(1);
    let c2 = b(13) ^ b(12) ^ b(11) ^ b(10) ^ b(8) ^ b(6) ^ b(5) ^ b(2);
    let c3 = b(14) ^ b(13) ^ b(12) ^ b(11) ^ b(9) ^ b(7) ^ b(6) ^ b(3);
    let c4 = (0..15).fold(0u8, |a, i| a ^ b(i));
    c0 | (c1 << 1) | (c2 << 2) | (c3 << 3) | (c4 << 4)
}

/// PCIe LCRC (CRC-32, polynomial 04C11DB7h, initial FFFFFFFFh, bit-reversed bytes, complemented) over the bytes of a TLP including its Sequence Number.
pub fn lcrc(bytes: &[u8]) -> u32 {
    let mut c: u32 = 0xffff_ffff;
    for &b in bytes {
        for i in 0..8 {
            let fb = ((c >> 31) & 1) ^ ((b >> i) & 1) as u32;
            c <<= 1;
            if fb == 1 {
                c ^= 0x04c1_1db7;
            }
        }
    }
    (!c).reverse_bits()
}

/// PCIe DLLP CRC-16 (polynomial 100Bh, initial FFFFh, complemented) over the 4 DLLP bytes.
pub fn dllp_crc(bytes: &[u8; 4]) -> u16 {
    let mut c: u16 = 0xffff;
    for &b in bytes {
        for i in 0..8 {
            let fb = ((c >> 15) & 1) ^ ((b >> i) & 1) as u16;
            c <<= 1;
            if fb == 1 {
                c ^= 0x100b;
            }
        }
    }
    (!c).reverse_bits()
}

/// A DLLP as it sits in a Tunneled Packet: Pre-Header 0FACh (B0 = 0Fh, B1 = ACh, Figure 11-2), the 4 DLLP bytes, the 16-bit CRC.
pub fn dllp_bytes(d: [u8; 4]) -> Vec<u8> {
    let mut v = DLLP_PRE.to_be_bytes().to_vec();
    v.extend_from_slice(&d);
    v.extend_from_slice(&dllp_crc(&d).to_le_bytes());
    v
}

/// The four bytes of a TLP Pre-Header (Figures 11-1, 11-8): B0 = {TYPE = 1111b, LEN[10:7]}, B1 = {LEN[6:0], CHK[4]}, B2 = {CHK[3:0], Sequence Number[11:8]}, B3 = Sequence Number[7:0].
pub fn pre_header(len: u16, chk: u8, seq: u16) -> [u8; 4] {
    [0xf0 | ((len >> 7) & 0xf) as u8, (((len & 0x7f) << 1) as u8) | ((chk >> 4) & 1), ((chk & 0xf) << 4) | ((seq >> 8) & 0xf) as u8, seq as u8]
}

/// A TLP as it sits in a Tunneled Packet. `tlp_dws` is the TLP (header DWs, data DWs, digest, first byte in bits 31:24 of its DW); `seq` the 12-bit Sequence Number. The Pre-Header
/// (TYPE = 1111b, LEN, CHK) and the Sequence Number share a DW (`pre_header`); LEN counts DWs of the TLP after that DW with a fixed offset of 4 (Table 11-2: 0 = 3 DW header + LCRC),
/// the LCRC DW follows the TLP.
pub fn tlp_bytes(tlp_dws: &[u32], seq: u16) -> Vec<u8> {
    let len = (tlp_dws.len() + 1 - 4) as u16;
    let v = (0xfu16 << 11) | (len & 0x7ff);
    let mut out = pre_header(len & 0x7ff, chk(v), seq).to_vec();
    let mut body: Vec<u8> = vec![];
    for w in tlp_dws {
        body.extend_from_slice(&w.to_be_bytes());
    }
    let mut crc_in = (seq & 0xfff).to_be_bytes().to_vec();
    crc_in.extend_from_slice(&body);
    let l = lcrc(&crc_in);
    out.extend_from_slice(&body);
    out.extend_from_slice(&l.to_le_bytes());
    out
}

/// Encapsulate DLLPs (at most 2, or 3 with Extended Encapsulation) and at most one TLP (at most 1 DLLP before it, 2 with Extended) into Tunneled Packets of `hop`: one PDF 3 packet
/// when everything fits in 252 bytes, else the DLLPs and the start of the TLP in the PDF 3 packet and the rest in PDF 4 packets of 252 bytes (11.1.1.1.3).
pub fn encapsulate(hop: u8, dllps: &[[u8; 4]], tlp: Option<(&[u32], u16)>) -> Vec<Tlp> {
    let mut b = vec![];
    for d in dllps {
        b.extend(dllp_bytes(*d));
    }
    if let Some((t, seq)) = tlp {
        b.extend(tlp_bytes(t, seq));
    }
    if b.len() <= SEG {
        return vec![Tlp::tunneled(PDF_TLP_DLLP, hop, &b)];
    }
    let mut out = vec![];
    for (i, ch) in b.chunks(SEG).enumerate() {
        out.push(Tlp::tunneled(if i == 0 { PDF_TLP_DLLP } else { PDF_TLP_NEXT }, hop, ch));
    }
    out
}

/// What the Adapter Layer finds in the payload of a PDF 3 packet.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Item {
    Dllp([u8; 4]),
    /// TLP DWs (without LCRC), Sequence Number, the LCRC that was sent, whether CHK matched, and the number of bytes of the TLP present (a segmented TLP continues in PDF 4).
    Tlp { dws: Vec<u32>, seq: u16, lcrc: u32, chk_ok: bool, complete: bool },
}

/// Why a payload is not a valid sequence of DLLPs and one TLP.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Bad {
    /// The Pre-Header matches neither 0FACh nor a TLP Pre-Header.
    PreHeader,
    /// The CHK of a TLP Pre-Header is wrong.
    Chk,
    /// The payload ends inside a DLLP.
    Short,
    /// More DLLPs than the Extended Encapsulation setting allows, or a DLLP after a TLP.
    Count,
    /// The CRC-16 of a DLLP is wrong.
    DllpCrc,
}

/// Parse the payload of a PDF 3 packet (`extended`: the Extended Encapsulation bit). A TLP that does not end in the packet is reported `complete: false` with what is there.
pub fn parse(p: &[u8], extended: bool) -> Result<Vec<Item>, Bad> {
    let mut i = 0;
    let mut out = vec![];
    let mut ndllp = 0;
    let mut have_tlp = false;
    while i < p.len() {
        if have_tlp {
            return Err(Bad::Count);
        }
        if i + 2 <= p.len() && u16::from_be_bytes([p[i], p[i + 1]]) == DLLP_PRE {
            if i + 8 > p.len() {
                return Err(Bad::Short);
            }
            let d = [p[i + 2], p[i + 3], p[i + 4], p[i + 5]];
            if u16::from_le_bytes([p[i + 6], p[i + 7]]) != dllp_crc(&d) {
                return Err(Bad::DllpCrc);
            }
            ndllp += 1;
            if ndllp > if extended { 3 } else { 2 } {
                return Err(Bad::Count);
            }
            out.push(Item::Dllp(d));
            i += 8;
        } else if p[i] >> 4 == 0xf {
            if i + 4 > p.len() {
                return Err(Bad::Short);
            }
            let len = (((p[i] & 0xf) as u16) << 7) | (p[i + 1] >> 1) as u16;
            let chk_ok = chk((0xf << 11) | len) == (((p[i + 1] & 1) << 4) | (p[i + 2] >> 4));
            if !chk_ok {
                return Err(Bad::Chk);
            }
            let after = (len as usize + 4) * 4; // the TLP and its LCRC after the Pre-Header DW
            let rest = &p[i + 4..];
            let complete = rest.len() >= after;
            let n = rest.len().min(after);
            let body = if complete { &rest[..after - 4] } else { &rest[..n] };
            let mut dws = vec![];
            for c in body.chunks(4) {
                let mut b = [0u8; 4];
                b[..c.len()].copy_from_slice(c);
                dws.push(u32::from_be_bytes(b));
            }
            let lcrc = if complete { u32::from_le_bytes([rest[after - 4], rest[after - 3], rest[after - 2], rest[after - 1]]) } else { 0 };
            out.push(Item::Tlp { dws, seq: (((p[i + 2] & 0xf) as u16) << 8) | p[i + 3] as u16, lcrc, chk_ok, complete });
            have_tlp = true;
            i += if complete { 4 + after } else { p.len() - i };
        } else {
            return Err(Bad::PreHeader);
        }
    }
    Ok(out)
}

/// Reassemble a TLP sent in PDF 3 + PDF 4 pieces: the bytes of all pieces concatenated, parsed as one payload.
pub fn reassemble(pieces: &[Tlp], extended: bool) -> Result<Vec<Item>, Bad> {
    let mut b = vec![];
    for t in pieces {
        b.extend_from_slice(&t.payload);
    }
    parse(&b, extended)
}

/// One Ordered Set packet: PDF 1, the payload is the PCIe Ordered Set bytes with TS Ordered Sets sent 16 times in a row (11.1.1.2.1).
pub fn os_packet(hop: u8, os: &[u8]) -> Tlp {
    Tlp::tunneled(PDF_OS, hop, os)
}
