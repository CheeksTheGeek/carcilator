// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! `spd5_dev`: the SPD5118 hub (`ddr5mod::spd5118::Hub`) on periph's I2C target engine, and `spd5_host`: a host that reads the 1024-byte
//! image through the hub's 128-byte pages, judges it with every rule of `ddr5mod::spd5` (a fault run loads the negative image of one
//! rule), reads the protect registers MR12 / MR13 (`check_wp`) and re-reads the image in shuffled 128-byte pages (a bus scoreboard).
//!
//! `spd5_dev` ports: inputs `wake`, `scl`, `sda`; outputs `scl_lo`, `sda_lo`. Parameters `HID`, `MODTYPE` (key byte 3 code of the reference
//! image: 1 RDIMM, 2 UDIMM, 5 CUDIMM), `WAKE_PS`, `TIME_UNIT_FS`; plusargs `+SPD5_FAULT=<rule id>` (the image that breaks exactly that
//! rule), `+SPD5_WP=<mask>` (protect bits, default 0x1FF), `+HUB_FAULT=<name>` (a `HubFault`).
//! `spd5_host` ports: `wake`, `scl`, `sda`, outputs `scl_lo`, `sda_lo`, `done`, `viol`.

use crate::{Report, idx_in, idx_out, param};
use carcilator_rt::foreign::{Foreign, Init, Io};
use ddr5mod::sb::AsBehavior;
use ddr5mod::spd5::{self, LEN, ModType, Spd5, SpdRule};
use ddr5mod::spd5118::{Hub, HubFault};
use periph::Rng;
use periph::i2c::controller::{Bus, Controller, ControllerCfg, Txn, TxnResult};
use std::collections::VecDeque;
use periph::i2c::target::{Target, TargetCfg};
use periph::i2c::timing::Mode;
use periph_carc::common::{TimeBase, bit};

fn mod_type(n: i64) -> ModType {
    match n {
        1 => ModType::Rdimm,
        2 => ModType::Udimm,
        3 => ModType::Sodimm,
        4 => ModType::Lrdimm,
        5 => ModType::Cudimm,
        7 => ModType::Mrdimm,
        _ => panic!("spd5: MODTYPE {n}"),
    }
}

fn num(s: &str) -> u64 {
    s.strip_prefix("0x").map_or_else(|| s.parse().unwrap_or(0), |h| u64::from_str_radix(h, 16).unwrap_or(0))
}

pub struct Spd5Dev {
    t: Target<AsBehavior<Hub>>,
    tb: TimeBase,
    wake: usize,
    scl: usize,
    sda: usize,
    o_scl: usize,
    o_sda: usize,
    banner: Option<String>,
}

impl Foreign for Spd5Dev {
    const CLOCKED: bool = false;
    fn new(init: &Init<'_>) -> Self {
        let mt = mod_type(init.plusarg("SPD5_MODTYPE=").map_or(param(init, "MODTYPE", 1), |s| num(s) as i64));
        let hid = param(init, "HID", 0) as u8;
        let (img, what) = match init.plusarg("SPD5_FAULT=") {
            Some(id) => {
                let r = SpdRule::from_id(id).unwrap_or_else(|| panic!("spd5_dev {}: +SPD5_FAULT={id}: no such rule", init.instance));
                (spd5::negative(r, mt).unwrap_or_else(|| panic!("spd5_dev {}: {id} has no negative image", init.instance)), format!("fault {id}"))
            }
            None => (Spd5::reference(mt).0, "reference".to_string()),
        };
        let mut hub = Hub::new(hid).with_nvm(&img);
        hub.wp = init.plusarg("SPD5_WP=").map_or(0x1ff, |s| num(s) as u16);
        if let Some(c) = init.plusarg("SPD5_TEMP=") {
            hub.set_temp_c(c.parse().unwrap_or_else(|_| panic!("spd5_dev {}: +SPD5_TEMP={c}", init.instance)));
        }
        if let Some(f) = init.plusarg("HUB_FAULT=") {
            hub.fault = Some(HubFault::by_name(f).unwrap_or_else(|| panic!("spd5_dev {}: +HUB_FAULT={f}", init.instance)));
        }
        Spd5Dev {
            t: Target::new(TargetCfg::seven(0x50 | (hid & 7)), AsBehavior(hub)),
            tb: TimeBase::new(init),
            wake: idx_in(init, "wake"),
            scl: idx_in(init, "scl"),
            sda: idx_in(init, "sda"),
            o_scl: idx_out(init, "scl_lo"),
            o_sda: idx_out(init, "sda_lo"),
            banner: Some(format!("MOD DEVICE [{}] spd5118 hid={hid} image={what} wp={:#06x}\n", init.instance, 0)),
        }
    }
    fn reset(&mut self, io: &mut Io<'_>) {
        io.set_output(self.o_scl, 0);
        io.set_output(self.o_sda, 0);
    }
    fn eval(&mut self, io: &mut Io<'_>) {
        if let Some(b) = self.banner.take() {
            io.print(&b);
        }
        let w = bit(io, self.wake, false);
        self.tb.guard(io, "spd5 device", w);
        let t = self.tb.ps(io);
        let bus = Bus { scl: bit(io, self.scl, true), sda: bit(io, self.sda, true) };
        let d = self.t.eval(t, bus);
        io.set_output(self.o_scl, u64::from(d.scl_lo));
        io.set_output(self.o_sda, u64::from(d.sda_lo));
    }
}

