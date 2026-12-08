// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The data path of the user refresh port against the DDR4 device model: the DDRMC model's REF events (channel 0, rank 0) drive the MIG-shaped controller of
//! `ddr4-mig` with `internal_refresh = false` (PG313: in user mode "the MC does not track tREFI"; only requests refresh), through the DFI and the DFI PHY to
//! the DDR4 component models of `ddr4` (the composed pin-level bench). The device model enforces tRFC, the precharge-all before REF and the postponement limit
//! (9 * tREFI): a refresh that goes missing is a device violation, and a refresh that is not requested never happens.
//! PG313 does not define the NoC data path; this is the DRAM side of the refresh command only (rank 0 of channel 0; the controller refreshes all its ranks per request).
use ddr4::{Density, Width};
use ddr4_dfi::tb::PinBench;
use ddr4_dfi::{CtlCycle, DfiCfg, DramParams, PhyCycle};
use ddr4_mig::app::AppIn;
use ddr4_mig::{Controller, MigCfg};
use versal_uref::bench::{Pl, Ps};
use versal_uref::chk::{Ev, Monitor, Pins};
use versal_uref::model::MAXCH;
use versal_uref::{Cfg, Fault, In, Model, Out};

struct R {
    refs_model: u64,
    refs_dram: u64,
    dev_viol: Vec<String>,
    dfi_viol: usize,
    mon: Vec<versal_uref::chk::Viol>,
    acks0: u64,
}

fn run(cycles: u64, cut_rank0_at: Option<u64>) -> R {
    let p = DramParams::new(Width::X8, Density::Gb4, "DDR4-2666U", 750, true).unwrap();
    let dfi = DfiCfg::new(4, 8, p.wl(), p.rl());
    let cfg = MigCfg { p: p.clone(), dfi, ecc: false, reset_clks: 2700, cke_clks: 2700, neg: 0, zq_every: 3 };
    let mut mc = Controller::new(cfg.clone());
    mc.internal_refresh = false;
    let mut pb = PinBench::new(cfg.dfi, &cfg.p, 2_000_000, 2_000_000);
    // one DFI cycle = 4 memory clocks = 3000 ps = one mc_clk cycle of the model
    let mut ucfg = Cfg::new(Fault::None);
    ucfg.mc_clk_ps = 3000;
    ucfg.cal_cycles = 12_000;
    let mut m = Model::new(ucfg);
    let mut mon = Monitor::new(ucfg);
    let mut pl = Pl::new(ucfg, 3);
    let mut ps = Ps::new(ucfg);
    let (mut last, mut seen_ack) = (Out::default(), false);
    let (mut queued, mut inflight, mut refs_model) = (0u64, false, 0u64);
    let mut prev_rsp = PhyCycle::default();
    let mut app_prev = AppIn::default();
    let mut calib_at_cal_done = true;
    pb.run_with(cycles, &mut |n, rsp| -> CtlCycle {
        let c = n + 1;
        let before = *mc.out();
        if c == ucfg.cal_cycles {
            calib_at_cal_done = before.calib_complete;
        }
        pl.step(c, &last);
        if let Some(x) = cut_rank0_at
            && c >= x
        {
            pl.en[0] &= !1;
        }
        let w = ps.step(c, seen_ack);
        let o = m.step(&In { rank_en: pl.en, ref_req: [false; MAXCH], reg: ps.reg() });
        mon.step(c * ucfg.mc_clk_ps, &Pins { en: pl.en, ack: o.ack, available: o.available, cal_done: o.cal_done }, &Ev { reg: w, refs: o.refs });
        seen_ack |= o.ack.iter().any(|&a| a != 0);
        last = o;
        // the REF events of (channel 0, rank 0) are the user's refresh requests of the DDRMC's controller; the controller acks each when its REF has gone out
        if o.refs[0] & 1 != 0 {
            queued += 1;
            refs_model += 1;
        }
        if before.ref_ack {
            inflight = false;
        }
        let want = queued > 0 && !inflight && before.calib_complete;
        if want {
            queued -= 1;
            inflight = true;
        }
        let app = AppIn { ref_req: want, ..AppIn::default() };
        let (_, ctl) = mc.cycle(&app_prev, &prev_rsp);
        app_prev = app;
        prev_rsp = *rsp;
        ctl
    });
    assert!(calib_at_cal_done, "the controller must be calibrated when the model's cal_done rises");
    R { refs_model, refs_dram: mc.stats.refreshes, dev_viol: pb.log.device_violations.clone(), dfi_viol: pb.log.dfi_violations.len(), mon: mon.viol.clone(), acks0: mon.acks[0][0] }
}

#[test]
fn every_counted_request_is_one_refresh_at_the_dram_and_the_device_model_is_content() {
    // 90 tREFI at 2600 DFI cycles per tREFI would be slow; 12 tREFI is beyond the 9 tREFI postponement window several times over
    let r = run(12_000 + 12 * 2600, None);
    assert!(r.mon.is_empty(), "{:?}", r.mon);
    assert!(r.acks0 >= 8, "only {} handshakes on (channel 0, rank 0)", r.acks0);
    assert!(r.refs_model >= 8);
    // the last REF may still be in flight at the end of the run
    assert!(r.refs_dram <= r.refs_model && r.refs_model - r.refs_dram <= 1, "model {} REFs, DRAM {}", r.refs_model, r.refs_dram);
    assert!(r.dev_viol.is_empty(), "device violations: {:?}", &r.dev_viol[..r.dev_viol.len().min(3)]);
    assert_eq!(r.dfi_viol, 0);
}

#[test]
fn without_requests_the_dram_is_not_refreshed_and_the_device_model_notices() {
    // the user stops requesting rank 0 after 3 tREFI of user mode: the controller does not refresh by itself, so the postponement limit of the device is exceeded
    let r = run(12_000 + 16 * 2600, Some(12_000 + 3 * 2600));
    assert!(r.refs_dram <= 4, "{} REFs reached the DRAM although the user stopped requesting", r.refs_dram);
    assert!(r.dev_viol.iter().any(|v| v.contains("postpone") || v.contains("tREFI")), "no postponement violation: {:?}", &r.dev_viol[..r.dev_viol.len().min(3)]);
}
