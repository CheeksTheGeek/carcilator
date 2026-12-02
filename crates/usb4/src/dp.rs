// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! DisplayPort tunneling (USB4 Chapter 10): the AUX Path and Main-Link Path Tunneled Packet types (Tables 10-4, 10-5), the AUX Packet with its CRC32 over the 21 byte AUX payload
//! (10.3.4.2.1), HPD Packets with ECC (10.3.4.2.2), the DP Clock Sync Packet and the Lifetime Counter / Filtered Lifetime Counter of 10.6 (including ECN "DP Clock Sync Window Count
//! ppm": at most 10 ppm deviation of the Window Count over 100 ms), DP BW Allocation Mode granularity and estimation (10.7), and DP IN / DP OUT adapter handshakes. AUX payload
//! content is `dp::aux` (the repository's DisplayPort model: a DPCD sink answers the tunneled requests in the E2E runs).

use crate::codec;
use crate::tlp::Tlp;

pub const AUX_PDF_AUX: u8 = 0;
pub const AUX_PDF_HPD: u8 = 1;
pub const AUX_PDF_SET_CONFIG: u8 = 2;
pub const AUX_PDF_ACK: u8 = 3;
pub const ML_PDF_SST_VIDEO: u8 = 1;
pub const ML_PDF_BLANK_START: u8 = 2;
pub const ML_PDF_MSA: u8 = 3;
pub const ML_PDF_SECONDARY: u8 = 4;
pub const ML_PDF_CLOCK_SYNC: u8 = 5;
pub const ML_PDF_MST: u8 = 6;
pub const ML_PDF_FEC: u8 = 7;
pub const ML_PDF_LLCP: u8 = 8;
pub const ML_PDF_128_CTRL_DATA: u8 = 9;
pub const ML_PDF_128_DATA: u8 = 0xa;
pub const ML_PDF_LINK_CTRL: u8 = 0xb;

/// The CRC32 of an AUX Packet: CRC-32C over the AUX payload zero-padded to 21 bytes (10.3.4.2.1.1).
pub fn aux_crc(aux: &[u8]) -> u32 {
    let mut b = aux.to_vec();
    b.resize(21, 0);
    codec::crc32c(&b)
}

/// An AUX Packet: CRC32, the AUX payload bytes (1..20, between SYNC and STOP), one reserved byte 00h (Figure 10-6).
pub fn aux_packet(hop: u8, aux: &[u8]) -> Tlp {
    assert!((1..=20).contains(&aux.len()));
    let mut p = aux_crc(aux).to_le_bytes().to_vec();
    p.extend_from_slice(aux);
    p.push(0);
    Tlp::tunneled(AUX_PDF_AUX, hop, &p)
}

/// The AUX payload of an AUX Packet if the CRC is right and the length is legal.
pub fn aux_payload(p: &Tlp) -> Option<Vec<u8>> {
    let n = p.payload.len();
    if p.pdf != AUX_PDF_AUX || !(6..=25).contains(&n) || p.payload[n - 1] != 0 {
        return None;
    }
    let aux = &p.payload[4..n - 1];
    (u32::from_le_bytes([p.payload[0], p.payload[1], p.payload[2], p.payload[3]]) == aux_crc(aux)).then(|| aux.to_vec())
}

/// An HPD Packet: payload ECC in bits 7:0, reserved 30:8, Plug flag bit 31 (Figure 10-8).
pub fn hpd_packet(hop: u8, plug: bool) -> Tlp {
    let w = codec::with_ecc((plug as u32) << 31);
    Tlp::tunneled(AUX_PDF_HPD, hop, &w.to_le_bytes())
}

/// The Plug flag of an HPD Packet whose ECC is right (a single-bit error is corrected), `None` when it is not (10.3.4.2.2).
pub fn hpd_plug(p: &Tlp) -> Option<bool> {
    if p.pdf != AUX_PDF_HPD || p.payload.len() != 4 {
        return None;
    }
    let w = u32::from_le_bytes([p.payload[0], p.payload[1], p.payload[2], p.payload[3]]);
    match codec::fix_ecc(w) {
        codec::Fix::Clean(w) | codec::Fix::Corrected(w, _) => (w & 0x7fff_ff00 == 0).then_some(w >> 31 == 1),
        codec::Fix::Bad => None,
    }
}

/// The 72 bit Filtered Lifetime Counter of 10.6.1.2: LC sampled at every Update Counter Event, `FLC[n] = LC_Frac[n] >> 5 + FLC[n-1] - FLC[n-1] >> 5` in a 64.8 fixed point format with 8 bit
/// truncation.
#[derive(Clone, Copy, Debug, Default)]
pub struct Flc {
    pub v: u128,
    pub n: u64,
}

impl Flc {
    pub fn update(&mut self, lc: u64) {
        let frac = (lc as u128) << 8;
        self.v = if self.n == 0 { frac >> 5 } else { (frac >> 5) + self.v - (self.v >> 5) } & ((1u128 << 72) - 1);
        self.n += 1;
    }
}

/// Lifetime Counter increments per Symbol clock: 1 per clock at RBR / HBR, 1 per 2 at HBR2 / HBR3, 1 per 32 UI at UHBR (10.6.1.2); given the clocks of the link symbol clock.
pub fn lc_per_symbol_clock(uhbr: bool, hbr2_or_3: bool) -> f64 {
    if uhbr {
        20.0 / 32.0 // a 128b/132b link symbol is 32 UI wide: 1 LC per 32 UI; per 10-UI symbol clock that is 10/32 -- callers count UI directly
    } else if hbr2_or_3 {
        0.5
    } else {
        1.0
    }
}