pub struct Spd5Host {
    ctrl: Controller,
    tb: TimeBase,
    rep: Report,
    addr: u8,
    start_ps: u64,
    pushed: bool,
    n_txn: usize,
    judged: bool,
    page_order: Vec<u8>,
    probe: Option<Probe>,
    wake: usize,
    scl: usize,
    sda: usize,
    o: [usize; 4],
}

/// One step of the hub probe (`+SPD5_PROBE=1`): a transaction and what is checked on its result, or an acknowledge poll.
enum Step {
    Tx(Txn, &'static str),
    Poll(Vec<u8>),
}

struct Probe {
    steps: VecDeque<Step>,
    cur: Option<(Step, usize)>,
    polls: u32,
    temp: f64,
    started: bool,
    done: bool,
    /// index in `Controller::results` of the next transaction to be pushed
    next_idx: usize,
}

fn thermal(temp_c: f64) -> [u8; 2] {
    let q = ((temp_c * 4.0).round() as i16) & 0x7ff;
    [((q & 0x3f) << 2) as u8, ((q >> 6) & 0x1f) as u8]
}

fn build_probe(addr: u8, temp: f64) -> VecDeque<Step> {
    use Step::{Poll, Tx};
    let hi_lim = thermal(temp - 1.0);
    let mut wrap = vec![0x80 | 0x0E, 0x05];
    wrap.extend((0..20u8).map(|i| 0xA0 + i));
    VecDeque::from(vec![
        Tx(Txn::write_read(addr, &[0x00], 7), "id"),
        Tx(Txn::write(addr, &[0x80 | 0x03, 0x5A]), "wpw"),
        Tx(Txn::write(addr, &[0x0C, 0x00]), "-"),
        Tx(Txn::write_read(addr, &[0x0C], 1), "wpr"),
        Tx(Txn::write_read(addr, &[0x34], 1), "m52a"),
        Tx(Txn::write_read(addr, &[0x31], 2), "temp"),
        Tx(Txn::write(addr, &[0x1C, hi_lim[0], hi_lim[1]]), "-"),
        Tx(Txn::write_read(addr, &[0x33], 1), "m51a"),
        Tx(Txn::write(addr, &[0x13, 0x01]), "-"),
        Tx(Txn::write_read(addr, &[0x33], 1), "m51b"),
        Tx(Txn::write(addr, &[0x0B, 5]), "-"),
        Tx(Txn::write(addr, &[0x80 | 0x05, 0xC3]), "-"),
        Poll(vec![0x80 | 0x05]),
        Tx(Txn::write_read(addr, &[0x80 | 0x05], 1), "r85"),
        Tx(Txn::write(addr, &[0x0B, 0]), "-"),
        Tx(Txn::write_read(addr, &[0x80 | 0x05], 1), "r85b"),
        Tx(Txn::write(addr, &[0x0B, 0x08]), "-"),
        Tx(Txn::write(addr, &[0x80 | 0x07, 0x05, 0x11]), "-"),
        Tx(Txn::write(addr, &[0x80 | 0x07, 0x05]), "imm"),
        Poll(vec![0x80 | 0x07, 0x05]),
        Tx(Txn::write_read(addr, &[0x34], 1), "m52b"),
        Tx(Txn::write(addr, &wrap), "-"),
        Poll(vec![0x80 | 0x0E, 0x05]),
        Tx(Txn::write_read(addr, &[0x80, 0x05], 16), "rwrap"),
        Tx(Txn::write(addr, &[0x0B, 0x00, 0x00]), "-"),
    ])
}

impl Foreign for Spd5Host {
    const CLOCKED: bool = false;
    fn new(init: &Init<'_>) -> Self {
        let mut rng = Rng::new(init.plusarg("SPD5_SEED=").map_or(param(init, "SEED", 1), |s| num(s) as i64) as u64);
        let mut order: Vec<u8> = (0..8).collect();
        for i in (1..order.len()).rev() {
            order.swap(i, rng.below(i as u64 + 1) as usize);
        }
        Spd5Host {
            ctrl: Controller::new(ControllerCfg::new(Mode::FastPlus, param(init, "HZ", 1_000_000) as u64)),
            tb: TimeBase::new(init),
            rep: Report::new(init),
            addr: 0x50 | (param(init, "HID", 0) as u8 & 7),
            start_ps: param(init, "START_PS", 2_000_000) as u64,
            pushed: false,
            n_txn: 0,
            judged: false,
            page_order: order,
            probe: init.test_plusarg("SPD5_PROBE").then(|| Probe {
                steps: VecDeque::new(),
                cur: None,
                polls: 0,
                temp: init.plusarg("SPD5_TEMP=").and_then(|c| c.parse().ok()).unwrap_or(25.0),
                started: false,
                done: false,
                next_idx: 0,
            }),
            wake: idx_in(init, "wake"),
            scl: idx_in(init, "scl"),
            sda: idx_in(init, "sda"),
            o: [idx_out(init, "scl_lo"), idx_out(init, "sda_lo"), idx_out(init, "done"), idx_out(init, "viol")],
        }
    }
    fn reset(&mut self, io: &mut Io<'_>) {
        for o in self.o {
            io.set_output(o, 0);
        }
    }
    fn eval(&mut self, io: &mut Io<'_>) {
        let w = bit(io, self.wake, false);
        self.tb.guard(io, "spd5 host", w);
        let t = self.tb.ps(io);
        let bus = Bus { scl: bit(io, self.scl, true), sda: bit(io, self.sda, true) };
        let mut drive = Default::default();
        if t >= self.start_ps {
            if !self.pushed {
                self.pushed = true;
                // pass 1: pages 0..7 in order (select page through MR11, then 128 bytes from NVM offset 0); the protect registers
                // MR12 / MR13; pass 2: the pages in the shuffled order
                let mut n = 0;
                for pass in 0..2 {
                    for k in 0..8 {
                        let page = if pass == 0 { k } else { self.page_order[k as usize] };
                        self.ctrl.push(Txn::write(self.addr, &[0x0B, page]));
                        self.ctrl.push(Txn::write_read(self.addr, &[0x80], 128));
                        n += 2;
                    }
                    if pass == 0 {
                        self.ctrl.push(Txn::write_read(self.addr, &[0x0C], 2));
                        n += 1;
                    }
                }
                self.ctrl.push(Txn::write(self.addr, &[0x0B, 0]));
                self.n_txn = n + 1;
            }
            drive = self.ctrl.eval(t, bus);
            if !self.judged && self.ctrl.results.len() >= self.n_txn && self.n_txn > 0 {
                self.judged = true;
                self.judge(io, t as i64);
            }
            if self.judged {
                self.run_probe(io, t as i64);
            }
        }
        io.set_output(self.o[0], u64::from(drive.scl_lo));
        io.set_output(self.o[1], u64::from(drive.sda_lo));
        io.set_output(self.o[2], u64::from(self.judged && self.probe.as_ref().is_none_or(|p| p.done)));
        io.set_output(self.o[3], self.rep.total);
    }
}

impl Spd5Host {
    /// Advance the hub probe: judge the result of the step in flight, start the next one.
    fn run_probe(&mut self, io: &mut Io<'_>, t: i64) {
        let n_img = self.n_txn;
        let Some(mut p) = self.probe.take() else { return };
        if p.done {
            self.probe = Some(p);
            return;
        }
        if !p.started {
            p.started = true;
            p.next_idx = n_img;
            p.steps = build_probe(self.addr, p.temp);
        }
        if let Some((step, idx)) = p.cur.take() {
            if self.ctrl.results.len() > idx {
                let r = self.ctrl.results[idx].clone();
                match step {
                    Step::Tx(_, tag) => self.judge_step(io, t, tag, &r, p.temp),
                    Step::Poll(w) => {
                        if r.nacked {
                            p.polls += 1;
                            if p.polls > 4000 {
                                self.rep.found(io, "SPD5118-O11", t, "the write cycle never ended");
                            } else {
                                self.ctrl.push(Txn::write(self.addr, &w));
                                p.cur = Some((Step::Poll(w), p.next_idx));
                                p.next_idx += 1;
                            }
                        } else {
                            p.polls = 0;
                        }
                    }
                }
            } else {
                p.cur = Some((step, idx));
            }
        }
        if p.cur.is_none() {
            match p.steps.pop_front() {
                Some(Step::Tx(tx, tag)) => {
                    self.ctrl.push(tx.clone());
                    p.cur = Some((Step::Tx(tx, tag), p.next_idx));
                    p.next_idx += 1;
                }
                Some(Step::Poll(w)) => {
                    self.ctrl.push(Txn::write(self.addr, &w));
                    p.cur = Some((Step::Poll(w), p.next_idx));
                    p.next_idx += 1;
                }
                None => {
                    p.done = true;
                    io.print(&format!("SPD5 PROBE DONE [{}] steps judged violations={}\n", self.rep.name, self.rep.total));
                }
            }
        }
        self.probe = Some(p);
    }

