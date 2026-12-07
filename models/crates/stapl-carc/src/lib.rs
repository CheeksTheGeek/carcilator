// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The Jam player as a Carcilator foreign module.
//!
//! [`JamHost`] (combinational, `wake` input) plays a `.jam` program against the JTAG pins of the design. The player of the `stapl` crate runs on
//! its own thread in lockstep with the simulation: every `JamJtag::clocks` call becomes one job on the `periph` JTAG
//! [`periph::jtag::Driver`], and the evaluation that sees the driver idle hands the sampled TDO bits back and waits for the player's next call;
//! `delay_us` waits for simulated time. Ports: inputs `wake`, `tdo`; outputs `tck` `tms` `tdi` `trst_n` `done` `fail`. Parameters `HALF_PS`,
//! `START_PS`. Plusargs: `+JAM_FILE=<path>` (required), `+JAM_INIT=name=value,name=value` (the initialisation list), `+JAM_EXPECT=<n>` (the
//! EXIT code that counts as success, default 0).
//!
//! Output: one `JAM PRINT: <message>` / `JAM EXPORT <key>=<value>` line per PRINT / EXPORT, then `JAM PLAYER PASS [<instance>] exit=<n> clocks=<c>`
//! or `JAM PLAYER FAIL [<instance>]: <reason>`; the testbench adds the final `JAM E2E PASS` / `JAM E2E FAIL` line (player and pin checker).

use carcilator_rt::foreign::{Foreign, Init, Io};
use periph::Ps;
use periph::jtag::Pins;
use periph::jtag::driver::{Driver, DriverCfg};
use periph_carc::common::{TimeBase, bit, idx_in, idx_out, param};
use stapl::{JamJtag, Outcome};
use std::sync::mpsc::{Receiver, Sender, channel};

enum Req {
    Clocks(Vec<(bool, bool)>),
    Delay(u64),
}

enum Msg {
    Req(Req),
    Done(Outcome),
}

/// The player's view of the simulated JTAG: a blocking call = one request to the simulation thread and its answer.
struct SimJtag {
    tx: Sender<Msg>,
    rx: Receiver<Vec<bool>>,
}

impl JamJtag for SimJtag {
    fn clocks(&mut self, seq: &[(bool, bool)]) -> Vec<bool> {
        if seq.is_empty() || self.tx.send(Msg::Req(Req::Clocks(seq.to_vec()))).is_err() {
            return vec![false; seq.len()];
        }
        self.rx.recv().unwrap_or_else(|_| vec![false; seq.len()])
    }

    fn delay_us(&mut self, us: u64) {
        if self.tx.send(Msg::Req(Req::Delay(us))).is_ok() {
            let _ = self.rx.recv();
        }
    }
}

fn parse_init(s: &str) -> Vec<(String, i64)> {
    s.split(',').filter_map(|kv| kv.split_once('=')).filter_map(|(k, v)| Some((k.trim().to_string(), v.trim().parse().ok()?))).collect()
}

pub struct JamHost {
    name: String,
    drv: Driver,
    tb: TimeBase,
    rx: Receiver<Msg>,
    tx: Sender<Vec<bool>>,
    /// A clocks job is in the driver; the answer is the bits of the scan with this index.
    wait_scan: Option<usize>,
    /// A delay is running until this time.
    wait_until: Option<Ps>,
    pins: Pins,
    outcome: Option<Outcome>,
    expect: i32,
    reported: bool,
    failed: bool,
    start_ps: Ps,
    wake: usize,
    tdo: usize,
    o_tck: usize,
    o_tms: usize,
    o_tdi: usize,
    o_trst: usize,
    o_done: usize,
    o_fail: usize,
}

impl Foreign for JamHost {
    const CLOCKED: bool = false;

