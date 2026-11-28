// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! User refresh / ZQ requests (PG150: `app_ref_req` / `app_zq_req` pulsed for one cycle, acknowledged once the command has been
//! sent): one pulse gives exactly one acknowledge, and the REF / ZQCS goes out promptly (not at the next periodic refresh).

mod common;
use common::*;
use ddr4::Uninit;
use ddr4_dfi::tb::FastBench;
use ddr4_dfi::{CtlCycle, PhyCycle};
use ddr4_mig::Controller;
use ddr4_mig::app::AppIn;

const AT: u64 = 5000;

/// (refreshes issued in the 150 cycles after `AT`, ZQCS issued then, ref acks, zq acks)
fn run(ref_req: bool, zq_req: bool) -> (u64, u64, u64, u64) {
    let (cfg, _) = setup(&Opts::new(0, 0, 0));
    let mut mc = Controller::new(cfg.clone());
    let mut fb = FastBench::new(cfg.dfi, Uninit::Zero);
    let (mut acks_r, mut acks_z) = (0u64, 0u64);
    let (mut r0, mut z0, mut r1, mut z1) = (0, 0, 0, 0);
    let mut prev_rsp = PhyCycle::default();
    let mut app_prev = AppIn::default();
    let dfi = cfg.dfi;
    fb.run_with(9000, &dfi, &mut |n, rsp| -> CtlCycle {
        let before = *mc.out();
        acks_r += before.ref_ack as u64;
        acks_z += before.zq_ack as u64;
        if n == AT - 1 {
            (r0, z0) = (mc.stats.refreshes, mc.stats.zqcs);
        }
        if n == AT + 150 {
            (r1, z1) = (mc.stats.refreshes, mc.stats.zqcs);
        }
        let app = AppIn { ref_req: ref_req && n == AT, zq_req: zq_req && n == AT, ..AppIn::default() };
        let (_, ctl) = mc.cycle(&app_prev, &prev_rsp);
        app_prev = app;
        prev_rsp = *rsp;
        ctl
    });
    assert!(fb.log.dfi_violations.is_empty());
    (r1 - r0, z1 - z0, acks_r, acks_z)
}

#[test]
fn user_refresh_and_zq_requests_are_acknowledged_once() {
    let base = run(false, false);
    let r = run(true, false);
    let z = run(false, true);
    eprintln!("base {base:?} refresh-request {r:?} zq-request {z:?}");
    assert_eq!(base, (0, 0, 0, 0), "no periodic refresh near the request");
    assert_eq!((r.0, r.2), (1, 1), "one REF and one acknowledge for a refresh request");
    assert_eq!((z.3, z.1), (1, 1), "one ZQ acknowledge and one ZQCS for a ZQ request");
    assert!(z.0 >= 1, "the ZQCS follows a refresh");
}
