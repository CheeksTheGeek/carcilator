// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The register bridge of an RTL SD Host Controller with a BRAM style register port (nbdd0121/sdhci `sd_host_intf`): [`NbddBridge`] runs the
//! driver program of `sdx::sdhci::Driver` (the same program the behavioural model runs) on a thread and turns every `RegIf` access into a
//! cycle of the RTL's register port.
//!
//! Port protocol of the RTL (sd_host_intf.sv, "BRAM port, 256 Bytes in size"): `en`, `we[3:0]` (byte enables, 0 = read), `addr` (the low two bits are
//! ignored), `wrdata`; the registers capture the access at the rising edge of `clk` and `rddata` is valid after that edge (registered read). The bridge
//! changes its outputs at the FALLING edge of `clk` (so the RTL samples stable values at the next rising edge, no delta race) and samples `rddata` at the
//! following falling edge. One access = one clock cycle of `en`.
//!
//! The driver's host memory (`mem_wr` / `mem_rd`, used only by DMA programs) is a scratch array: the RTL has no DMA.

use crate::common::{Reporter, TimeBase, bit, idx_in, idx_out, param, val};
use carcilator_rt::foreign::{Foreign, Init, Io};
use periph::Ps;
use sdx::sdhci::{Driver, RegIf};
use sdx::seed::Rng;
use std::sync::mpsc::{Receiver, Sender, channel};

enum Req {
    Wr(u32, u8, u32),
    Rd(u32, u8),
    MemWr(u32, Vec<u8>),
    MemRd(u32, usize),
    Wait(Ps),
    Fin(Vec<String>),
}

enum Rsp {
    Ack,
    Val(u32),
    Bytes(Vec<u8>),
}

struct ThreadRegs {
    tx: Sender<Req>,
    rx: Receiver<Rsp>,
}

impl RegIf for ThreadRegs {
    fn wr(&mut self, off: u32, size: u8, v: u32) {
        self.tx.send(Req::Wr(off, size, v)).expect("module gone");
        self.rx.recv().expect("module gone");
    }
    fn rd(&mut self, off: u32, size: u8) -> u32 {
        self.tx.send(Req::Rd(off, size)).expect("module gone");
        match self.rx.recv().expect("module gone") {
            Rsp::Val(v) => v,
            _ => panic!("unexpected response"),
        }
    }
    fn mem_wr(&mut self, a: u32, b: &[u8]) {
        self.tx.send(Req::MemWr(a, b.to_vec())).expect("module gone");
        self.rx.recv().expect("module gone");
    }
    fn mem_rd(&mut self, a: u32, n: usize) -> Vec<u8> {
        self.tx.send(Req::MemRd(a, n)).expect("module gone");
        match self.rx.recv().expect("module gone") {
            Rsp::Bytes(b) => b,
            _ => panic!("unexpected response"),
        }
    }
    fn wait(&mut self, ps: Ps) {
        self.tx.send(Req::Wait(ps)).expect("module gone");
        self.rx.recv().expect("module gone");
    }
}

/// The access on the port: (read?, byte offset, size, shift of the register inside the word).
struct Access {
    read: bool,
    off: u32,
    size: u8,
}

pub struct NbddBridge {
    rep: Reporter,
    tb: TimeBase,
    rx: Receiver<Req>,
    tx: Sender<Rsp>,
    start_ps: Ps,
    wait_until: Option<Ps>,
    /// An access is on the port since the last falling edge.
    cur: Option<Access>,
    /// Idle falling edges to insert before the next access (seeded).
    idle: u64,
    rng: Option<Rng>,
    mem: Vec<u8>,
    finished: Option<Vec<String>>,
    reported: bool,
    prev_clk: Option<bool>,
    clk: usize,
    rddata: usize,
    o: [usize; 6],
    out: [u64; 6],
    accesses: u64,
    log: bool,
    /// +NBDD_GAP=<n>: n idle clock cycles after every register access (a fixed pacing for experiments).
    gap: u64,
}

