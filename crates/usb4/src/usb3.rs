// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! USB3 tunneling (USB4 Chapter 9): the PDF of every encapsulated USB3 construct (Table 9-2), Link Command packets (Gen X: framed Link Command Word twice; Gen T: coalesced
//! Link Commands of 1 or 2 DWs), framed Transaction / Link Management / Isochronous Timestamp packets (Gen X: 4 framing symbols and the 16 byte header packet; Gen T: the header
//! packet alone, ECN "Gen T Isochronous Deprecation": CRC-16 zero, Isochronous Transfer Type reserved), Data Packet segmentation into 252 byte pieces and its reassembly rules
//! (9.1.1.8), Nullified Data Packets, PM Packets. Header packet content is `usb3::hdr` (the repository's USB3 model).

use crate::tlp::Tlp;
use usb3::hdr::{self, Lcw, Pkt};

pub const PDF_OOBM_OR_LFPS: u8 = 0;
pub const PDF_OS: u8 = 1;
pub const PDF_LC: u8 = 2;
pub const PDF_TP: u8 = 3;
pub const PDF_DP_START: u8 = 4;
pub const PDF_DP_MIDDLE: u8 = 5;
pub const PDF_DP_END: u8 = 6;
pub const PDF_NDP: u8 = 7;
pub const PDF_PM: u8 = 0xe;
/// Segment size of a USB3 Data Packet in Tunneled Packets (9.1.1.8).
pub const SEG: usize = 252;
/// USB3 framing symbols (USB 3.2 7.2.1.1.1): SHP = K27.7 (FBh), SLC = K29.7?, EPF = K29.7 (FDh), SLC = K30.7 (FEh?). The values are those of `usb3::sym`'s K codes, kept here as bytes.
pub const SHP: u8 = 0xfb;
pub const SLC: u8 = 0x5c;
pub const EPF: u8 = 0xfd;

/// The Link Command Tunneled Packet of a Gen X Adapter: 2 DWs, SLC SLC SLC EPF then the Link Command Word twice (Figure 9-3).
pub fn lc_genx(hop: u8, lcw: u16) -> Tlp {
    let l = lcw.to_le_bytes();
    Tlp::tunneled(PDF_LC, hop, &[SLC, SLC, SLC, EPF, l[0], l[1], l[0], l[1]])
}

/// The Coalesced Link Command Tunneled Packet of a Gen T Adapter: 1 or 2 DWs (Figure 9-4).
pub fn lc_gent(hop: u8, words: &[u32]) -> Tlp {
    assert!(words.len() == 1 || words.len() == 2);
    let mut b = vec![];
    for w in words {
        b.extend_from_slice(&w.to_le_bytes());
    }
    Tlp::tunneled(PDF_LC, hop, &b)
}

/// A framed header packet of a Gen X Adapter: SHP SHP SHP EPF + the 16 wire bytes (Gen X ITP / LMP / TP are 5 DWs).
pub fn framed_hp_genx(hp: &Pkt, lcw: Lcw) -> Vec<u8> {
    let mut v = vec![SHP, SHP, SHP, EPF];
    v.extend_from_slice(&hdr::hp_bytes_ssp(hp.to_dw(), lcw));
    v
}

/// A header packet of a Gen T Adapter: the 16 bytes, CRC-16 field zero (ECN "Gen T Isochronous Deprecation").
pub fn hp_gent(hp: &Pkt, lcw: Lcw) -> Vec<u8> {
    let mut v = hdr::hp_bytes_ssp(hp.to_dw(), lcw).to_vec();
    v[12] = 0;
    v[13] = 0;
    v
}

/// A TP / LMP Tunneled Packet (PDF 3).
pub fn tp_packet(hop: u8, payload: &[u8]) -> Tlp {
    Tlp::tunneled(PDF_TP, hop, payload)
}

/// Segment a USB3 Data Packet (framed DPH and DPP as bytes) into Start / Middle / End Tunneled Packets (9.1.1.8): one Start Segment when it is 252 bytes or less, else 252 byte pieces
/// with a last piece of up to 252 bytes (padding to a DW is the transport's).
pub fn segment_dp(hop: u8, dp: &[u8]) -> Vec<Tlp> {
    if dp.len() <= SEG {
        return vec![Tlp::tunneled(PDF_DP_START, hop, dp)];
    }
    let n = dp.len().div_ceil(SEG);
    dp.chunks(SEG).enumerate().map(|(i, c)| Tlp::tunneled(if i == 0 { PDF_DP_START } else if i + 1 == n { PDF_DP_END } else { PDF_DP_MIDDLE }, hop, c)).collect()
}

