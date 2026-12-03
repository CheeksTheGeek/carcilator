// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The tick bench of the OTG A-device (mode 12, tick = 1 us): a scripted host application and link partner that drives the register-write port of
//! the device (`rtl/usb2x_ref/otg_a.sv`, twin [`crate::otg_a_sim::ADevice`]) through the USB 2.0 and USB 3.0 state diagrams of the OTG and EH 3.0
//! supplement, and [`AChecker`] judging every cycle. Plusargs: `+OTGA_SCEN=n` (1 SuperSpeed role swap and the downstream paths, 2 the upstream
//! paths, 3 the USB 2.0 states with the B-connect debounce, 4 a random sweep against the reference transition function, 5 an Embedded Host),
//! `+SEED=n`.

use crate::Ps;
use crate::bench::{Args, TickBench, Viol, viol};
use crate::otg_a::*;
use crate::otg_a_sim::write_word;
use std::collections::VecDeque;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Cond {
    S2(S2),
    S3(S3),
    BConn,
    RspEn,
    SfRel,
    NtfConf,
    Wreset,
    BusReset,
}

#[derive(Clone, Copy, Debug)]
enum Step {
    Set(u32, bool),
    Wait(u64),
    Until(Cond, u64),
}

fn set(n: u32, v: bool) -> Step {
    Step::Set(n, v)
}

fn until3(s: S3) -> Step {
    Step::Until(Cond::S3(s), 600_000)
}

fn until2(s: S2) -> Step {
    Step::Until(Cond::S2(s), 2_000_000)
}

struct Sc {
    v: Vec<Step>,
}

impl Sc {
    fn s(&mut self, n: u32, v: bool) -> &mut Sc {
        self.v.push(set(n, v));
        self
    }
    /// Raise input `n`, wait for the state, release it.
    fn to3(&mut self, n: u32, s: S3) -> &mut Sc {
        self.v.push(set(n, true));
        self.v.push(until3(s));
        self.v.push(set(n, false));
        self
    }
    fn w(&mut self, ticks: u64) -> &mut Sc {
        self.v.push(Step::Wait(ticks));
        self
    }
    fn u3(&mut self, s: S3) -> &mut Sc {
        self.v.push(until3(s));
        self
    }
    fn u2(&mut self, s: S2) -> &mut Sc {
        self.v.push(until2(s));
        self
    }
    fn cfg(&mut self, otg: bool, eh: bool, ss: bool) -> &mut Sc {
        self.s(i::OTG, otg).s(i::EH, eh).s(i::SS_HOST_SUPPORT, ss).s(i::ID, !otg && false)
    }
    /// Power up with VBUS: the session starts, VBUS valid after 3 ms.
    fn session(&mut self) -> &mut Sc {
        self.s(i::A_BUS_REQ, true);
        self.u2(S2::WaitVrise);
        self.w(3_000);
        self.s(i::A_VBUS_VLD, true);
        self.u2(S2::WaitBcon)
    }
    /// A downstream link up to a3_ds_host.
    fn ds_host_up(&mut self) -> &mut Sc {
        self.to3(i::A3_B_RX_TERM, S3::DsTraining);
        self.to3(i::A3_DS_TRAINING_SUCCESS, S3::DsHost)
    }
    /// The role swap to a3_us_disconnected from a3_ds_host.
    fn swap_to_us(&mut self) -> &mut Sc {
        self.s(i::CFG_SEL, true);
        self.v.push(Step::Until(Cond::RspEn, 2_400_000));
        self.s(i::CFG_SEL, false);
        self.s(i::B3_NTF_HOST_REQ_INIT, true);
        self.u3(S3::DsRsp);
        self.v.push(Step::Until(Cond::SfRel, 2_400_000));
        self.s(i::NTF_CONFIRM, true);
        self.u3(S3::DsSwapping);
        self.s(i::NTF_CONFIRM, false).s(i::B3_NTF_HOST_REQ_INIT, false);
        self.v.push(Step::Until(Cond::Wreset, 200_000));
        self.to3(i::WRESET_RSP_COMPLETE, S3::UsDisconnected)
    }
}

