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
        let mut sc = if wake { LpmScenario::remote_wake(rev) } else { LpmScenario::standard(rev) };
        let rw = !a.flag("LPM_NORW");
        let enc = if wake { 6 } else { 3 };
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
