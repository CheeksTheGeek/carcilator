// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Rust twin of `xdma_user_bridge` (rtl/xdma_ref): the AXI Bridge reference user logic. A command block written through the BAR window
//! with AXI address bit 28 set drives an AXI4 master on `s_axib_*` and an AXI4-Lite master on `s_axil_*`; the result words go back into
//! the BAR memory. Register map and CMD bits as in `rtl/xdma_ref/xdma_user.sv`.

use std::collections::VecDeque;
use xdma_carc::io::*;

pub fn pat(seed: u32, i: u32) -> u8 {
    (seed.wrapping_add(i).wrapping_mul(0x9E37_79B1) >> 24) as u8
}

/// Bursts of one transfer: at most 256 beats, never across 4 KB.
pub fn plan(addr: u64, len: u64, beat: u64) -> Vec<(u64, u64)> {
    let mut v = Vec::new();
    let mut pos = 0;
    while pos < len {
        let a = addr + pos;
        let n = (len - pos).min(4096 - a % 4096).min(256 * beat - a % beat);
        v.push((a, n));
        pos += n;
    }
    v
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Slot {
    Mis,
    Resp,
    R130,
    R20c,
    R138,
    I0,
    I1,
    I2,
    R138b,
}

#[derive(Clone, Debug)]
enum Op {
    LiteW(u32, u32),
    LiteR(u32, Slot),
    Wr,
    Rd,
    Sample(Slot),
    Wait(u32),
}

#[derive(Default)]
struct Burst {
    a: u64,
    n: u64,
    pos: u64,
    nbeats: u64,
    k: u64,
    aw_done: bool,
}

#[derive(Default)]
pub struct BrUser {
    /// CMD, PCIE_LO, PCIE_HI, LEN, SEED, AXI_ADDR (the command block's registers 0x00..0x14) and the interrupt level (0x18).
    pub regs: [u32; 6],
    pub irq: bool,
    ops: VecDeque<Op>,
    cur: Option<Op>,
    // progress of the current op
    lite_aw: bool,
    lite_w: bool,
    lite_ar: bool,
    bursts: VecDeque<Burst>,
    b_wait: bool,
    wait: u32,
    mis: u32,
    resp: u32,
    st: [u32; 9],
    done_pending: bool,
    pub go: Option<u32>,
}

impl BrUser {
    pub fn tap(&mut self, addr: u64, v: u32) {
        if addr >> 28 & 1 == 0 {
            return;
        }
        match (addr & 0xff) >> 2 {
            0 => {
                self.regs[0] = v;
                self.go = Some(v);
            }
            n @ 1..=5 => self.regs[n as usize] = v,
            6 => self.irq = v & 1 != 0,
            _ => {}
        }
    }

    fn start(&mut self, cmd: u32) {
        self.mis = 0;
        self.resp = 0;
        self.st = [0; 9];
        let mut ops = VecDeque::new();
        let (lo, hi) = (self.regs[1], self.regs[2]);
        if cmd & 2 != 0 {
            ops.push_back(Op::LiteW(0x208, hi));
            ops.push_back(Op::LiteW(0x20c, lo & 0xffff_0000));
            ops.push_back(Op::LiteR(0x20c, Slot::R20c));
            ops.push_back(Op::LiteR(0x130, Slot::R130));
        }
        if cmd & 4 != 0 {
            ops.push_back(Op::Wr);
        }
        if cmd & 8 != 0 {
            ops.push_back(Op::Rd);
        }
        if cmd & 0x40 != 0 {
            ops.push_back(Op::LiteR(0x138, Slot::R138));
            ops.push_back(Op::Sample(Slot::I0));
            ops.push_back(Op::LiteW(0x13c, 0x0200_0000));
            ops.push_back(Op::Wait(8));
            ops.push_back(Op::Sample(Slot::I1));
            ops.push_back(Op::LiteW(0x138, 0x0200_0000));
            ops.push_back(Op::Wait(8));
            ops.push_back(Op::Sample(Slot::I2));
            ops.push_back(Op::LiteR(0x138, Slot::R138b));
        }
        self.ops = ops;
        self.done_pending = true;
    }

    fn slot(&mut self, s: Slot, v: u32) {
        let i = match s {
            Slot::Mis => 0,
            Slot::Resp => 1,
            Slot::R130 => 2,
            Slot::R20c => 3,
            Slot::R138 => 4,
            Slot::I0 => 5,
            Slot::I1 => 6,
            Slot::I2 => 7,
            Slot::R138b => 8,
        };
        self.st[i] = v;
    }

    /// One cycle: `o` is what the bridge drives now; sets the AXI master and AXI4-Lite master fields of `u`.
    pub fn step(&mut self, o: &UserOut, u: &mut UserIn, mem: &mut [u8], beat: usize) {
        let b64 = beat as u64;
        if let Some(cmd) = self.go.take()
            && self.cur.is_none() && self.ops.is_empty() && !self.done_pending {
                self.start(cmd);
            }
        if self.cur.is_none() {
            self.cur = self.ops.pop_front();
            if let Some(op) = &self.cur {
                self.lite_aw = false;
                self.lite_w = false;
                self.lite_ar = false;
                self.b_wait = false;
                if matches!(op, Op::Wr | Op::Rd) {
                    let (axi, len) = (u64::from(self.regs[5]), u64::from(self.regs[3]));
                    let mut pos = 0;
                    self.bursts = plan(axi, len, b64)
                        .into_iter()
                        .map(|(a, n)| {
                            let p = pos;
                            pos += n;
                            Burst { a, n, pos: p, nbeats: ((a % b64 + n).div_ceil(b64)), k: 0, aw_done: false }
                        })
                        .collect();
                }
                if let Op::Wait(n) = op {
                    self.wait = *n;
                }
            } else if self.done_pending {
                // all ops done: the status words into the BAR memory, the done word last
                self.done_pending = false;
                let s = self.st;
                let words = [(0x804u64, self.mis), (0x808, self.resp), (0x80c, s[2]), (0x810, s[3]), (0x814, s[4]), (0x818, s[5]), (0x81c, s[6]), (0x820, s[7]), (0x824, s[8]), (0x800, 0x600d_0001)];
                for (a, v) in words {
                    mem[a as usize..a as usize + 4].copy_from_slice(&v.to_le_bytes());
                }
                if self.regs[0] & 0x10 != 0 {
                    self.irq = true;
                }
            }
        }
        let Some(op) = self.cur.clone() else { return };
        match op {
            Op::LiteW(a, d) => {
                let l = &o.lite_s;
                u.lite_s.aw_valid = !self.lite_aw;
                u.lite_s.aw_addr = a;
                u.lite_s.w_valid = !self.lite_w;
                u.lite_s.w_data = d;
                u.lite_s.w_strb = 0xf;
                u.lite_s.b_ready = true;
                if !self.lite_aw && l.aw_ready {
                    self.lite_aw = true;
                }
                if !self.lite_w && l.w_ready {
                    self.lite_w = true;
                }
                if l.b_valid && self.lite_aw && self.lite_w {
                    self.cur = None;
                }
            }
            Op::LiteR(a, slot) => {
                let l = &o.lite_s;
                u.lite_s.ar_valid = !self.lite_ar;
                u.lite_s.ar_addr = a;
                u.lite_s.r_ready = true;
                if !self.lite_ar && l.ar_ready {
                    self.lite_ar = true;
                }
                if l.r_valid && self.lite_ar {
                    self.slot(slot, l.r_data);
                    self.cur = None;
                }
            }
            Op::Sample(slot) => {
                self.slot(slot, u32::from(o.interrupt_out));
                self.cur = None;
            }
            Op::Wait(_) => {
                if self.wait == 0 {
                    self.cur = None;
                } else {
                    self.wait -= 1;
                }
            }
            Op::Wr => {
                let seed = self.regs[4];
                let Some(b) = self.bursts.front_mut() else {
                    self.cur = None;
                    return;
                };
                let s = &o.axi_s;
                if !b.aw_done {
                    u.axi_s.aw_valid = true;
                    u.axi_s.aw_id = 1;
                    u.axi_s.aw_addr = b.a;
                    u.axi_s.aw_len = (b.nbeats - 1) as u8;
                    u.axi_s.aw_size = beat.trailing_zeros() as u8;
                    u.axi_s.aw_burst = 1;
                    if s.aw_ready {
                        b.aw_done = true;
                    }
                } else if b.k < b.nbeats {
                    let ob = b.a % b64;
                    let mut data = vec![0u8; beat];
                    let mut strb = 0u64;
                    for (j, d) in data.iter_mut().enumerate() {
                        let idx = (b.k * b64) as i64 + j as i64 - ob as i64;
                        if idx >= 0 && (idx as u64) < b.n {
                            *d = pat(seed, (b.pos + idx as u64) as u32);
                            strb |= 1 << j;
                        }
                    }
                    u.axi_s.w_valid = true;
                    u.axi_s.w_data = data;
                    u.axi_s.w_strb = strb;
                    u.axi_s.w_last = b.k + 1 == b.nbeats;
                    if s.w_ready {
                        b.k += 1;
                    }
                } else {
                    u.axi_s.b_ready = true;
                    if s.b_valid {
                        if u32::from(s.b_resp) > (self.resp & 3) {
                            self.resp = self.resp & !3 | u32::from(s.b_resp);
                        }
                        self.bursts.pop_front();
                    }
                }
            }
            Op::Rd => {
                let seed = self.regs[4];
                let fixed = self.regs[0] & 0x20 != 0;
                let Some(b) = self.bursts.front_mut() else {
                    self.cur = None;
                    return;
                };
                let s = &o.axi_s;
                u.axi_s.r_ready = true;
                if !b.aw_done {
                    u.axi_s.ar_valid = true;
                    u.axi_s.ar_id = 2;
                    u.axi_s.ar_addr = b.a;
                    u.axi_s.ar_len = (b.nbeats - 1) as u8;
                    u.axi_s.ar_size = beat.trailing_zeros() as u8;
                    u.axi_s.ar_burst = if fixed { 0 } else { 1 };
                    if s.ar_ready {
                        b.aw_done = true;
                    }
                }
                if s.r_valid {
                    let ob = b.a % b64;
                    let rr = u32::from(s.r_resp);
                    if rr > (self.resp >> 2 & 3) {
                        self.resp = self.resp & !0xc | rr << 2;
                    }
                    for j in 0..beat {
                        let idx = (b.k * b64) as i64 + j as i64 - ob as i64;
                        if idx >= 0 && (idx as u64) < b.n && s.r_data[j] != pat(seed, (b.pos + idx as u64) as u32) {
                            self.mis += 1;
                        }
                    }
                    b.k += 1;
                    if s.r_last {
                        self.bursts.pop_front();
                    }
                }
            }
        }
    }
}
