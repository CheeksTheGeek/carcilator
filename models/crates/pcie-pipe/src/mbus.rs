// SPDX-License-Identifier: GPL-3.0-or-later
//! PIPE message bus framing (Rev 7.1 section 6.1.4): an 8-bit bus per direction, idle = 0, commands NOP, write_uncommitted,
//! write_committed, read, read completion, write_ack.

use std::collections::VecDeque;

pub const CMD_NOP: u8 = 0;
pub const CMD_WR_UNCOMMITTED: u8 = 1;
pub const CMD_WR_COMMITTED: u8 = 2;
pub const CMD_READ: u8 = 3;
pub const CMD_READ_CPL: u8 = 4;
pub const CMD_WRITE_ACK: u8 = 5;

/// One transaction.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Msg {
    WriteU { addr: u16, data: u8 },
    WriteC { addr: u16, data: u8 },
    Read { addr: u16 },
    ReadCpl { data: u8 },
    WriteAck,
}

impl Msg {
    /// The bytes of the transaction, one per PCLK.
    pub fn bytes(&self) -> Vec<u8> {
        match *self {
            Msg::WriteU { addr, data } => vec![CMD_WR_UNCOMMITTED << 4 | (addr >> 8) as u8 & 0xf, addr as u8, data],
            Msg::WriteC { addr, data } => vec![CMD_WR_COMMITTED << 4 | (addr >> 8) as u8 & 0xf, addr as u8, data],
            Msg::Read { addr } => vec![CMD_READ << 4 | (addr >> 8) as u8 & 0xf, addr as u8],
            Msg::ReadCpl { data } => vec![CMD_READ_CPL << 4, data],
            Msg::WriteAck => vec![CMD_WRITE_ACK << 4],
        }
    }
}

/// Cycles a command occupies (Table 6-10), `None` for a reserved encoding.
pub fn cmd_cycles(cmd: u8) -> Option<usize> {
    match cmd {
        CMD_NOP | CMD_WRITE_ACK => Some(1),
        CMD_READ | CMD_READ_CPL => Some(2),
        CMD_WR_UNCOMMITTED | CMD_WR_COMMITTED => Some(3),
        _ => None,
    }
}

/// What a decoder saw on one cycle.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Dec {
    /// Nothing completed.
    None,
    Msg(Msg),
    /// A reserved command encoding was driven.
    Reserved(u8),
}

/// Frame decoder: transactions start on idle to non-idle or right after the end of the previous one.
#[derive(Default, Clone)]
pub struct Decoder {
    buf: Vec<u8>,
    need: usize,
}

impl Decoder {
    pub fn reset(&mut self) {
        self.buf.clear();
        self.need = 0;
    }
    /// True while a multi-cycle transaction is in progress.
    pub fn in_frame(&self) -> bool {
        self.need != 0
    }
    pub fn push(&mut self, b: u8) -> Dec {
        if self.need == 0 {
            if b == 0 {
                return Dec::None;
            }
            let cmd = b >> 4;
            match cmd_cycles(cmd) {
                None => return Dec::Reserved(cmd),
                Some(n) => {
                    self.buf.clear();
                    self.need = n;
                }
            }
        }
        self.buf.push(b);
        if self.buf.len() < self.need {
            return Dec::None;
        }
        self.need = 0;
        let v = std::mem::take(&mut self.buf);
        let cmd = v[0] >> 4;
        let addr = || (u16::from(v[0] & 0xf) << 8) | u16::from(v[1]);
        Dec::Msg(match cmd {
            CMD_WR_UNCOMMITTED => Msg::WriteU { addr: addr(), data: v[2] },
            CMD_WR_COMMITTED => Msg::WriteC { addr: addr(), data: v[2] },
            CMD_READ => Msg::Read { addr: addr() },
            CMD_READ_CPL => Msg::ReadCpl { data: v[1] },
            _ => Msg::WriteAck,
        })
    }
}

/// Transmit queue of one side of the bus.
#[derive(Default, Clone)]
pub struct Sender {
    q: VecDeque<u8>,
}

impl Sender {
    pub fn send(&mut self, m: Msg) {
        self.q.extend(m.bytes());
    }
    pub fn busy(&self) -> bool {
        !self.q.is_empty()
    }
    pub fn reset(&mut self) {
        self.q.clear();
    }
    /// The byte for this cycle.
    pub fn next(&mut self) -> u8 {
        self.q.pop_front().unwrap_or(0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trip_back_to_back() {
        let msgs = [
            Msg::WriteU { addr: 0x402, data: 0x15 },
            Msg::WriteC { addr: 0x403, data: 0x2a },
            Msg::Read { addr: 0x3 },
            Msg::ReadCpl { data: 0x77 },
            Msg::WriteAck,
        ];
        let mut s = Sender::default();
        for m in msgs {
            s.send(m);
        }
        let mut d = Decoder::default();
        let mut got = Vec::new();
        for _ in 0..20 {
            if let Dec::Msg(m) = d.push(s.next()) {
                got.push(m);
            }
        }
        assert_eq!(got, msgs);
    }
}
