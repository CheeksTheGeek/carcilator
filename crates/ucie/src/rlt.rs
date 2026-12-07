// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Runtime Link Testing using Parity (UCIe 4.0 3.9, registers 9.5.3.9 .. 9.5.3.13): "When this mechanism is enabled, the Adapter inserts 64*N Bytes every 256*256*N Bytes of data,
//! where N is obtained from the Error and Link Testing Control register" and "ParityByte X, bit 0 = ^((DataByte [X]) ^ (DataByte [X + 64*N]) ^ (DataByte [X + 128*N]) ^ ....)".
//! All data bytes transmitted on the Link (excluding the parity bytes themselves) are counted; "the remaining 7 bits of the inserted byte are Reserved" (zero here: "defined here").
//! The Physical Layer moves the stream in chunks of one byte per functional Lane (`cb`), `64 * N` is a multiple of every chunk size the models use (8, 16, 32, 64), so every chunk is
//! either data or parity.

/// Data bytes per parity insert and per unit of N: 256 * 256 (3.9).
pub const DATA_PER_N: u64 = 256 * 256;
/// Parity bytes per unit of N: 64 (3.9).
pub const PARITY_PER_N: usize = 64;

/// "Number of 64 Byte Inserts" (9.5.3.9 bits 8:6): 000b one, 001b two, 010b four; the other encodings are reserved.
pub fn n_of(ctl: u32) -> Option<u32> {
    match ctl >> 6 & 7 {
        0 => Some(1),
        1 => Some(2),
        2 => Some(4),
        _ => None,
    }
}

/// The Transmitter's counters: the bytes elapsed, the running parity of byte class X.
#[derive(Clone, Debug)]
pub struct Tx {
    n: u32,
    count: u64,
    acc: Vec<bool>,
    out: usize,
    pub inserts: u64,
}

impl Tx {
    pub fn new(n: u32) -> Tx {
        Tx { n, count: 0, acc: vec![false; PARITY_PER_N * n as usize], out: 0, inserts: 0 }
    }

    /// Bytes of data between two inserts.
    pub fn interval(&self) -> u64 {
        DATA_PER_N * u64::from(self.n)
    }

    /// The parity bytes are the next thing to transmit ("sent immediately and without any gap after the preceding data").
    pub fn due(&self) -> bool {
        self.count >= self.interval()
    }

    /// Bytes of data counted so far in this interval.
    pub fn count(&self) -> u64 {
        self.count
    }

    /// Data bytes go out.
    pub fn data(&mut self, c: &[u8]) {
        for b in c {
            let x = (self.count % self.acc.len() as u64) as usize;
            self.acc[x] ^= b & 1 == 1;
            self.count += 1;
        }
    }

    /// Index X of the parity byte that comes next (0 at the start of an insert).
    pub fn next_x(&self) -> usize {
        self.out
    }

    /// The next `cb` parity bytes (bit 0 only), when an insert is due; the counters restart after the last one.
    pub fn parity(&mut self, cb: usize) -> Option<Vec<u8>> {
        if !self.due() {
            return None;
        }
        let c: Vec<u8> = self.acc[self.out..self.out + cb].iter().map(|b| u8::from(*b)).collect();
        self.out += cb;
        if self.out >= self.acc.len() {
            self.out = 0;
            self.count = 0;
            self.acc.fill(false);
            self.inserts += 1;
        }
        Some(c)
    }
}

/// The Receiver: the same bookkeeping, and the comparison with the parity bytes that arrive.
#[derive(Clone, Debug)]
pub struct Rx {
    n: u32,
    count: u64,
    acc: Vec<bool>,
    got: Vec<u8>,
    pub inserts: u64,
    /// Parity bytes that differed.
    pub errors: u64,
    /// The Parity Log (9.5.3.10): bit (X modulo the number of Lanes) for the parity byte X with an error.
    pub log: u64,
}

impl Rx {
    pub fn new(n: u32) -> Rx {
        Rx { n, count: 0, acc: vec![false; PARITY_PER_N * n as usize], got: Vec::new(), inserts: 0, errors: 0, log: 0 }
    }

    /// A chunk of the stream: returns true when it was data (to be handed on), false when it was parity (checked here). `lanes` is the width of the Link.
    pub fn chunk(&mut self, c: &[u8], lanes: usize) -> bool {
        if self.count < DATA_PER_N * u64::from(self.n) {
            for b in c {
                let x = (self.count % self.acc.len() as u64) as usize;
                self.acc[x] ^= b & 1 == 1;
                self.count += 1;
            }
            return true;
        }
        self.got.extend_from_slice(c);
        if self.got.len() >= self.acc.len() {
            for x in 0..self.acc.len() {
                if (self.got[x] & 1 == 1) != self.acc[x] {
                    self.errors += 1;
                    let bit = x % lanes;
                    if bit < 64 {
                        self.log |= 1 << bit;
                    }
                }
            }
            self.got.clear();
            self.acc.fill(false);
            self.count = 0;
            self.inserts += 1;
        }
        false
    }
}
