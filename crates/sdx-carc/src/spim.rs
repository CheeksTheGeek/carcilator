// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! SDIO in SPI mode on the pins: [`SpiHostM`] (the host program `sdx::sdio_spi::SpiProg` on a thread, its bytes clocked out by `sdx::spi_bit::SpiHostEng`),
//! [`SpiCardM`] (the SDIO card of the SPI mode behind SCLK / MOSI / MISO / CS and the interrupt pin) and [`SpiMonM`] (the bus decoder and the rule checker
//! `SDX-I1 .. SDX-I10`). Every module is combinational and evaluated on the testbench's `wake` clock (1 ns granularity, WAKE_PS = 2000).
//! Selection: `+SDX_FAULT=<name of an sdx::fault::IFault>`, `+SDX_SEED=<n>` (host idle bit times between bytes, NCR of the card).

use crate::common::{Reporter, TimeBase, bit, idx_in, idx_out};
use carcilator_rt::foreign::{Foreign, Init, Io};
use periph::Ps;
use sdx::fault::IFault;
use sdx::sdio_spi::{SpiLink, SpiProg, SpiSdioCard};
use sdx::seed::Rng;
use sdx::spi_bit::{SpiCardEng, SpiHostEng, SpiMonEng};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};

static LIVE_MON: AtomicU64 = AtomicU64::new(0);
static TOTAL_VIOLATIONS: AtomicU64 = AtomicU64::new(0);

fn fault(init: &Init<'_>) -> IFault {
    match init.plusarg("SDX_FAULT=") {
        None | Some("") | Some("none") => IFault::None,
        Some(f) => IFault::parse(f).unwrap_or_else(|| panic!("sdx: unknown +SDX_FAULT={f} for the SDIO SPI scenario")),
    }
}

/// The card's NCR in bytes: 1 unseeded (as the bench), 0 ..= 8 from the seed (SD-PM Table 5-5 / `sdx::sdio_spi::NCR_MAX`).
fn ncr(seed: u64) -> u32 {
    if seed == 0 { 1 } else { Rng::new(seed ^ 0xc4).below(9) as u32 }
}

enum Req {
    Xfer(bool, u8),
    Fin(Vec<String>),
}

struct ThreadLink {
    tx: Sender<Req>,
    rx: Receiver<(u8, bool)>,
    irq: bool,
}

impl SpiLink for ThreadLink {
    fn xfer(&mut self, cs_low: bool, mosi: u8) -> u8 {
        self.tx.send(Req::Xfer(cs_low, mosi)).expect("module gone");
        let (b, irq) = self.rx.recv().expect("module gone");
        self.irq = irq;
        b
    }
    fn irq_high(&self) -> bool {
        self.irq
    }
}

pub struct SpiHostM {
    eng: SpiHostEng,
    rep: Reporter,
    tb: TimeBase,
    rx: Receiver<Req>,
    tx: Sender<(u8, bool)>,
    inflight: bool,
    finished: Option<Vec<String>>,
    reported: bool,
    wake: usize,
    miso: usize,
    irq: usize,
    o: [usize; 5],
}

impl SpiHostM {
    fn pump(&mut self) {
        loop {
            if self.inflight {
                if let Some(d) = self.eng.done.pop_front() {
                    self.tx.send((d.miso, d.irq_high)).expect("program gone");
                    self.inflight = false;
                    continue;
                }
                break;
            }
            if self.finished.is_some() {
                break;
            }
            match self.rx.recv() {
                Ok(Req::Xfer(cs, b)) => {
                    self.eng.submit(cs, b);
                    self.inflight = true;
                }
                Ok(Req::Fin(e)) => self.finished = Some(e),
                Err(_) => self.finished = Some(vec!["the host program thread died".into()]),
            }
        }
    }
}

impl Foreign for SpiHostM {
    const CLOCKED: bool = false;

    fn new(init: &Init<'_>) -> Self {
        let seed = crate::bus::seed(init);
        let (req_tx, req_rx) = channel::<Req>();
        let (rsp_tx, rsp_rx) = channel::<(u8, bool)>();
        let mut link = ThreadLink { tx: req_tx.clone(), rx: rsp_rx, irq: true };
        std::thread::spawn(move || {
            let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| SpiProg::new(&mut link).run()));
            let _ = req_tx.send(Req::Fin(r.unwrap_or_else(|_| vec!["the host program panicked".into()])));
        });
        SpiHostM {
            eng: SpiHostEng::new(seed),
            rep: Reporter::new("SDX", init),
            tb: TimeBase::new(init),
            rx: req_rx,
            tx: rsp_tx,
            inflight: false,
            finished: None,
            reported: false,
            wake: idx_in(init, "wake"),
            miso: idx_in(init, "miso"),
            irq: idx_in(init, "irq_n"),
            o: [idx_out(init, "sclk"), idx_out(init, "mosi"), idx_out(init, "cs_n"), idx_out(init, "done"), idx_out(init, "fail")],
        }
    }

    fn reset(&mut self, io: &mut Io<'_>) {
        io.set_output(self.o[0], 0);
        io.set_output(self.o[1], 1);
        io.set_output(self.o[2], 1);
        io.set_output(self.o[3], 0);
        io.set_output(self.o[4], 0);
    }

    fn eval(&mut self, io: &mut Io<'_>) {
        let w = bit(io, self.wake, false);
        self.tb.guard(io, "SDX SPI host", w);
        let t: Ps = self.tb.ps(io);
        self.pump();
        let p = self.eng.eval(t, bit(io, self.miso, true), bit(io, self.irq, true));
        self.pump();
        let finished = self.finished.is_some() && self.eng.idle();
        let problems = self.finished.clone().unwrap_or_default();
        if finished && !self.reported {
            self.reported = true;
            if problems.is_empty() {
                io.print(&format!("SDX E2E PASS [{}] t={t} ps\n", self.rep.name));
            } else {
                io.print(&format!("SDX E2E FAIL [{}]: {} problems, first: {}\n", self.rep.name, problems.len(), problems[0]));
            }
        }
        io.set_output(self.o[0], u64::from(p.sclk));
        io.set_output(self.o[1], u64::from(p.mosi));
        io.set_output(self.o[2], u64::from(p.cs_n));
        io.set_output(self.o[3], u64::from(finished));
        io.set_output(self.o[4], u64::from(!problems.is_empty()));
    }
}

