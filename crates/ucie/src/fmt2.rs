// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Format 1 (Raw) and Format 2 (68B Flit) of UCIe 4.0 section 3.3.1 / 3.3.2, with the stack identifier and protocol identifier encodings of Tables 3-2 and 3-3.
//! The encode/decode models, the PDS rules and the byte-stream deframer (`Stream2Rx`) are driven over the Physical Layer by `d2d::Adapter`, checked by `chk`, and covered by `tests/formats.rs`.

use crate::d2d::{AN_ACK, AN_EXPLICIT, AN_NAK, crc16};

/// Payload bytes per Format 2 flit: "The Protocol Layer sends 64B of protocol information per Flit" (UCIe 4.0 3.3.2).
pub const F2_PAYLOAD: usize = 64;
/// A Format 2 flit is 68 bytes: a 2-byte header, 64 bytes and a 2-byte CRC (UCIe 4.0 3.3.2).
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

/// The Sequence Number field a PDS Flit Header carries: "the bitwise inverted value of NEXT_TX_FLIT_SEQ_NUM - 1" (Table 3-3, byte 1 bits 5:4 = 00b), where the subtraction wraps
/// 1 -> 255 like the Ack / Nak sequence numbers (0 is reserved).
pub fn pds_seq_field(next_tx: u8) -> u8 {
    !crate::d2d::prev_seq(next_tx)
}

/// How many of the four PDS conditions the two header bytes meet (3.3.2.1: byte 0 bit 4, byte 1 bit 7, byte 1 bit 6, and byte 1 bits 5:4 == 00b with the sequence number matching
/// `expected`, the value a PDS Flit Header has in this position).
pub fn pds_conditions(b0: u8, b1: u8, expected: u8) -> u8 {
    let seq = (b0 & 0xf) << 4 | (b1 & 0xf);
    u8::from(b0 & 0x10 != 0) + u8::from(b1 & 0x80 != 0) + u8::from(b1 & 0x40 != 0) + u8::from(b1 & 0x30 == 0 && seq == expected)
}

/// Receiver decision: with Retry any two of four conditions make a PDS Flit Header; without Retry conditions (1) and (2); with Adapter Compliance and Test Flit injection three of four.
pub fn is_pds(b0: u8, b1: u8, retry: bool, test_flits: bool, expected: u8) -> bool {
    if test_flits {
        pds_conditions(b0, b1, expected) >= 3
    } else if retry {
        pds_conditions(b0, b1, expected) >= 2
    } else {
        b0 & 0x10 != 0 && b1 & 0x80 != 0
    }
}

/// Length in bytes of the PDS token that starts `offset` bytes after the last 256B boundary of the stream (3.3.2.1: the header, zero padding to the next 64B multiple, two more 64B
/// chunks of zeros, then zeros up to a 256B multiple).
pub fn pds_len(offset: usize) -> usize {
    let mut total = (offset + 2).div_ceil(64) * 64 + 128;
    total = total.div_ceil(256) * 256;
    total - offset
}

/// A Pause of Data Stream token: the 2-byte PDS header and zero padding to the next 64B multiple, then at least two further all-zero 64B chunks, then up to a 256B multiple
/// (3.3.2.1). `offset` is the number of bytes already transferred since the last 256B boundary.
pub fn pds_token(offset: usize, seq_field: u8) -> Vec<u8> {
    let mut v = vec![0u8; pds_len(offset)];
    v[0] = 0x10 | (seq_field >> 4);
    v[1] = 0xc0 | (seq_field & 0xf);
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

// ---- the Format 2 byte stream (3.3.2.1) -----------------------------------------------------------------------------------------------

/// What the deframer of a Format 2 byte stream found.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Ev2 {
    /// A 68B flit (header, 64 payload bytes, CRC).
    Flit(Box<[u8; F2_FLIT]>),
    /// A Pause of Data Stream token: its two header bytes, its length and how its zero padding was.
    Pds { hdr: [u8; 2], len: usize, body: PdsBody },
}

/// The padding of a PDS token (3.3.2.1: header, zeros to the next 64B multiple, two more 64B chunks of zeros, then zeros up to a 256B multiple).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PdsBody {
    Zero,
    /// A nonzero byte inside the token that does not start a flit.
    NonZero,
    /// Data starts at a 64B boundary before the end of the token: the token is shorter than required (the data is not part of the token).
    Short,
}

/// Deframer of the Format 2 byte stream, used by the receiving Adapter and by the checker. Bytes are pushed as they arrive from the Physical Layer; `next` yields flits and PDS
/// tokens. `off` is the number of bytes since the last 256B boundary of the stream (0 at the start of a data stream and after a PDS token).
#[derive(Clone, Debug)]
pub struct Stream2Rx {
    buf: std::collections::VecDeque<u8>,
    pub off: usize,
    pub retry: bool,
    /// The sequence number field a PDS header has at this point (`pds_seq_field` of the partner's NEXT_TX_FLIT_SEQ_NUM); the consumer sets it between two `next` calls.
    pub expected: u8,
}

impl Stream2Rx {
    pub fn new(retry: bool) -> Stream2Rx {
        Stream2Rx { buf: std::collections::VecDeque::new(), off: 0, retry, expected: 0 }
    }

    pub fn push(&mut self, data: &[u8]) {
        self.buf.extend(data.iter().copied());
    }

    /// Is the stream in its middle: bytes of a flit are buffered or the last 256B boundary is not reached (false after a PDS token and before the first flit)?
    pub fn mid_stream(&self) -> bool {
        !self.buf.is_empty() || self.off != 0
    }

    /// Forget a partial flit: "the Adapter must discard any partially received 68B Flits after state change" (3.3.2.1, Retrain).
    pub fn clear(&mut self) {
        self.buf.clear();
        self.off = 0;
    }

    pub fn next_event(&mut self) -> Option<Ev2> {
        if self.buf.len() < 2 {
            return None;
        }
        let (b0, b1) = (self.buf[0], self.buf[1]);
        if is_pds(b0, b1, self.retry, false, self.expected) {
            let len = pds_len(self.off);
            if self.buf.len() < len {
                return None;
            }
            // `pad_end`: index of the first byte after the header padding (the 64B boundary after the header)
            let pad_end = (self.off + 2).div_ceil(64) * 64 - self.off;
            let mut body = PdsBody::Zero;
            let mut used = len;
            for i in 2..len {
                if self.buf[i] != 0 {
                    // a flit starts at a 64B boundary after the padding (one byte later when its byte 0 is zero: an Ack flit): the token ends there
                    if i >= pad_end && (i - pad_end) % 64 <= 1 {
                        used = i - (i - pad_end) % 64;
                        body = PdsBody::Short;
                    } else {
                        body = PdsBody::NonZero;
                    }
                    break;
                }
            }
            self.buf.drain(..used);
            self.off = 0;
            return Some(Ev2::Pds { hdr: [b0, b1], len: used, body });
        }
        if self.buf.len() < F2_FLIT {
            return None;
        }
        let mut f = [0u8; F2_FLIT];
        for (i, b) in self.buf.drain(..F2_FLIT).enumerate() {
            f[i] = b;
        }
        self.off = (self.off + F2_FLIT) % 256;
        Some(Ev2::Flit(Box::new(f)))
    }
}