fn scen1(rng: &mut periph::Rng, seeded: bool) -> Vec<Step> {
    let mut s = Sc { v: Vec::new() };
    let poll = if seeded { (rng.next_u64() % 3) as u32 } else { 2 };
    s.cfg(true, false, true);
    s.s(i::POLL_SUB0, poll & 1 == 1).s(i::POLL_SUB1, poll >= 2).s(i::REC_SUB0, false).s(i::REC_SUB1, true);
    s.session();
    s.u3(S3::DsDisconnected);
    s.ds_host_up();
    s.swap_to_us();
    // back down: us_disconnected -> us_training -> us_peripheral -> us_rsp -> us_swapping -> ds_disconnected
    s.to3(i::A3_B_RX_TERM, S3::UsTraining);
    s.to3(i::A3_US_TRAINING_SUCCESS, S3::UsPeripheral);
    s.s(i::B3_NTF_HOST_REL, true);
    s.u3(S3::UsRsp);
    s.v.push(Step::Until(Cond::NtfConf, 200_000));
    s.to3(i::A3_B_WRESET_DETECT, S3::UsSwapping);
    s.s(i::B3_NTF_HOST_REL, false);
    s.to3(i::WRESET_RSP_COMPLETE, S3::DsDisconnected);
    // the downstream error and reset paths
    s.ds_host_up();
    s.to3(i::A3_PORT_CFG_ERROR, S3::DsError);
    s.to3(i::A3_WARM_RESET, S3::DsResetting);
    s.to3(i::A3_RESET_COMPLETE, S3::DsHost);
    s.to3(i::A3_HOT_RESET, S3::DsResetting);
    s.u3(S3::DsDisconnected); // the polling timer (or the Rx detect timer) times out
    s.to3(i::A3_B_RX_TERM, S3::DsTraining);
    s.to3(i::A3_LOOPBACK_SET, S3::DsLoopback);
    s.to3(i::A3_LOOPBACK_EXIT, S3::DsDisconnected);
    s.to3(i::A3_B_RX_TERM, S3::DsTraining);
    s.to3(i::A3_LOOPBACK_SET, S3::DsLoopback);
    s.to3(i::A3_LOOPBACK_EXIT_ERROR, S3::DsError);
    s.to3(i::A3_WARM_RESET, S3::DsResetting);
    s.s(i::POLL_SUB0, false).s(i::POLL_SUB1, false); // the Rx detect timer (150 ms) before the polling timer (360 ms)
    s.to3(i::A3_WARM_RESET, S3::DsResetting);
    s.u3(S3::DsDisconnected);
    s.s(i::POLL_SUB1, true);
    s.to3(i::A3_B_RX_TERM, S3::DsTraining);
    s.u3(S3::DsDisconnected); // the polling timer
    s.to3(i::A3_B_RX_TERM, S3::DsTraining);
    s.to3(i::A3_COMPLIANCE_MODE_ENTRY, S3::DsCompliance);
    s.w(3_000);
    s.to3(i::A3_SS_DISABLED, S3::DsDisabled);
    s.w(500);
    s.s(i::A3_SS_DISABLED, false);
    s.u3(S3::DsDisconnected);
    s.ds_host_up();
    s.s(i::LINK_RECOV, true);
    s.u3(S3::DsError); // the recovery timer
    s.s(i::LINK_RECOV, false);
    s.to3(i::A3_WARM_RESET, S3::DsResetting);
    s.to3(i::A3_RESET_COMPLETE, S3::DsHost);
    s.to3(i::A3_U1_U2_EXIT_FAIL, S3::DsError);
    // the session ends
    s.to3(i::A_BUS_DROP, S3::None);
    s.u2(S2::AIdle);
    s.w(100);
    s.v
}

