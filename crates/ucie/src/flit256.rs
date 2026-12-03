// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The 256B flit formats of the Die-to-Die Adapter (UCIe 4.0 3.3.3, 3.3.4): Format 3 Standard 256B End Header, Format 4 Standard 256B Start Header, Format 5 Latency-Optimized 256B
//! without Optional Bytes and Format 6 Latency-Optimized 256B with Optional Bytes, each for a protocol class (the byte positions differ per class). One table (`layout`) holds, per
//! (format, class), the Flit Header position, the payload byte ranges the Protocol Layer supplies, the reserved ranges the Adapter drives with zeros and the two CRC ranges; the
//! Adapter, the checker and the tests all read it. The positions were read from the rendered Figures 3-14 .. 3-26 (pages 93, 94, 97 .. 99 of the 4.0 PDF).

use crate::d2d::crc16;

/// Bytes of a 256B flit (UCIe 4.0 3.3.3).
pub const FLIT: usize = 256;

/// The protocol class that selects the figure of a format: Streaming (Figures 3-15, 3-17, 3-21, 3-25), CXL.cachemem (the same positions as Streaming: Figures 3-17, 3-21, 3-24,
/// where the H-slot bytes of Format 6 are part of the protocol layer's bytes) and CXL.io (the DLP bytes at the end of chunk 1 or 3 belong to the Adapter, the Flit Marker bytes
/// to the Protocol Layer: Figures 3-18, 3-20, 3-23).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Class {
    Stream,
    Cache,
    Io,
    /// Management Flits (flit type 10b; Figures 3-16, 3-19, 3-22, 3-26): the Management Transport Credit Return DWORD (CRD) sits at the DLP position or the end of chunk 3.
    Mgmt,
}

/// A byte range of a flit: start and length.
pub type Range = (usize, usize);

/// Positions of one flit format (for one protocol class).
#[derive(Clone, Copy, Debug)]
pub struct Layout {
    /// The format number (Table 3-6): 3, 4, 5 or 6.
    pub fmt: u8,
    /// Flit Header byte 0 (byte 1 follows): 236 in Format 3 (End Header), 0 in Formats 4 .. 6.
    pub fh: usize,
    /// The bytes the Protocol Layer supplies, in order.
    pub pay: &'static [Range],
    /// Bytes the Adapter drives with zeros (reserved).
    pub rsvd: &'static [Range],
    /// The four DLP bytes (DLP B2 .. B5) of CXL.io flits that the Adapter fills and the receiving Adapter forwards on the DLLP interface (empty for the other classes).
    pub dlp: &'static [Range],
    /// The 4 bytes of the Credit Return DWORD of a Management flit (empty for the other classes).
    pub crd: &'static [Range],
    /// CRC0 covers `crc0` and sits at `c0_at` (byte 0 low, byte 1 high), CRC1 covers `crc1` and sits at `c1_at`.
    pub crc0: Range,
    pub crc1: Range,
    pub c0_at: usize,
    pub c1_at: usize,
}

// Figure 3-15 (Format 3, Streaming): 44B of chunk 3, FH B0 / B1 at +44 / +45 (flit bytes 236 / 237), 4B from the Protocol Layer (238..241), 10B reserved (242..251), CRC bytes 252 .. 255.
const F3_PAY: &[Range] = &[(0, 236), (238, 4)];
const F3_RSVD: &[Range] = &[(242, 10)];
// Figure 3-17 (Format 4, Streaming): FH at 0 / 1, payload 2..241 (62B + 64B + 64B + 50B), 10B reserved (242..251), CRC bytes 252 .. 255.
const F4_PAY: &[Range] = &[(2, 240)];
const F4_RSVD: &[Range] = &[(242, 10)];
// Figure 3-21 (Format 5, Streaming): FH at 0 / 1, 62B + 58B of payload (2..121), 4B reserved (122..125), CRC0 at 126 / 127, chunk 2 (128..191), 52B of chunk 3 (192..243),
// 10B reserved (244..253), CRC1 at 254 / 255.
const F5_PAY: &[Range] = &[(2, 120), (128, 64), (192, 52)];
const F5_RSVD: &[Range] = &[(122, 4), (244, 10)];
// Figure 3-25 (Format 6, Streaming): FH at 0 / 1, payload 2..125 (62B + 62B), CRC0 at 126 / 127, chunk 2 (128..191), 62B of chunk 3 (192..253), CRC1 at 254 / 255; no reserved bytes.
const F6_PAY: &[Range] = &[(2, 124), (128, 64), (192, 62)];
const F6_RSVD: &[Range] = &[];