/// A DP Clock Sync Packet (Figure 10-67): Window Count, FLC[71:0], CRC32 (Length 20h).
pub fn clock_sync(hop: u8, window_count: u32, flc: u128) -> Tlp {
    let mut d = [0u32; 8];
    d[2] = window_count;
    d[3] = flc as u32;
    d[4] = (flc >> 32) as u32;
    d[5] = ((flc >> 64) & 0xff) as u32;
    // CRC over DW1, DW3, DW2, DW7, DW6, DW5, DW4 of the packet = payload DW0, DW2, DW1, DW6, DW5, DW4, DW3 (the header being DW0 of the figure)
    let full = [0u32, d[0], d[1], d[2], d[3], d[4], d[5], d[6], 0];
    let crc = codec::clock_sync_crc(&full);
    d[7] = crc;
    let mut b = vec![];
    for w in d {
        b.extend_from_slice(&w.to_le_bytes());
    }
    Tlp::tunneled(ML_PDF_CLOCK_SYNC, hop, &b)
}

/// Parse a DP Clock Sync Packet: (Window Count, FLC) when length and CRC are right and reserved fields are zero.
pub fn parse_clock_sync(p: &Tlp) -> Option<(u32, u128)> {
    if p.pdf != ML_PDF_CLOCK_SYNC || p.payload.len() != 0x20 {
        return None;
    }
    let d: Vec<u32> = p.payload.chunks(4).map(|c| u32::from_le_bytes([c[0], c[1], c[2], c[3]])).collect();
    let full = [0u32, d[0], d[1], d[2], d[3], d[4], d[5], d[6], 0];
    if d[0] != 0 || d[1] != 0 || d[5] >> 8 != 0 || d[6] != 0 || codec::clock_sync_crc(&full) != d[7] {
        return None;
    }
    Some((d[2], (d[3] as u128) | ((d[4] as u128) << 32) | ((d[5] as u128) << 64)))
}

/// The Window Count a DP IN Adapter sends: the FLC captured at a Measure Window Event minus the FLC captured at the previous one (10.6.2.1).
pub fn window_count(cur: u128, prev: u128) -> u32 {
    (cur.wrapping_sub(prev) & 0xffff_ffff) as u32
}

/// ECN "DP Clock Sync Window Count ppm": the largest allowed deviation of the Window Count over 100 ms is 10 ppm; `counts` are Window Counts of consecutive 2^21 ns windows.
pub fn window_count_within_10ppm(counts: &[u32]) -> bool {
    // a 100 ms span is 47 windows of 2^21 ns (98.6 ms)
    if counts.len() < 2 {
        return true;
    }
    let (lo, hi) = (*counts.iter().min().unwrap() as f64, *counts.iter().max().unwrap() as f64);
    (hi - lo) / hi * 1e6 <= 10.0
}

/// DP BW Allocation Mode (10.7): the BW granularity of ADP_DP_CS_2 bits 12:11 in units of Gbps x 100 (0: 0.25, 1: 0.5, 2: 1), the number of granularity units a BW in Mbps needs.
pub fn bw_granularity_mbps(gr: u8) -> u32 {
    match gr & 3 {
        0 => 250,
        1 => 500,
        _ => 1000,
    }
}

/// Requested / Allocated BW field value (8 bit, in granularity units) for a bandwidth in Mbps, rounded up.
pub fn bw_units(mbps: u32, gr: u8) -> u8 {
    (mbps.div_ceil(bw_granularity_mbps(gr))).min(255) as u8
}

/// The state of the DP IN Adapter's BW allocation handshake: the DPTX requests (DR), the Connection Manager grants up to the Estimated BW and acknowledges (CM Ack).
#[derive(Clone, Copy, Debug, Default)]
pub struct BwAlloc {
    pub enabled: bool,
    pub estimated: u8,
    pub requested: u8,
    pub allocated: u8,
    pub pending: bool,
}

impl BwAlloc {
    /// The DPTX requests `units`: when the DP IN Adapter is in BW Allocation Mode it sets DR and raises a DP_BW notification.
    pub fn request(&mut self, units: u8) -> bool {
        if !self.enabled {
            return false;
        }
        self.requested = units;
        self.pending = true;
        true
    }

    /// The Connection Manager answers: the allocation is at most the request and the Estimated BW; the request is then completed.
    pub fn grant(&mut self) -> u8 {
        self.allocated = self.requested.min(self.estimated);
        self.pending = false;
        self.allocated
    }
}

/// An AUX request as bytes: a native read of `n` bytes at `addr` (`dp::aux::Req`).
pub fn aux_native_read(addr: u32, n: usize) -> Vec<u8> {
    ::dp::aux::Req::native_read(addr, n).to_bytes()
}

/// The AUX request in the AUX payload bytes of an AUX Packet.
pub fn aux_req(b: &[u8]) -> Option<::dp::aux::Req> {
    ::dp::aux::Req::parse(b)
}

/// The reply a DPRX gives when it has nothing to say yet.
pub fn aux_defer() -> ::dp::aux::Rep {
    ::dp::aux::Rep::defer()
}
