// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Hand-made pin sequences for the port monitor: a tiny AXI4 / AXI4-Lite master that talks to `Monitor::step` directly, with no shell behind it.
#![allow(dead_code)]
use ddr4_mig::axi::{AxiIn, AxiOut};
use versal_ddr4::chk::{Monitor, Snap};
use versal_ddr4::core::{LiteIn, LiteOut};

pub const SETTLE: u64 = 20;

pub struct T {
    pub m: Monitor,
}

pub fn data(seed: u8) -> [u8; 64] {
    let mut d = [0u8; 64];
    for (i, b) in d.iter_mut().enumerate() {
        *b = seed.wrapping_mul(31).wrapping_add((i as u8).wrapping_mul(7).wrapping_add(1));
    }
    d
}

pub fn flipped(d: &[u8; 64], fd: u64) -> [u8; 64] {
    let mut r = *d;
    let v = u64::from_le_bytes(r[..8].try_into().unwrap()) ^ fd;
    r[..8].copy_from_slice(&v.to_le_bytes());
    r
}

pub fn flipped_beat1(d: &[u8; 64], fd: u64) -> [u8; 64] {
    let mut r = *d;
    let v = u64::from_le_bytes(r[8..16].try_into().unwrap()) ^ fd;
    r[8..16].copy_from_slice(&v.to_le_bytes());
    r
}

pub fn chk_of(d: &[u8; 64], fe: u8) -> u32 {
    u32::from(ddr4_mig::ecc::encode(u64::from_le_bytes(d[..8].try_into().unwrap())) ^ fe)
}

pub fn lo(d: &[u8; 64]) -> u32 {
    u32::from_le_bytes(d[..4].try_into().unwrap())
}

pub fn hi(d: &[u8; 64]) -> u32 {
    u32::from_le_bytes(d[4..8].try_into().unwrap())
}

