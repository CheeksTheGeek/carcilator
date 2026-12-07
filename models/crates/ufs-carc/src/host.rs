// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! [`UfsHost`]: the host side of the link. The driver runs on a thread against a [`ThreadEnv`]; the module answers its requests at link-clock
//! edges, charging the register access and wait times of the model, and serves the UFSHCI controller and its checker on the same clock.

use crate::common::{Reporter, WordRx, WordTx, bit, idx_in, idx_out};
use carcilator_rt::foreign::{Foreign, Init, Io};
use periph::Ps;
use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex};
use ufs::chk::Rail;
use ufs::drv::{Drv, DrvFault, HostEnv, Inject};
use ufs::hchk::HciChk;
use ufs::hci::{Hci, HciFault};
use ufs::mem::Mem;
use ufs::scen::{Opts, session};

enum Req {
    R32(u32),
    W32(u32, u32),
    Wait(Ps),
    Irq,
    Rst(bool),
    Rail(Rail, Ps),
    Neg(bool),
    Inject(Inject),
    Fin(Result<(), String>, String),
}

enum Rsp {
    Val(u32),
    Ack,
    Bool(bool),
}

struct ThreadEnv {
    tx: Sender<Req>,
    rx: Receiver<Rsp>,
    mem: Arc<Mutex<Mem>>,
    now: Arc<AtomicU64>,
}

impl ThreadEnv {
    fn call(&mut self, r: Req) -> Rsp {
        self.tx.send(r).expect("module gone");
        self.rx.recv().expect("module gone")
    }
}

impl HostEnv for ThreadEnv {
    fn now(&self) -> Ps {
        self.now.load(Ordering::SeqCst)
    }
    fn r32(&mut self, off: u32) -> u32 {
        match self.call(Req::R32(off)) {
            Rsp::Val(v) => v,
            _ => panic!("unexpected response"),
        }
    }
    fn w32(&mut self, off: u32, v: u32) {
        self.call(Req::W32(off, v));
    }
    fn mw(&mut self, addr: u64, data: &[u8]) {
        self.mem.lock().unwrap().write(addr, data);
    }
    fn mr(&mut self, addr: u64, len: usize) -> Vec<u8> {
        self.mem.lock().unwrap().vec(addr, len)
    }
    fn wait(&mut self, ps: Ps) {
        self.call(Req::Wait(ps));
    }
    fn irq(&mut self) -> bool {
        match self.call(Req::Irq) {
            Rsp::Bool(b) => b,
            _ => panic!("unexpected response"),
        }
    }
    fn rst_n(&mut self, level: bool) {
        self.call(Req::Rst(level));
    }
    fn rail(&mut self, rail: Rail, ramp_ps: Ps) {
        self.call(Req::Rail(rail, ramp_ps));
    }
    fn negative(&mut self, on: bool) {
        self.call(Req::Neg(on));
    }
    fn inject(&mut self, i: Inject) {
        self.call(Req::Inject(i));
    }
}

pub struct UfsHost {
    hci: Hci,
    hchk: HciChk,
    mem: Arc<Mutex<Mem>>,
    rep: Reporter,
    rx: Receiver<Req>,
    tx: Sender<Rsp>,
    now: Arc<AtomicU64>,
    irq_flag: Arc<AtomicBool>,
    pending: Option<(Ps, Rsp)>,
    fin: Option<(Result<(), String>, String)>,
    settle: u32,
    stats_note: String,
    rxw: WordRx,
    txw: WordTx,
    rx_q: VecDeque<(Ps, Vec<u8>)>,
    out_q: VecDeque<(Ps, Vec<u8>)>,
    rst: bool,
    neg: bool,
    rails: [u8; 3],
    rail_at: [Option<Ps>; 3],
    t: Ps,
    i_rx: [usize; 3],
    o_tx: [usize; 3],
    o_rst: usize,
    o_neg: usize,
    o_rail: [usize; 3],
    o_done: usize,
}

fn rail_idx(r: Rail) -> usize {
    match r {
        Rail::Vcc => 0,
        Rail::Vccq => 1,
        Rail::Vccq2 => 2,
    }
}

impl UfsHost {
    fn process(&mut self, te: Ps) {
        let mut mem = self.mem.lock().unwrap();
        self.t = te;
        self.hci.step(te, &mut mem);
        self.hchk.sync(te, &self.hci, &mem);
        for (ready, b) in self.hci.tx.drain(..).collect::<Vec<_>>() {
            self.hchk.link(ready, true, &b, &mem, &self.hci);
            self.out_q.push_back((ready, b));
        }
        while self.rx_q.front().is_some_and(|x| x.0 <= te) {
            let (at, b) = self.rx_q.pop_front().unwrap();
            self.hchk.link(at, false, &b, &mem, &self.hci);
            self.hci.rx(at, &b, &mut mem);
        }
        self.hchk.sync(te, &self.hci, &mem);
    }

