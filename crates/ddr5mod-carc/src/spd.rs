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
use periph::i2c::controller::{Bus, Controller, ControllerCfg, Txn};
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
    wake: usize,
    scl: usize,
    sda: usize,
    o: [usize; 4],
}

impl Foreign for Spd5Host {
    const CLOCKED: bool = false;
    fn new(init: &Init<'_>) -> Self {
        let mut rng = Rng::new(param(init, "SEED", 1) as u64);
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
        }
        io.set_output(self.o[0], u64::from(drive.scl_lo));
        io.set_output(self.o[1], u64::from(drive.sda_lo));
        io.set_output(self.o[2], u64::from(self.judged));
        io.set_output(self.o[3], self.rep.total);
    }
}

impl Spd5Host {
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
