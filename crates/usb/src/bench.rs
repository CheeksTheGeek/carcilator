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
        3 => Some(Box::new(HsicBench::new(tick, a))),
        5 => Some(Box::new(BcBench::new(tick, a))),
        6 => Some(Box::new(OtgBench::new(tick, a))),
        4 => Some(Box::new(crate::eusb2_bench::EusbBench::new(a))),
        8 => Some(Box::new(crate::eusb2_bench::EusbHsBench::new(a))),
        12 => Some(Box::new(crate::otg_a_bench::OtgABench::new(a))),
        9 => Some(Box::new(crate::eusb2x_bench::RsmBench::new(a))),
        10 => Some(Box::new(crate::eusb2_l0_bench::L0Bench::new(a))),
        11 => Some(Box::new(crate::eusb2_hsw_bench::HswBench::new(a))),
        13 => Some(Box::new(crate::eusb2_v2_bench::V2Bench::new(a))),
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
                if let Some((t1, ok, ep, addr)) = self.tok_due
                    && now >= t1 {
                        inp.tok_v = true;
                        inp.tok_in = true;
                        inp.tok_addr = addr;
                        inp.tok_ep = ep;
                        inp.tok_crc_ok = ok;
                        self.tok_due = None;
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
        3 => {
            let mut dev = crate::hsic_sim::HsicDevice::new(tick, fault);
            Some(Box::new(move |w| dev.tick(&crate::hsic_sim::HsIn::from_word(w)).to_word()))
        }
        5 => {
            let mut dev = crate::bc::BcDevice::new(fault);
            Some(Box::new(move |w| dev.tick(&crate::bc::BcIn::from_word(w)).to_word()))
        }
        4 => {
            let mut dev = crate::eusb2_sim::EusbPort::new(fault);
            Some(Box::new(move |w| dev.tick(&crate::eusb2_sim::PortIn::from_word(w)).to_word()))
        }
        8 => {
            let mut dev = crate::eusb2_hs::HsDev::new(fault);
            Some(Box::new(move |w| dev.tick(&crate::eusb2_hs::HsIn::from_word(w)).to_word()))
        }
        6 => {
            let mut dev = crate::otg_sim::OtgDevice::new(fault);
            Some(Box::new(move |w| dev.tick(&crate::otg_sim::OtgIn::from_word(w)).to_word()))
        }
        7 => {
            let mut dev = EhsetHost::new(fault);
            Some(Box::new(move |w| dev.tick(&EhIn::from_word(w)).to_word()))
        }
        12 => {
            let mut dev = crate::otg_a_sim::ADevice::new(fault);
            Some(Box::new(move |w| dev.tick(w)))
        }
        9 => {
            let mut dev = crate::eusb2_rsm::RepDevice::new(fault);
            Some(Box::new(move |w| dev.tick(w)))
        }
        10 => {
            let mut dev = crate::eusb2_l0_bench::L0Dev::new(fault);
            Some(Box::new(move |w| dev.tick(w)))
        }
        11 => {
            let mut dev = crate::eusb2_hsw_bench::HswDev::new(fault);
            Some(Box::new(move |w| dev.tick(w)))
        }
        13 => {
            let mut dev = crate::eusb2_v2_bench::TpDev::new(fault);
            Some(Box::new(move |w| dev.tick(w)))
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

// ---------------------------------------------------------------------------------------------------------------------------------
// HSIC
// ---------------------------------------------------------------------------------------------------------------------------------

use crate::hsic::{HsicChecker, HsicEv, Side};
use crate::hsic_sim::{HsOut, HsicDevice, REPLY_BITS};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Hp {
    Pre,
    Enable,
    WaitConn,
    Gap,
    Packet,
    WaitReply,
    // ms scenario
    Reset,
    IdleSusp,
    Resume,
    IdleWake,
    WakeK,
    Idle2,
    AuxDisc,
    AuxGap,
    Reset2,
    BringUp,
    WaitConn2,
    AuxHold,
    Tail,
    Done,
}

/// The host side of an HSIC run against the RTL controller `hsic_dev.sv`. `hsic_ns`: tick = one bit time (2083 ps, exact 6250/3), the
/// discovery, CONNECT, data packets and keepers; `hsic_ms`: tick = 1 us, the reset / suspend / resume / remote wake / AUX disconnect.
/// Plusargs: `+HSIC_MS` selects the ms scenario (tick 1 us), `+SEED=n`, `+HFAULT=n` (1 keeper off late, 2 STROBE 3000 ppm slow, 3 DATA
/// setup 200 ps, 4 DATA rises in IDLE, 11 RESET 9 ms, 12 host resume 19 ms, 13 AUX 0.5 ms, 14 RESET 0.5 ms after AUX, 15 bring-up 2 ms
/// after AUX, 16 AUX held 4 ms after CONNECT, 17 AUX before CONNECT).
pub struct HsicBench {
    chk: HsicChecker,
    ns: bool,
    tick: Ps,
    hf: u64,
    n: u64,
    ph: Hp,
    pc: u64,
    host: (bool, bool, bool),
    last_host: (bool, bool, bool),
    last_dev: (bool, bool, bool),
    dev_slow: bool,
    keeper: bool,
    aux_h: bool,
    wake: bool,
    buf: Vec<(Ps, u32, HsicEv)>,
    seq: u32,
    bus: (bool, bool),
    idle_ticks: u64,
    off_at: Option<u64>,
    on_at: Option<u64>,
    dev_connected: bool,
    dev_seen_connected: bool,
    prev_susp: bool,
    prev_rx: bool,
    dev_pkt_ctx: bool,
    prev_s_change: bool,
    dev_tx_seen: bool,
    pkts: u32,
    plan: Vec<u64>,
    gap: u64,
    rng: periph::Rng,
    t_ce: Option<Ps>,
    conn_events: u32,
    resets: u32,
    suspends: u32,
    wakes: u32,
    replies: u32,
    pkt_bits: u64,
    pkt_start: u64,
    wait_n: u64,
    aux_off_t: Ps,
    finished: bool,
}

impl HsicBench {
    pub fn new(tick: Ps, a: &dyn Args) -> HsicBench {
        let ns = tick < 100_000;
        let hf = a.num("HFAULT").unwrap_or(0);
        let mut rng = periph::Rng::new(a.num("SEED").unwrap_or(1));
        let seeded = a.num("SEED").is_some();
        let plan: Vec<u64> = if ns { (0..3).map(|_| if seeded { 21 + 2 * (rng.next_u64() % 40) } else { 41 }).collect() } else { Vec::new() };
        let gap = if seeded { 10 + rng.next_u64() % 30 } else { 20 };
        HsicBench {
            chk: HsicChecker::new(Rev::LATEST, ns),
            ns,
            tick,
            hf,
            n: 0,
            ph: Hp::Pre,
            pc: 0,
            host: (true, false, false),
            last_host: (false, false, false),
            last_dev: (false, false, false),
            dev_slow: false,
            keeper: false,
            aux_h: false,
            wake: false,
            buf: Vec::new(),
            seq: 0,
            bus: (false, false),
            idle_ticks: 0,
            off_at: None,
            on_at: None,
            dev_connected: false,
            dev_seen_connected: false,
            prev_susp: false,
            prev_rx: false,
            dev_pkt_ctx: false,
            prev_s_change: false,
            dev_tx_seen: false,
            pkts: 0,
            plan,
            gap,
            rng,
            t_ce: None,
            conn_events: 0,
            resets: 0,
            suspends: 0,
            wakes: 0,
            replies: 0,
            pkt_bits: 0,
            pkt_start: 0,
            wait_n: 0,
            aux_off_t: 0,
            finished: false,
        }
    }

    /// Time of tick `n` in ps.
    fn tm(&self, n: u64) -> Ps {
        if self.ns { n * 6250 / 3 } else { n * self.tick }
    }

    fn half(&self) -> Ps {
        if self.ns { 1042 } else { 0 }
    }

    fn push(&mut self, t: Ps, e: HsicEv) {
        self.seq += 1;
        self.buf.push((t, self.seq, e));
    }

    /// Events for a side's pin change: DATA moves half a bit before the STROBE edge (centred), both at once otherwise.
    #[allow(clippy::too_many_arguments)]
    fn drive_ev(&mut self, side: Side, old: (bool, bool, bool), new: (bool, bool, bool), t: Ps, setup: Ps, stretch_ppm: i64, t0: Ps) {
        if old == new {
            return;
        }
        let st = |x: Ps| t0 + ((x - t0.min(x)) as i128 * (1_000_000 + i128::from(stretch_ppm)) / 1_000_000) as Ps;
        let (t_s, t_d) = if stretch_ppm != 0 { (st(t), st(t).saturating_sub(setup)) } else { (t, t.saturating_sub(setup)) };
        // the analog edges of the pins that change (30 % - 70 % crossing times, defined here: 500 ps nominal at VDD 1.2 V)
        if new.0 {
            let slow = if side == Side::Host { self.hf == 18 } else { self.dev_slow };
            let rise_ps = if slow { 700 } else { 500 };
            let vdd_mv = if side == Side::Host && self.hf == 19 { 1_400 } else { 1_200 };
            if !old.0 || new.1 != old.1 {
                self.push(t_s, HsicEv::Edge { t: t_s, strobe: true, rise_ps, vdd_mv });
            }
            if !old.0 || new.2 != old.2 {
                let td = if new.0 && old.0 && new.2 != old.2 && setup > 0 { t_d } else { t_s };
                self.push(td, HsicEv::Edge { t: td, strobe: false, rise_ps, vdd_mv });
            }
        }
        if new.0 && old.0 && new.2 != old.2 && setup > 0 {
            self.push(t_d, HsicEv::Drive { t: t_d, side, oe: true, s: old.1, d: new.2 });
            if new.1 != old.1 {
                self.push(t_s, HsicEv::Drive { t: t_s, side, oe: true, s: new.1, d: new.2 });
            }
        } else {
            self.push(t_s, HsicEv::Drive { t: t_s, side, oe: new.0, s: new.1, d: new.2 });
        }
    }
}

impl TickBench for HsicBench {
    fn tick(&mut self, _now: Ps, b: u32) -> u32 {
        let out = HsOut::from_word(b);
        let n = self.n;
        self.n += 1;
        let t_now = self.tm(n);
        let dev_t = self.tm(n.saturating_sub(1));
        let half = self.half();
        // the device's registered output of the previous tick
        let dev = (out.oe, out.s, out.d);
        self.dev_slow = out.slow;
        let s_changed = dev.1 != self.last_dev.1 || dev.0 != self.last_dev.0;
        if dev != self.last_dev {
            let stretch = 0;
            let ctx = if self.dev_pkt_ctx { half } else { 0 };
            self.drive_ev(Side::Dev, self.last_dev, dev, dev_t, ctx, stretch, 0);
            // end of CONNECT: DATA falls as IDLE starts
            if self.last_dev == (true, false, true) && dev == (true, true, false) {
                self.t_ce = Some(dev_t);
                self.conn_events += 1;
            }
            if self.last_dev.0 && !dev.0 && self.dev_tx_seen {
                // the reply is over
            }
            self.last_dev = dev;
        }
        // a data packet is under way once STROBE changed in two consecutive ticks
        self.dev_pkt_ctx = s_changed && self.prev_s_change;
        self.prev_s_change = s_changed;
        if out.connected && !self.dev_connected {
            self.dev_seen_connected = true;
        }
        self.dev_connected = out.connected;
        if out.suspended && !self.prev_susp {
            self.suspends += 1;
            self.push(dev_t, HsicEv::Suspend { t: dev_t });
        }
        self.prev_susp = out.suspended;
        if self.prev_rx && !out.rx_active {
            // the controller received a packet end: a reply follows
        }
        self.prev_rx = out.rx_active;
        // keepers (ns): off one bit after the bus left IDLE, on three bits after it returned (a host that cannot do this keeps them on)
        if let Some(t) = self.off_at
            && n >= t && self.keeper {
                self.keeper = false;
                self.off_at = None;
                self.push(t_now, HsicEv::Keeper { t: t_now, on: false });
            }
        if let Some(t) = self.on_at
            && n >= t && !self.keeper {
                self.keeper = true;
                self.on_at = None;
                self.push(t_now, HsicEv::Keeper { t: t_now, on: true });
            }
        self.script(n, t_now, out, dev_t);
        // the resolved bus the controller sees (host drive, else device drive, else the keepers)
        let hd = self.host;
        let bus = if hd.0 {
            (hd.1, hd.2)
        } else if dev.0 {
            (dev.1, dev.2)
        } else if self.keeper {
            (true, false)
        } else {
            self.bus
        };
        self.bus = bus;
        let idle = bus == (true, false);
        self.idle_ticks = if idle { self.idle_ticks + 1 } else { 0 };
        if self.ns && self.keeper && !idle && self.off_at.is_none() && self.dev_seen_connected_or_enabled() {
            self.off_at = Some(n + if self.hf == 1 { 4 } else { 1 });
        }
        if self.ns && !self.keeper && self.idle_ticks == 2 && self.on_at.is_none() && self.ph != Hp::Pre {
            self.on_at = Some(n + 1);
        }
        // flush: nothing can still be produced earlier than t_now - 1 tick - half
        let horizon = t_now.saturating_sub(self.tick + 4_000);
        self.flush(horizon);
        
        u32::from(self.host.0) | (u32::from(self.host.1) << 1) | (u32::from(self.host.2) << 2) | (u32::from(self.aux_h) << 3) | (u32::from(self.keeper) << 4) | (u32::from(self.bus.0) << 8) | (u32::from(self.bus.1) << 9) | (1 << 10) | (u32::from(self.aux_h) << 11) | (u32::from(self.wake) << 12)
    }
    fn done(&self) -> bool {
        self.ph == Hp::Done
    }
    fn finish(&mut self) -> Vec<Viol> {
        self.finished = true;
        self.flush(Ps::MAX);
        let end = self.tm(self.n);
        self.chk.finish(end);
        self.chk.violations().iter().map(viol).collect()
    }
    fn outcome(&self) -> Result<String, String> {
        let c = &self.chk;
        if !self.dev_seen_connected {
            return Err("the controller never connected".into());
        }
        if self.ns {
            Ok(format!("mode=hsic_ns connects={} packets={} replies={} tick_ps={}", c.connects, c.packets, self.replies, self.tick))
        } else {
            Ok(format!("mode=hsic_ms connects={} resets={} resumes={} dev_resumes={} suspends={} disconnects={}", c.connects, c.resets, c.resumes, c.dev_resumes, c.suspends, c.disconnects))
        }
    }
}

impl HsicBench {
    fn dev_seen_connected_or_enabled(&self) -> bool {
        self.ph != Hp::Pre && self.ph != Hp::Enable
    }

    fn flush(&mut self, horizon: Ps) {
        let mut ready: Vec<(Ps, u32, HsicEv)> = Vec::new();
        let mut keep: Vec<(Ps, u32, HsicEv)> = Vec::new();
        for e in self.buf.drain(..) {
            if e.0 <= horizon { ready.push(e) } else { keep.push(e) }
        }
        self.buf = keep;
        ready.sort_by_key(|e| (e.0, e.1));
        for (_, _, e) in ready {
            if std::env::var_os("HSIC_EV").is_some() {
                eprintln!("EV {e:?}");
            }
            self.chk.ev(&e);
        }
    }

    fn set_host(&mut self, t: Ps, new: (bool, bool, bool), setup: Ps, ppm: i64, t0: Ps) {
        let old = self.last_host;
        self.drive_ev(Side::Host, old, new, t, setup, ppm, t0);
        self.last_host = new;
        self.host = new;
    }

    fn script(&mut self, n: u64, t: Ps, out: HsOut, dev_t: Ps) {
        let half = self.half();
        self.pc += 1;
        let _ = dev_t;
        match self.ph {
            Hp::Pre => {
                if self.pc == 1 {
                    self.set_host(t, (false, false, false), 0, 0, 0);
                    if self.hf == 17 {
                        self.aux_h = true;
                        self.push(t, HsicEv::Aux { t, side: Side::Host, level: true });
                    }
                }
                let pre = if self.hf == 17 { 1_500 } else if self.ns { 20 } else { 100 };
                if self.pc >= pre {
                    if self.aux_h {
                        self.aux_h = false;
                        self.push(t, HsicEv::Aux { t, side: Side::Host, level: false });
                    }
                    self.set_host(t, (true, true, false), 0, 0, 0);
                    self.ph = Hp::Enable;
                    self.pc = 0;
                }
            }
            Hp::Enable => {
                let len = if self.ns { 6 } else { 5 };
                if self.pc >= len {
                    self.set_host(t, (false, true, false), 0, 0, 0);
                    self.keeper = true;
                    self.push(t, HsicEv::Keeper { t, on: true });
                    self.ph = Hp::WaitConn;
                    self.pc = 0;
                }
            }
            Hp::WaitConn => {
                if out.connected && self.pc > 4 {
                    self.ph = if self.ns { Hp::Gap } else { Hp::Reset };
                    self.pc = 0;
                } else if self.pc > 2_000 {
                    self.ph = Hp::Done;
                }
            }
            Hp::Gap => {
                if self.pc >= self.gap {
                    self.ph = Hp::Packet;
                    self.pc = 0;
                    self.pkt_bits = self.plan.get(self.pkts as usize).copied().unwrap_or(41);
                    self.pkt_start = n;
                    self.dev_tx_seen = false;
                }
            }
            Hp::Packet => {
                // tick pc-1 = 0: the start edge; bit j at tick j; then IDLE for 5 ticks
                let j = self.pc - 1;
                let bits = self.pkt_bits;
                let t0 = self.tm(self.pkt_start);
                let (ppm, setup) = (if self.hf == 2 { 3000 } else { 0 }, if self.hf == 3 { 200 } else { half });
                if j == 0 && self.hf == 4 {
                    // DATA rises while STROBE is high, then the start follows
                    self.set_host(t, (true, true, true), 0, 0, 0);
                } else if j == 0 {
                    self.set_host(t, (true, false, false), 0, 0, 0);
                } else if j <= bits {
                    let v = (true, j % 2 == 1, HsicDevice::pattern(j));
                    self.set_host(t, v, setup, ppm, t0);
                } else if j <= bits + 5 {
                    let v = (true, true, false);
                    self.set_host(t, v, setup, ppm, t0);
                } else {
                    self.set_host(t, (false, true, false), 0, 0, 0);
                    self.ph = Hp::WaitReply;
                    self.pc = 0;
                    self.wait_n = 0;
                }
            }
            Hp::WaitReply => {
                if out.oe {
                    self.dev_tx_seen = true;
                }
                self.wait_n += 1;
                let replied = self.dev_tx_seen && !out.oe;
                if replied || self.wait_n > 400 {
                    if replied {
                        self.replies += 1;
                    }
                    self.pkts += 1;
                    self.ph = if self.pkts >= 3 || self.wait_n > 400 { Hp::Tail } else { Hp::Gap };
                    self.pc = 0;
                    let _ = REPLY_BITS;
                    self.gap = 20 + self.rng.next_u64() % 30;
                }
            }
            Hp::Tail => {
                if self.pc >= 60 {
                    self.ph = Hp::Done;
                }
            }
            // ---- the ms scenario (tick 1 us) ----
            Hp::Reset => {
                let len = if self.hf == 11 { 9_000 } else { 10_000 };
                if self.pc == 1 {
                    self.set_host(t, (true, false, false), 0, 0, 0);
                    self.resets += 1;
                }
                if self.pc > len {
                    self.set_host(t, (true, true, false), 0, 0, 0);
                    self.ph = Hp::IdleSusp;
                    self.pc = 0;
                }
            }
            Hp::IdleSusp => {
                if self.pc == 6 {
                    self.set_host(t, (false, true, false), 0, 0, 0);
                }
                if self.pc >= 4_500 {
                    self.ph = Hp::Resume;
                    self.pc = 0;
                }
            }
            Hp::Resume => {
                let len = if self.hf == 12 { 19_000 } else { 20_000 };
                if self.pc == 1 {
                    self.set_host(t, (true, false, true), 0, 0, 0);
                }
                if self.pc > len {
                    self.set_host(t, (true, true, false), 0, 0, 0);
                    self.ph = Hp::IdleWake;
                    self.pc = 0;
                }
            }
            Hp::IdleWake => {
                if self.pc == 6 {
                    self.set_host(t, (false, true, false), 0, 0, 0);
                }
                if self.pc >= 4_200 {
                    self.wake = true;
                }
                if self.wake && out.oe && !out.s && out.d {
                    self.wake = false;
                    self.wakes += 1;
                    self.ph = Hp::WakeK;
                    self.pc = 0;
                }
                if self.pc > 9_000 {
                    self.ph = Hp::Idle2;
                    self.pc = 0;
                }
            }
            Hp::WakeK => {
                // the host takes over 2 ms into the device's K and drives 20 ms
                if self.pc == 2_000 {
                    self.set_host(t, (true, false, true), 0, 0, 0);
                }
                if self.pc == 22_000 {
                    self.set_host(t, (true, true, false), 0, 0, 0);
                }
                if self.pc == 22_006 {
                    self.set_host(t, (false, true, false), 0, 0, 0);
                    self.ph = Hp::Idle2;
                    self.pc = 0;
                }
            }
            Hp::Idle2 => {
                if self.pc >= 1_000 {
                    self.ph = Hp::AuxDisc;
                    self.pc = 0;
                }
            }
            Hp::AuxDisc => {
                let len = if self.hf == 13 { 500 } else { 1_500 };
                if self.pc == 1 {
                    self.aux_h = true;
                    self.push(t, HsicEv::Aux { t, side: Side::Host, level: true });
                }
                if self.pc > len {
                    self.aux_h = false;
                    self.aux_off_t = t;
                    self.push(t, HsicEv::Aux { t, side: Side::Host, level: false });
                    self.ph = Hp::AuxGap;
                    self.pc = 0;
                }
            }
            Hp::AuxGap => {
                let gap = if self.hf == 14 { 500 } else { 1_500 };
                if self.hf == 15 {
                    // no RESET: the bring-up comes 2 ms after the AUX that ended the disconnect
                    if self.pc >= 2_000 {
                        self.ph = Hp::BringUp;
                        self.pc = 0;
                    }
                } else if self.pc >= gap {
                    self.ph = Hp::Reset2;
                    self.pc = 0;
                }
            }
            Hp::Reset2 => {
                if self.pc == 1 {
                    self.set_host(t, (true, false, false), 0, 0, 0);
                    self.resets += 1;
                }
                // RESET lasts 10 ms; the bring-up follows at least 5 ms after the AUX that ended the disconnect
                if self.pc > 10_000 {
                    self.set_host(t, (true, true, false), 0, 0, 0);
                    self.ph = Hp::BringUp;
                    self.pc = 0;
                }
            }
            Hp::BringUp => {
                if self.pc == 1 {
                    self.aux_h = true;
                    self.push(t, HsicEv::Aux { t, side: Side::Host, level: true });
                    self.set_host(t, (true, true, false), 0, 0, 0);
                    self.t_ce = None;
                }
                if self.pc == 6 {
                    self.set_host(t, (false, true, false), 0, 0, 0);
                    self.ph = Hp::WaitConn2;
                    self.pc = 0;
                }
            }
            Hp::WaitConn2 => {
                if let Some(ce) = self.t_ce {
                    let hold = if self.hf == 16 { 4_000 } else { 1_000 } * 1_000_000;
                    self.ph = Hp::AuxHold;
                    self.aux_off_t = ce + hold;
                } else if self.pc > 3_000 {
                    self.ph = Hp::Done;
                }
            }
            Hp::AuxHold => {
                if t >= self.aux_off_t {
                    self.aux_h = false;
                    self.push(t, HsicEv::Aux { t, side: Side::Host, level: false });
                    self.ph = Hp::Tail;
                    self.pc = 0;
                }
            }
            Hp::Done => {}
        }
    }
}

// ---------------------------------------------------------------------------------------------------------------------------------
// Battery Charging 1.2 detection
// ---------------------------------------------------------------------------------------------------------------------------------

use crate::bc::{BcChecker, BcEv, BcIn, BcOut, PortKind};
use crate::connect::{Battery, ConnCfg, ConnChecker, ConnEv};

/// The charging port (SDP / CDP / DCP) around the RTL portable device `bc_pd.sv`; tick = 1 ms. Plusargs: `+BC_KIND=n` (1 SDP, 2 CDP, 3
/// DCP; default 2), `+BC_NOCONTACT`, `+BC_CONTACT_AT=ms`, `+BC_RESTART` (the PD disconnects and detects again), `+SEED=n`, `+HFAULT=n`
/// (1 CDP VDM_SRC 30 ms late, 2 CDP removes VDM_SRC 30 ms late, 3 CDP drops IDP_SINK 15 ms after the connect, 4 the host resets the PD 50
/// ms after the connect).
pub struct BcBench {
    bc: BcChecker,
    cc: ConnChecker,
    tick: Ps,
    kind: u8,
    contact: bool,
    contact_at: u64,
    restart: bool,
    hf: u64,
    n: u64,
    vbus_at: u64,
    last: BcOut,
    last_in: BcIn,
    cdp_vdm: bool,
    vdp_since: Option<u64>,
    vdp_off_since: Option<u64>,
    sink_off_at: Option<u64>,
    sink_on: bool,
    connect_n: Option<u64>,
    reset_sent: bool,
    configured: bool,
    idle: bool,
    restart_sent: bool,
    restart_hold: bool,
    done_n: Option<u64>,
    declared: Option<u8>,
    finished: bool,
}

impl BcBench {
    pub fn new(tick: Ps, a: &dyn Args) -> BcBench {
        let mut r = periph::Rng::new(a.num("SEED").unwrap_or(1));
        let seeded = a.num("SEED").is_some();
        let kind = match (a.num("BC_KIND"), seeded) {
            (Some(k), _) => k as u8,
            (None, true) => 1 + (r.next_u64() % 3) as u8,
            _ => 2,
        };
        let contact_at = a.num("BC_CONTACT_AT").unwrap_or(if seeded { r.next_u64() % 60 } else { 3 });
        BcBench {
            bc: BcChecker::new(),
            cc: ConnChecker::new(ConnCfg::new(Rev::LATEST, Battery::Good)),
            tick,
            kind,
            contact: !a.flag("BC_NOCONTACT"),
            contact_at,
            restart: a.flag("BC_RESTART"),
            hf: a.num("HFAULT").unwrap_or(0),
            n: 0,
            vbus_at: 5,
            last: BcOut::default(),
            last_in: BcIn::default(),
            cdp_vdm: false,
            vdp_since: None,
            vdp_off_since: None,
            sink_off_at: None,
            sink_on: false,
            connect_n: None,
            reset_sent: false,
            configured: false,
            idle: false,
            restart_sent: false,
            restart_hold: false,
            done_n: None,
            declared: None,
            finished: false,
        }
    }

    fn ms(&self, n: u64) -> Ps {
        n * self.tick
    }
}

impl TickBench for BcBench {
    fn tick(&mut self, now: Ps, b: u32) -> u32 {
        let out = BcOut::from_word(b);
        let n = self.n;
        self.n += 1;
        let dev_t = now.saturating_sub(self.tick);
        let vbus = n >= self.vbus_at;
        if n == self.vbus_at {
            self.bc.ev(&BcEv::Vbus { t: now, valid: true });
            self.cc.ev(&ConnEv::Vbus { t: now, valid: true });
            self.cc.ev(&ConnEv::Draw { t: now, ua: 1_000 });
        }
        // the PD's outputs of the previous tick
        let l = self.last;
        // simultaneous changes: sources going off come before sources going on
        let mut ch: Vec<(bool, u8)> = Vec::new();
        if out.dcd != l.dcd {
            ch.push((out.dcd, 0));
        }
        if out.vdp != l.vdp {
            ch.push((out.vdp, 1));
        }
        if out.vdm != l.vdm {
            ch.push((out.vdm, 2));
        }
        ch.sort_by_key(|c| c.0);
        for (on, which) in ch {
            match which {
                0 => self.bc.ev(&BcEv::Dcd { t: dev_t, on }),
                1 => {
                    self.bc.ev(&BcEv::Vdp { t: dev_t, on });
                    self.bc.ev(&BcEv::PortDpAbove { t: dev_t, above: on });
                    if on {
                        self.vdp_since = Some(n);
                        self.vdp_off_since = None;
                    } else {
                        self.vdp_since = None;
                        self.vdp_off_since = Some(n);
                    }
                }
                _ => {
                    self.bc.ev(&BcEv::Vdm { t: dev_t, on });
                    if on && self.kind == 2 {
                        self.sink_on = true;
                        self.bc.ev(&BcEv::PortIdpSink { t: dev_t, on: true });
                    }
                }
            }
        }
        if out.sample_dm {
            self.bc.ev(&BcEv::SampleDm { t: dev_t, hi: self.last_in.dm_above });
        }
        if out.sample_dp {
            self.bc.ev(&BcEv::SampleDp { t: dev_t, hi: self.last_in.dp_above });
        }
        if out.decl_v {
            let kind = match out.decl {
                1 => PortKind::Sdp,
                2 => PortKind::Cdp,
                _ => PortKind::Dcp,
            };
            self.declared = Some(out.decl);
            self.bc.ev(&BcEv::Declare { t: dev_t, kind });
        }
        if out.pullup != l.pullup {
            self.bc.ev(&BcEv::Pullup { t: dev_t, on: out.pullup });
            if out.pullup {
                self.cc.ev(&ConnEv::Connect { t: dev_t });
                self.connect_n = Some(n);
                self.configured = false;
                self.idle = false;
                self.reset_sent = false;
                if self.kind == 2 {
                    self.sink_off_at = Some(n + if self.hf == 3 { 15 } else { 5 });
                }
            } else {
                // the PD starts a new session: the connect clocks restart
                self.cc.ev(&ConnEv::Disconnect { t: dev_t });
                self.cc.ev(&ConnEv::Vbus { t: dev_t, valid: true });
                self.connect_n = None;
                self.restart_hold = false;
            }
        }
        if out.draw != l.draw {
            let ua = [1_000, 100_000, 400_000, 400_000][usize::from(out.draw & 3)];
            self.cc.ev(&ConnEv::Draw { t: dev_t, ua });
        }
        self.last = out;
        // the CDP's VDM_SRC: after TVDMSRC_EN (10 ms; 30 ms with the fault) of D+ above VDAT_REF, removed TVDMSRC_DIS after
        if self.kind == 2 {
            let en = if self.hf == 1 { 30 } else { 10 };
            let dis = if self.hf == 2 { 30 } else { 10 };
            if !self.cdp_vdm && self.vdp_since.is_some_and(|s| n >= s + en) {
                self.cdp_vdm = true;
                self.bc.ev(&BcEv::PortVdm { t: now, on: true });
            }
            if self.cdp_vdm && self.vdp_off_since.is_some_and(|s| n >= s + dis) {
                self.cdp_vdm = false;
                self.bc.ev(&BcEv::PortVdm { t: now, on: false });
            }
            if let Some(t) = self.sink_off_at
                && n >= t && self.sink_on {
                    self.sink_on = false;
                    self.sink_off_at = None;
                    self.bc.ev(&BcEv::PortIdpSink { t: now, on: false });
                }
        }
        // the host's side after the connect: debounce, reset, configure, idle
        if let Some(c) = self.connect_n {
            let dt = n - c;
            if !self.reset_sent && dt >= if self.hf == 4 { 50 } else { 100 } {
                self.reset_sent = true;
                self.cc.ev(&ConnEv::ResetStart { t: now });
            }
            if !self.configured && dt >= 300 {
                self.configured = true;
                self.cc.ev(&ConnEv::Configured { t: now });
            }
            if !self.idle && dt >= 1_100 {
                self.idle = true;
                self.cc.ev(&ConnEv::BusIdle { t: now });
            }
            if self.restart && !self.restart_sent && dt >= 150 && !self.idle {
                self.restart_sent = true;
                self.restart_hold = true;
            }
            if dt >= 1_200 && self.done_n.is_none() && !(self.restart && !self.restart_sent) {
                self.done_n = Some(n);
            }
        }
        // restart: the PD disconnects, detects again; after the second connect the run ends the same way
        if self.n > 6_000 && self.done_n.is_none() {
            self.done_n = Some(n);
        }
        // the port's comparators for the next tick
        let dp_low = self.contact && n >= self.vbus_at + self.contact_at && out.dcd;
        let dm_above = out.vdp && (self.kind == 3 || (self.kind == 2 && self.cdp_vdm));
        let dp_above = out.vdm && self.kind == 3;
        let inp = BcIn { vbus, dp_low, dm_above, dp_above, configured: self.configured, idle: self.idle, restart: self.restart_hold };
        if dp_low != self.last_in.dp_low {
            self.bc.ev(&BcEv::DpLow { t: now, low: dp_low });
        }
        self.last_in = inp;
        inp.to_word()
    }
    fn done(&self) -> bool {
        self.done_n.is_some_and(|d| self.n > d + 3)
    }
    fn finish(&mut self) -> Vec<Viol> {
        self.finished = true;
        let end = self.n * self.tick;
        self.bc.finish(end);
        self.cc.finish(end);
        let mut v: Vec<Viol> = self.bc.violations().iter().map(viol).collect();
        v.extend(self.cc.violations().iter().map(viol));
        v
    }
    fn outcome(&self) -> Result<String, String> {
        let _ = self.ms(0);
        match self.declared {
            None => Err("the PD never declared a port type".into()),
            Some(d) => Ok(format!("mode=bc kind={d} detections={} declares={} restarts={} connects={}", self.bc.detections, self.bc.declares, self.bc.restarts, self.cc.connects)),
        }
    }
}


// ---------------------------------------------------------------------------------------------------------------------------------
// OTG
// ---------------------------------------------------------------------------------------------------------------------------------

use crate::otg::{OtgChecker, OtgEv, Side as OSide};
use crate::otg_sim::{OtgIn, OtgOut};

/// The A-device and the bus around the RTL B-device `otg_b.sv`; tick = 100 us. Scenarios (`+OTG_SCEN=n`): 1 SRP then HNP (default), 2 the
/// B-device's ADP probing and the attach of an A-device, 3 an A-device's ADP probing. Plusargs: `+OTG_NORESP` (the A-device never answers
/// SRP), `+OTG_NOCONNECT` (the B-device does not connect), `+OTG_NOHNP` (the A-device never answers the HNP request), `+OTG_SMALL` (an ADP change of 150 nF), `+SEED=n`, `+HFAULT=n` (1 SRP answered
/// after 5.2 s, 2 VBUS rises in 150 ms, 3 the A-device gives up waiting for the connect after 0.5 s, 4 pull-up 200 ms after the HNP SE0,
/// 5 pull-up off after 100 ms of idle J, 6 resume 100 ms after the suspend, 7 ADP probing starts 300 ms after the session end, 8 A probes
/// every 1.2 s, 9 attached device of 500 nF, 10 VBUS 500 ms after the ADP change, 11 a bad OTG descriptor).
pub struct OtgBench {
    chk: OtgChecker,
    tick: Ps,
    scen: u8,
    hf: u64,
    no_resp: bool,
    no_connect: bool,
    no_hnp: bool,
    small: bool,
    n: u64,
    last: OtgOut,
    // bus state
    vbus: bool,
    se0: bool,
    dp_high: bool,
    idle: bool,
    hnp_en: bool,
    req_srp: bool,
    req_host: bool,
    cap: u32,
    // script
    pulse_start: Option<u64>,
    respond_at: Option<u64>,
    vbus_rise_at: Option<u64>,
    connected_n: Option<u64>,
    hnp_phase: u8,
    hnp_t: u64,
    attach_at: u64,
    attached: bool,
    probe_n: u32,
    a_probe_t: Ps,
    a_probes: u32,
    a_session_end_n: u64,
    a_adp_start_n: u64,
    a_change_vbus_at: Option<u64>,
    done_at: Option<u64>,
    srp_fails: u32,
    hnps: u32,
    pulses: u32,
    seed_extra: u64,
    resp_ticks: u64,
    rise_ticks: u64,
    acon_ticks: u64,
    bidl_ticks: u64,
    a_period: u64,
    a_react: u64,
}

impl OtgBench {
    pub fn new(tick: Ps, a: &dyn Args) -> OtgBench {
        let mut r = periph::Rng::new(a.num("SEED").unwrap_or(1));
        let seeded = a.num("SEED").is_some();
        let scen = a.num("OTG_SCEN").unwrap_or(if seeded { 1 + r.next_u64() % 3 } else { 1 }) as u8;
        let extra = if seeded { r.next_u64() % 400 } else { 0 };
        OtgBench {
            chk: OtgChecker::new(),
            tick,
            scen,
            hf: a.num("HFAULT").unwrap_or(0),
            no_resp: a.flag("OTG_NORESP"),
            no_connect: a.flag("OTG_NOCONNECT"),
            no_hnp: a.flag("OTG_NOHNP"),
            small: a.flag("OTG_SMALL"),
            n: 0,
            last: OtgOut::default(),
            vbus: false,
            se0: true,
            dp_high: false,
            idle: false,
            hnp_en: false,
            req_srp: false,
            req_host: false,
            cap: 5_000,
            pulse_start: None,
            respond_at: None,
            vbus_rise_at: None,
            connected_n: None,
            hnp_phase: 0,
            hnp_t: 0,
            attach_at: 52_000,
            attached: false,
            probe_n: 0,
            a_probe_t: 0,
            a_probes: 0,
            a_session_end_n: 100,
            a_adp_start_n: 0,
            a_change_vbus_at: None,
            done_at: None,
            srp_fails: 0,
            hnps: 0,
            pulses: 0,
            seed_extra: extra,
            resp_ticks: if seeded { 500 + r.next_u64() % 44_000 } else { 3_000 },
            rise_ticks: if seeded { 50 + r.next_u64() % 900 } else { 200 },
            acon_ticks: if seeded { 50 + r.next_u64() % 1_300 } else { 200 },
            bidl_ticks: if seeded { 1_600 + r.next_u64() % 350 } else { 1_700 },
            a_period: if seeded { 13_700 + r.next_u64() % 4_500 } else { 16_000 },
            a_react: if seeded { 200 + r.next_u64() % 1_700 } else { 1_000 },
        }
    }

    fn t(&self, n: u64) -> Ps {
        n * self.tick
    }
}

impl TickBench for OtgBench {
    fn tick(&mut self, now: Ps, b: u32) -> u32 {
        let out = OtgOut::from_word(b);
        let n = self.n;
        self.n += 1;
        let dev_t = now.saturating_sub(self.tick);
        let l = self.last;
        if n == 0 {
            self.chk.ev(&OtgEv::Se0 { t: 0, on: true });
            self.chk.ev(&OtgEv::Vbus { t: 0, above: false });
            if self.no_connect {
                self.chk.ev(&OtgEv::BAbsent { t: 0 });
            }
            if self.hf == 11 {
                self.chk.descriptor(&[5, 9, 0x02, 0x00, 0x02], 0);
            } else {
                self.chk.descriptor(&[5, 9, 0x07, 0x00, 0x02], 0);
            }
        }
        // the B-device's outputs of the previous tick
        if out.bpull != l.bpull {
            self.chk.ev(&OtgEv::BPullup { t: dev_t, on: out.bpull });
            if out.bpull && !self.vbus {
                self.pulse_start = Some(n);
                self.pulses += 1;
            } else if !out.bpull && self.pulse_start.is_some() {
                // SRP pulse over: the A-device answers
                self.pulse_start = None;
                if !self.no_resp && self.scen != 3 {
                    self.respond_at = Some(n + if self.hf == 1 { 52_000 } else { self.resp_ticks });
                }
            }
            if !out.bpull && self.hnp_phase == 2 {
                // the HNP request: SE0 on the bus, the A-device reacts
                self.se0 = true;
                self.chk.ev(&OtgEv::Se0 { t: dev_t, on: true });
                self.hnp_t = n + if self.hf == 4 { 1_530 } else { self.acon_ticks };
                self.hnp_phase = 3;
                self.hnps += 1;
            }
        }
        if out.sample && !l.sample {
            self.chk.ev(&OtgEv::Sample { t: dev_t, side: OSide::B });
        }
        if out.srp_fail {
            self.srp_fails += 1;
            self.chk.ev(&OtgEv::SrpFailed { t: dev_t });
            self.done_at = Some(n + 100);
        }
        if out.hnp_fail {
            self.req_host = false;
            self.chk.ev(&OtgEv::HnpFailed { t: dev_t });
        }
        if out.probe {
            self.probe_n += 1;
            let cap = self.cap;
            self.chk.ev(&OtgEv::AdpProbe { t: dev_t, side: OSide::B, cap_nf: cap });
        }
        if out.breset && !l.breset {
            self.chk.ev(&OtgEv::BReset { t: dev_t });
            self.chk.ev(&OtgEv::Idle { t: dev_t, idle: false });
            self.idle = false;
            self.dp_high = true;
            self.hnp_phase = 5;
        }
        if out.breset && !l.breset {
            // nothing more
        }
        if !out.breset && l.breset {
            // B host activity: after the reset the bus goes idle 50 ms later
            self.hnp_t = n + 500;
        }
        if out.connected && !l.connected {
            self.connected_n = Some(n);
            self.chk.ev(&OtgEv::BConnected { t: dev_t });
        }
        self.last = out;
        // the ADP capacitance the controller reads one tick after its probe
        let cap_nf = self.cap;
        self.script(n, now, out);
        let i = OtgIn { vbus: self.vbus, se0: self.se0, dp_high: self.dp_high, idle: self.idle, hnp_en: self.hnp_en, req_srp: self.req_srp, req_host: self.req_host, no_connect: self.no_connect, cap_nf };
        i.to_word()
    }
    fn done(&self) -> bool {
        self.done_at.is_some_and(|d| self.n > d)
    }
    fn finish(&mut self) -> Vec<Viol> {
        self.chk.finish(self.n * self.tick);
        self.chk.violations().iter().map(viol).collect()
    }
    fn outcome(&self) -> Result<String, String> {
        let c = &self.chk;
        Ok(format!("mode=otg scen={} srp_pulses={} hnps={} probes={} adp_changes={} srp_fails={}", self.scen, c.srp_pulses, c.hnps, c.probes, c.adp_changes, self.srp_fails))
    }
}

impl OtgBench {
    fn script(&mut self, n: u64, now: Ps, out: OtgOut) {
        let t = |s: &Self, k: u64| s.t(k);
        let _ = t;
        match self.scen {
            1 => {
                if n == 100 {
                    self.req_srp = true;
                }
                if self.respond_at == Some(n) {
                    self.respond_at = None;
                    self.chk.ev(&OtgEv::AVbusOn { t: now });
                    self.vbus_rise_at = Some(n + if self.hf == 2 { 1_500 } else { self.rise_ticks });
                    self.req_srp = false;
                }
                if self.vbus_rise_at == Some(n) {
                    self.vbus_rise_at = None;
                    self.vbus = true;
                    self.se0 = false;
                    self.chk.ev(&OtgEv::Se0 { t: now, on: false });
                    self.chk.ev(&OtgEv::Vbus { t: now, above: true });
                    if self.no_connect {
                        self.done_at = Some(n + if self.hf == 3 { 5 } else { 20_000 });
                        self.hnp_phase = 9;
                        self.hnp_t = n + if self.hf == 3 { 5 } else { 20_000 };
                    }
                }
                if self.no_connect && self.hnp_phase == 9 && n == self.hnp_t {
                    self.chk.ev(&OtgEv::AEndSession { t: now });
                    self.hnp_phase = 10;
                }
                // HNP: 200 ms after the connect the A-device enables it and suspends the bus 50 ms later
                if let Some(c) = self.connected_n {
                    if self.hnp_phase == 0 && n == c + 2_000 {
                        self.hnp_en = true;
                        self.chk.ev(&OtgEv::HnpEnabled { t: now });
                    }
                    if self.hnp_phase == 0 && n == c + 2_500 {
                        self.idle = true;
                        self.req_host = true;
                        self.hnp_phase = 2;
                        self.chk.ev(&OtgEv::Idle { t: now, idle: true });
                    }
                    if self.hf == 6 && n == c + 2_700 {
                        self.chk.ev(&OtgEv::AResume { t: now });
                    }
                }
                if self.hnp_phase == 3 && n == self.hnp_t {
                    // the A-device turns on its D+ pull-up
                    self.hnp_phase = 4;
                    if self.no_hnp {
                        self.done_at = Some(n + 3_000);
                    } else {
                        self.dp_high = true;
                        self.se0 = false;
                        self.chk.ev(&OtgEv::Se0 { t: now, on: false });
                        self.chk.ev(&OtgEv::APullup { t: now, on: true });
                    }
                }
                if self.hnp_phase == 5 && n == self.hnp_t {
                    // the B-device (host) stopped: the bus is idle J; the A-device waits 170 ms (100 ms with the fault)
                    self.idle = true;
                    self.chk.ev(&OtgEv::Idle { t: now, idle: true });
                    self.hnp_t = n + if self.hf == 5 { 1_000 } else { self.bidl_ticks };
                    self.hnp_phase = 6;
                } else if self.hnp_phase == 6 && n == self.hnp_t {
                    self.dp_high = false;
                    self.chk.ev(&OtgEv::APullup { t: now, on: false });
                    self.idle = false;
                    self.hnp_phase = 7;
                    self.hnp_t = n + 400;
                } else if self.hnp_phase == 7 && n == self.hnp_t {
                    self.done_at = Some(n);
                    self.hnp_phase = 8;
                }
                if self.no_resp && self.srp_fails == 0 && n > 100_000 {
                    self.done_at = Some(n);
                }
                let _ = out;
            }
            2 => {
                // the B-device probes every 2 s; at 5.2 s a device (the A-device's VBUS capacitance) is attached
                if !self.attached && n >= self.attach_at + self.seed_extra {
                    self.attached = true;
                    let add = if self.small { 150 } else if self.hf == 9 { 500 } else { 4_000 };
                    self.cap += add;
                    if !self.small {
                        self.chk.ev(&OtgEv::DeviceAttached { t: now, cap_nf: add });
                    }
                }
                if self.respond_at == Some(n) {
                    self.respond_at = None;
                    self.chk.ev(&OtgEv::AVbusOn { t: now });
                    self.vbus_rise_at = Some(n + self.rise_ticks);
                }
                if self.vbus_rise_at == Some(n) {
                    self.vbus_rise_at = None;
                    self.vbus = true;
                    self.se0 = false;
                    self.chk.ev(&OtgEv::Se0 { t: now, on: false });
                    self.chk.ev(&OtgEv::Vbus { t: now, above: true });
                }
                if self.connected_n.is_some_and(|c| n == c + 500) {
                    self.done_at = Some(n);
                }
                if self.attached && self.done_at.is_none() && n > self.attach_at + self.seed_extra + 80_000 {
                    self.done_at = Some(n);
                }
            }
            _ => {
                // an A-device: session ends, it probes every 1.6 s and drives VBUS when the probed capacitance changes
                let _ = out;
                if n == self.a_session_end_n {
                    self.chk.ev(&OtgEv::Vbus { t: now, above: false });
                    self.a_adp_start_n = n + if self.hf == 7 { 3_000 } else { 500 };
                }
                if self.a_adp_start_n != 0 && n == self.a_adp_start_n {
                    self.chk.ev(&OtgEv::AdpStart { t: now });
                    self.a_probe_t = now;
                    self.a_probes = 0;
                }
                if self.a_adp_start_n != 0 && n >= self.a_adp_start_n {
                    let period = if self.hf == 8 { 12_000 } else { self.a_period };
                    if (n - self.a_adp_start_n).is_multiple_of(period) && n > self.a_adp_start_n {
                        self.a_probes += 1;
                        let cap = if self.a_probes >= 4 { 9_000 } else { 5_000 };
                        self.chk.ev(&OtgEv::AdpProbe { t: now, side: OSide::A, cap_nf: cap });
                        if self.a_probes == 4 {
                            self.a_change_vbus_at = Some(n + if self.hf == 10 { 5_000 } else { self.a_react });
                        }
                    }
                }
                if self.a_change_vbus_at == Some(n) {
                    self.a_change_vbus_at = None;
                    self.chk.ev(&OtgEv::AVbusOn { t: now });
                    self.vbus_rise_at = Some(n + self.rise_ticks);
                }
                if self.vbus_rise_at == Some(n) {
                    self.vbus_rise_at = None;
                    self.vbus = true;
                    self.se0 = false;
                    self.chk.ev(&OtgEv::Se0 { t: now, on: false });
                    self.chk.ev(&OtgEv::Vbus { t: now, above: true });
                }
                if self.connected_n.is_some_and(|c| n == c + 500) {
                    self.done_at = Some(n);
                }
                if n > 120_000 && self.done_at.is_none() {
                    self.done_at = Some(n);
                }
            }
        }
    }
}