fn scen2() -> Vec<Step> {
    let mut s = Sc { v: Vec::new() };
    s.cfg(true, false, true);
    s.s(i::POLL_SUB0, false).s(i::POLL_SUB1, true).s(i::REC_SUB0, false).s(i::REC_SUB1, true);
    s.session();
    s.u3(S3::DsDisconnected);
    s.ds_host_up();
    s.swap_to_us();
    s.to3(i::US_RX_DETECT_LIMIT_REACHED, S3::UsError);
    s.to3(i::A3_B_WRESET_DETECT, S3::UsDisconnected);
    s.to3(i::A3_B_RX_TERM, S3::UsTraining);
    s.u3(S3::UsError); // polling timer
    s.to3(i::A3_B_WRESET_DETECT, S3::UsDisconnected);
    s.to3(i::A3_B_RX_TERM, S3::UsTraining);
    s.to3(i::A3_US_TRAINING_SUCCESS, S3::UsPeripheral);
    s.s(i::A3_B_HRESET_DETECT, true);
    s.w(50);
    s.s(i::A3_B_HRESET_DETECT, false);
    s.s(i::LINK_RECOV, true);
    s.u3(S3::UsError); // recovery timer
    s.s(i::LINK_RECOV, false);
    s.to3(i::A3_B_WRESET_DETECT, S3::UsDisconnected);
    s.to3(i::A3_B_RX_TERM, S3::UsTraining);
    s.to3(i::A3_US_TRAINING_SUCCESS, S3::UsPeripheral);
    s.to3(i::A3_PORT_CFG_ERROR, S3::UsError);
    s.to3(i::A3_B_WRESET_DETECT, S3::UsDisconnected);
    s.to3(i::A3_B_RX_TERM, S3::UsTraining);
    s.to3(i::A3_US_TRAINING_SUCCESS, S3::UsPeripheral);
    s.to3(i::A3_NTF_HOST_REQ_INIT, S3::UsRsp);
    s.to3(i::A3_B_WRESET_DETECT, S3::UsDisconnected); // a warm reset without NTF_HOST_REL
    s.to3(i::A3_B_RX_TERM, S3::UsTraining);
    s.to3(i::A3_US_TRAINING_SUCCESS, S3::UsPeripheral);
    s.to3(i::A3_NTF_HOST_REQ_INIT, S3::UsRsp);
    s.u3(S3::UsError); // TRSP_WRST_ERR without a warm reset
    s.to3(i::A3_B_WRESET_DETECT, S3::UsDisconnected);
    s.to3(i::A3_B_RX_TERM, S3::UsTraining);
    s.to3(i::A3_US_TRAINING_SUCCESS, S3::UsPeripheral);
    s.to3(i::A3_U1_U2_EXIT_FAIL, S3::UsError);
    s.to3(i::A_BUS_DROP, S3::None);
    s.u2(S2::AIdle);
    // a ds path with the RSP confirm error timer: ds_rsp without CONFIRM
    s.session();
    s.u3(S3::DsDisconnected);
    s.ds_host_up();
    s.s(i::CFG_SEL, true);
    s.v.push(Step::Until(Cond::RspEn, 2_400_000));
    s.s(i::B3_NTF_HOST_REQ_INIT, true);
    s.u3(S3::DsRsp);
    s.u3(S3::DsError); // TRSP_CNF_ERR
    s.s(i::B3_NTF_HOST_REQ_INIT, false).s(i::CFG_SEL, false);
    s.to3(i::A_BUS_DROP, S3::None);
    s.u2(S2::AIdle);
    s.w(100);
    s.v
}

