// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Tick benches: the Rust half of the Carcilator runs of the USB 2.0 extension protocols (LPM, test modes, HSIC, eUSB2, BC 1.2, OTG).
//! A bench is clocked by the testbench tick (`TICK_PS` per cycle, defined per configuration), owns the timeline (`now = n * tick`), plays the
//! peer of the reference RTL on two 32-bit port words (`a` = bench to RTL, `b` = RTL to bench), and runs the protocol checker on the
//! events it observed. `crates/usb-carc` wraps a [`TickBench`] as a Carcilator foreign module; the same benches run against the Rust
//! device models in the model-to-model tests.

use crate::Ps;

/// Plusargs / parameters of a run.
pub trait Args {
    /// `+NAME=value` as a number.
    fn num(&self, name: &str) -> Option<u64>;
    /// `+NAME`
    fn flag(&self, name: &str) -> bool;
}

/// One checker violation as the bench reports it.
#[derive(Clone, Debug)]
pub struct Viol {
    pub id: &'static str,
    pub name: String,
    pub t: Ps,
    pub msg: String,
}

/// The Rust side of one Carcilator configuration.
pub trait TickBench {
    /// One tick at `now` (= n * tick); `b` is what the RTL drove (registered at the previous edge); returns the `a` word.
    fn tick(&mut self, now: Ps, b: u32) -> u32;
    /// The scenario is over: [`TickBench::finish`] can be called.
    fn done(&self) -> bool;
    /// Run the checker over what was seen and return the violations (once).
    fn finish(&mut self) -> Vec<Viol>;
    /// The outcome line of a run without violations (counters), or the reason a run failed on its own (no violation).
    fn outcome(&self) -> Result<String, String>;
}

pub fn viol<R: periph::rules::HasId>(v: &crate::Violation<R>) -> Viol {
    Viol { id: v.rule.rid(), name: format!("{:?}", v.rule), t: v.t, msg: v.msg.clone() }
}

/// Build the bench of a mode (`MODE` parameter of the shell): 1 = LPM.
pub fn make(mode: u64, tick: Ps, a: &dyn Args) -> Option<Box<dyn TickBench + Send>> {
    match mode {
        1 => Some(Box::new(LpmBench::new(tick, a))),
        2 => Some(Box::new(TmBench::new(tick, a))),
        7 => Some(Box::new(EhsetBench::new(tick, a))),
        _ => None,
    }
}

// ---------------------------------------------------------------------------------------------------------------------------------
// LPM
// ---------------------------------------------------------------------------------------------------------------------------------

use crate::lpm::{LINK_L1, LpmChecker, US, attr};
use crate::lpm_sim::{LpmHostSm, LpmIn, LpmOut, LpmScenario};
use crate::rev::Rev;

pub struct LpmBench {
    host: LpmHostSm,
    chk: LpmChecker,
    tick: Ps,
    desc_fault: bool,
    finished: bool,
    sc: LpmScenario,
}

impl LpmBench {
    /// Plusargs: `+LPM_WAKE` device-initiated exit, `+LPM_NYET` the device is not ready, `+LPM_NORW` bRemoteWake 0,
    /// `+LPM_LS=n` bLinkState, `+HFAULT=n` host defect (see `tools/usb2x/run_all.sh`).
    pub fn new(tick: Ps, a: &dyn Args) -> LpmBench {
        let rev = Rev::LATEST;
        let wake = a.flag("LPM_WAKE");
        let mut sc = match a.num("SEED") {
            Some(seed) => LpmScenario::random(rev, seed, wake),
            None if wake => LpmScenario::remote_wake(rev),
            None => LpmScenario::standard(rev),
        };
        let rw = !a.flag("LPM_NORW");
        let enc = ((sc.attr >> 4) & 0xF) as u8;
        sc.attr = attr(a.num("LPM_LS").unwrap_or(u64::from(LINK_L1)) as u8, enc, rw);
        sc.nyet = a.flag("LPM_NYET");
        let hf = a.num("HFAULT").unwrap_or(0);
        match hf {
            1 => sc.bad_ext_crc = true,
            2 => sc.ext_endp = 3,
            3 => sc.ext_gap = 50_000,
            4 => sc.subpid = 0b0100,
            5 => sc.attr |= 1 << 9,
            6 => sc.host_resume_after = 20 * US,
            7 => sc.host_k = Some(40 * US),
            8 => sc.reflect = 60 * US,
            9 => sc.reflect_k = 30 * US,
            10 => sc.txn_after = 5 * US,
            11 => {
                sc.reflect = 40 * US;
                sc.reflect_k = 980 * US;
            }
            12 => sc.txn_after = 600 * US,
            13 => sc.sof_slip = US,
            _ => {}
        }
        LpmBench { host: LpmHostSm::new(sc.clone(), tick), chk: LpmChecker::new(rev), tick, desc_fault: hf == 14, finished: false, sc }
    }
}

