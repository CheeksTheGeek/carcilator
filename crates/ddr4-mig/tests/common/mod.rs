// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Shared bench glue: the controller + user BFM under the composed (DfiPhy + devices) or the fast (DfiMem) path.
#![allow(dead_code)]

use ddr4::{Density, Uninit, Width};
use ddr4_dfi::tb::{FastBench, PinBench, RunLog};
use ddr4_dfi::{CtlCycle, DfiCfg, DramParams, PhyCycle};
use ddr4_mig::app::{AddrMap, AppChecker, AppIn};
use ddr4_mig::bfm::AppBfm;
use ddr4_mig::ctrl::MigStats;
use ddr4_mig::{Controller, MigCfg};

pub struct Out {
    pub log: RunLog,
    pub reads: u64,
    pub writes: u64,
    pub errors: u64,
    pub first_error: Option<String>,
    pub done: bool,
    pub app_viol: usize,
    pub stats: MigStats,
    pub done_cycle: Option<u64>,
}

#[derive(Clone, Copy)]
pub struct Opts {
    pub neg: u32,
    pub ecc: bool,
    pub ntxn: u64,
    pub seed: u64,
    pub cycles: u64,
    /// Fast path only: corrupt lane/mask of every stored beat at this DFI cycle.
    pub corrupt_at: Option<(u64, usize, u8)>,
}

impl Opts {
    pub fn new(ntxn: u64, seed: u64, cycles: u64) -> Opts {
        Opts {
            neg: 0,
            ecc: false,
            ntxn,
            seed,
            cycles,
            corrupt_at: None,
        }
    }
}

pub fn setup(o: &Opts) -> (MigCfg, AddrMap) {
    let p = DramParams::new(Width::X8, Density::Gb4, "DDR4-2666U", 750, !o.ecc).unwrap();
    let dfi = DfiCfg::new(4, if o.ecc { 9 } else { 8 }, p.wl(), p.rl());
    let map = AddrMap::new(p.bank_groups, p.row_bits, p.col_bits);
    let cfg = MigCfg {
        p,
        dfi,
        ecc: o.ecc,
        reset_clks: 2700,
        cke_clks: 2700,
        neg: o.neg,
        zq_every: 3,
    };
    (cfg, map)
}

type Run<'a> = &'a mut dyn FnMut(u64, &mut dyn FnMut(u64, &PhyCycle) -> CtlCycle);

fn drive(cfg: &MigCfg, map: AddrMap, o: &Opts, run: Run) -> (Controller, AppBfm, usize, Option<u64>) {
    let mut mc = Controller::new(cfg.clone());
    let mut bfm = AppBfm::new(map, o.seed, o.ntxn, 24);
    bfm.allow_mask = !o.ecc;
    let mut chk = AppChecker::default();
    let mut prev_rsp = PhyCycle::default();
    let mut app_prev = AppIn::default();
    let mut viol = 0usize;
    let mut done_at = None;
    run(o.cycles, &mut |n, rsp| {
        if done_at.is_none() && bfm.done() {
            done_at = Some(n);
        }
        let before = *mc.out();
        let app = bfm.step(&before);
        viol += chk.check(&app_prev, &before).len();
        let (_, ctl) = mc.cycle(&app_prev, &prev_rsp);
        app_prev = app;
        prev_rsp = *rsp;
        ctl
    });
    (mc, bfm, viol, done_at)
}

fn pack(log: RunLog, mc: &Controller, bfm: &AppBfm, viol: usize, done_cycle: Option<u64>) -> Out {
    Out {
        log,
        reads: bfm.reads_checked,
        writes: bfm.writes_done,
        errors: bfm.errors,
        first_error: bfm.first_error.clone(),
        done: bfm.done(),
        app_viol: viol,
        stats: mc.stats,
        done_cycle,
    }
}

pub fn composed(o: Opts) -> Out {
    let (cfg, map) = setup(&o);
    let mut pb = PinBench::new(cfg.dfi, &cfg.p, 2_000_000, 2_000_000);
    let (mc, bfm, viol, d) = {
        let pbr = &mut pb;
        let mut f = |c: u64, ctl: &mut dyn FnMut(u64, &PhyCycle) -> CtlCycle| pbr.run_with(c, ctl);
        drive(&cfg, map, &o, &mut f)
    };
    pack(pb.log, &mc, &bfm, viol, d)
}

pub fn fast(o: Opts) -> Out {
    let (cfg, map) = setup(&o);
    let mut fb = FastBench::new(cfg.dfi, Uninit::Zero);
    fb.mem.corrupt_at = o.corrupt_at;
    let dfi = cfg.dfi;
    let (mc, bfm, viol, d) = {
        let fbr = &mut fb;
        let mut f = |c: u64, ctl: &mut dyn FnMut(u64, &PhyCycle) -> CtlCycle| fbr.run_with(c, &dfi, ctl);
        drive(&cfg, map, &o, &mut f)
    };
    pack(fb.log, &mc, &bfm, viol, d)
}

pub fn report(tag: &str, o: &Out) {
    eprintln!(
        "{tag}: reads {} writes {} errors {} dfi_viol {} dev_viol {} app_viol {} done {:?} stats {:?}",
        o.reads,
        o.writes,
        o.errors,
        o.log.dfi_violations.len(),
        o.log.device_violations.len(),
        o.app_viol,
        o.done_cycle,
        o.stats
    );
    for v in o.log.dfi_violations.iter().take(3) {
        eprintln!("  dfi: {v}");
    }
    for v in o.log.device_violations.iter().take(5) {
        eprintln!("  dev: {v}");
    }
    if let Some(e) = &o.first_error {
        eprintln!("  first error: {e}");
    }
}