// Figure 3-18 (Format 4, CXL.io): chunk 3 is 46B (192..237), DLP B2 .. B5 at 238..241, 10B reserved. Figure 3-14 gives the same for Format 3 (44B + FH + DLP).
const F3_IO_PAY: &[Range] = &[(0, 236)];
const F4_IO_PAY: &[Range] = &[(2, 236)];
const DLP_238: &[Range] = &[(238, 4)];
// Figure 3-20 (Format 5, CXL.io): chunk 1 is 58B (64..121) followed by DLP B2 .. B5 at 122..125; chunk 3 is 52B (192..243), 6B reserved (244..249) and Flit_Marker /
// Optimized_Update_FC bytes FM B0 .. B3 at 250..253 (they come from the Protocol Layer).
const F5_IO_PAY: &[Range] = &[(2, 120), (128, 64), (192, 52), (250, 4)];
const F5_IO_RSVD: &[Range] = &[(244, 6)];
const DLP_122: &[Range] = &[(122, 4)];
// Figure 3-23 (Format 6, CXL.io): chunk 3 is 56B (192..247), 2B reserved (248, 249), FM B0 .. B3 at 250..253.
const F6_IO_PAY: &[Range] = &[(2, 120), (128, 64), (192, 56), (250, 4)];
const F6_IO_RSVD: &[Range] = &[(248, 2)];

// Management flits: Figure 3-16 (Format 3: 40B of chunk 3, 4B reserved at 232..235, FH, CRD at 238..241), Figure 3-19 (Format 4: 42B of chunk 3, 4B reserved at 234..237, CRD at
// 238..241), Figure 3-22 (Format 5: 4B reserved at 122..125, 48B of chunk 3, CRD at 240..243, 10B reserved), Figure 3-26 (Format 6: 52B of chunk 3, 6B reserved at 244..249, CRD at 250..253).
const F3_MG_PAY: &[Range] = &[(0, 232)];
const F3_MG_RSVD: &[Range] = &[(232, 4), (242, 10)];
const F4_MG_PAY: &[Range] = &[(2, 232)];
const F4_MG_RSVD: &[Range] = &[(234, 4), (242, 10)];
const F5_MG_PAY: &[Range] = &[(2, 120), (128, 64), (192, 48)];
const F5_MG_RSVD: &[Range] = &[(122, 4), (244, 10)];
const F6_MG_PAY: &[Range] = &[(2, 124), (128, 64), (192, 52)];
const F6_MG_RSVD: &[Range] = &[(244, 6)];
const CRD_238: &[Range] = &[(238, 4)];
const CRD_240: &[Range] = &[(240, 4)];
const CRD_250: &[Range] = &[(250, 4)];

/// The layout of `fmt` (3 .. 6) for `class`; `None` for the other formats.
pub fn layout(fmt: u8, class: Class) -> Option<Layout> {
    if class == Class::Mgmt {
        let none: &'static [Range] = &[];
        return match fmt {
            3 => Some(Layout { fmt, fh: 236, pay: F3_MG_PAY, rsvd: F3_MG_RSVD, dlp: none, crd: CRD_238, crc0: (0, 128), crc1: (128, 114), c0_at: 252, c1_at: 254 }),
            4 => Some(Layout { fmt, fh: 0, pay: F4_MG_PAY, rsvd: F4_MG_RSVD, dlp: none, crd: CRD_238, crc0: (0, 128), crc1: (128, 114), c0_at: 252, c1_at: 254 }),
            5 => Some(Layout { fmt, fh: 0, pay: F5_MG_PAY, rsvd: F5_MG_RSVD, dlp: none, crd: CRD_240, crc0: (0, 126), crc1: (128, 126), c0_at: 126, c1_at: 254 }),
            6 => Some(Layout { fmt, fh: 0, pay: F6_MG_PAY, rsvd: F6_MG_RSVD, dlp: none, crd: CRD_250, crc0: (0, 126), crc1: (128, 126), c0_at: 126, c1_at: 254 }),
            _ => None,
        };
    }
    let io = class == Class::Io;
    let none: &'static [Range] = &[];
    let l = match fmt {
        3 => Layout { fmt, fh: 236, pay: if io { F3_IO_PAY } else { F3_PAY }, rsvd: F3_RSVD, dlp: if io { DLP_238 } else { none }, crd: none, crc0: (0, 128), crc1: (128, 114), c0_at: 252, c1_at: 254 },
        4 => Layout { fmt, fh: 0, pay: if io { F4_IO_PAY } else { F4_PAY }, rsvd: F4_RSVD, dlp: if io { DLP_238 } else { none }, crd: none, crc0: (0, 128), crc1: (128, 114), c0_at: 252, c1_at: 254 },
        5 => Layout { fmt, fh: 0, pay: if io { F5_IO_PAY } else { F5_PAY }, rsvd: if io { F5_IO_RSVD } else { F5_RSVD }, dlp: if io { DLP_122 } else { none }, crd: none, crc0: (0, 126), crc1: (128, 126), c0_at: 126, c1_at: 254 },
        6 => Layout { fmt, fh: 0, pay: if io { F6_IO_PAY } else { F6_PAY }, rsvd: if io { F6_IO_RSVD } else { F6_RSVD }, dlp: if io { DLP_122 } else { none }, crd: none, crc0: (0, 126), crc1: (128, 126), c0_at: 126, c1_at: 254 },
        _ => return None,
    };
    Some(l)
}