impl TickBench for LpmBench {
    fn tick(&mut self, now: Ps, b: u32) -> u32 {
        let inp: LpmIn = self.host.step(now, &LpmOut::from_word(b));
        inp.to_word()
    }
    fn done(&self) -> bool {
        self.host.done()
    }
    fn finish(&mut self) -> Vec<Viol> {
        if self.finished {
            return Vec::new();
        }
        self.finished = true;
        let mut d = vec![7u8, 0x10, 2];
        d.extend_from_slice(&if self.desc_fault { 0x0100_0006u32 } else { 0x0000_0006u32 }.to_le_bytes());
        self.chk.descriptor(&d, 0);
        for e in self.host.finished_events() {
            self.chk.ev(&e);
        }
        self.chk.finish();
        self.chk.violations().iter().map(viol).collect()
    }
    fn outcome(&self) -> Result<String, String> {
        let (resp, c) = (self.host.resp, &self.chk);
        if self.sc.nyet {
            return if resp.is_some() { Ok(format!("mode=lpm nyet=1 entries={} exits={}", c.entries, c.exits)) } else { Err("no handshake to the LPM token".into()) };
        }
        if resp.is_none() {
            return Err("no handshake to the LPM token".into());
        }
        if resp != Some(crate::pkt::Pid::Ack) {
            return Ok(format!("mode=lpm resp={:?} entries={} exits={}", resp, c.entries, c.exits));
        }
        if c.exits == 0 {
            return Err(format!("the link never left L1 (entries {})", c.entries));
        }
        Ok(format!("mode=lpm entries={} exits={} dev_exits={} tick_ps={}", c.entries, c.exits, c.dev_exits, self.tick))
    }
}

// ---------------------------------------------------------------------------------------------------------------------------------
// Test modes (7.1.20) and EHSET
// ---------------------------------------------------------------------------------------------------------------------------------

use crate::line::Speed;
use crate::lpm::pkt_end;
use crate::pkt::{Packet, Pid};
use crate::tm::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum TmPh {
    Request,
    WaitAnswer,
    WaitMode,
    InMode,
    PowerCycle,
    Done,
}

/// The host side of a test-mode run against the RTL controller `tm_dev.sv`: SetFeature(TEST_MODE), then the observations of the mode,
/// then the exit action. Plusargs: `+TM_SEL=n` selector (default 1), `+TM_HUB` the port is a downstream facing hub port, `+TM_BADREQ`
/// bmRequestType / wIndex defect, `+TM_BUSRESET` a bus reset while in the mode (a port stays in test mode), `+TM_EHSET` the EHSET packet scene, `+SEED=n`, `+HFAULT=n` (host timing defects of the EHSET packet scene).
pub struct TmBench {
    chk: TmChecker,
    tick: Ps,
    ph: TmPh,
    sel: u8,
    hub: bool,
    bad_req: bool,
    t_req: Ps,
    wait: u64,
    mode_t: Ps,
    last_out: TmOut,
    prev_mode: u8,
    tokens: Vec<(Ps, [u8; 3], bool, u8, bool)>,
    next_tok: usize,
    tok_due: Option<(Ps, bool, u8, u8)>,
    pkts: u32,
    pc_tick: Option<u64>,
    n: u64,
    ehset_scene: bool,
    bus_reset: bool,
    br_done: bool,
    hfault: u64,
    scene: Vec<TmEv>,
    finished: bool,
    pub inp: TmIn,
}