/// Reassemble: the bytes of the Data Packet from a Start .. End run of segments, `Err` when the run breaks the rules (a Middle / End after nothing, after an End, a short segment that is
/// not last).
pub fn reassemble_dp(segs: &[Tlp]) -> Result<Vec<u8>, &'static str> {
    let mut out = vec![];
    for (i, s) in segs.iter().enumerate() {
        match (i, s.pdf) {
            (0, PDF_DP_START) => {}
            (0, _) => return Err("a segment that is not a Start Segment begins a Data Packet"),
            (_, PDF_DP_MIDDLE | PDF_DP_END) => {}
            _ => return Err("a Start Segment inside a Data Packet"),
        }
        if i + 1 < segs.len() && s.payload.len() != SEG {
            return Err("a segment other than the last is not 252 bytes");
        }
        if i + 1 == segs.len() && segs.len() > 1 && s.pdf != PDF_DP_END {
            return Err("the Data Packet does not end with an End Segment");
        }
        out.extend_from_slice(&s.payload);
    }
    Ok(out)
}

/// Is `pdf` one a Gen X (`gen_t = false`) or Gen T Adapter sends (Table 9-2)?
pub fn pdf_defined(pdf: u8, gen_t: bool) -> bool {
    match pdf {
        0 | 2..=7 => true,
        1 => !gen_t,
        0xe => gen_t,
        _ => false,
    }
}

/// Gen X Link Command packet check: Length 8, framing, the LCW twice and valid (CRC-5).
pub fn lc_genx_ok(p: &Tlp) -> bool {
    p.payload.len() == 8 && p.payload[..4] == [SLC, SLC, SLC, EPF] && p.payload[4..6] == p.payload[6..8] && hdr::Lc::from_word(u16::from_le_bytes([p.payload[4], p.payload[5]])).is_ok()
}

/// Gen T header bytes check: the CRC-16 field is zero and the Transfer Type of a TP is not the Isochronous value (ECN "Gen T Isochronous Deprecation"). `b` is the 16 header bytes.
pub fn gent_hdr_ok(b: &[u8]) -> (bool, bool) {
    let crc_zero = b.len() >= 14 && b[12] == 0 && b[13] == 0;
    // TP (Type bits 4:0 of DW0 = 00100b): TT in DW1 bits 14:12; an ACK TP has it, Isochronous = 101b
    let dw0 = u32::from_le_bytes([b[0], b[1], b[2], b[3]]);
    let dw1 = u32::from_le_bytes([b[4], b[5], b[6], b[7]]);
    let is_tp = dw0 & 31 == hdr::TYPE_TP;
    let is_dp = dw0 & 31 == hdr::TYPE_DP;
    let tt = (dw1 >> 12) & 7;
    let tt_ok = !((is_tp || is_dp) && tt == 0b101);
    (crc_zero, tt_ok)
}

/// Length of an ITP Tunneled Packet payload: the framed Isochronous Timestamp Packet (Gen X: 4 framing symbols and 16 bytes) or the 16 byte packet (Gen T), and the 8 byte TMU Time
/// Capture field (Figures 9-5, 9-6: Length 1Ch / 18h).
pub const fn itp_len(gen_t: bool) -> usize {
    if gen_t { 24 } else { 28 }
}

/// An ITP Tunneled Packet (9.1.1.7): PDF 3, the ITP header packet (`ts` the 27 bit Isochronous Timestamp, `delta` its 14 bit correction field) and the TMU Time Capture in ns, least
/// significant byte first.
pub fn itp_packet(hop: u8, gen_t: bool, ts: u32, delta: u16, lcw: Lcw, capture_ns: u64) -> Tlp {
    let hp = Pkt::Itp { ts, corr: delta };
    let mut b = if gen_t { hp_gent(&hp, lcw) } else { framed_hp_genx(&hp, lcw) };
    b.extend_from_slice(&capture_ns.to_le_bytes());
    Tlp::tunneled(PDF_TP, hop, &b)
}

/// What a PDF 3 packet's payload says when it carries an ITP header packet.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ItpInfo {
    /// The payload has the length of Figures 9-5 / 9-6.
    pub len_ok: bool,
    /// The TMU Time Capture field (0 when the packet is too short to hold it).
    pub capture: u64,
    /// The correction (Delta) field of the ITP.
    pub delta: u16,
}

/// `Some` when the PDF 3 payload is an Isochronous Timestamp Packet (header packet type 01100b after the Gen X framing).
pub fn itp_info(payload: &[u8], gen_t: bool) -> Option<ItpInfo> {
    let off = if gen_t { 0 } else { 4 };
    if !gen_t && payload.len() >= 4 && payload[..4] != [SHP, SHP, SHP, EPF] {
        return None;
    }
    if payload.len() < off + 8 {
        return None;
    }
    let dw0 = u32::from_le_bytes([payload[off], payload[off + 1], payload[off + 2], payload[off + 3]]);
    if dw0 & 31 != hdr::TYPE_ITP {
        return None;
    }
    let dw1 = u32::from_le_bytes([payload[off + 4], payload[off + 5], payload[off + 6], payload[off + 7]]);
    let cap_at = off + 16;
    let capture = if payload.len() >= cap_at + 8 { u64::from_le_bytes(payload[cap_at..cap_at + 8].try_into().unwrap()) } else { 0 };
    Some(ItpInfo { len_ok: payload.len() == itp_len(gen_t), capture, delta: ((dw1 >> 7) & 0x3fff) as u16 })
}
