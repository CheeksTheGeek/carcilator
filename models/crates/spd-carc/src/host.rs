// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! [`SpdHost`]: an I2C host that reads an SPD image, judges it and probes the device's write protection.
//!
//! Script: (1) read the whole image in one sequential read from address 0; (2) read it again in 64-byte blocks in a random order with an
//! explicit address each time and compare with the first read (a bus-level scoreboard: a mismatch is `E2E FAIL [scoreboard]`); (3) judge the
//! first read with every rule of `spd::check`; (4) with `PROBE = 1`: for each of the 16 blocks read a byte, write the same byte back,
//! acknowledge-poll until the write cycle ends, read it again, and judge the 16 probes with `spd::hub::device_check`; then write an
//! 8-byte page into block 15 (when the device accepts it), poll and read it back (scoreboard).
//!
//! Ports: inputs `wake`, `scl`, `sda`; outputs `scl_lo`, `sda_lo`, `done`, `fail` (a scoreboard mismatch), `viol[31:0]` (rule violations).
//! Parameters: `ADDR` (0x50), `MODE` (0 Standard, 1 Fast, 2 Fast-mode Plus), `HZ`, `PROBE`, `SEED`, `START_PS`, `WAKE_PS`, `TIME_UNIT_FS`.

use carcilator_rt::foreign::{Foreign, Init, Io};
use periph::i2c::controller::{Bus, Controller, ControllerCfg, Txn, TxnResult};
use periph::i2c::timing::Mode;
use periph::{Ps, Rng};
use periph_carc::common::{TimeBase, bit, idx_in, idx_out, param};
use spd::hub::{Probe, device_check};
use spd::{IMAGE_LEN, check};

#[derive(Clone, Debug, PartialEq, Eq)]
enum St {
    ReadAll,
    Blocks { order: Vec<u8>, i: usize },
    ProbeRead(u8),
    ProbeWrite { b: u8, byte: u8 },
    ProbePoll { b: u8, byte: u8, acked: bool, polls: u32 },
    ProbeBack { b: u8, byte: u8, acked: bool },
    UserWrite,
    UserPoll { polls: u32 },
    UserBack,
    Done,
}

const USER_ADDR: u16 = 15 * 64 + 16;

pub struct SpdHost {
    ctrl: Controller,
    tb: TimeBase,
    name: String,
    addr: u8,
    probe: bool,
    start_ps: Ps,
    st: St,
    pushed: bool,
    processed: usize,
    img: Vec<u8>,
    probes: Vec<Probe>,
    user_data: Vec<u8>,
    user_done: &'static str,
    rule_violations: u64,
    fails: Vec<String>,
    reported: bool,
    wake: usize,
    scl: usize,
    sda: usize,
    o_scl: usize,
    o_sda: usize,
    o_done: usize,
    o_fail: usize,
    o_viol: usize,
}

fn mode_of(m: i64) -> Mode {
    match m {
        0 => Mode::Standard,
        1 => Mode::Fast,
        2 => Mode::FastPlus,
        _ => panic!("spd_host: MODE {m} (want 0..2)"),
    }
}

impl Foreign for SpdHost {
    const CLOCKED: bool = false;

    fn new(init: &Init<'_>) -> Self {
        let cfg = ControllerCfg::new(mode_of(param(init, "MODE", 2)), param(init, "HZ", 1_000_000) as u64);
        let seed = param(init, "SEED", 1) as u64;
        let mut rng = Rng::new(seed);
        let user_data: Vec<u8> = (0..8).map(|_| rng.byte()).collect();
        SpdHost {
            ctrl: Controller::new(cfg),
            tb: TimeBase::new(init),
            name: init.instance.to_string(),
            addr: param(init, "ADDR", 0x50) as u8,
            probe: param(init, "PROBE", 1) != 0,
            start_ps: param(init, "START_PS", 2_000_000) as u64,
            st: St::ReadAll,
            pushed: false,
            processed: 0,
            img: Vec::new(),
            probes: Vec::new(),
            user_data,
            user_done: "skipped",
            rule_violations: 0,
            fails: Vec::new(),
            reported: false,
            wake: idx_in(init, "wake"),
            scl: idx_in(init, "scl"),
            sda: idx_in(init, "sda"),
            o_scl: idx_out(init, "scl_lo"),
            o_sda: idx_out(init, "sda_lo"),
            o_done: idx_out(init, "done"),
            o_fail: idx_out(init, "fail"),
            o_viol: idx_out(init, "viol"),
        }
    }