impl TmBench {
    pub fn new(tick: Ps, a: &dyn Args) -> TmBench {
        let seed = a.num("SEED");
        let mut r = periph::Rng::new(seed.unwrap_or(1));
        let sel = match (a.num("TM_SEL"), seed) {
            (Some(s), _) => s as u8,
            (None, Some(_)) => 1 + (r.next_u64() % 4) as u8,
            _ => 1,
        };
        let hub = a.flag("TM_HUB");
        let mut tokens = Vec::new();
        // (offset after the mode entry, token bytes, must-be-NAKed-flag, endpoint, crc ok)
        let good = Packet::token(Pid::In, 5, 1).to_bytes();
        let mut bad = good.clone();
        bad[2] ^= 0x10;
        let other = Packet::token(Pid::In, 9, 1).to_bytes();
        let ep3 = Packet::token(Pid::In, 5, 3).to_bytes();
        let base = [(20, good.clone(), 1u8, true), (40, bad, 1, false), (60, other, 1, true), (80, ep3, 3, true)];
        for (k, (off, b, ep, ok)) in base.into_iter().enumerate() {
            let jitter = if seed.is_some() { r.next_u64() % 7 } else { 0 };
            tokens.push(((off + jitter) * US + k as Ps * 1000, [b[0], b[1], b[2]], ok, ep, true));
        }
        let hfault = a.num("HFAULT").unwrap_or(0);
        TmBench {
            chk: TmChecker::new(Rev::LATEST, if hub { Port::HubDownstream } else { Port::Upstream }, 5, 3),
            tick,
            ph: TmPh::Request,
            sel,
            hub,
            bad_req: a.flag("TM_BADREQ"),
            t_req: 0,
            wait: 0,
            mode_t: 0,
            last_out: TmOut::default(),
            prev_mode: 0,
            tokens,
            next_tok: 0,
            tok_due: None,
            pkts: 0,
            pc_tick: None,
            n: 0,
            ehset_scene: a.flag("TM_EHSET") || hfault == 6,
            bus_reset: a.flag("TM_BUSRESET"),
            br_done: false,
            hfault,
            scene: Vec::new(),
            finished: false,
            inp: TmIn::default(),
        }
    }

    fn mode_of(m: u8) -> Option<TestMode> {
        TestMode::of_selector(m, Rev::LATEST)
    }
}