impl Foreign for NbddBridge {
    const CLOCKED: bool = false;

    fn new(init: &Init<'_>) -> Self {
        let seed = crate::bus::seed(init);
        // +NBDD_ONLY=drv|br: seed only the driver pacing or only the bridge's idle cycles (experiments)
        let only = init.plusarg("NBDD_ONLY=").map(str::to_string).unwrap_or_default();
        let (dseed, bseed) = (if only == "br" { 0 } else { seed }, if only == "drv" { 0 } else { seed });
        let (req_tx, req_rx) = channel::<Req>();
        let (rsp_tx, rsp_rx) = channel::<Rsp>();
        let mut regs = ThreadRegs { tx: req_tx.clone(), rx: rsp_rx };
        let program = init.plusarg("NBDD_PROGRAM=").map(str::to_string).unwrap_or_else(|| "pio".into());
        // +NBDD_FAST_ID: identify the card at the transfer rate (a debugging shortcut: the gate uses the 400 kHz identification clock)
        let id_n = if init.test_plusarg("NBDD_FAST_ID") { 1 } else { 32 };
        // +NBDD_WR_PAUSE_US=<n>: the driver waits n us between Buffer Write Ready and the first word of each PIO write block (docs/ref/oss-sdhci-nbdd.md)
        let wr_pause: u64 = init.plusarg("NBDD_WR_PAUSE_US=").and_then(|v| v.parse().ok()).unwrap_or(0);
        std::thread::spawn(move || {
            let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                let mut d = Driver::new(&mut regs, sdx::fault::HFault::None).with_seed(dseed).with_id_clock(id_n).with_write_pause(wr_pause);
                match program.as_str() {
                    "pio" => d.run_pio(),
                    "pio1" => d.run_pio_single(),
                    p => vec![format!("unknown +NBDD_PROGRAM={p}")],
                }
            }));
            let _ = req_tx.send(Req::Fin(r.unwrap_or_else(|_| vec!["the driver panicked".into()])));
        });
        NbddBridge {
            rep: Reporter::new("SDX", init),
            tb: TimeBase::new(init),
            rx: req_rx,
            tx: rsp_tx,
            start_ps: param(init, "START_PS", 5_000_000).max(0) as Ps,
            wait_until: None,
            cur: None,
            idle: 0,
            rng: (bseed != 0).then(|| Rng::new(bseed ^ 0xbd)),
            mem: vec![0; 1 << 16],
            finished: None,
            reported: false,
            prev_clk: None,
            clk: idx_in(init, "clk"),
            rddata: idx_in(init, "rddata"),
            o: [idx_out(init, "en"), idx_out(init, "we"), idx_out(init, "addr"), idx_out(init, "wrdata"), idx_out(init, "done"), idx_out(init, "fail")],
            out: [0; 6],
            accesses: 0,
            log: init.test_plusarg("NBDD_LOG"),
            gap: init.plusarg("NBDD_GAP=").and_then(|v| v.parse().ok()).unwrap_or(0),
        }
    }

    fn reset(&mut self, io: &mut Io<'_>) {
        for &o in &self.o {
            io.set_output(o, 0);
        }
    }

    fn eval(&mut self, io: &mut Io<'_>) {
        self.step(io);
        // every output is driven on every evaluation (an output left unset reads X in the testbench)
        for i in 0..6 {
            io.set_output(self.o[i], self.out[i]);
        }
    }
}

