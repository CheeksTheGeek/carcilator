// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The tick benches of the eUSB2 additions: `RsmBench` (mode 9, the repeater state machines of chapter 5 against `rtl/usb2x_ref/eusb2_rep.sv`).
//! Plusargs of mode 9: `+RSM_SCEN=n` (1 a host repeater from Default to Lx and back, 2 a peripheral repeater, 3 every (state, event) pair of
//! the machine, 4 random events), `+SEED=n`.

use crate::Ps;
use crate::bench::{Args, TickBench, Viol, viol};
use crate::eusb2_rsm::*;
use std::collections::VecDeque;

pub const RSM_TICK_PS: Ps = 62_500;

pub struct RsmBench {
    chk: RsmChecker,
    scen: u8,
    events: Vec<Ev>,
    pc: usize,
    n: u64,
    hist: VecDeque<Option<Ev>>,
    done_at: Option<u64>,
    failed: Option<String>,
    rng: periph::Rng,
}

fn host_path() -> Vec<Ev> {
    use Ev::*;
    vec![
        CmRap, CmReset, PullUp, CfgHost, CmRap, PullUp, CmReset, Se0Seen, DevChirp, DevChirpEnd, HostChirp, ChirpDone, EorHs, EorDone, PktEusb, PktEnd, PktUsb2, PktEnd, CmL1, RemoteWakeUsb2, SoResume, EoResume, CmL2, SoResume, EoResume, CmFs, JAfterCmFs, RemoteWakeUsb2,
        WakeDoneIdle, CmReset, Se0Seen, EorFsLs, EorDone, PktUsb2, WakeTimer, SoResume, EoResume, PktEusb, DiscAnn, CfgHost, PullUp, CmReset, Se0Seen, DevChirp, DevChirpEnd, EorFsLs, EorDone, CmReset, PortReset, CfgHost, CmTest, PktEusb, PktEnd, PortReset,
    ]
}

fn periph_path() -> Vec<Ev> {
    use Ev::*;
    vec![
        CmRap, CfgPeriph, Ed1Announce, AckDone, Se0Seen, DevChirp, DevChirpEnd, HostChirp, ChirpDone, Se0Seen, EorDone, PktEusb, PktEnd, PktUsb2, PktEnd, CmL1, WakeEusb, WakeDoneResume, EoResume, CmL2, ResumeUsb2, EoResume, SoWake, WakeDoneIdle, Se0Seen, EorFsLs,
        EorDone, PktUsb2, Se0Seen, EorFsLs, EorDone, PktUsb2, ResumeTimer, EoResume, CmFs, JAfterCmFs, ResumeUsb2, EoResume, CmFs, CmFsTimeout, DevChirp, DevChirpEnd, EorFsLs, EorDone, PktEusb, DiscAnn, CfgPeriph, Ed1Announce, AckDone, PortReset,
    ]
}

/// Every (state, event) pair: the path to the state, the event, a Port Reset.
fn every_pair() -> Vec<Ev> {
    let mut v = Vec::new();
    for s in ALL_STATES {
        let p = path_to(s);
        for e in ALL_EVENTS {
            v.extend(p.iter().copied());
            v.push(e);
            v.push(Ev::PortReset);
        }
    }
    v
}

impl RsmBench {
    pub fn new(a: &dyn Args) -> RsmBench {
        let seeded = a.num("SEED").is_some();
        let mut rng = periph::Rng::new(a.num("SEED").unwrap_or(1));
        let scen = a.num("RSM_SCEN").unwrap_or(if seeded { 1 + rng.next_u64() % 4 } else { 1 }) as u8;
        let events = match scen {
            1 => host_path(),
            2 => periph_path(),
            3 => every_pair(),
            _ => (0..20_000).map(|_| ALL_EVENTS[(rng.next_u64() % 36) as usize]).collect(),
        };
        RsmBench { chk: RsmChecker::new(), scen, events, pc: 0, n: 0, hist: VecDeque::new(), done_at: None, failed: None, rng }
    }
}

impl TickBench for RsmBench {
    fn tick(&mut self, now: Ps, b: u32) -> u32 {
        let n = self.n;
        self.n += 1;
        if n >= 2 {
            match RsDut::from_word(b) {
                None => {
                    if self.failed.is_none() {
                        self.failed = Some(format!("the repeater reports a state code that is no state ({b:#010x})"));
                    }
                }
                Some(d) => {
                    // the report of tick n is the result of the event sent at tick n - 2
                    let ev = self.hist.get(self.hist.len().wrapping_sub(2)).copied().flatten();
                    self.chk.step(now, ev, &d);
                }
            }
        }
        // the next event (sometimes with a quiet tick in between: the random scenario and every fifth event)
        let quiet = self.scen == 4 && self.rng.next_u64().is_multiple_of(5);
        let ev = if quiet || self.pc >= self.events.len() {
            None
        } else {
            let e = self.events[self.pc];
            self.pc += 1;
            Some(e)
        };
        if self.pc >= self.events.len() && self.done_at.is_none() {
            self.done_at = Some(n + 6);
        }
        self.hist.push_back(ev);
        if self.hist.len() > 4 {
            self.hist.pop_front();
        }
        ev.map_or(0, |e| e as u32 + 1)
    }
    fn done(&self) -> bool {
        self.done_at.is_some_and(|d| self.n > d)
    }
    fn finish(&mut self) -> Vec<Viol> {
        self.chk.violations().iter().map(viol).collect()
    }
    fn outcome(&self) -> Result<String, String> {
        if let Some(f) = &self.failed {
            return Err(f.clone());
        }
        let c = &self.chk;
        let rows = c.rows_seen.iter().filter(|x| **x).count();
        if self.scen == 3 && rows != TABLE.len() {
            return Err(format!("the scenario took {rows} of the {} transitions of the table", TABLE.len()));
        }
        Ok(format!("mode=eusb2rep scen={} events={} transitions={} rows={} states={}", self.scen, c.events, c.transitions, rows, c.states_seen.count_ones()))
    }
}