impl TickBench for TmBench {
    fn tick(&mut self, now: Ps, b: u32) -> u32 {
        let out = TmOut::from_word(b);
        let dev_t = now.saturating_sub(self.tick);
        let mut inp = TmIn { hub: self.hub, ..TmIn::default() };
        self.n += 1;
        // device outputs of the previous tick
        if out.acc_v {
            let state = DevState::Configured;
            let (bm, wl) = if self.bad_req { (0x02, 1) } else { (0, 0) };
            self.chk.ev(&TmEv::Request { t: self.t_req, selector: self.sel, bm_request_type: bm, w_index_lo: wl, recipient_ok: !self.bad_req, accepted: out.acc, state });
            self.ph = if out.acc { TmPh::WaitMode } else { TmPh::Done };
            self.wait = 0;
        }
        if out.mode != 0 && self.prev_mode == 0 {
            if let Some(m) = TmBench::mode_of(out.mode) {
                self.chk.ev(&TmEv::Mode { t: dev_t, mode: m });
            }
            self.mode_t = dev_t;
            self.ph = TmPh::InMode;
            self.wait = 0;
        }
        self.prev_mode = out.mode;
        if out.nak_v {
            let bytes = Packet::Handshake(Pid::Nak).to_bytes();
            self.chk.ev(&TmEv::Pkt { t0: dev_t, t1: pkt_end(dev_t, &bytes), from_host: false, bytes });
        }
        if out.pkt_v {
            let mut bytes = test_packet_bytes();
            if out.pkt_bad {
                bytes[5] ^= 0x01;
            }
            self.pkts += 1;
            self.chk.ev(&TmEv::Pkt { t0: dev_t, t1: pkt_end(dev_t, &bytes), from_host: false, bytes });
        }
        if out.line != 0 && out.line != self.last_out.line {
            self.chk.ev(&TmEv::Line { t: dev_t, st: if out.line == 1 { Hs::J } else { Hs::K } });
        }
        if out.exited {
            let pc = self.pc_tick.is_some();
            self.chk.ev(&TmEv::Exit { t: dev_t, power_cycle: pc });
            if self.ph == TmPh::PowerCycle {
                self.ph = TmPh::Done;
            }
        }
        self.last_out = out;
        // host actions
        match self.ph {
            TmPh::Request if self.n >= 20 => {
                inp.req_v = true;
                inp.sel = self.sel;
                inp.req_ok = !self.bad_req;
                self.t_req = now;
                self.ph = TmPh::WaitAnswer;
            }
            TmPh::WaitAnswer | TmPh::WaitMode => {
                self.wait += 1;
                // an accepted request whose mode never shows: the entry deadline (3 ms) passed with margin
                if self.ph == TmPh::WaitMode && self.wait * self.tick > 10 * MS {
                    self.ph = TmPh::PowerCycle;
                }
                if self.ph == TmPh::WaitAnswer && self.wait * self.tick > MS {
                    self.ph = TmPh::Done;
                }
            }
            TmPh::InMode => {
                let since = now.saturating_sub(self.mode_t);
                let m = self.last_out.mode;
                // deliver a token to the controller in the first tick at or after its end
                if let Some((t1, ok, ep, addr)) = self.tok_due {
                    if now >= t1 {
                        inp.tok_v = true;
                        inp.tok_in = true;
                        inp.tok_addr = addr;
                        inp.tok_ep = ep;
                        inp.tok_crc_ok = ok;
                        self.tok_due = None;
                    }
                }
                if self.next_tok < self.tokens.len() && m == 3 && since >= self.tokens[self.next_tok].0 && self.tok_due.is_none() {
                    let (_, b, ok, ep, _) = self.tokens[self.next_tok];
                    let bytes = b.to_vec();
                    let t1 = pkt_end(now, &bytes);
                    self.chk.ev(&TmEv::Pkt { t0: now, t1, from_host: true, bytes: bytes.clone() });
                    self.tok_due = Some((t1, ok, ep, bytes[1] & 0x7F));
                    self.next_tok += 1;
                }
                if self.bus_reset && !self.br_done && since >= 30 * US {
                    inp.bus_reset = true;
                    self.br_done = true;
                }
                let observe = match m {
                    3 => 120 * US,
                    4 => 600 * US,
                    _ => 100 * US,
                };
                if since > observe {
                    inp.pwr_cycle = true;
                    self.pc_tick = Some(self.n);
                    self.ph = TmPh::PowerCycle;
                }
            }
            TmPh::PowerCycle => {
                self.wait += 1;
                if self.wait * self.tick > 100 * US + 200 * self.tick {
                    self.ph = TmPh::Done;
                }
            }
            _ => {}
        }
        if self.ph == TmPh::Done && !self.finished && self.ehset_scene {
            self.scene_ehset();
        }
        inp.to_word()
    }
    fn done(&self) -> bool {
        self.ph == TmPh::Done
    }
    fn finish(&mut self) -> Vec<Viol> {
        self.finished = true;
        for e in std::mem::take(&mut self.scene) {
            self.chk.ev(&e);
        }
        self.chk.finish(self.n * self.tick);
        self.chk.violations().iter().map(viol).collect()
    }
    fn outcome(&self) -> Result<String, String> {
        let c = &self.chk;
        if c.requests == 0 {
            return Err("no SetFeature request was answered".into());
        }
        Ok(format!("mode=tm sel={} modes={} packets={} naks={} requests={}", self.sel, c.modes, self.pkts, c.naks, c.requests))
    }
}