impl NbddBridge {
    fn step(&mut self, io: &mut Io<'_>) {
        let clk = bit(io, self.clk, false);
        let falling = self.prev_clk == Some(true) && !clk;
        self.prev_clk = Some(clk);
        if !falling {
            return;
        }
        let t: Ps = self.tb.ps(io);
        if self.log && t > 5_000_000 && t < 5_200_000 {
            io.print(&format!("NBDD edge t={t} cur={} rddata={:#x} x={}\n", self.cur.is_some(), val(io, self.rddata), io.input_has_x(self.rddata)));
        }
        // the access that was on the port during the last cycle is complete: sample the read data, release the port
        if let Some(a) = self.cur.take() {
            self.accesses += 1;
            self.out[0] = 0;
            self.out[1] = 0;
            if a.read {
                let w = if io.input_has_x(self.rddata) { 0xdead_beef } else { val(io, self.rddata) as u32 };
                let sh = (a.off & 3) * 8;
                let v = match a.size {
                    1 => (w >> sh) & 0xff,
                    2 => (w >> sh) & 0xffff,
                    _ => w,
                };
                if self.log && self.accesses < 4000 {
                    io.print(&format!("NBDD log t={t} rd {:#x}/{} = {v:#x}\n", a.off, a.size));
                }
                self.tx.send(Rsp::Val(v)).expect("driver gone");
            } else {
                self.tx.send(Rsp::Ack).expect("driver gone");
            }
            if let Some(g) = self.rng.as_mut() {
                self.idle = g.below(4);
            }
            self.idle = self.idle.max(self.gap);
        }
        if self.idle > 0 {
            self.idle -= 1;
            return;
        }
        // serve the driver until it starts an access, waits, or finishes
        loop {
            if let Some(u) = self.wait_until {
                if t < u {
                    return;
                }
                self.wait_until = None;
                self.tx.send(Rsp::Ack).expect("driver gone");
            }
            if self.finished.is_some() || t < self.start_ps {
                break;
            }
            match self.rx.recv() {
                Ok(Req::Wr(off, size, v)) => {
                    if self.log && self.accesses < 4000 {
                        io.print(&format!("NBDD log t={t} wr {off:#x}/{size} = {v:#x}\n"));
                    }
                    let we = ((1u32 << size) - 1) << (off & 3);
                    let m = if size >= 4 { u32::MAX } else { (1u32 << (8 * u32::from(size))) - 1 };
                    self.out[0] = 1;
                    self.out[1] = u64::from(we & 0xf);
                    self.out[2] = u64::from(off & 0xfc);
                    self.out[3] = u64::from((v & m) << ((off & 3) * 8));
                    self.cur = Some(Access { read: false, off, size });
                    return;
                }
                Ok(Req::Rd(off, size)) => {
                    self.out[0] = 1;
                    self.out[1] = 0;
                    self.out[2] = u64::from(off & 0xfc);
                    self.out[3] = 0;
                    self.cur = Some(Access { read: true, off, size });
                    return;
                }
                Ok(Req::MemWr(a, b)) => {
                    for (i, x) in b.iter().enumerate() {
                        if let Some(m) = self.mem.get_mut(a as usize + i) {
                            *m = *x;
                        }
                    }
                    self.tx.send(Rsp::Ack).expect("driver gone");
                }
                Ok(Req::MemRd(a, n)) => {
                    let b = (0..n).map(|i| self.mem.get(a as usize + i).copied().unwrap_or(0)).collect();
                    self.tx.send(Rsp::Bytes(b)).expect("driver gone");
                }
                Ok(Req::Wait(ps)) => self.wait_until = Some(t + ps),
                Ok(Req::Fin(e)) => self.finished = Some(e),
                Err(_) => self.finished = Some(vec!["the driver thread died".into()]),
            }
        }
        if let Some(errs) = self.finished.clone() {
            if !self.reported {
                self.reported = true;
                if errs.is_empty() {
                    io.print(&format!("NBDD: PASS [{}] t={} ps, {} register accesses\n", self.rep.name, t, self.accesses));
                } else {
                    io.print(&format!("NBDD: FAIL [{}] {} problems, first: {}\n", self.rep.name, errs.len(), errs[0]));
                    for e in errs.iter().take(8) {
                        io.print(&format!("NBDD: problem: {e}\n"));
                    }
                }
            }
            self.out[4] = 1;
            self.out[5] = u64::from(!errs.is_empty());
        }
    }
}