    fn reset(&mut self, io: &mut Io<'_>) {
        for o in [self.o_scl, self.o_sda, self.o_done, self.o_fail, self.o_viol] {
            io.set_output(o, 0);
        }
    }

    fn eval(&mut self, io: &mut Io<'_>) {
        let w = bit(io, self.wake, false);
        self.tb.guard(io, "SPD host", w);
        let t = self.tb.ps(io);
        let bus = Bus { scl: bit(io, self.scl, true), sda: bit(io, self.sda, true) };
        let drive = if t >= self.start_ps {
            if !self.pushed {
                self.pushed = true;
                self.ctrl.push(Txn::write_read(self.addr, &[0, 0], IMAGE_LEN));
            }
            let d = self.ctrl.eval(t, bus);
            while self.processed < self.ctrl.results.len() {
                let r = self.ctrl.results[self.processed].clone();
                self.processed += 1;
                self.advance(io, r);
            }
            d
        } else {
            Default::default()
        };
        let finished = self.st == St::Done;
        if finished && !self.reported {
            self.reported = true;
            if self.fails.is_empty() && self.rule_violations == 0 {
                io.print(&format!("SPD HOST PASS [{}] bytes={IMAGE_LEN} probes={} userwrite={} t={t} ps\n", self.name, self.probes.len(), self.user_done));
            } else if !self.fails.is_empty() {
                io.print(&format!("SPD HOST FAIL [scoreboard] [{}]: {} mismatches, first: {}; rule violations {}\n", self.name, self.fails.len(), self.fails[0], self.rule_violations));
            } else {
                io.print(&format!("SPD HOST FAIL [{}]: {} rule violations\n", self.name, self.rule_violations));
            }
        }
        io.set_output(self.o_scl, u64::from(drive.scl_lo));
        io.set_output(self.o_sda, u64::from(drive.sda_lo));
        io.set_output(self.o_done, u64::from(finished));
        io.set_output(self.o_fail, u64::from(!self.fails.is_empty()));
        io.set_output(self.o_viol, self.rule_violations);
    }
}

fn a2(a: u16) -> [u8; 2] {
    [(a >> 8) as u8, a as u8]
}

impl SpdHost {
    fn push(&mut self, t: Txn) {
        self.ctrl.push(t);
    }

    fn violation(&mut self, io: &mut Io<'_>, id: &str, name: &str, off: u16, msg: &str) {
        self.rule_violations += 1;
        io.print(&format!("SPD VIOLATION [{}] {id} {name} byte={off}: {msg}\n", self.name));
    }

    fn fail(&mut self, m: String) {
        self.fails.push(m);
    }