impl TmBench {
    /// The EHSET packet scene (4.2.1, 4.2.2): the SETUP + DATA of GetDescriptor and the host's ACK, with the gaps of `+HFAULT`.
    fn scene_ehset(&mut self) {
        let bit = |n: f64| Speed::Hs.bits_f(n);
        let mut t = 1000 * US;
        let setup = Packet::token(Pid::Setup, 5, 0).to_bytes();
        let data = Packet::data(Pid::Data0, &[0x80, 6, 0, 1, 0, 0, 18, 0]).to_bytes();
        let t1 = pkt_end(t, &setup);
        self.scene.push(TmEv::Pkt { t0: t, t1, from_host: true, bytes: setup });
        t = t1 + if self.hfault == 6 { bit(200.0) } else { bit(100.0) };
        let t2 = pkt_end(t, &data);
        self.scene.push(TmEv::Pkt { t0: t, t1: t2, from_host: true, bytes: data });
        // the device's data (an IN transaction), then the host's ACK
        let d = Packet::data(Pid::Data1, &[0u8; 18]).to_bytes();
        t = t2 + bit(24.0);
        let t3 = pkt_end(t, &d);
        self.scene.push(TmEv::Pkt { t0: t, t1: t3, from_host: false, bytes: d });
        t = t3 + bit(24.0);
        let ack = Packet::Handshake(Pid::Ack).to_bytes();
        let t4 = pkt_end(t, &ack);
        self.scene.push(TmEv::Pkt { t0: t, t1: t4, from_host: true, bytes: ack });
    }
}

// EHSET host: the RTL `ehset_host.sv` is the host under test, the bench plays the fixture (HS-OPT).
pub struct EhsetBench {
    chk: TmChecker,
    tick: Ps,
    pid: u16,
    vid_ok: bool,
    n: u64,
    enum_at: u64,
    finished: bool,
    done: bool,
    sofs: u64,
    steps: u32,
    modes: u32,
}

impl EhsetBench {
    /// Plusargs: `+EH_PID=n` (decimal, e.g. 262 for 0x0106; default 0x0106), `+EH_VID=n` (default 0x1A0A), `+SEED=n` (random PID of the
    /// map and enumeration time).
    pub fn new(tick: Ps, a: &dyn Args) -> EhsetBench {
        let mut r = periph::Rng::new(a.num("SEED").unwrap_or(1));
        let seeded = a.num("SEED").is_some();
        let pids = [0x0101u16, 0x0102, 0x0103, 0x0104, 0x0106, 0x0107, 0x0108];
        let pid = match (a.num("EH_PID"), seeded) {
            (Some(p), _) => p as u16,
            (None, true) => pids[(r.next_u64() % 7) as usize],
            _ => 0x0106,
        };
        let vid = a.num("EH_VID").unwrap_or(u64::from(EHSET_VID)) as u16;
        EhsetBench {
            chk: TmChecker::new(Rev::LATEST, Port::Host, 5, 3),
            tick,
            pid,
            vid_ok: vid == EHSET_VID,
            n: 0,
            enum_at: if seeded { 4 + r.next_u64() % 40 } else { 4 },
            finished: false,
            done: false,
            sofs: 0,
            steps: 0,
            modes: 0,
        }
    }
}