    fn advance(&mut self, t: Ps) {
        loop {
            let mut next: Option<Ps> = self.hci.next_event();
            if let Some(q) = self.rx_q.front().map(|x| x.0) {
                next = Some(next.map_or(q, |n| n.min(q)));
            }
            if !self.hci.tx.is_empty() {
                next = Some(next.map_or(self.t, |n| n.min(self.t)));
            }
            match next {
                Some(n) if n <= t => self.process(n.max(self.t)),
                _ => break,
            }
        }
        self.t = t.max(self.t);
        // the auto-hibernate rules also judge the time between two events (HCI-X15, HCI-X16)
        self.hchk.ah8_check(self.t, &self.hci);
    }

    fn handle(&mut self, t: Ps, r: Req) {
        let mmio = self.hci.lat.mmio;
        match r {
            Req::R32(off) => {
                let v = self.hci.mmio_read(t, off);
                let mem = self.mem.lock().unwrap();
                self.hchk.mmio(t, false, off, v, &self.hci, &mem);
                self.pending = Some((t + mmio, Rsp::Val(v)));
            }
            Req::W32(off, v) => {
                {
                    let mem = self.mem.lock().unwrap();
                    self.hchk.mmio(t, true, off, v, &self.hci, &mem);
                }
                self.hci.mmio_write(t, off, v);
                self.pending = Some((t + mmio, Rsp::Ack));
            }
            Req::Wait(ps) => self.pending = Some((t + ps, Rsp::Ack)),
            Req::Irq => self.pending = Some((t, Rsp::Bool(self.hci.irq()))),
            Req::Rst(l) => {
                self.rst = l;
                self.pending = Some((t, Rsp::Ack));
            }
            Req::Rail(r, ramp) => {
                let i = rail_idx(r);
                self.rails[i] = 1;
                self.rail_at[i] = Some(t + ramp);
                self.pending = Some((t, Rsp::Ack));
            }
            Req::Neg(b) => {
                self.neg = b;
                self.pending = Some((t, Rsp::Ack));
            }
            Req::Inject(i) => {
                let mut mem = self.mem.lock().unwrap();
                match i {
                    Inject::HoldDataOut(true) => self.hci.hold_data_out = true,
                    Inject::HoldDataOut(false) => self.hci.release_data_out(t, &mut mem),
                    Inject::DataOutMismatch => self.hci.mismatch_next = true,
                }
                self.pending = Some((t, Rsp::Ack));
            }
            Req::Fin(res, note) => {
                self.fin = Some((res, note));
            }
        }
    }

    fn pump(&mut self, t: Ps) {
        loop {
            if let Some((ready, _)) = &self.pending {
                if t < *ready {
                    break;
                }
                let (_, rsp) = self.pending.take().unwrap();
                if self.tx.send(rsp).is_err() {
                    break;
                }
            }
            if self.fin.is_some() {
                break;
            }
            match self.rx.recv() {
                Ok(req) => {
                    self.advance(t);
                    self.handle(t, req);
                }
                Err(_) => break,
            }
        }
    }
}

fn opts(init: &Init<'_>) -> (Opts, u64) {
    let seed = init.plusarg("UFS_SEED=").and_then(|v| v.parse().ok()).unwrap_or(1);
    let min = init.test_plusarg("UFS_MIN");
    let sv = init.test_plusarg("UFS_SV");
    let o = Opts { seed, min, sv, rpmb_adv: init.test_plusarg("UFS_RPMB_ADV"), rpmb_ext: !sv, ..Opts::default() };
    (o, seed)
}