    fn advance(&mut self, io: &mut Io<'_>, r: TxnResult) {
        let st = self.st.clone();
        match st {
            St::ReadAll => {
                if r.acks.iter().any(|a| !*a) || r.data.len() != IMAGE_LEN {
                    self.fail(format!("image read: acks {:?}, {} bytes", r.acks.iter().filter(|a| !**a).count(), r.data.len()));
                    self.st = St::Done;
                    return;
                }
                self.img = r.data;
                for f in check(&self.img).expect("1024 bytes") {
                    self.violation(io, f.rule.id(), &format!("{:?}", f.rule), f.offset, &f.msg);
                }
                let mut order: Vec<u8> = (0..16).collect();
                let mut rng = Rng::new(0x5bd1_e995 ^ self.img.iter().map(|b| u64::from(*b)).sum::<u64>());
                for i in (1..order.len()).rev() {
                    order.swap(i, rng.below(i as u64 + 1) as usize);
                }
                let b = order[0];
                self.push(Txn::write_read(self.addr, &a2(u16::from(b) * 64), 64));
                self.st = St::Blocks { order, i: 0 };
            }
            St::Blocks { order, i } => {
                let b = usize::from(order[i]);
                if r.data != self.img[b * 64..b * 64 + 64] {
                    self.fail(format!("block {b} read separately differs from the sequential read"));
                }
                if i + 1 < order.len() {
                    let nb = order[i + 1];
                    self.push(Txn::write_read(self.addr, &a2(u16::from(nb) * 64), 64));
                    self.st = St::Blocks { order, i: i + 1 };
                } else if self.probe {
                    self.start_probe(0);
                } else {
                    self.st = St::Done;
                }
            }
            St::ProbeRead(b) => {
                let byte = r.data.first().copied().unwrap_or(0);
                let a = u16::from(b) * 64 + 3;
                self.push(Txn::write(self.addr, &[a2(a)[0], a2(a)[1], byte]));
                self.st = St::ProbeWrite { b, byte };
            }
            St::ProbeWrite { b, byte } => {
                // acks: address, two address bytes, the data byte
                let acked = r.acks.get(3).copied().unwrap_or(false);
                let a = u16::from(b) * 64 + 3;
                self.push(Txn::write(self.addr, &a2(a)));
                self.st = St::ProbePoll { b, byte, acked, polls: 0 };
            }
            St::ProbePoll { b, byte, acked, polls } => {
                let a = u16::from(b) * 64 + 3;
                if r.nacked {
                    if polls > 2000 {
                        self.fail(format!("block {b}: the write cycle never ended"));
                        self.st = St::Done;
                        return;
                    }
                    self.push(Txn::write(self.addr, &a2(a)));
                    self.st = St::ProbePoll { b, byte, acked, polls: polls + 1 };
                } else {
                    self.push(Txn::write_read(self.addr, &a2(a), 1));
                    self.st = St::ProbeBack { b, byte, acked };
                }
            }
            St::ProbeBack { b, byte, acked } => {
                let after = r.data.first().copied().unwrap_or(!byte);
                self.probes.push(Probe { block: b, data_acked: acked, unchanged: after == byte });
                if b < 15 {
                    self.start_probe(b + 1);
                } else {
                    for (rule, block, msg) in device_check(&self.probes.clone()) {
                        self.violation(io, rule.id(), &format!("{rule:?}"), u16::from(block) * 64 + 3, &msg);
                    }
                    let block15_open = self.probes.last().is_some_and(|p| p.data_acked);
                    if block15_open {
                        let mut w = a2(USER_ADDR).to_vec();
                        w.extend(&self.user_data);
                        self.push(Txn::write(self.addr, &w));
                        self.st = St::UserWrite;
                    } else {
                        self.st = St::Done;
                    }
                }
            }
            St::UserWrite => {
                if r.acks.iter().any(|a| !*a) {
                    self.fail("the end-user page write was refused after block 15 had accepted a byte".into());
                    self.st = St::Done;
                    return;
                }
                self.push(Txn::write(self.addr, &a2(USER_ADDR)));
                self.st = St::UserPoll { polls: 0 };
            }
            St::UserPoll { polls } => {
                if r.nacked {
                    if polls > 2000 {
                        self.fail("the end-user write cycle never ended".into());
                        self.st = St::Done;
                        return;
                    }
                    self.push(Txn::write(self.addr, &a2(USER_ADDR)));
                    self.st = St::UserPoll { polls: polls + 1 };
                } else {
                    self.push(Txn::write_read(self.addr, &a2(USER_ADDR), 8));
                    self.st = St::UserBack;
                }
            }
            St::UserBack => {
                if r.data == self.user_data {
                    self.user_done = "ok";
                } else {
                    self.user_done = "BAD";
                    self.fail(format!("end-user page read back {:02x?}, wrote {:02x?}", r.data, self.user_data));
                }
                self.st = St::Done;
            }
            St::Done => {}
        }
    }

    fn start_probe(&mut self, b: u8) {
        let a = u16::from(b) * 64 + 3;
        self.push(Txn::write_read(self.addr, &a2(a), 1));
        self.st = St::ProbeRead(b);
    }
}