pub struct SpiCardM {
    eng: SpiCardEng,
    tb: TimeBase,
    wake: usize,
    sclk: usize,
    mosi: usize,
    cs_n: usize,
    o_miso: usize,
    o_irq: usize,
}

impl Foreign for SpiCardM {
    const CLOCKED: bool = false;

    fn new(init: &Init<'_>) -> Self {
        let seed = crate::bus::seed(init);
        SpiCardM {
            eng: SpiCardEng::new(SpiSdioCard::new(fault(init), ncr(seed))),
            tb: TimeBase::new(init),
            wake: idx_in(init, "wake"),
            sclk: idx_in(init, "sclk"),
            mosi: idx_in(init, "mosi"),
            cs_n: idx_in(init, "cs_n"),
            o_miso: idx_out(init, "miso"),
            o_irq: idx_out(init, "irq_n"),
        }
    }

    fn reset(&mut self, io: &mut Io<'_>) {
        io.set_output(self.o_miso, 1);
        io.set_output(self.o_irq, 1);
    }

    fn eval(&mut self, io: &mut Io<'_>) {
        let w = bit(io, self.wake, false);
        self.tb.guard(io, "SDX SPI card", w);
        let t: Ps = self.tb.ps(io);
        let (miso, irq) = self.eng.eval(t, bit(io, self.sclk, false), bit(io, self.mosi, true), bit(io, self.cs_n, true));
        io.set_output(self.o_miso, u64::from(miso));
        io.set_output(self.o_irq, u64::from(irq));
    }
}

pub struct SpiMonM {
    eng: SpiMonEng,
    rep: Reporter,
    tb: TimeBase,
    wake: usize,
    sclk: usize,
    mosi: usize,
    miso: usize,
    cs_n: usize,
    irq: usize,
    o_viol: usize,
    seen: usize,
    done: bool,
}

impl Foreign for SpiMonM {
    const CLOCKED: bool = false;

    fn new(init: &Init<'_>) -> Self {
        LIVE_MON.fetch_add(1, Ordering::SeqCst);
        SpiMonM {
            eng: SpiMonEng::new(),
            rep: Reporter::new("SDX", init),
            tb: TimeBase::new(init),
            wake: idx_in(init, "wake"),
            sclk: idx_in(init, "sclk"),
            mosi: idx_in(init, "mosi"),
            miso: idx_in(init, "miso"),
            cs_n: idx_in(init, "cs_n"),
            irq: idx_in(init, "irq_n"),
            o_viol: idx_out(init, "viol"),
            seen: 0,
            done: false,
        }
    }

    fn reset(&mut self, io: &mut Io<'_>) {
        io.set_output(self.o_viol, 0);
    }

    fn eval(&mut self, io: &mut Io<'_>) {
        let w = bit(io, self.wake, false);
        self.tb.guard(io, "SDX SPI monitor", w);
        if io.input_has_x(self.sclk) {
            io.set_output(self.o_viol, self.rep.total);
            return;
        }
        let t: Ps = self.tb.ps(io);
        self.eng.eval(t, bit(io, self.sclk, false), bit(io, self.mosi, true), bit(io, self.miso, true), bit(io, self.cs_n, true), bit(io, self.irq, true));
        let new: Vec<_> = self.eng.ck.v[self.seen..].to_vec();
        self.seen = self.eng.ck.v.len();
        for v in &new {
            self.rep.violation(io, v);
        }
        io.set_output(self.o_viol, self.rep.total);
    }
}

impl Drop for SpiMonM {
    fn drop(&mut self) {
        if self.done {
            return;
        }
        self.done = true;
        TOTAL_VIOLATIONS.fetch_add(self.rep.total, Ordering::SeqCst);
        if LIVE_MON.fetch_sub(1, Ordering::SeqCst) == 1 {
            println!("SDX VIOLATIONS: {}", TOTAL_VIOLATIONS.load(Ordering::SeqCst));
        }
    }
}
