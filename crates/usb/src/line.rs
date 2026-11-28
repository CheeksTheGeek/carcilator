// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Line signalling: speeds, bit times, NRZI, bit stuffing, SYNC and EOP (USB 2.0 7.1.7.4, 7.1.8 - 7.1.10, 7.1.13.2), as timed
//! line-state edges, and the decoder that turns edges back into packets with their line-level measurements.

use crate::Ps;

/// Signalling speed.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Speed {
    Ls,
    Fs,
    Hs,
}

impl Speed {
    pub fn rate_hz(self) -> u64 {
        match self {
            Speed::Ls => 1_500_000,
            Speed::Fs => 12_000_000,
            Speed::Hs => 480_000_000,
        }
    }

    /// Time of `n` bit times in ps (defined here: one rounding of `n * 1e12 / rate`, never an accumulated rounded period).
    pub fn bits_ps(self, n: u64) -> Ps {
        (u128::from(n) * 1_000_000_000_000 / u128::from(self.rate_hz())) as Ps
    }

    /// `n` bit times with a rate error of `ppm` (positive = slower).
    pub fn bits_ps_ppm(self, n: u64, ppm: i64) -> Ps {
        let base = u128::from(n) * 1_000_000_000_000 / u128::from(self.rate_hz());
        (base as i128 * (1_000_000 + i128::from(ppm)) / 1_000_000) as Ps
    }

    /// `bits` (possibly fractional, to 1/1000) bit times: one rounding of the exact rational, so `bits_f(18.0) == bits_ps(18)`.
    pub fn bits_f(self, bits: f64) -> Ps {
        (u128::from((bits * 1000.0).round() as u64) * 1_000_000_000 / u128::from(self.rate_hz())) as Ps
    }

    /// The largest data payload of a packet (8.4.4).
    pub fn max_payload(self) -> usize {
        match self {
            Speed::Ls => 8,
            Speed::Fs => 1023,
            Speed::Hs => 1024,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Speed::Ls => "LS",
            Speed::Fs => "FS",
            Speed::Hs => "HS",
        }
    }
}

/// The differential line state (logical J / K; SE0; the high-speed idle state).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Line {
    J,
    K,
    Se0,
    /// High-speed idle (both lines near 0 V, 7.1.7.4.2).
    Idle,
}

/// Who drives the line.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Src {
    Host,
    Device,
}

pub type Edge = (Ps, Line);

/// Deliberate transmitter defects of the line coding.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct TxOpts {
    /// Bit rate error in ppm (positive = slower).
    pub rate_ppm: i64,
    /// Omit the first stuffed zero (a bit stuff violation).
    pub skip_stuff: bool,
    /// Replace the SYNC pattern's last bit (a bad SYNC).
    pub bad_sync: bool,
    /// FS / LS: SE0 width of the EOP in bit times (default 2).
    pub se0_bits: Option<u64>,
    /// HS: EOP length in symbols (default 8, SOF 40).
    pub hs_eop_syms: Option<u64>,
    /// Drop one data bit (a packet that is not a whole number of bytes).
    pub drop_bit: bool,
    /// Append one extra bit after the last byte (whole bytes plus one bit).
    pub extra_bit: bool,
}

/// An encoded packet: the edges, the SOP time, and the two end times.
#[derive(Clone, Debug)]
pub struct Wave {
    pub edges: Vec<Edge>,
    pub sop: Ps,
    /// FS / LS: the SE0 to J transition that ends the packet. HS: the return to idle.
    pub end: Ps,
}