impl Foreign for UfsHost {
    const CLOCKED: bool = true;
    fn new(init: &Init<'_>) -> Self {
        let (tx_req, rx_req) = channel::<Req>();
        let (tx_rsp, rx_rsp) = channel::<Rsp>();
        let mem = Arc::new(Mutex::new(Mem::new()));
        let now = Arc::new(AtomicU64::new(0));
        let irq = Arc::new(AtomicBool::new(false));
        let (o, seed) = opts(init);
        let df = init.plusarg("UFS_DRVFAULT=").map(|n| ufs::find_fault(DrvFault::ALL, n).unwrap_or_else(|| panic!("ufs: unknown +UFS_DRVFAULT={n}"))).unwrap_or(DrvFault::None);
        let hf = init.plusarg("UFS_HCIFAULT=").map(|n| ufs::find_fault(HciFault::ALL, n).unwrap_or_else(|| panic!("ufs: unknown +UFS_HCIFAULT={n}"))).unwrap_or(HciFault::None);
        let fast = init.test_plusarg("UFS_FASTPOWER") && !matches!(df, DrvFault::VccSlow | DrvFault::Vccq2Slow | DrvFault::VccqSlow);
        let env = ThreadEnv { tx: tx_req.clone(), rx: rx_rsp, mem: mem.clone(), now: now.clone() };
        std::thread::spawn(move || {
            let mut d = Drv::new(env, seed);
            d.fault = df;
            d.fast_power = fast;
            let res = session(&mut d, &o);
            let st = d.st.clone();
            let note = format!(
                "nops={} queries={} commands={} reads={} writes={} tms={} resets={} irqs={} ia_irqs={} sg_entries={} uic={}",
                st.nops, st.queries, st.commands, st.reads, st.writes, st.tms, st.resets, st.irqs, st.ia_irqs, st.sg_entries, st.uic
            );
            let _ = tx_req.send(Req::Fin(res, note));
        });
        let mut hci = Hci::new();
        hci.fault = hf;
        UfsHost {
            hci,
            hchk: HciChk::new(),
            mem,
            rep: Reporter::new(init),
            rx: rx_req,
            tx: tx_rsp,
            now,
            irq_flag: irq,
            pending: None,
            fin: None,
            settle: 0,
            stats_note: String::new(),
            rxw: WordRx::default(),
            txw: WordTx::default(),
            rx_q: VecDeque::new(),
            out_q: VecDeque::new(),
            rst: true,
            neg: false,
            rails: [0; 3],
            rail_at: [None; 3],
            t: 0,
            i_rx: [idx_in(init, "rx_v"), idx_in(init, "rx_d"), idx_in(init, "rx_l")],
            o_tx: [idx_out(init, "tx_v"), idx_out(init, "tx_d"), idx_out(init, "tx_l")],
            o_rst: idx_out(init, "rst_n"),
            o_neg: idx_out(init, "neg"),
            o_rail: [idx_out(init, "vcc"), idx_out(init, "vccq"), idx_out(init, "vccq2")],
            o_done: idx_out(init, "done"),
        }
    }

    fn reset(&mut self, io: &mut Io<'_>) {
        for &o in &[self.o_tx[0], self.o_tx[1], self.o_tx[2], self.o_neg, self.o_done, self.o_rail[0], self.o_rail[1], self.o_rail[2]] {
            io.set_output(o, 0);
        }
        io.set_output(self.o_rst, 1);
    }

    fn eval(&mut self, io: &mut Io<'_>) {
        let t = io.time();
        self.now.store(t, Ordering::SeqCst);
        // device -> host words
        let v = bit(io, self.i_rx[0], false);
        let d = io.input_u64(self.i_rx[1]) as u32;
        let l = bit(io, self.i_rx[2], false);
        if let Some(b) = self.rxw.push(v, d, l) {
            self.rx_q.push_back((t, b));
        }
        // supply ramps reaching their minimum
        for i in 0..3 {
            if let Some(at) = self.rail_at[i] {
                if t >= at {
                    self.rails[i] = 2;
                    self.rail_at[i] = None;
                }
            }
        }
        self.advance(t);
        self.pump(t);
        self.advance(t);
        self.irq_flag.store(self.hci.irq(), Ordering::SeqCst);
        // host -> device words
        if !self.txw.busy() {
            if let Some((ready, _)) = self.out_q.front() {
                if *ready <= t {
                    let (_, b) = self.out_q.pop_front().unwrap();
                    self.txw.load(&b);
                }
            }
        }
        let (tv, td, tl) = self.txw.next();
        io.set_output(self.o_tx[0], u64::from(tv));
        io.set_output(self.o_tx[1], u64::from(td));
        io.set_output(self.o_tx[2], u64::from(tl));
        io.set_output(self.o_rst, u64::from(self.rst));
        io.set_output(self.o_neg, u64::from(self.neg));
        for i in 0..3 {
            io.set_output(self.o_rail[i], u64::from(self.rails[i]));
        }
        self.rep.flush(io, &self.hchk.rep.viol);
        if let Some((res, note)) = self.fin.clone() {
            self.stats_note = note;
            self.settle += 1;
            if self.settle == 400 {
                self.rep.flush(io, &self.hchk.rep.viol);
                let c = &self.hchk.counts;
                let counts = format!(
                    "{} doorbells={} completions={} ia_count_checks={} ia_timer_checks={} interrupt_cmds={} uic_checked={} tm_checked={} data_out={} batches={}",
                    self.stats_note, c.doorbells, c.completions, c.ia_count_checks, c.ia_timer_checks, c.interrupt_cmds, c.uic, c.tm, c.data_out, c.batches
                );
                match res {
                    Ok(()) => io.print(&format!("UFS E2E PASS [{}] {counts}\n", self.rep.name)),
                    Err(e) => io.print(&format!("UFS E2E FAIL [{}]: {e} ({counts})\n", self.rep.name)),
                }
                io.set_output(self.o_done, 1);
                io.finish();
            }
        }
    }
}
