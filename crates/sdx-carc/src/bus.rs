// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The SD bus modules: [`SdxHost`], [`SdxCard`], [`SdxMon`] (pins as in `periph-carc`'s SD modules: `clk`, `cmd`, `dat[3:0]` are the
//! bus after the pull-ups and the wired AND of the testbench). The host additionally outputs `jump_ps`: while the clock is stopped for a
//! long idle time the testbench advances simulation time by that many ps at once (the models run on simulation time, not on edge counts).

use crate::common::{Reporter, TimeBase, bit, idx_in, idx_out, val};
use carcilator_rt::foreign::{Foreign, Init, Io};
use periph::Ps;
use periph::sd::{Bus, Drive};
use sdx::eng::{CardEng, Done, HostCfg, HostEng, Txn};
use sdx::link::{BusMon, Link};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::Arc;

static LIVE_MON: AtomicU64 = AtomicU64::new(0);
static TOTAL_VIOLATIONS: AtomicU64 = AtomicU64::new(0);

fn scenario(init: &Init<'_>) -> (String, String) {
    let sc = init.plusarg("SDX_SC=").map(str::to_string).unwrap_or_else(|| "phys_sduc".into());
    let f = init.plusarg("SDX_FAULT=").map(str::to_string).unwrap_or_default();
    (sc, if f == "none" { String::new() } else { f })
}

/// `+SDX_SEED=<n>` (0 / absent: no perturbation), see `sdx::seed`.
pub fn seed(init: &Init<'_>) -> u64 {
    init.plusarg("SDX_SEED=").and_then(|v| v.parse().ok()).unwrap_or(0)
}

fn bus_in(io: &Io<'_>, clk: bool, cmd: usize, dat: usize) -> Bus {
    let d = if io.input_has_x(dat) { 0xf } else { (val(io, dat) & 0xf) as u8 };
    Bus { clk, cmd: bit(io, cmd, true), dat: d }
}

// ---------------------------------------------------------------------------------------------------------------- host program link

enum Req {
    Txn(Txn),
    Idle(Ps),
    Wide(bool),
    Ff(Ps),
    BgTake,
    Irq,
    Fin(Vec<String>),
}

enum Rsp {
    Done(Box<Done>),
    Ack,
    Blocks(Vec<Vec<u8>>),
    Level(bool),
}

/// The [`Link`] a host program runs against inside its thread: every call is a request to the module and blocks for the answer.
struct ThreadLink {
    tx: Sender<Req>,
    rx: Receiver<Rsp>,
    now: Arc<AtomicU64>,
}

impl Link for ThreadLink {
    fn txn(&mut self, t: Txn) -> Done {
        self.tx.send(Req::Txn(t)).expect("module gone");
        match self.rx.recv().expect("module gone") {
            Rsp::Done(d) => *d,
            _ => panic!("unexpected response"),
        }
    }
    fn idle(&mut self, ps: Ps) {
        self.tx.send(Req::Idle(ps)).expect("module gone");
        self.rx.recv().expect("module gone");
    }
    fn set_wide(&mut self, wide: bool) {
        self.tx.send(Req::Wide(wide)).expect("module gone");
        self.rx.recv().expect("module gone");
    }
    fn set_ff(&mut self, ps: Ps) {
        self.tx.send(Req::Ff(ps)).expect("module gone");
        self.rx.recv().expect("module gone");
    }
    fn bg_take(&mut self) -> Vec<Vec<u8>> {
        self.tx.send(Req::BgTake).expect("module gone");
        match self.rx.recv().expect("module gone") {
            Rsp::Blocks(b) => b,
            _ => panic!("unexpected response"),
        }
    }
    fn irq(&mut self) -> bool {
        self.tx.send(Req::Irq).expect("module gone");
        match self.rx.recv().expect("module gone") {
            Rsp::Level(l) => l,
            _ => panic!("unexpected response"),
        }
    }
    fn now(&self) -> Ps {
        self.now.load(Ordering::SeqCst)
    }
}

// ---------------------------------------------------------------------------------------------------------------- host

pub struct SdxHost {
    eng: HostEng,
    rep: Reporter,
    tb: TimeBase,
    rx: Receiver<Req>,
    tx: Sender<Rsp>,
    now: Arc<AtomicU64>,
    inflight: bool,
    idle_req: bool,
    finished: Option<Vec<String>>,
    reported: bool,
    wake: usize,
    cmd: usize,
    dat: usize,
    o_clk: usize,
    o_cmd: usize,
    o_cmd_oe: usize,
    o_dat: usize,
    o_dat_oe: usize,
    o_jump: usize,
    o_done: usize,
    o_fail: usize,
}