    fn judge_step(&mut self, io: &mut Io<'_>, t: i64, tag: &str, r: &TxnResult, temp: f64) {
        let d = &r.data;
        let mut bad = |id: &str, m: String| self.rep.found(io, id, t, &m);
        match tag {
            "id" if d != &[0x51, 0x18, 0, 0, 0, 0x03, 0x52] => bad("SPD5118-O3", format!("MR0..MR6 read {d:02X?}")),
            "wpw" if r.acks.get(2) != Some(&false) => bad("SPD5118-O1", "a data byte to a protected block was acknowledged".into()),
            "wpr" if d != &[0xFF] => bad("SPD5118-O2", format!("MR12 after an attempt to clear it reads {d:02X?}")),
            "m52a" => {
                let v = d.first().copied().unwrap_or(0);
                if v & 0x40 == 0 {
                    bad("SPD5118-O1", format!("MR52[6] not set ({v:02X})"));
                }
                if v & 0x20 == 0 {
                    bad("SPD5118-O2", format!("MR52[5] not set ({v:02X})"));
                }
            }
            "temp" if d != &thermal(temp) => bad("SPD5118-O5", format!("MR49 / MR50 read {d:02X?}, want {:02X?}", thermal(temp))),
            "m51a" if d.first().is_none_or(|v| v & 1 == 0) => bad("SPD5118-O6", format!("MR51 {d:02X?}: the high limit flag is not set")),
            "m51b" if d.first().is_none_or(|v| v & 1 != 0) => bad("SPD5118-O6", format!("MR51 {d:02X?}: MR19 did not clear the flag")),
            "r85" if d != &[0xC3] => bad("SPD5118-O4", format!("page 5 byte read back {d:02X?}")),
            "r85b" if d == &[0xC3] => bad("SPD5118-O4", "page 0 shows the page 5 write".into()),
            "imm" if !r.nacked => bad("SPD5118-O11", "an access during the write cycle was acknowledged".into()),
            "m52b" if d.first().is_none_or(|v| v & 0x80 == 0) => bad("SPD5118-O11", format!("MR52[7] not set ({d:02X?})")),
            "rwrap" => {
                let mut want = [0u8; 16];
                let mut p = 0x0E;
                for i in 0..20u8 {
                    want[p] = 0xA0 + i;
                    p = (p + 1) & 15;
                }
                if d.as_slice() != want {
                    bad("SPD5118-O9", format!("page wrap read-back {d:02X?}"));
                }
            }
            _ => {}
        }
    }

