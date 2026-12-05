// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The SD Host Controller as a Carcilator module: [`SdhciSys`] = the controller model (`sdx::sdhci::Sdhci`) with its host memory, the SD bus
//! pins of its host engine, and the driver program (`sdx::sdhci::Driver`) run on a thread against the register interface. The card and the
//! rule monitor of the SD bus are the `sdx_card` / `sdx_mon` modules of the scenario `sdhci`. The rules of the register interface are checked
//! inside the model: a violation is printed by this module and fails the run.

use crate::common::{Reporter, TimeBase, bit, idx_in, idx_out, val};
use carcilator_rt::foreign::{Foreign, Init, Io};
use periph::Ps;
use periph::sd::Bus;
use sdx::fault::HFault;
use sdx::sdhci::{Driver, HcVer, RegIf, Sdhci};
use std::sync::mpsc::{Receiver, Sender, channel};

enum Req {
    Wr(u32, u8, u32),
    Rd(u32, u8),
    MemWr(u64, Vec<u8>),
    MemRd(u64, usize),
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
    fn mem_wr(&mut self, a: u64, b: &[u8]) {
        self.tx.send(Req::MemWr(a, b.to_vec())).expect("module gone");
        self.rx.recv().expect("module gone");
    }
    fn mem_rd(&mut self, a: u64, n: usize) -> Vec<u8> {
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

pub struct SdhciSys {
    hc: Sdhci,
    rep: Reporter,
    tb: TimeBase,
    rx: Receiver<Req>,
    tx: Sender<Rsp>,
    wait_until: Option<Ps>,
    finished: Option<Vec<String>>,
    reported: bool,
    printed: usize,
    wake: usize,
    cmd: usize,
    dat: usize,
    o: [usize; 8],
}

impl SdhciSys {
    fn pump(&mut self, t: Ps) {
        loop {
            if let Some(u) = self.wait_until {
                if t < u {
                    return;
                }
                self.wait_until = None;
                self.tx.send(Rsp::Ack).expect("driver gone");
            }
            if self.finished.is_some() {
                return;
            }
            match self.rx.recv() {
                Ok(Req::Wr(o, s, v)) => {
                    self.hc.reg_write(o, s, v);
                    self.tx.send(Rsp::Ack).expect("driver gone");
                }
                Ok(Req::Rd(o, s)) => {
                    let v = self.hc.reg_read(o, s);
                    self.tx.send(Rsp::Val(v)).expect("driver gone");
                }
                Ok(Req::MemWr(a, b)) => {
                    self.hc.mem.wr(a, &b);
                    self.tx.send(Rsp::Ack).expect("driver gone");
                }
                Ok(Req::MemRd(a, n)) => {
                    let b = self.hc.mem.rd(a, n);
                    self.tx.send(Rsp::Bytes(b)).expect("driver gone");
                }
                Ok(Req::Wait(ps)) => self.wait_until = Some(t + ps),
                Ok(Req::Fin(e)) => self.finished = Some(e),
                Err(_) => self.finished = Some(vec!["the driver thread died".into()]),
            }
        }
    }
}

impl Foreign for SdhciSys {
    const CLOCKED: bool = false;

    fn new(init: &Init<'_>) -> Self {
        let f = match init.plusarg("SDX_FAULT=") {
            Some(n) if n != "none" => HFault::parse(n).unwrap_or_else(|| panic!("sdx: unknown +SDX_FAULT={n} for the SD Host Controller")),
            _ => HFault::None,
        };
        let seed = crate::bus::seed(init);
        let (req_tx, req_rx) = channel::<Req>();
        let (rsp_tx, rsp_rx) = channel::<Rsp>();
        let mut regs = ThreadRegs { tx: req_tx.clone(), rx: rsp_rx };
        // +SDX_SC=sdhci4 (+SDX_HCVER=4.00|4.10|4.20, default 4.20): the Version 4 mode / ADMA3 controller and its driver program
        let v4 = init.plusarg("SDX_SC=") == Some("sdhci4");
        let ver = HcVer::parse(init.plusarg("SDX_HCVER=").unwrap_or("4.20")).unwrap_or_else(|| panic!("sdx: unknown +SDX_HCVER"));
        std::thread::spawn(move || {
            let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                let mut d = Driver::new(&mut regs, f).with_seed(seed);
                if v4 { d.run_v4(ver) } else { d.run() }
            }));
            let _ = req_tx.send(Req::Fin(r.unwrap_or_else(|_| vec!["the driver panicked".into()])));
        });
        SdhciSys {
            hc: if v4 { Sdhci::new(f).with_version(ver).with_caps(f.cap_a64(), ver >= HcVer::V410).with_seed(seed) } else { Sdhci::new(f).with_seed(seed) },
            rep: Reporter::new("SDX", init),
            tb: TimeBase::new(init),
            rx: req_rx,
            tx: rsp_tx,
            wait_until: None,
            finished: None,
            reported: false,
            printed: 0,
            wake: idx_in(init, "wake"),
            cmd: idx_in(init, "cmd"),
            dat: idx_in(init, "dat"),
            o: [
                idx_out(init, "clk"),
                idx_out(init, "cmd_o"),
                idx_out(init, "cmd_oe"),
                idx_out(init, "dat_o"),
                idx_out(init, "dat_oe"),
                idx_out(init, "jump_ps"),
                idx_out(init, "done"),
                idx_out(init, "fail"),
            ],
        }
    }

    fn reset(&mut self, io: &mut Io<'_>) {
        for (i, &o) in self.o.iter().enumerate() {
            io.set_output(o, if i == 1 || i == 3 { if i == 1 { 1 } else { 0xf } } else { 0 });
        }
    }

    fn eval(&mut self, io: &mut Io<'_>) {
        let w = bit(io, self.wake, false);
        self.tb.guard(io, "SDHCI", w);
        let t: Ps = self.tb.ps(io);
        self.pump(t);
        let d = if io.input_has_x(self.dat) { 0xf } else { (val(io, self.dat) & 0xf) as u8 };
        let (clk, drv) = self.hc.eval(t, &Bus { clk: false, cmd: bit(io, self.cmd, true), dat: d });
        self.pump(t);
        while self.printed < self.hc.v.len() {
            let v = self.hc.v[self.printed].clone();
            self.printed += 1;
            self.rep.violation(io, &v);
        }
        let errs = self.finished.clone().unwrap_or_default();
        let finished = self.finished.is_some();
        let fail = !errs.is_empty() || !self.hc.v.is_empty();
        if finished && !self.reported {
            self.reported = true;
            if errs.is_empty() {
                io.print(&format!("SDX E2E PASS [{}] t={} ps\n", self.rep.name, t));
            } else {
                io.print(&format!("SDX E2E FAIL [{}]: {} problems, first: {}\n", self.rep.name, errs.len(), errs[0]));
            }
        }
        io.set_output(self.o[0], u64::from(clk));
        io.set_output(self.o[1], u64::from(drv.cmd || !drv.cmd_oe));
        io.set_output(self.o[2], u64::from(drv.cmd_oe));
        io.set_output(self.o[3], u64::from(drv.dat));
        io.set_output(self.o[4], u64::from(drv.dat_oe));
        io.set_output(self.o[5], 0);
        io.set_output(self.o[6], u64::from(finished));
        io.set_output(self.o[7], u64::from(fail));
    }
}
