// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Format 1 (Raw) and Format 2 (68B Flit) of UCIe 4.0 section 3.3.1 / 3.3.2, with the stack identifier and protocol identifier encodings of Tables 3-2 and 3-3.
//! These are pure encode/decode models with known-answer and negative tests (`tests/formats.rs`); they are not yet driven over the Physical Layer model, the checker or the SV reference.

use crate::d2d::{AN_ACK, AN_EXPLICIT, AN_NAK, crc16};

pub const F2_PAYLOAD: usize = 64;
pub const F2_FLIT: usize = 68;

/// Protocol Identifier of a PCIe / CXL flit (Table 3-2, byte 0 bits 7:6).
pub const PID2_NOP_PDS: u8 = 0;
pub const PID2_CXL_IO: u8 = 1;
pub const PID2_CXL_CACHEMEM: u8 = 2;
pub const PID2_ARBMUX: u8 = 3;

/// A Format 2 flit header.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Hdr2 {
    pub pid: u8,
    pub stack: bool,
    pub pds: bool,
    pub an: u8,
    pub seq: u8,
}

/// Format 1: the Adapter passes the Protocol Layer's bytes through unchanged.
pub fn raw_format(data: &[u8]) -> Vec<u8> {
    data.to_vec()
}

/// Assemble a 68B flit with Retry: 2 header bytes (Table 3-3), 64 payload bytes, CRC over the first 66 bytes (3.3.2: Flit Byte 0 is CRC message Byte 0).
pub fn build2(payload: &[u8], h: Hdr2) -> [u8; F2_FLIT] {
    let mut f = [0u8; F2_FLIT];
    f[0] = h.pid << 6 | u8::from(h.stack) << 5 | u8::from(h.pds) << 4 | (h.seq >> 4);
    f[1] = u8::from(h.pds) << 7 | u8::from(h.pds) << 6 | h.an << 4 | (h.seq & 0xf);
    let n = payload.len().min(F2_PAYLOAD);
    f[2..2 + n].copy_from_slice(&payload[..n]);
    let c = crc16(&f[..66]);
    f[66] = c as u8;
    f[67] = (c >> 8) as u8;
    f
}

pub fn crc_ok2(f: &[u8; F2_FLIT]) -> bool {
    let c = crc16(&f[..66]);
    f[66] == c as u8 && f[67] == (c >> 8) as u8
}

pub fn parse2(f: &[u8; F2_FLIT]) -> Hdr2 {
    Hdr2 { pid: f[0] >> 6, stack: f[0] & 0x20 != 0, pds: f[0] & 0x10 != 0 && f[1] >> 6 == 3, an: (f[1] >> 4) & 3, seq: (f[0] & 0xf) << 4 | (f[1] & 0xf) }
}

/// How many of the four PDS conditions the two header bytes meet (3.3.2.1: byte 0 bit 4, byte 1 bit 7, byte 1 bit 6, byte 1 bits 5:4 == 00b).
pub fn pds_conditions(b0: u8, b1: u8) -> u8 {
    u8::from(b0 & 0x10 != 0) + u8::from(b1 & 0x80 != 0) + u8::from(b1 & 0x40 != 0) + u8::from(b1 & 0x30 == 0)
}

/// Receiver decision: with Retry any two of four conditions make a PDS Flit Header; without Retry conditions (1) and (2); with Adapter Compliance and Test Flit injection three of four.
pub fn is_pds(b0: u8, b1: u8, retry: bool, test_flits: bool) -> bool {
    if test_flits {
        pds_conditions(b0, b1) >= 3
    } else if retry {
        pds_conditions(b0, b1) >= 2
    } else {
        b0 & 0x10 != 0 && b1 & 0x80 != 0
    }
}

/// A Pause of Data Stream token: the 2-byte PDS header and zero padding to the next 64B multiple, then at least two further all-zero 64B chunks, then up to a 256B multiple
/// (3.3.2.1). `offset` is the number of bytes already transferred since the last 256B boundary.
pub fn pds_token(offset: usize, seq_field: u8) -> Vec<u8> {
    let mut v = vec![0u8; 2];
    v[0] = 0x10 | (seq_field >> 4);
    v[1] = 0xc0 | (seq_field & 0xf);
    let mut total = offset + 2;
    total = total.div_ceil(64) * 64;
    total += 128;
    total = total.div_ceil(256) * 256;
    v.resize(total - offset, 0);
    v
}

/// What a Receiver does with a PDS token's body: the bytes after the header must all be zero, otherwise it is a PDS error (3.3.2.1).
pub fn pds_body_ok(token: &[u8]) -> bool {
    token.len() >= 2 && token[2..].iter().all(|b| *b == 0)
}

/// The Ack/Nak encodings of byte 1 bits 5:4 are `AN_EXPLICIT`, `AN_ACK`, `AN_NAK` (the value 11b is reserved).
pub fn an_valid(an: u8) -> bool {
    matches!(an, AN_EXPLICIT | AN_ACK | AN_NAK)
}