/// NRZ bits of a packet: SYNC then the stuffed bytes (LSb first).
pub fn packet_bits(speed: Speed, bytes: &[u8], opts: &TxOpts) -> Vec<bool> {
    let mut bits: Vec<bool> = Vec::new();
    let sync_zeros = if speed == Speed::Hs { 31 } else { 7 };
    bits.extend(std::iter::repeat_n(false, sync_zeros));
    bits.push(!opts.bad_sync);
    // the SYNC's final one counts as the first one of a sequence (7.1.9)
    let mut ones = u32::from(!opts.bad_sync);
    let mut skipped = false;
    let mut data: Vec<bool> = Vec::new();
    for &b in bytes {
        for i in 0..8 {
            data.push((b >> i) & 1 == 1);
        }
    }
    if opts.drop_bit {
        data.pop();
    }
    if opts.extra_bit {
        data.push(false);
    }
    for bit in data {
        bits.push(bit);
        if bit {
            ones += 1;
            if ones == 6 {
                if opts.skip_stuff && !skipped {
                    skipped = true;
                } else {
                    bits.push(false);
                }
                ones = 0;
            }
        } else {
            ones = 0;
        }
    }
    bits
}

/// Encode a packet's byte string (PID first) as line edges starting at `t0` from idle.
pub fn encode(speed: Speed, t0: Ps, bytes: &[u8], is_sof: bool, opts: &TxOpts) -> Wave {
    let bits = packet_bits(speed, bytes, opts);
    let at = |n: u64| t0 + speed.bits_ps_ppm(n, opts.rate_ppm);
    let mut edges: Vec<Edge> = Vec::new();
    let mut cur = Line::J;
    for (i, &b) in bits.iter().enumerate() {
        if !b {
            cur = if cur == Line::J { Line::K } else { Line::J };
            edges.push((at(i as u64), cur));
        } else if i == 0 {
            // a leading one would be no edge: never produced (SYNC starts with zero)
        }
    }
    let n = bits.len() as u64;
    if speed == Speed::Hs {
        // EOP: eight (forty for SOF) symbols of the opposite state, no stuffing, then idle (7.1.13.2.2)
        let syms = opts.hs_eop_syms.unwrap_or(if is_sof { 40 } else { 8 });
        cur = if cur == Line::J { Line::K } else { Line::J };
        edges.push((at(n), cur));
        let end = at(n + syms);
        edges.push((end, Line::Idle));
        Wave { sop: t0, end, edges }
    } else {
        // EOP: SE0 for two bit times, then J for one bit time (7.1.7.4.1)
        let se0 = opts.se0_bits.unwrap_or(2);
        edges.push((at(n), Line::Se0));
        let end = at(n + se0);
        edges.push((end, Line::J));
        Wave { sop: t0, end, edges }
    }
}

/// A packet as seen on the line, with the measurements the rules need.
#[derive(Clone, Debug)]
pub struct RxPacket {
    pub src: Src,
    pub speed: Speed,
    /// The first edge of SYNC.
    pub sop: Ps,
    /// FS / LS: the SE0 to J transition. HS: the return to idle.
    pub end: Ps,
    /// Packet bytes after unstuffing (PID first), SYNC and EOP removed.
    pub bytes: Vec<u8>,
    pub sync_ok: bool,
    /// Bit period measured over the SYNC pattern, ps (`None` if too few edges).
    pub measured_bit_ps: Option<f64>,
    pub stuff_error: bool,
    /// The decoded data bits are not a whole number of bytes.
    pub partial_byte: bool,
    /// FS / LS: width of SE0 (ps). HS: the length of the EOP in bit times.
    pub se0_ps: Ps,
    pub eop_syms: u64,
    /// FS / LS: the J after SE0 lasted at least one bit time (or the next edge came later).
    pub j_ok: bool,
    pub eop_seen: bool,
}

/// Decoder state: collects the edges of one packet.
#[derive(Debug)]
pub struct PacketDecoder {
    speed: Speed,
    src: Src,
    sop: Ps,
    edges: Vec<Edge>,
}

