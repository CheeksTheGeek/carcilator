// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Message-bus framing (PIPE 7.1 section 6.1.4, Tables 6-9..6-14), written from the specification for this crate: `M2P_MessageBus[7:0]` / `P2M_MessageBus[7:0]`, all zeroes
//! when idle, an idle to non-idle transition starts a transaction, a transaction takes the cycles of Table 6-10 and the next may follow immediately.

/// A decoded transaction.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Txn {
    /// Command 1: written into the write buffer, takes effect with a later `WriteCommitted` (all in one PCLK).
    WriteUncommitted { addr: u16, data: u8 },
    /// Command 2.
    WriteCommitted { addr: u16, data: u8 },
    /// Command 3.
    Read { addr: u16 },
    /// Command 4.
    ReadCompletion { data: u8 },
    /// Command 5.
    WriteAck,
    /// Command 0 (a bus byte of 00h in the middle of nothing is idle; the NOP command is the same all-zero byte).
    Nop,
    /// A reserved command encoding (6..15).
    Reserved(u8),
}

/// Cycles a command takes (Table 6-10); `None` for reserved encodings.
pub fn cycles(cmd: u8) -> Option<u8> {
    match cmd {
        0 | 5 => Some(1),
        1 | 2 => Some(3),
        3 | 4 => Some(2),
        _ => None,
    }
}

/// Encode a transaction into its bus bytes (idle between transactions is a separate `0`).
pub fn encode(t: Txn) -> Vec<u8> {
    match t {
        Txn::Nop => vec![0],
        Txn::WriteUncommitted { addr, data } => vec![0x10 | (addr >> 8) as u8 & 0xf, addr as u8, data],
        Txn::WriteCommitted { addr, data } => vec![0x20 | (addr >> 8) as u8 & 0xf, addr as u8, data],
        Txn::Read { addr } => vec![0x30 | (addr >> 8) as u8 & 0xf, addr as u8],
        Txn::ReadCompletion { data } => vec![0x40, data],
        Txn::WriteAck => vec![0x50],
        Txn::Reserved(c) => vec![c << 4],
    }
}

/// Framing decoder: feed one bus byte per PCLK, get a transaction on the cycle its last byte arrives.
#[derive(Clone, Debug, Default)]
pub struct Decoder {
    buf: Vec<u8>,
    need: u8,
}

impl Decoder {
    pub fn new() -> Self {
        Decoder::default()
    }

    /// One PCLK. `Some(txn)` when a transaction completes in this cycle.
    pub fn push(&mut self, byte: u8) -> Option<Txn> {
        if self.buf.is_empty() {
            if byte == 0 {
                return None;
            }
            let cmd = byte >> 4;
            match cycles(cmd) {
                None => return Some(Txn::Reserved(cmd)),
                Some(n) => {
                    self.need = n;
                }
            }
        }
        self.buf.push(byte);
        if self.buf.len() as u8 == self.need {
            let b = std::mem::take(&mut self.buf);
            let addr = |b: &Vec<u8>| ((b[0] as u16 & 0xf) << 8) | b[1] as u16;
            return Some(match b[0] >> 4 {
                1 => Txn::WriteUncommitted { addr: addr(&b), data: b[2] },
                2 => Txn::WriteCommitted { addr: addr(&b), data: b[2] },
                3 => Txn::Read { addr: addr(&b) },
                4 => Txn::ReadCompletion { data: b[1] },
                5 => Txn::WriteAck,
                _ => Txn::Nop,
            });
        }
        None
    }

    /// Is a transaction partly received?
    pub fn busy(&self) -> bool {
        !self.buf.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(txns: &[Txn]) -> Vec<Txn> {
        let mut d = Decoder::new();
        let mut out = vec![];
        for t in txns {
            for b in encode(*t) {
                if let Some(x) = d.push(b) {
                    out.push(x);
                }
            }
            if let Some(x) = d.push(0) {
                out.push(x);
            }
        }
        out
    }

    #[test]
    fn framing_round_trips_every_command() {
        let v = [Txn::WriteUncommitted { addr: 0x40a, data: 3 }, Txn::WriteCommitted { addr: 0x801, data: 0x87 }, Txn::Read { addr: 0x800 }, Txn::ReadCompletion { data: 0xaa }, Txn::WriteAck];
        assert_eq!(run(&v), v.to_vec());
    }

    #[test]
    fn back_to_back_transactions_need_no_idle() {
        let mut d = Decoder::new();
        let bytes = [0x24, 0x0a, 0x01, 0x50, 0x34, 0x00];
        let got: Vec<Txn> = bytes.iter().filter_map(|b| d.push(*b)).collect();
        assert_eq!(got, vec![Txn::WriteCommitted { addr: 0x40a, data: 1 }, Txn::WriteAck, Txn::Read { addr: 0x400 }]);
    }

    #[test]
    fn reserved_command_is_reported() {
        let mut d = Decoder::new();
        assert_eq!(d.push(0x60), Some(Txn::Reserved(6)));
    }
}