    fn judge(&mut self, io: &mut Io<'_>, t: i64) {
        let r = &self.ctrl.results;
        let mut img = Vec::new();
        let mut idx = 0;
        for _ in 0..8 {
            idx += 1; // the MR11 write
            img.extend_from_slice(&r[idx].data);
            idx += 1;
        }
        let wp = &r[idx].data;
        idx += 1;
        let mut img2 = vec![0u8; LEN];
        for k in 0..8 {
            idx += 1;
            let page = usize::from(self.page_order[k]);
            let d = &r[idx].data;
            idx += 1;
            if d.len() == 128 {
                img2[page * 128..page * 128 + 128].copy_from_slice(d);
            }
        }
        if img.len() != LEN {
            self.rep.found(io, "SPD5-SB", t, &format!("image read returned {} bytes", img.len()));
        } else {
            let a: [u8; LEN] = img.clone().try_into().unwrap();
            for rule in spd5::check(&a) {
                self.rep.found(io, rule.id(), t, &format!("{:?}", rule));
            }
            if img2 != img {
                self.rep.found(io, "SPD5-SB", t, "the shuffled page read differs from the sequential read");
            }
        }
        if wp.len() == 2 {
            for rule in spd5::check_wp(u16::from(wp[0]) | u16::from(wp[1]) << 8) {
                self.rep.found(io, rule.id(), t, "write-protect bits MR12 / MR13");
            }
        }
        io.print(&format!("SPD5 HOST DONE [{}] bytes={} violations={}\n", self.rep.name, img.len(), self.rep.total));
    }
}