fn scen3(rng: &mut periph::Rng, seeded: bool) -> Vec<Step> {
    let mut s = Sc { v: Vec::new() };
    let _ = (rng, seeded);
    s.cfg(true, false, false);
    // vrise timeout: VBUS never rises
    s.s(i::A_BUS_REQ, true);
    s.u2(S2::WaitVrise);
    s.u2(S2::WaitVfall);
    s.s(i::A_BUS_REQ, false);
    s.u2(S2::AIdle);
    // a session: the B-device connects (short debounce), the A-device resets the bus, suspends, HNP, a_peripheral, back
    s.session();
    s.s(i::BPU, true);
    s.v.push(Step::Until(Cond::BConn, 10_000));
    s.u2(S2::Host);
    s.v.push(Step::Until(Cond::BusReset, 32_000_000));
    s.s(i::A_BUS_REQ, false);
    s.u2(S2::Suspend);
    s.s(i::A_BUS_REQ, true); // a_bus_req resumes the bus: a_host again
    s.u2(S2::Host);
    s.s(i::A_SET_B_HNP_EN, true);
    s.s(i::A_BUS_REQ, false);
    s.u2(S2::Suspend);
    s.w(1_000);
    s.s(i::BPU, false);
    s.u2(S2::Peripheral);
    s.u2(S2::WaitBcon); // a_bidl_adis_tmr
    s.s(i::A_SET_B_HNP_EN, false);
    // a long wait, then a late connect: the long debounce applies (TA_BCON_SDB_WIN)
    s.w(150_000);
    s.s(i::BPU, true);
    s.v.push(Step::Until(Cond::BConn, 300_000));
    s.u2(S2::Host);
    s.s(i::BPU, false);
    s.u2(S2::WaitBcon);
    // an SRP connect: the long debounce
    s.s(i::SRP_INIT, true).s(i::BPU, true);
    s.v.push(Step::Until(Cond::BConn, 300_000));
    s.u2(S2::Host);
    s.s(i::BPU, false).s(i::SRP_INIT, false);
    s.u2(S2::WaitBcon);
    // an overcurrent condition in a_host: a_vbus_err, then cleared
    s.s(i::BPU, true);
    s.u2(S2::Host);
    s.s(i::A_VBUS_VLD, false);
    s.u2(S2::VbusErr);
    s.s(i::A_CLR_ERR, true);
    s.u2(S2::WaitVfall);
    s.s(i::A_CLR_ERR, false).s(i::BPU, false);
    s.u2(S2::AIdle);
    s.s(i::A_VBUS_VLD, true);
    // an OTG device whose Micro-A plug is detached: b_idle, then attached again
    s.s(i::A_BUS_REQ, false).s(i::ID, true);
    s.u2(S2::BIdle);
    s.s(i::ID, false);
    s.u2(S2::AIdle);
    // the session and the timers a_wait_bcon / a_wait_vfall
    s.s(i::A_VBUS_VLD, false);
    s.session();
    s.u2(S2::WaitVfall); // a_wait_bcon_tmr
    s.s(i::A_BUS_REQ, false).s(i::A_VBUS_VLD, false);
    s.u2(S2::AIdle);
    // a_suspend ends with the a_aidl_bdis_tmr (HNP enabled)
    s.session();
    s.s(i::BPU, true);
    s.u2(S2::Host);
    s.s(i::A_SET_B_HNP_EN, true).s(i::A_BUS_REQ, false);
    s.u2(S2::Suspend);
    s.u2(S2::WaitVfall);
    s.s(i::BPU, false).s(i::A_SET_B_HNP_EN, false);
    s.u2(S2::AIdle);
    s.s(i::A_VBUS_VLD, false);
    s.w(100);
    s.v
}

fn scen5() -> Vec<Step> {
    // an Embedded Host: no id, no HNP, the SuperSpeed host
    let mut s = Sc { v: Vec::new() };
    s.cfg(false, true, true);
    s.s(i::POLL_SUB1, true);
    s.session();
    s.u3(S3::DsDisconnected);
    s.s(i::BPU, true);
    s.w(1_000);
    s.s(i::BPU, false); // a USB 2.0 connect during the SuperSpeed session is held (the a_wait_bcon state stays)
    s.ds_host_up();
    s.s(i::A_BUS_REQ, true);
    s.to3(i::A_BUS_DROP, S3::None);
    s.u2(S2::AIdle);
    s.s(i::A_BUS_REQ, true);
    s.u2(S2::WaitVrise);
    s.s(i::A_VBUS_VLD, true).s(i::A3_SS_DISABLED, true);
    s.u2(S2::WaitBcon);
    s.u3(S3::DsDisabled);
    s.s(i::BPU, true);
    s.v.push(Step::Until(Cond::BConn, 10_000));
    s.u2(S2::Host);
    s.s(i::A_BUS_REQ, false);
    s.u2(S2::Suspend);
    s.s(i::A_SET_B_HNP_EN, true);
    s.w(300_000); // an EH ignores the a_aidl_bdis_tmr
    s.s(i::BPU, false);
    s.u2(S2::WaitBcon);
    s.s(i::A_BUS_DROP, true);
    s.u2(S2::WaitVfall);
    s.u2(S2::AIdle);
    s.w(100);
    s.v
}