impl TickBench for EhsetBench {
    fn tick(&mut self, now: Ps, b: u32) -> u32 {
        let out = EhOut::from_word(b);
        let dev_t = now.saturating_sub(self.tick);
        let mut inp = EhIn::default();
        if self.n == self.enum_at {
            inp = EhIn { enum_v: true, pid: self.pid, vid_ok: self.vid_ok };
            self.chk.ev(&TmEv::Enumerated { t: now, vid: if self.vid_ok { EHSET_VID } else { 0x1234 }, pid: self.pid });
        }
        self.n += 1;
        if out.sof_v {
            let bytes = Packet::Sof { frame: (self.sofs / 8 % 2048) as u16 }.to_bytes();
            self.sofs += 1;
            self.chk.ev(&TmEv::Pkt { t0: dev_t, t1: pkt_end(dev_t, &bytes), from_host: true, bytes });
        }
        if out.mode_v {
            self.modes += 1;
            if let Some(m) = TestMode::of_selector(out.mode, Rev::LATEST) {
                self.chk.ev(&TmEv::Mode { t: dev_t, mode: m });
            }
        }
        if out.step_v {
            self.steps += 1;
            self.chk.ev(&TmEv::Step { t: dev_t });
        }
        if out.term_off {
            self.chk.ev(&TmEv::TermOff { t: dev_t });
        }
        if out.k_end {
            self.chk.ev(&TmEv::ResumeKEnd { t: dev_t });
        }
        if out.done && self.n > self.enum_at + 40 {
            self.done = true;
        }
        inp.to_word()
    }
    fn done(&self) -> bool {
        self.done
    }
    fn finish(&mut self) -> Vec<Viol> {
        self.finished = true;
        self.chk.finish(self.n * self.tick);
        self.chk.violations().iter().map(viol).collect()
    }
    fn outcome(&self) -> Result<String, String> {
        Ok(format!("mode=ehset pid={:#06x} sofs={} steps={} modes={}", self.pid, self.sofs, self.steps, self.modes))
    }
}

// ---------------------------------------------------------------------------------------------------------------------------------
// The Rust twins: the same bench against the Rust device models instead of the RTL
// ---------------------------------------------------------------------------------------------------------------------------------

/// The Rust twin of the RTL of `mode`: a function from the bench's word `a` (of the previous tick) to the device's word `b`.
pub fn twin(mode: u64, tick: Ps, a: &dyn Args) -> Option<Box<dyn FnMut(u32) -> u32 + Send>> {
    let fault = a.num("FAULT").unwrap_or(0) as u8;
    match mode {
        1 => {
            let mut dev = crate::lpm_sim::LpmDevice::new(5, tick);
            dev.f = match fault {
                1 => crate::lpm_sim::LpmDevFaults { entry_adjust: 30, ..Default::default() },
                2 => crate::lpm_sim::LpmDevFaults { force_wake: true, ..Default::default() },
                3 => crate::lpm_sim::LpmDevFaults { k_short: 300, ..Default::default() },
                4 => crate::lpm_sim::LpmDevFaults { ack_unsupported: true, ..Default::default() },
                5 => crate::lpm_sim::LpmDevFaults { extra_resp_ticks: 5, ..Default::default() },
                6 => crate::lpm_sim::LpmDevFaults { enter_after_nyet: true, ..Default::default() },
                7 => crate::lpm_sim::LpmDevFaults { nak: true, ..Default::default() },
                _ => Default::default(),
            };
            Some(Box::new(move |w| dev.tick(&crate::lpm_sim::LpmIn::from_word(w)).to_word()))
        }
        2 => {
            let mut dev = TmDevice::new(tick, fault);
            Some(Box::new(move |w| dev.tick(&TmIn::from_word(w)).to_word()))
        }
        7 => {
            let mut dev = EhsetHost::new(fault);
            Some(Box::new(move |w| dev.tick(&EhIn::from_word(w)).to_word()))
        }
        _ => None,
    }
}

/// Run a bench against a twin; returns the violations and the outcome. `max_ticks` bounds the run.
pub fn run_twin(bench: &mut dyn TickBench, dev: &mut dyn FnMut(u32) -> u32, tick: Ps, max_ticks: u64) -> (Vec<Viol>, Result<String, String>) {
    let (mut a_prev, mut b_prev) = (0u32, 0u32);
    let mut n = 0u64;
    while !bench.done() && n < max_ticks {
        let a = bench.tick(n * tick, b_prev);
        b_prev = dev(a_prev);
        a_prev = a;
        n += 1;
    }
    let v = bench.finish();
    let out = if n >= max_ticks { Err(format!("no end after {max_ticks} ticks")) } else { bench.outcome() };
    (v, out)
}