impl SdxHost {
    /// Serve the program thread until it waits for the engine.
    fn pump(&mut self) {
        loop {
            if self.inflight {
                if let Some(d) = self.eng.done.pop_front() {
                    self.tx.send(Rsp::Done(Box::new(d))).expect("program gone");
                    self.inflight = false;
                    continue;
                }
                if self.idle_req && self.eng.idle() {
                    self.tx.send(Rsp::Ack).expect("program gone");
                    self.inflight = false;
                    self.idle_req = false;
                    continue;
                }
                break;
            }
            if self.finished.is_some() {
                break;
            }
            match self.rx.recv() {
                Ok(Req::Txn(t)) => {
                    self.eng.submit(t);
                    self.inflight = true;
                }
                Ok(Req::Idle(ps)) => {
                    self.eng.stop_clock(ps);
                    self.inflight = true;
                    self.idle_req = true;
                }
                Ok(Req::Wide(w)) => {
                    self.eng.cfg.wide = w;
                    self.tx.send(Rsp::Ack).expect("program gone");
                }
                Ok(Req::Ff(ps)) => {
                    self.eng.cfg.ff_ps = ps;
                    self.tx.send(Rsp::Ack).expect("program gone");
                }
                Ok(Req::BgTake) => {
                    let b = self.eng.bg_take();
                    self.tx.send(Rsp::Blocks(b)).expect("program gone");
                }
                Ok(Req::Irq) => {
                    let l = self.eng.dat1_low;
                    self.tx.send(Rsp::Level(l)).expect("program gone");
                }
                Ok(Req::Fin(errs)) => self.finished = Some(errs),
                Err(_) => self.finished = Some(vec!["the host program thread died".into()]),
            }
        }
    }
}

impl Foreign for SdxHost {
    const CLOCKED: bool = false;

    fn new(init: &Init<'_>) -> Self {
        let (sc, fault) = scenario(init);
        let (req_tx, req_rx) = channel::<Req>();
        let (rsp_tx, rsp_rx) = channel::<Rsp>();
        let now = Arc::new(AtomicU64::new(0));
        let mut link = ThreadLink { tx: req_tx.clone(), rx: rsp_rx, now: now.clone() };
        std::thread::spawn(move || {
            let errs = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| sdx::reg::run_prog(&sc, &fault, &mut link)));
            let errs = errs.unwrap_or_else(|_| vec!["the host program panicked".into()]);
            let _ = req_tx.send(Req::Fin(errs));
        });
        let half = init.param_int("HALF_PS").unwrap_or(20_000).max(2) as u64;
        SdxHost {
            eng: HostEng::new(HostCfg::new(half)),
            rep: Reporter::new("SDX", init),
            tb: TimeBase::new(init),
            rx: req_rx,
            tx: rsp_tx,
            now,
            inflight: false,
            idle_req: false,
            finished: None,
            reported: false,
            wake: idx_in(init, "wake"),
            cmd: idx_in(init, "cmd"),
            dat: idx_in(init, "dat"),
            o_clk: idx_out(init, "clk"),
            o_cmd: idx_out(init, "cmd_o"),
            o_cmd_oe: idx_out(init, "cmd_oe"),
            o_dat: idx_out(init, "dat_o"),
            o_dat_oe: idx_out(init, "dat_oe"),
            o_jump: idx_out(init, "jump_ps"),
            o_done: idx_out(init, "done"),
            o_fail: idx_out(init, "fail"),
        }
    }

    fn reset(&mut self, io: &mut Io<'_>) {
        io.set_output(self.o_clk, 0);
        io.set_output(self.o_cmd, 1);
        io.set_output(self.o_cmd_oe, 0);
        io.set_output(self.o_dat, 0xf);
        io.set_output(self.o_dat_oe, 0);
        io.set_output(self.o_jump, 0);
        io.set_output(self.o_done, 0);
        io.set_output(self.o_fail, 0);
    }

    fn eval(&mut self, io: &mut Io<'_>) {
        let w = bit(io, self.wake, false);
        self.tb.guard(io, "SDX host", w);
        let t: Ps = self.tb.ps(io);
        self.now.store(t, Ordering::SeqCst);
        self.pump();
        let bus = bus_in(io, false, self.cmd, self.dat);
        let (clk, d) = self.eng.eval(t, &bus);
        self.pump();
        let finished = self.finished.is_some() && self.eng.idle();
        let problems = self.finished.clone().unwrap_or_default();
        if finished && !self.reported {
            self.reported = true;
            if problems.is_empty() {
                io.print(&format!("SDX E2E PASS [{}] t={} ps\n", self.rep.name, t));
            } else {
                io.print(&format!("SDX E2E FAIL [{}]: {} problems, first: {}\n", self.rep.name, problems.len(), problems[0]));
            }
        }
        io.set_output(self.o_clk, u64::from(clk));
        io.set_output(self.o_cmd, u64::from(d.cmd || !d.cmd_oe));
        io.set_output(self.o_cmd_oe, u64::from(d.cmd_oe));
        io.set_output(self.o_dat, u64::from(d.dat));
        io.set_output(self.o_dat_oe, u64::from(d.dat_oe));
        io.set_output(self.o_jump, self.eng.jump);
        io.set_output(self.o_done, u64::from(finished));
        io.set_output(self.o_fail, u64::from(!problems.is_empty()));
    }
}