pub struct OtgABench {
    chk: AChecker,
    scen: u8,
    steps: Vec<Step>,
    pc: usize,
    wait: u64,
    until_left: u64,
    in_wait: bool,
    queue: VecDeque<u32>,
    /// the model of the device's register file after each tick's write (ring)
    inr: u64,
    hist: VecDeque<u64>,
    n: u64,
    last: Option<Dut>,
    rng: periph::Rng,
    done_at: Option<u64>,
    failed: Option<String>,
    pub timeouts: u32,
    timed_out: Vec<String>,
    pulses: [u32; 4],
    pseen: [bool; 4],
}

impl OtgABench {
    pub fn new(a: &dyn Args) -> OtgABench {
        let seeded = a.num("SEED").is_some();
        let mut rng = periph::Rng::new(a.num("SEED").unwrap_or(1));
        let scen = a.num("OTGA_SCEN").unwrap_or(if seeded { 1 + rng.next_u64() % 5 } else { 1 }) as u8;
        let steps = match scen {
            1 => scen1(&mut rng, seeded),
            2 => scen2(),
            3 => scen3(&mut rng, seeded),
            5 => scen5(),
            _ => Vec::new(),
        };
        OtgABench { chk: AChecker::new(), scen, steps, pc: 0, wait: 0, until_left: 0, in_wait: false, queue: VecDeque::new(), inr: 0, hist: VecDeque::new(), n: 0, last: None, rng, done_at: None, failed: None, timeouts: 0, timed_out: Vec::new(), pulses: [0; 4], pseen: [false; 4] }
    }

    fn cond_met(c: Cond, d: &Dut, pulse: &mut [bool; 4]) -> bool {
        let mut take = |k: usize| std::mem::take(&mut pulse[k]);
        match c {
            Cond::S2(s) => d.s2 == s,
            Cond::S3(s) => d.s3 == s,
            Cond::BConn => d.b_conn,
            Cond::RspEn => d.rsp_en,
            Cond::SfRel => take(0),
            Cond::NtfConf => take(1),
            Cond::Wreset => take(2),
            Cond::BusReset => take(3),
        }
    }

    /// The random sweep of scenario 4: flip a random input every few ticks (the sweep checks the device against the reference function).
    fn random_inputs(&mut self) {
        if self.n.is_multiple_of(7) && self.queue.is_empty() {
            // inputs that carry the machine through its states: everything except the configuration constants
            let idx = (self.rng.next_u64() % 38) as u32;
            let skip = [i::CFG_SEL, i::NTF_CONFIRM, i::LINK_RECOV];
            if skip.contains(&idx) || idx >= i::OTG {
                return;
            }
            // weights: a few inputs are held high most of the time (a_vbus_vld, a_bus_req)
            let v = match idx {
                i::A_VBUS_VLD | i::A_BUS_REQ => !self.rng.next_u64().is_multiple_of(8),
                i::ID | i::A_BUS_DROP | i::A_CLR_ERR | i::A3_SS_DISABLED => self.rng.next_u64().is_multiple_of(12),
                _ => self.rng.next_u64().is_multiple_of(3),
            };
            self.queue.push_back(write_word(idx, v));
        }
    }
}