impl T {
    pub fn new() -> T {
        T { m: Monitor::new(true, true, SETTLE) }
    }
    pub fn with(onoff_reset: bool, ecc_test: bool) -> T {
        T { m: Monitor::new(onoff_reset, ecc_test, SETTLE) }
    }
    pub fn snap(&mut self, axi: AxiIn, axo: AxiOut, lite: LiteIn, lout: LiteOut, irq: bool) {
        self.m.step(&Snap { axi, axo, lite, lout, irq });
    }
    pub fn idle(&mut self, n: u64) {
        for _ in 0..n {
            self.snap(AxiIn::default(), AxiOut::default(), LiteIn::default(), LiteOut::default(), false);
        }
    }
    pub fn settle(&mut self) {
        self.idle(SETTLE + 2);
    }
    /// AXI4-Lite write, both channels in one cycle, response taken at once.
    pub fn lw(&mut self, off: u32, v: u32) {
        let i = LiteIn { awvalid: true, awaddr: off, wvalid: true, wdata: v, ..LiteIn::default() };
        self.snap(AxiIn::default(), AxiOut::default(), i, LiteOut { awready: true, wready: true, ..LiteOut::default() }, false);
        self.snap(AxiIn::default(), AxiOut::default(), LiteIn { bready: true, ..LiteIn::default() }, LiteOut { bvalid: true, ..LiteOut::default() }, false);
    }
    /// AXI4-Lite read returning `v` with the interrupt output `irq`.
    pub fn lr(&mut self, off: u32, v: u32, irq: bool) {
        self.snap(AxiIn::default(), AxiOut::default(), LiteIn { arvalid: true, araddr: off, ..LiteIn::default() }, LiteOut { arready: true, ..LiteOut::default() }, false);
        self.snap(AxiIn::default(), AxiOut::default(), LiteIn { rready: true, ..LiteIn::default() }, LiteOut { rvalid: true, rdata: v, ..LiteOut::default() }, irq);
    }
    /// A 64-byte INCR write of `d` with strobes `strb` to `addr` (one beat), response taken.
    pub fn wr(&mut self, addr: u64, d: &[u8; 64], strb: u64) {
        self.wr_beats(addr, 6, 1, &[*d], strb);
    }
    pub fn wr_burst(&mut self, addr: u64, size: u8, d: &[u8; 64], strb: u64) {
        self.wr_beats(addr, size, 1, &[*d], strb);
    }
    pub fn wr_beats(&mut self, addr: u64, size: u8, burst: u8, beats: &[[u8; 64]], strb: u64) {
        let len = beats.len() as u8 - 1;
        let aw = AxiIn { awvalid: true, awaddr: addr, awlen: len, awsize: size, awburst: burst, ..AxiIn::default() };
        self.snap(aw, AxiOut { awready: true, ..AxiOut::default() }, LiteIn::default(), LiteOut::default(), false);
        for (k, d) in beats.iter().enumerate() {
            let w = AxiIn { wvalid: true, wdata: *d, wstrb: strb, wlast: k == len as usize, ..AxiIn::default() };
            self.snap(w, AxiOut { wready: true, ..AxiOut::default() }, LiteIn::default(), LiteOut::default(), false);
        }
        self.snap(AxiIn { bready: true, ..AxiIn::default() }, AxiOut { bvalid: true, ..AxiOut::default() }, LiteIn::default(), LiteOut::default(), false);
    }
    /// One read beat of `size` at `addr` returning `d` with `resp`.
    pub fn rd(&mut self, addr: u64, size: u8, burst: u8, d: &[u8; 64], resp: u8) {
        self.rd_beats(addr, size, burst, &[(*d, resp)]);
    }
    pub fn rd_beats(&mut self, addr: u64, size: u8, burst: u8, outs: &[([u8; 64], u8)]) {
        let ar = AxiIn { arvalid: true, araddr: addr, arlen: outs.len() as u8 - 1, arsize: size, arburst: burst, ..AxiIn::default() };
        self.snap(ar, AxiOut { arready: true, ..AxiOut::default() }, LiteIn::default(), LiteOut::default(), false);
        for (d, resp) in outs {
            self.snap(AxiIn { rready: true, ..AxiIn::default() }, AxiOut { rvalid: true, rdata: *d, rresp: *resp, rlast: true, ..AxiOut::default() }, LiteIn::default(), LiteOut::default(), false);
        }
    }
    /// FI_D[63:0] = `fd`, FI_ECC = `fe` (the three control writes), then a full write of `d` to `addr`.
    pub fn inject(&mut self, addr: u64, fd: u64, fe: u32, d: &[u8; 64]) {
        self.lw(0x300, fd as u32);
        self.lw(0x304, (fd >> 32) as u32);
        self.lw(0x380, fe);
        self.wr(addr, d, u64::MAX);
    }
    /// Address and data handshakes of a one-beat write, no write response taken (the B channel stays pending).
    pub fn wr_no_b(&mut self, addr: u64, d: &[u8; 64], strb: u64) {
        let aw = AxiIn { awvalid: true, awaddr: addr, awlen: 0, awsize: 6, awburst: 1, ..AxiIn::default() };
        self.snap(aw, AxiOut { awready: true, ..AxiOut::default() }, LiteIn::default(), LiteOut::default(), false);
        let w = AxiIn { wvalid: true, wdata: *d, wstrb: strb, wlast: true, ..AxiIn::default() };
        self.snap(w, AxiOut { wready: true, ..AxiOut::default() }, LiteIn::default(), LiteOut::default(), false);
    }
    /// A write data beat with no address handshake before it.
    pub fn w_only(&mut self, d: &[u8; 64]) {
        let w = AxiIn { wvalid: true, wdata: *d, wstrb: u64::MAX, wlast: true, ..AxiIn::default() };
        self.snap(w, AxiOut { wready: true, ..AxiOut::default() }, LiteIn::default(), LiteOut::default(), false);
    }
    /// The write response handshake.
    pub fn b_ok(&mut self) {
        self.snap(AxiIn { bready: true, ..AxiIn::default() }, AxiOut { bvalid: true, ..AxiOut::default() }, LiteIn::default(), LiteOut::default(), false);
    }
    pub fn ids(&self) -> Vec<&'static str> {
        self.m.ids()
    }
}
