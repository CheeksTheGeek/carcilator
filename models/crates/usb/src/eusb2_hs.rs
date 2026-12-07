// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The high-speed side of the eUSB2 twin: the HS repeater forwarding a packet (first SYNC bit, consumed SYNC bits, EOP dribble), the HSx
//! transmitter (SYNC, scrambling, bit stuffing, inter-packet delay) and the isochronous IN device (DATA PID sequence). The Rust twin of
//! `rtl/usb2x_ref/eusb2_hs.sv`. One tick is half an HS UI (1.0417 ns); a symbol lasts two ticks.

/// The scrambler step of the transmitter (G(X) = X16 + X5 + X4 + X3 + 1): the output bit and the next state.
fn lfsr_step(l: u16) -> (u16, bool) {
    let out = (l >> 15) & 1 == 1;
    let mut n = l << 1;
    if out {
        n ^= 0x0039;
    }
    (n, out)
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct HsIn {
    /// 0 idle, 1 J, 2 K, 3 SE0
    pub sym: u8,
    /// 0 repeater, 1 HSx transmitter, 2 isochronous IN device
    pub mode: u8,
    pub start: bool,
    /// HSx: number of packets (1 - 3); iso: transactions per microframe
    pub count: u8,
    /// HSx: payload length of a packet (bytes)
    pub len: u8,
    pub pid: u8,
}

impl HsIn {
    pub fn to_word(&self) -> u32 {
        u32::from(self.sym) | (u32::from(self.mode) << 2) | (u32::from(self.start) << 4) | (u32::from(self.count) << 8) | (u32::from(self.len) << 16) | (u32::from(self.pid) << 24)
    }
    pub fn from_word(w: u32) -> HsIn {
        HsIn { sym: (w & 3) as u8, mode: ((w >> 2) & 3) as u8, start: w & 0x10 != 0, count: ((w >> 8) & 0xF) as u8, len: ((w >> 16) & 0xFF) as u8, pid: ((w >> 24) & 0xFF) as u8 }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct HsOut {
    pub sym: u8,
    /// a packet is on the wire
    pub valid: bool,
    /// the HSx transmitter starts a new UI
    pub ui: bool,
    /// the repeater adds dribble
    pub dribble: bool,
    /// iso: a transaction with `pid` and `size`
    pub txn: bool,
    pub pid: u8,
    pub size: u16,
    /// iso: 2 = bcdUSB 0220H, 0 = 0200H
    pub bcd: u8,
}

impl HsOut {
    pub fn to_word(&self) -> u32 {
        u32::from(self.sym) | (u32::from(self.valid) << 2) | (u32::from(self.ui) << 3) | (u32::from(self.dribble) << 4) | (u32::from(self.txn) << 5) | (u32::from(self.pid) << 6) | (u32::from(self.bcd) << 9) | (u32::from(self.size) << 16)
    }
    pub fn from_word(w: u32) -> HsOut {
        HsOut { sym: (w & 3) as u8, valid: w & 4 != 0, ui: w & 8 != 0, dribble: w & 0x10 != 0, txn: w & 0x20 != 0, pid: ((w >> 6) & 7) as u8, bcd: ((w >> 9) & 7) as u8, size: (w >> 16) as u16 }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Hf {
    Idle,
    Wait,
    Fwd,
    Drib,
}

/// Faults: repeater: 1 consumes 7 SYNC bits (EUSB-24), 2 the first forwarded bit is a partial J (EUSB-24), 3 dribble of 10 ticks
/// (EUSB-25), 4 SE0 inside the dribble (EUSB-25); HSx: 1 the next packet follows after 31 bit times (EUSB-29), 2 the third byte is not
/// scrambled (EUSB-28), 3 SYNC of 23 K (EUSB-27), 4 no stuffed 0 (EUSB-28); isochronous: 1 seven transactions (EUSB-26), 2 the sequence
/// 2 1 0 2 for four (EUSB-26), 3 a non-last packet of 1000 bytes (EUSB-26), 4 bcdUSB 0200H (EUSB-26).
#[derive(Clone, Debug)]
pub struct HsDev {
    pub fault: u8,
    st: Hf,
    j: u32,
    cnt: u32,
    tx: bool,
    pkt: u32,
    npk: u32,
    ui: u32,
    syms: Vec<u8>,
    gap: u32,
    phase: bool,
    iso_i: u32,
    iso_n: u32,
    iso_on: bool,
}

impl HsDev {
    pub fn new(fault: u8) -> HsDev {
        HsDev { fault, st: Hf::Idle, j: 0, cnt: 0, tx: false, pkt: 0, npk: 0, ui: 0, syms: Vec::new(), gap: 0, phase: false, iso_i: 0, iso_n: 0, iso_on: false }
    }

    /// The HSx symbols (1 J, 2 K) of a packet of the twin: SYNC, PID, scrambled and stuffed payload (the byte `i` is `(7 i + 3) mod 256`).
    pub fn hsx_symbols(&self, pid: u8, len: u8) -> Vec<u8> {
        let f = self.fault;
        let mut syms: Vec<u8> = vec![2; if f == 3 { 23 } else { 24 }];
        if f == 3 {
            syms.push(1);
        }
        for _ in 0..7 {
            syms.push(2);
            syms.push(1);
        }
        syms.push(2);
        syms.push(2);
        let mut logical: Vec<bool> = (0..8).map(|i| (pid >> i) & 1 == 1).collect();
        let mut l: u16 = 0xFFFF;
        for n in 0..u32::from(len) {
            let p = ((n * 7 + 3) & 0xFF) as u8;
            let mut o = 0u8;
            for i in 0..8 {
                let (nl, out) = lfsr_step(l);
                if !(f == 2 && n == 2) {
                    l = nl;
                }
                o |= (((p >> i) & 1) ^ u8::from(out)) << i;
            }
            for i in 0..8 {
                logical.push((o >> i) & 1 == 1);
            }
        }
        let mut ones = 1;
        let mut cur = 2u8;
        for b in logical {
            if !b {
                cur = if cur == 2 { 1 } else { 2 };
            }
            syms.push(cur);
            if b {
                ones += 1;
                if ones == 6 {
                    if f != 4 {
                        cur = if cur == 2 { 1 } else { 2 };
                        syms.push(cur);
                    }
                    ones = 0;
                }
            } else {
                ones = 0;
            }
        }
        syms
    }

    pub fn tick(&mut self, i: &HsIn) -> HsOut {
        let f = self.fault;
        let mut o = HsOut::default();
        match i.mode {
            0 => {
                // repeater: the first forwarded bit starts at input tick s of the packet
                let s = match f {
                    1 => 13,
                    2 => 7,
                    _ => 5,
                };
                match self.st {
                    Hf::Idle => {
                        if i.sym != 0 && i.sym != 3 {
                            self.st = Hf::Wait;
                            self.j = 0;
                        }
                    }
                    Hf::Wait | Hf::Fwd => {
                        self.j += 1;
                        if self.j >= s {
                            self.st = Hf::Fwd;
                            o.sym = i.sym;
                            o.valid = true;
                            if i.sym == 3 {
                                self.st = Hf::Drib;
                                self.cnt = 0;
                                o.sym = 0;
                            }
                        }
                    }
                    Hf::Drib => {}
                }
                if self.st == Hf::Drib {
                    let d = if f == 3 { 10 } else { 4 };
                    o.valid = true;
                    o.dribble = self.cnt < d;
                    if self.cnt < d {
                        o.sym = if f == 4 && self.cnt < 2 {
                            3
                        } else if (self.cnt / 2).is_multiple_of(2) {
                            1
                        } else {
                            2
                        };
                    } else {
                        o.sym = 3;
                        if i.sym != 3 {
                            self.st = Hf::Idle;
                            o.sym = 0;
                            o.valid = false;
                        }
                    }
                    self.cnt += 1;
                }
            }
            1 => {
                if i.start && !self.tx {
                    self.tx = true;
                    self.pkt = 0;
                    self.npk = u32::from(i.count.max(1));
                    self.syms = self.hsx_symbols(i.pid, i.len);
                    self.ui = 0;
                    self.phase = false;
                    self.gap = 0;
                }
                if self.tx {
                    let n = self.syms.len() as u32;
                    if self.ui < n {
                        o.valid = true;
                        o.sym = self.syms[self.ui as usize];
                        o.ui = !self.phase;
                        if self.phase {
                            self.ui += 1;
                        }
                        self.phase = !self.phase;
                    } else {
                        // the inter-packet delay in bit times, two ticks each
                        let ipg = if f == 1 { 31 } else { 32 };
                        self.gap += 1;
                        if self.gap >= 2 * ipg {
                            self.pkt += 1;
                            self.gap = 0;
                            self.ui = 0;
                            self.phase = false;
                            if self.pkt >= self.npk {
                                self.tx = false;
                            }
                        }
                    }
                }
            }
            _ => {
                if i.start && !self.iso_on {
                    self.iso_on = true;
                    self.iso_i = 0;
                    self.iso_n = if f == 1 { 7 } else { u32::from(i.count) };
                }
                o.bcd = if f == 4 { 0 } else { 2 };
                if self.iso_on {
                    let n = self.iso_n;
                    let k = self.iso_i;
                    let pid = if f == 2 && n == 4 && k == 3 {
                        2
                    } else if n <= 3 {
                        n - 1 - k
                    } else if k < 3 {
                        2 - k
                    } else {
                        (n - 1 - k) % 3
                    };
                    o.txn = true;
                    o.pid = pid as u8;
                    o.size = if k + 1 == n {
                        100
                    } else if f == 3 {
                        1000
                    } else {
                        1024
                    };
                    self.iso_i += 1;
                    if self.iso_i >= n {
                        self.iso_on = false;
                    }
                }
            }
        }
        o
    }
}