impl TickBench for OtgABench {
    fn tick(&mut self, now: Ps, b: u32) -> u32 {
        let n = self.n;
        self.n += 1;
        // the observation of the device
        if n >= 2 {
            match Dut::from_word(b) {
                None => {
                    if self.failed.is_none() {
                        self.failed = Some(format!("the device reports a state code that is no state ({b:#010x})"));
                    }
                }
                Some(d) => {
                    // the transition from the previous report to this one used the registers after the write of tick n - 3
                    if n >= 3 {
                        let inp = self.hist[self.hist.len() - 3];
                        self.chk.step(now, inp, &d);
                    }
                    let pulse = [d.ev_sf_rel, d.ev_ntf_conf, d.ev_wreset, d.ev_busreset];
                    for (k, p) in pulse.iter().enumerate() {
                        self.pulses[k] += u32::from(*p);
                        self.pseen[k] |= *p;
                    }
                    if std::env::var_os("OTGA_TRACE").is_some() && self.last.is_none_or(|l| (l.s2, l.s3, l.b_conn) != (d.s2, d.s3, d.b_conn)) {
                        eprintln!("n={n} pc={} {:?}/{:?} bconn={}", self.pc, d.s2, d.s3, d.b_conn);
                    }
                    self.last = Some(d);
                    // the script
                    if self.scen == 4 {
                        if n == 4 {
                            for (k, v) in [(i::OTG, true), (i::SS_HOST_SUPPORT, true), (i::POLL_SUB1, true), (i::REC_SUB1, true)] {
                                self.queue.push_back(write_word(k, v));
                            }
                        }
                        if n > 10 {
                            self.random_inputs();
                        }
                        if n >= 300_000 && self.done_at.is_none() {
                            self.done_at = Some(n);
                        }
                    } else if self.queue.is_empty() {
                        self.script(&d);
                    }
                }
            }
        }
        // the register write of this tick
        let a = self.queue.pop_front().unwrap_or(0);
        if a & 0x80 != 0 {
            let (k, v) = (a & 0x3F, a & 0x40 != 0);
            if v {
                self.inr |= 1 << k;
            } else {
                self.inr &= !(1u64 << k);
            }
        }
        self.hist.push_back(self.inr);
        if self.hist.len() > 8 {
            self.hist.pop_front();
        }
        a
    }
    fn done(&self) -> bool {
        self.done_at.is_some_and(|d| self.n > d + 5)
    }
    fn finish(&mut self) -> Vec<Viol> {
        self.chk.finish(self.n * TICK_PS);
        self.chk.violations().iter().map(viol).collect()
    }
    fn outcome(&self) -> Result<String, String> {
        if let Some(f) = &self.failed {
            return Err(f.clone());
        }
        if self.timeouts > 0 && self.scen != 4 {
            return Err(format!("{} wait(s) of the scenario timed out: {}", self.timeouts, self.timed_out.join("; ")));
        }
        let c = &self.chk;
        Ok(format!("mode=otga scen={} steps={} transitions={} s2_states={} s3_states={} s2m={:#x} s3m={:#x} b_conns={}", self.scen, c.steps, c.transitions, c.s2_seen.count_ones(), c.s3_seen.count_ones(), c.s2_seen, c.s3_seen, c.b_conns))
    }
}

impl OtgABench {
    fn script(&mut self, d: &Dut) {
        loop {
            let Some(st) = self.steps.get(self.pc).copied() else {
                if self.done_at.is_none() {
                    self.done_at = Some(self.n + 50);
                }
                return;
            };
            match st {
                Step::Set(k, v) => {
                    self.queue.push_back(write_word(k, v));
                    self.pc += 1;
                    return;
                }
                Step::Wait(t) => {
                    if !self.in_wait {
                        self.in_wait = true;
                        self.wait = t;
                    }
                    if self.wait == 0 {
                        self.in_wait = false;
                        self.pc += 1;
                        continue;
                    }
                    self.wait -= 1;
                    return;
                }
                Step::Until(c, max) => {
                    if !self.in_wait {
                        self.in_wait = true;
                        self.until_left = max;
                    }
                    if Self::cond_met(c, d, &mut self.pseen) {
                        self.in_wait = false;
                        self.pc += 1;
                        continue;
                    }
                    if self.until_left == 0 {
                        self.timeouts += 1;
                        self.timed_out.push(format!("step {} {:?}", self.pc, st));
                        self.in_wait = false;
                        self.pc += 1;
                        continue;
                    }
                    self.until_left -= 1;
                    return;
                }
            }
        }
    }
}