    fn new(init: &Init<'_>) -> Self {
        let (req_tx, req_rx) = channel::<Msg>();
        let (rsp_tx, rsp_rx) = channel::<Vec<bool>>();
        let file = init.plusarg("JAM_FILE=").map(str::to_string);
        let list = init.plusarg("JAM_INIT=").map(parse_init).unwrap_or_default();
        let expect = init.plusarg("JAM_EXPECT=").and_then(|s| s.parse().ok()).unwrap_or(0);
        let done_tx = req_tx.clone();
        std::thread::spawn(move || {
            let src = match file.as_deref().map(std::fs::read_to_string) {
                Some(Ok(s)) => s,
                Some(Err(e)) => {
                    let _ = done_tx.send(Msg::Done(Outcome { messages: vec![format!("cannot read the Jam file: {e}")], error: Some(stapl::JamError::Syntax), ..Outcome::default() }));
                    return;
                }
                None => {
                    let _ = done_tx.send(Msg::Done(Outcome { messages: vec!["no +JAM_FILE=".into()], error: Some(stapl::JamError::Syntax), ..Outcome::default() }));
                    return;
                }
            };
            let init: Vec<(&str, i64)> = list.iter().map(|(k, v)| (k.as_str(), *v)).collect();
            let mut j = SimJtag { tx: req_tx, rx: rsp_rx };
            let o = stapl::execute(&src, &init, &mut j);
            let _ = done_tx.send(Msg::Done(o));
        });
        JamHost {
            name: init.instance.to_string(),
            drv: Driver::new(DriverCfg { half: param(init, "HALF_PS", 50_000) as Ps }),
            tb: TimeBase::new(init),
            rx: req_rx,
            tx: rsp_tx,
            wait_scan: None,
            wait_until: None,
            pins: Pins::default(),
            outcome: None,
            expect,
            reported: false,
            failed: false,
            start_ps: param(init, "START_PS", 2_000_000) as Ps,
            wake: idx_in(init, "wake"),
            tdo: idx_in(init, "tdo"),
            o_tck: idx_out(init, "tck"),
            o_tms: idx_out(init, "tms"),
            o_tdi: idx_out(init, "tdi"),
            o_trst: idx_out(init, "trst_n"),
            o_done: idx_out(init, "done"),
            o_fail: idx_out(init, "fail"),
        }
    }

    fn reset(&mut self, io: &mut Io<'_>) {
        io.set_output(self.o_tck, 0);
        io.set_output(self.o_tms, 1);
        io.set_output(self.o_tdi, 0);
        io.set_output(self.o_trst, 1);
        io.set_output(self.o_done, 0);
        io.set_output(self.o_fail, 0);
    }

    fn eval(&mut self, io: &mut Io<'_>) {
        let w = bit(io, self.wake, false);
        self.tb.guard(io, "JAM host", w);
        let t = self.tb.ps(io);
        let mut pins = self.pins;
        if t >= self.start_ps && self.outcome.is_none() {
            let tdo = bit(io, self.tdo, false);
            pins = self.drv.eval(t, tdo);
            for _ in 0..16 {
                // finish the request in flight
                if let Some(idx) = self.wait_scan {
                    if !self.drv.idle() {
                        break;
                    }
                    self.wait_scan = None;
                    let _ = self.tx.send(self.drv.scans[idx].bits.clone());
                }
                if let Some(u) = self.wait_until {
                    if t < u {
                        break;
                    }
                    self.wait_until = None;
                    let _ = self.tx.send(Vec::new());
                }
                match self.rx.recv() {
                    Ok(Msg::Req(Req::Clocks(seq))) => {
                        self.wait_scan = Some(self.drv.scans.len());
                        self.drv.clocks(&seq);
                        pins = self.drv.eval(t, tdo);
                    }
                    Ok(Msg::Req(Req::Delay(us))) => self.wait_until = Some(t + us * 1_000_000),
                    Ok(Msg::Done(o)) => {
                        self.outcome = Some(o);
                        break;
                    }
                    Err(_) => {
                        self.outcome = Some(Outcome { error: Some(stapl::JamError::Syntax), messages: vec!["player thread ended".into()], ..Outcome::default() });
                        break;
                    }
                }
            }
        }
        self.pins = pins;
        if !self.reported && self.drv.idle() && let Some(o) = self.outcome.clone() {
            self.reported = true;
            for m in &o.messages {
                io.print(&format!("JAM PRINT: {m}\n"));
            }
            for (k, v) in &o.exports {
                io.print(&format!("JAM EXPORT {k}={v}\n"));
            }
            match (o.error, o.exit_code) {
                (None, Some(c)) if c == self.expect => {
                    io.print(&format!("JAM PLAYER PASS [{}] exit={c} clocks={} delay_us={} t={t} ps\n", self.name, o.clocks, o.delay_us));
                }
                (None, Some(c)) => {
                    self.failed = true;
                    io.print(&format!("JAM PLAYER FAIL [{}]: the program exited with {c}, expected {}\n", self.name, self.expect));
                }
                (Some(e), _) => {
                    self.failed = true;
                    io.print(&format!("JAM PLAYER FAIL [{}]: player error {e} at line {}\n", self.name, o.error_line));
                }
                (None, None) => {
                    self.failed = true;
                    io.print(&format!("JAM PLAYER FAIL [{}]: the program ended without EXIT\n", self.name));
                }
            }
        }
        io.set_output(self.o_tck, u64::from(pins.tck));
        io.set_output(self.o_tms, u64::from(pins.tms));
        io.set_output(self.o_tdi, u64::from(pins.tdi));
        io.set_output(self.o_trst, 1);
        io.set_output(self.o_done, u64::from(self.reported));
        io.set_output(self.o_fail, u64::from(self.reported && self.failed));
    }
}
