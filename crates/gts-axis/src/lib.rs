// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Pure (no I/O, no simulator) codecs of the AXI4-Stream TLP interface of the Intel GTS AXI Streaming IP for PCI Express (Intel/Altera 813754,
//! 2026.08.14, `docs/ref/intel_gts_ports.md`, `docs/ref/intel_gts_rules.md`) and its protocol checker ([`check`]).
//!
//! A TLP is a byte stream: the 32-byte header (guide 4.8.1 Tbl 23: the PCIe header in bytes 15:0 with DW0 in `tdata[31:0]` and every DW big endian, the prefix, the function
//! number and the BAR number in the rest) followed by the payload ("little endian D-word format": the first payload byte is stream byte 32). The stream is cut into beats of
//! `a/8` bytes; a TLP always starts a beat ("The rule of header starting on Byte Index 0 constrains the design to send one packet per cycle"), `tlast` marks the beat that holds
//! its last byte and `tkeep` the valid bytes of that beat (contiguous from byte 0). The TLP type ([`Tlp`]), the flow-control credit model ([`credit`]) are the P-tile crate's.

pub mod check;

pub use ptile_axis::credit;
pub use ptile_axis::{has_data, tlp, Tlp};

/// Bytes of the header (Tbl 23).
pub const HDR_BYTES: usize = 32;

/// One beat of the AXI4-Stream interface (`a/8` bytes of `tdata`, `tkeep`, `tlast`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Beat {
    pub tdata: Vec<u8>,
    pub tkeep: u64,
    pub tlast: bool,
}

/// The header fields of Tbl 23 that are not the PCIe header.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Side {
    pub prefix: u32,
    pub prefix_present: bool,
    pub pf: u8,
    pub vf: u16,
    pub vf_active: bool,
    pub bar: u8,
    pub slot: u8,
}

fn put_bits(b: &mut [u8; HDR_BYTES], lo: usize, w: usize, v: u64) {
    for i in 0..w {
        if v >> i & 1 != 0 {
            b[(lo + i) / 8] |= 1 << ((lo + i) % 8);
        }
    }
}

fn get_bits(b: &[u8], lo: usize, w: usize) -> u64 {
    (0..w).fold(0, |acc, i| acc | u64::from(b[(lo + i) / 8] >> ((lo + i) % 8) & 1) << i)
}

/// The 32-byte header of a TLP (Tbl 23): `t.hdr` in bytes 15:0 (DW k = bytes 4k..4k+3, little endian numeric value), the prefix of `t.prfx` (Fmt 100, Type in [28:24], the 24 low bits) at
/// bits [151:128] / [156:152] with Prefix Present at [157], then PF Number [162:160], VF Number [173:163], VF Active [174], BAR number [178:175], Slot number [183:179].
pub fn encode_header(t: &Tlp, s: &Side) -> [u8; HDR_BYTES] {
    let mut b = [0u8; HDR_BYTES];
    for (k, dw) in t.hdr.iter().enumerate() {
        b[4 * k..4 * k + 4].copy_from_slice(&dw.to_le_bytes());
    }
    put_bits(&mut b, 128, 24, u64::from(s.prefix & 0x00ff_ffff));
    put_bits(&mut b, 152, 5, u64::from(s.prefix >> 24 & 0x1f));
    put_bits(&mut b, 157, 1, u64::from(s.prefix_present));
    put_bits(&mut b, 160, 3, u64::from(s.pf));
    put_bits(&mut b, 163, 11, u64::from(s.vf));
    put_bits(&mut b, 174, 1, u64::from(s.vf_active));
    put_bits(&mut b, 175, 4, u64::from(s.bar));
    put_bits(&mut b, 179, 5, u64::from(s.slot));
    b
}

/// Is a reserved bit of the header set? (Tbl 23: [159:158], [191:184], [255:192].)
pub fn reserved_nonzero(b: &[u8]) -> bool {
    get_bits(b, 158, 2) != 0 || get_bits(b, 184, 8) != 0 || b[24..32].iter().any(|x| *x != 0)
}

/// The header fields of a 32-byte header; the PCIe header has 3 or 4 DWs by its Fmt (the 4th DW is dropped from `hdr` for a 3-DW header).
pub fn decode_header(b: &[u8]) -> (Vec<u32>, Side) {
    let dw = |k: usize| u32::from_le_bytes([b[4 * k], b[4 * k + 1], b[4 * k + 2], b[4 * k + 3]]);
    let n = ptile_axis::hdr_dws(dw(0));
    let hdr: Vec<u32> = (0..n).map(dw).collect();
    let s = Side {
        prefix: (get_bits(b, 128, 24) | get_bits(b, 152, 5) << 24 | 0b100 << 29) as u32 * u32::from(get_bits(b, 157, 1) != 0),
        prefix_present: get_bits(b, 157, 1) != 0,
        pf: get_bits(b, 160, 3) as u8,
        vf: get_bits(b, 163, 11) as u16,
        vf_active: get_bits(b, 174, 1) != 0,
        bar: get_bits(b, 175, 4) as u8,
        slot: get_bits(b, 179, 5) as u8,
    };
    (hdr, s)
}

/// The data DWs a TLP with this DW0 carries (Length; 0 = 1024), 0 for a type without data.
pub fn data_dws(dw0: u32) -> usize {
    if has_data(dw0) {
        match usize::from(tlp::length_dw(dw0)) {
            0 => 1024,
            n => n,
        }
    } else {
        0
    }
}

/// The stream of a TLP: the header followed by the payload, cut into beats of `abytes` bytes.
pub fn pack(t: &Tlp, s: &Side, abytes: usize) -> Vec<Beat> {
    let mut stream: Vec<u8> = encode_header(t, s).to_vec();
    for d in &t.data {
        stream.extend_from_slice(&d.to_le_bytes());
    }
    let n = stream.len().div_ceil(abytes);
    (0..n)
        .map(|i| {
            let part = &stream[i * abytes..stream.len().min((i + 1) * abytes)];
            let mut tdata = vec![0u8; abytes];
            tdata[..part.len()].copy_from_slice(part);
            Beat { tdata, tkeep: if part.len() == 64 { u64::MAX } else { (1u64 << part.len()) - 1 }, tlast: i + 1 == n }
        })
        .collect()
}

/// Reassembles TLPs from beats (a beat sequence that is not well formed is the checker's business: this only follows `tlast`).
#[derive(Clone, Debug, Default)]
pub struct Unpacker {
    buf: Vec<u8>,
}

impl Unpacker {
    pub fn new() -> Self {
        Self::default()
    }
    /// One accepted beat; the TLP when it ended (`None` while open, or when the stream was too short to hold a header).
    pub fn push(&mut self, b: &Beat) -> Option<(Tlp, Side)> {
        let n = if b.tkeep == u64::MAX { 64 } else { b.tkeep.count_ones() as usize };
        self.buf.extend_from_slice(&b.tdata[..n.min(b.tdata.len())]);
        if !b.tlast {
            return None;
        }
        let s = std::mem::take(&mut self.buf);
        if s.len() < HDR_BYTES {
            return None;
        }
        let (hdr, side) = decode_header(&s[..HDR_BYTES]);
        let data: Vec<u32> = s[HDR_BYTES..].chunks(4).map(|c| c.iter().enumerate().fold(0u32, |a, (i, x)| a | u32::from(*x) << (8 * i))).collect();
        Some((Tlp { prfx: side.prefix, hdr, data, bar: side.bar, func: side.pf, vf_active: side.vf_active, vf_num: side.vf, err: false }, side))
    }
}