/// Decode one packet from its edges (the first edge is the first K of SYNC, the last is the end edge: FS / LS the SE0 to J
/// transition, HS the idle edge). `edges` includes the SE0 edge for FS / LS.
pub fn decode(speed: Speed, src: Src, edges: &[Edge], j_hold_ps: Option<Ps>) -> RxPacket {
    let nominal = speed.bits_ps(1) as f64;
    let sop = edges[0].0;
    let end = edges[edges.len() - 1].0;
    let mut rx = RxPacket {
        src,
        speed,
        sop,
        end,
        bytes: Vec::new(),
        sync_ok: false,
        measured_bit_ps: None,
        stuff_error: false,
        partial_byte: false,
        se0_ps: 0,
        eop_syms: 0,
        j_ok: true,
        eop_seen: true,
    };
    // transitions that carry data are all edges up to (and for HS including) the start of the EOP symbol run
    let (data_edges, eop_start): (&[Edge], Ps) = if speed == Speed::Hs {
        // HS: the last edge is idle; the edge before it starts the EOP run
        if edges.len() < 3 {
            rx.eop_seen = false;
            return rx;
        }
        (&edges[..edges.len() - 2], edges[edges.len() - 2].0)
    } else {
        if edges.len() < 3 {
            rx.eop_seen = false;
            return rx;
        }
        (&edges[..edges.len() - 2], edges[edges.len() - 2].0)
    };
    if speed == Speed::Hs {
        let run = (end - eop_start) as f64 / nominal;
        rx.eop_syms = run.round() as u64;
    } else {
        rx.se0_ps = end - eop_start;
        if let Some(h) = j_hold_ps {
            rx.j_ok = h as f64 >= nominal * 0.9;
        }
    }
    // SYNC measurement: 6 intervals of one bit (FS / LS: edges 0..6); HS: 30 intervals
    let sync_edges = if speed == Speed::Hs { 30 } else { 6 };
    if data_edges.len() > sync_edges {
        rx.measured_bit_ps = Some((data_edges[sync_edges].0 - data_edges[0].0) as f64 / sync_edges as f64);
    }
    let bit = match rx.measured_bit_ps {
        Some(m) if (m / nominal - 1.0).abs() < 0.1 => m,
        _ => nominal,
    };
    // NRZ bits: each interval of n bit times between transitions is a zero then n-1 ones; the data run ends at the EOP symbol
    // (HS: the EOP's own zero is dropped: the EOP is a zero followed by seven ones, 7.1.13.2.2)
    let mut bits: Vec<bool> = Vec::new();
    for w in 0..data_edges.len() {
        let t_a = data_edges[w].0;
        let t_b = if w + 1 < data_edges.len() { data_edges[w + 1].0 } else { eop_start };
        let n = (((t_b - t_a) as f64) / bit).round().max(1.0) as usize;
        bits.push(false);
        bits.extend(std::iter::repeat_n(true, n - 1));
    }
    // unstuff and split SYNC
    let sync_len = if speed == Speed::Hs { 32 } else { 8 };
    let mut out: Vec<bool> = Vec::new();
    let mut ones = 0u32;
    let mut i = 0;
    while i < bits.len() {
        let b = bits[i];
        i += 1;
        if b {
            ones += 1;
            if ones == 7 {
                rx.stuff_error = true;
                ones = 0;
            }
            out.push(true);
        } else if ones == 6 {
            // stuffed zero
            ones = 0;
        } else {
            ones = 0;
            out.push(false);
        }
    }
    if out.len() >= sync_len {
        let sync = &out[..sync_len];
        rx.sync_ok = sync[..sync_len - 1].iter().all(|b| !b) && sync[sync_len - 1];
        let payload = &out[sync_len..];
        rx.partial_byte = !payload.len().is_multiple_of(8);
        for ch in payload.chunks_exact(8) {
            let mut v = 0u8;
            for (k, b) in ch.iter().enumerate() {
                v |= u8::from(*b) << k;
            }
            rx.bytes.push(v);
        }
    }
    rx
}

impl PacketDecoder {
    pub fn new(speed: Speed, src: Src, first: Edge) -> PacketDecoder {
        PacketDecoder { speed, src, sop: first.0, edges: vec![first] }
    }

    pub fn push(&mut self, e: Edge) {
        self.edges.push(e);
    }

    pub fn sop(&self) -> Ps {
        self.sop
    }

    pub fn speed(&self) -> Speed {
        self.speed
    }

    pub fn finish(&self, j_hold_ps: Option<Ps>) -> RxPacket {
        decode(self.speed, self.src, &self.edges, j_hold_ps)
    }
}