/// Byte `k` of the DLLP the Adapter's stub puts into the DLP bytes of the flit with sequence number `seq` (defined here: the DLLP interface is not modelled).
pub fn dlp_byte(seq: u8, k: usize) -> u8 {
    seq.wrapping_add(0x80).wrapping_add(k as u8)
}

impl Layout {
    /// Payload bytes of a flit in this format.
    pub fn payload_len(&self) -> usize {
        self.pay.iter().map(|r| r.1).sum()
    }

    /// Flit byte position of payload byte `j`.
    pub fn pos(&self, j: usize) -> usize {
        let mut k = j;
        for &(s, n) in self.pay {
            if k < n {
                return s + k;
            }
            k -= n;
        }
        panic!("payload byte {j} beyond {} bytes", self.payload_len());
    }

    /// Copy `payload` (up to `payload_len` bytes, the rest zero) into a fresh flit.
    pub fn put_payload(&self, payload: &[u8]) -> [u8; FLIT] {
        let mut f = [0u8; FLIT];
        for (j, b) in payload.iter().take(self.payload_len()).enumerate() {
            f[self.pos(j)] = *b;
        }
        f
    }

    /// The payload bytes of a flit, in order.
    pub fn payload(&self, f: &[u8; FLIT]) -> Vec<u8> {
        self.pay.iter().flat_map(|&(s, n)| f[s..s + n].iter().copied()).collect()
    }

    /// Write the DLP bytes of `seq` into a CXL.io flit (a stub pattern, defined here: `dlp_byte`).
    pub fn put_dlp(&self, f: &mut [u8; FLIT], seq: u8) {
        for (k, p) in self.dlp.iter().flat_map(|&(s, n)| s..s + n).enumerate() {
            f[p] = dlp_byte(seq, k);
        }
    }

    /// The DLP bytes of a CXL.io flit match the stub pattern of `seq` (vacuously true without DLP bytes).
    pub fn dlp_ok(&self, f: &[u8; FLIT], seq: u8) -> bool {
        self.dlp.iter().flat_map(|&(s, n)| s..s + n).enumerate().all(|(k, p)| f[p] == dlp_byte(seq, k))
    }

    /// The Credit Return DWORD of a Management flit (little endian), `None` without CRD bytes.
    pub fn crd(&self, f: &[u8; FLIT]) -> Option<u32> {
        let &(s, _) = self.crd.first()?;
        Some(u32::from_le_bytes([f[s], f[s + 1], f[s + 2], f[s + 3]]))
    }

    /// Write the Credit Return DWORD.
    pub fn put_crd(&self, f: &mut [u8; FLIT], d: u32) {
        if let Some(&(s, _)) = self.crd.first() {
            f[s..s + 4].copy_from_slice(&d.to_le_bytes());
        }
    }

    /// The reserved bytes of a flit are all zero.
    pub fn rsvd_zero(&self, f: &[u8; FLIT]) -> bool {
        self.rsvd.iter().all(|&(s, n)| f[s..s + n].iter().all(|b| *b == 0))
    }

    /// Flit Header bytes 0 and 1.
    pub fn header(&self, f: &[u8; FLIT]) -> (u8, u8) {
        (f[self.fh], f[self.fh + 1])
    }

    /// Set the Flit Header bytes.
    pub fn set_header(&self, f: &mut [u8; FLIT], b0: u8, b1: u8) {
        f[self.fh] = b0;
        f[self.fh + 1] = b1;
    }

    /// The CRC0 and CRC1 of the flit's bytes.
    pub fn crcs(&self, f: &[u8; FLIT]) -> (u16, u16) {
        (crc16(&f[self.crc0.0..self.crc0.0 + self.crc0.1]), crc16(&f[self.crc1.0..self.crc1.0 + self.crc1.1]))
    }

    /// Write CRC0 and CRC1.
    pub fn seal(&self, f: &mut [u8; FLIT]) {
        let (c0, c1) = self.crcs(f);
        f[self.c0_at] = c0 as u8;
        f[self.c0_at + 1] = (c0 >> 8) as u8;
        f[self.c1_at] = c1 as u8;
        f[self.c1_at + 1] = (c1 >> 8) as u8;
    }

    /// Both CRCs match.
    pub fn crc_ok(&self, f: &[u8; FLIT]) -> bool {
        let (c0, c1) = self.crcs(f);
        f[self.c0_at] == c0 as u8 && f[self.c0_at + 1] == (c0 >> 8) as u8 && f[self.c1_at] == c1 as u8 && f[self.c1_at + 1] == (c1 >> 8) as u8
    }
}