// ---------------------------------------------------------------------------------------------------------------- card

pub struct SdxCard {
    card: CardEng<sdx::seed::SeedDev<Box<dyn sdx::eng::Dev>>>,
    tb: TimeBase,
    wake: usize,
    clk: usize,
    cmd: usize,
    dat: usize,
    o_cmd: usize,
    o_cmd_oe: usize,
    o_dat: usize,
    o_dat_oe: usize,
}

impl Foreign for SdxCard {
    const CLOCKED: bool = false;

    fn new(init: &Init<'_>) -> Self {
        let (sc, fault) = scenario(init);
        SdxCard {
            card: CardEng::new(sdx::seed::SeedDev::new(sdx::reg::make_dev(&sc, &fault), seed(init))),
            tb: TimeBase::new(init),
            wake: idx_in(init, "wake"),
            clk: idx_in(init, "clk"),
            cmd: idx_in(init, "cmd"),
            dat: idx_in(init, "dat"),
            o_cmd: idx_out(init, "cmd_o"),
            o_cmd_oe: idx_out(init, "cmd_oe"),
            o_dat: idx_out(init, "dat_o"),
            o_dat_oe: idx_out(init, "dat_oe"),
        }
    }

    fn reset(&mut self, io: &mut Io<'_>) {
        io.set_output(self.o_cmd, 1);
        io.set_output(self.o_cmd_oe, 0);
        io.set_output(self.o_dat, 0xf);
        io.set_output(self.o_dat_oe, 0);
    }

    fn eval(&mut self, io: &mut Io<'_>) {
        let w = bit(io, self.wake, false);
        self.tb.guard(io, "SDX card", w);
        let t: Ps = self.tb.ps(io);
        let bus = bus_in(io, bit(io, self.clk, false), self.cmd, self.dat);
        let d = self.card.eval(t, &bus);
        io.set_output(self.o_cmd, u64::from(d.cmd || !d.cmd_oe));
        io.set_output(self.o_cmd_oe, u64::from(d.cmd_oe));
        io.set_output(self.o_dat, u64::from(d.dat));
        io.set_output(self.o_dat_oe, u64::from(d.dat_oe));
    }
}

// ---------------------------------------------------------------------------------------------------------------- monitor

pub struct SdxMon {
    mon: Box<dyn BusMon>,
    rep: Reporter,
    tb: TimeBase,
    wake: usize,
    clk: usize,
    cmd: usize,
    dat: usize,
    h_cmd_oe: usize,
    h_dat_oe: usize,
    c_cmd_oe: usize,
    c_dat_oe: usize,
    o_viol: usize,
    done: bool,
}

impl Foreign for SdxMon {
    const CLOCKED: bool = false;

    fn new(init: &Init<'_>) -> Self {
        let (sc, _) = scenario(init);
        LIVE_MON.fetch_add(1, Ordering::SeqCst);
        SdxMon {
            mon: sdx::reg::make_mon(&sc, init.plusarg("SDX_REV=")),
            rep: Reporter::new("SDX", init),
            tb: TimeBase::new(init),
            wake: idx_in(init, "wake"),
            clk: idx_in(init, "clk"),
            cmd: idx_in(init, "cmd"),
            dat: idx_in(init, "dat"),
            h_cmd_oe: idx_in(init, "h_cmd_oe"),
            h_dat_oe: idx_in(init, "h_dat_oe"),
            c_cmd_oe: idx_in(init, "c_cmd_oe"),
            c_dat_oe: idx_in(init, "c_dat_oe"),
            o_viol: idx_out(init, "viol"),
            done: false,
        }
    }

    fn reset(&mut self, io: &mut Io<'_>) {
        io.set_output(self.o_viol, 0);
    }

    fn eval(&mut self, io: &mut Io<'_>) {
        let w = bit(io, self.wake, false);
        self.tb.guard(io, "SDX monitor", w);
        if io.input_has_x(self.clk) {
            io.set_output(self.o_viol, self.rep.total);
            return;
        }
        let t: Ps = self.tb.ps(io);
        let bus = bus_in(io, bit(io, self.clk, false), self.cmd, self.dat);
        let oe = |io: &Io<'_>, i: usize| if io.input_has_x(i) { 0 } else { (val(io, i) & 0xf) as u8 };
        let h = Drive { cmd: bus.cmd, cmd_oe: oe(io, self.h_cmd_oe) & 1 != 0, dat: bus.dat, dat_oe: oe(io, self.h_dat_oe) };
        let c = Drive { cmd: bus.cmd, cmd_oe: oe(io, self.c_cmd_oe) & 1 != 0, dat: bus.dat, dat_oe: oe(io, self.c_dat_oe) };
        self.mon.eval(t, &bus, &h, &c);
        for v in self.mon.take() {
            self.rep.violation(io, &v);
        }
        io.set_output(self.o_viol, self.rep.total);
    }
}

impl Drop for SdxMon {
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
