// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Behavioural tests of the controller that the limit tests do not reach: the initialization sequence (JESD79-5 3.4/3.5: MRW, MPC, MRR) with its waits,
//! the refresh manager (tREFI tick, postponement up to `max_postpone`, REFab / REFsb order, JESD79-5 4.13), refresh management (4.41: RFM after RAAIMT
//! activations of a bank), the user interface (address checks, queue depth, `idle`) and the address map. Every expected number is written here from the
//! parameter tables or the clause, not read back from the controller's internals.

mod common;
use common::*;
use ddr5::command::{First, decode_first, enc_mpc, enc_mrr, enc_mrw, mpc};
use ddr5::{Config, Width};
use dfi_phy::DfiPhyModel;
use ddr5_mc::params::MR8_VALUE;
use ddr5_mc::{AddrMap, Ddr5Mc, Fault, McConfig, Params, RefreshMode, Request};

fn init_rig(spec: &Spec) -> Rig {
    let mut rig = Rig::new(spec);
    let mut n = 0;
    while rig.init_done_at.is_none() && n < 200_000 {
        rig.step();
        n += 1;
    }
    assert!(rig.init_done_at.is_some(), "initialization did not finish");
    rig
}

fn params(spec: &Spec, rig: &Rig) -> Params {
    Params::new(Config::new(spec.width, spec.density, spec.grade, spec.bin).unwrap(), &rig.phy.link())
}

#[test]
fn initialization_commands_order_values_and_waits_are_exact() {
    for refresh in [RefreshMode::AllBank, RefreshMode::SameBank] {
        let spec = Spec { refresh, ..Spec::default() };
        let rig = init_rig(&spec);
        let p = params(&spec, &rig);
        let fgr = refresh == RefreshMode::SameBank;
        let mrw_gap = p.tmrd.max(p.tmrw) + 2;
        // (first CA word, wait before the next command in memory clocks)
        let want: Vec<(u16, i64)> = vec![
            (enc_mrw(0, p.mr0_value, false).0, mrw_gap),
            (enc_mrw(6, p.mr6_value(), false).0, mrw_gap),
            (enc_mrw(8, MR8_VALUE, false).0, mrw_gap),
            (enc_mrw(13, p.mr13_code, false).0, mrw_gap),
            (enc_mrw(4, if fgr { 0x11 } else { 0x01 }, false).0, mrw_gap),
            (enc_mpc(mpc::ZQ_START), p.tzqcal + 4),
            (enc_mpc(mpc::ZQ_LATCH), p.tzqlat + 4),
            (enc_mpc(mpc::DLL_RESET), p.tdllk + 4),
            (enc_mrr(8).0, p.tmrr.max(p.rl + 9) + 4),
        ];
        let got: Vec<u16> = rig.cmd_log.iter().map(|c| c.1).collect();
        assert_eq!(got, want.iter().map(|w| w.0).collect::<Vec<_>>(), "{refresh:?}: initialization command words in order");
        // the first command comes four DFI clocks after the controller saw dfi_init_complete
        let seen = rig.init_seen.unwrap() as i64;
        assert_eq!(rig.cmd_log[0].0, 2 * (seen + 4), "{refresh:?}: first command");
        for (k, w) in want.iter().enumerate().take(want.len() - 1) {
            assert_eq!(rig.cmd_log[k + 1].0 - rig.cmd_log[k].0, w.1, "{refresh:?}: wait after command {k}");
        }
        // initialization finishes when the wait after the last command has elapsed (checked at the first memory clock of a DFI clock)
        let end = rig.cmd_log.last().unwrap().0 + want.last().unwrap().1;
        assert_eq!(rig.init_done_at.unwrap() as i64, end / 2, "{refresh:?}: init done");
        assert_eq!(rig.mc.stats.mode_cmds, 9);
        // the device took them: the registers hold what was written
        assert_eq!(rig.phy.mode_register(0), p.mr0_value);
        assert_eq!(rig.phy.mode_register(6), p.mr6_value());
        assert_eq!(rig.phy.mode_register(8), MR8_VALUE);
        assert_eq!(rig.phy.mode_register(13), p.mr13_code);
        assert_eq!(rig.phy.mode_register(4) & 0x11, if fgr { 0x11 } else { 0x01 });
        assert!(rig.device_rules().is_empty() && rig.dfi_rules().is_empty());
    }
}

fn refs(rig: &Rig) -> Vec<(i64, First)> {
    rig.cmd_log.iter().map(|&(m, w)| (m, decode_first(w))).filter(|(_, f)| matches!(f, First::RefAb { .. } | First::RefSb { .. })).collect()
}

#[test]
fn an_idle_controller_refreshes_every_trefi_exactly_in_both_modes() {
    for refresh in [RefreshMode::AllBank, RefreshMode::SameBank] {
        let spec = Spec { refresh, ..Spec::default() };
        let mut rig = init_rig(&spec);
        let p = params(&spec, &rig);
        // the first tick is one period after the memory clock at which the initialization finished: the end of the wait after its last command
        let done_m = rig.cmd_log.last().unwrap().0 + p.tmrr.max(p.rl + 9) + 4;
        let (period, bpg) = (if refresh == RefreshMode::SameBank { p.trefi2 / p.banks_per_group as i64 } else { p.trefi1 }, p.banks_per_group as i64);
        let end = done_m + 6 * period + 200;
        while (rig.steps as i64) * 2 < end {
            rig.step();
        }
        let r = refs(&rig);
        assert_eq!(r.len(), 6, "{refresh:?}: refreshes in six periods");
        for (k, (m, f)) in r.iter().enumerate() {
            assert_eq!(*m, done_m + (k as i64 + 1) * period, "{refresh:?}: refresh {k} issue clock");
            match (refresh, f) {
                (RefreshMode::AllBank, First::RefAb { rir: false, rm: true }) => {}
                (RefreshMode::SameBank, First::RefSb { ba, rir: false, rm: true }) => assert_eq!(*ba as i64, k as i64 % bpg, "REFsb bank address order"),
                _ => panic!("{refresh:?}: refresh command {f:?}"),
            }
        }
        assert!(rig.device_rules().is_empty() && rig.dfi_rules().is_empty());
    }
}

#[test]
fn refresh_is_postponed_behind_traffic_up_to_max_postpone_and_no_further() {
    for postpone in [0u32, 2, 4] {
        let spec = Spec { max_postpone: postpone, ..Spec::default() };
        let mut rig = init_rig(&spec);
        let p = params(&spec, &rig);
        let done_m = rig.cmd_log.last().unwrap().0 + p.tmrr.max(p.rl + 9) + 4;
        let cfg = Config::new(spec.width, spec.density, spec.grade, spec.bin).unwrap();
        let mut tr = Traffic::new(11, spec.width, &cfg);
        tr.write_pct = 50;
        // saturated traffic for ~14 tREFI: a request every clock the queues take
        let stop = done_m + 14 * p.trefi1;
        let mut pending: Option<(Request, Option<[u16; 16]>)> = None;
        while (rig.steps as i64) * 2 < stop {
            if pending.is_none() {
                pending = Some(tr.next());
            }
            let (r, e) = pending.take().unwrap();
            match rig.mc.submit(r) {
                Ok(()) => {
                    if let Some(d) = e {
                        rig.expect_read(r.id, d);
                    }
                }
                Err(r) => pending = Some((r, e)),
            }
            rig.step();
        }
        let r = refs(&rig);
        assert!(r.len() >= 5, "postpone {postpone}: only {} refreshes", r.len());
        for (k, (m, _)) in r.iter().enumerate() {
            // ticks so far (one per tREFI1 from done + tREFI1) minus refreshes issued before this one = the refresh debt when it issued
            let ticks = (m - done_m) / p.trefi1;
            let debt = ticks - k as i64;
            assert_eq!(debt, postpone as i64 + 1, "postpone {postpone}: refresh {k} at {m}: debt {debt}");
        }
        assert!(rig.device_rules().is_empty() && rig.dfi_rules().is_empty(), "{:?} {:?}", rig.device_rules(), rig.dfi_rules());
    }
}

/// `n` writes that alternate between two rows of bank (0, 0): every one is a row conflict, so every one is an ACT of the same bank.
fn thrash_one_bank(rig: &mut Rig, n: u32) {
    let mut i = 0;
    while i < n {
        let r = Request { id: i + 1, write: true, bg: 0, ba: 0, row: 7 + (i % 2) * 1000, col: 0, data: [0x11; 16] };
        if rig.mc.submit(r).is_ok() {
            i += 1;
        }
        rig.step();
    }
    rig.drain(400_000);
}

#[test]
fn rfm_is_issued_after_exactly_raaimt_activations_of_a_bank() {
    // RAAIMT 32 in normal mode, 16 in fine granularity mode (MR58 default 0x69, "defined here"); refresh is stopped so only the activations count
    for (refresh, imt) in [(RefreshMode::AllBank, 32usize), (RefreshMode::SameBank, 16)] {
        let spec = Spec { refresh, fault: Fault::RefSkip { after: 0 }, ..Spec::default() };
        let mut rig = init_rig(&spec);
        thrash_one_bank(&mut rig, 3 * imt as u32 + 5);
        let seq: Vec<bool> = rig
            .cmd_log
            .iter()
            .map(|&(_, w)| decode_first(w))
            .filter_map(|f| match f {
                First::Act { .. } => Some(false),
                First::RfmAb | First::RfmSb { .. } => Some(true),
                _ => None,
            })
            .collect();
        let rfm_at: Vec<usize> = seq.iter().enumerate().filter(|&(_, &r)| r).map(|(i, _)| i).collect();
        assert!(rfm_at.len() >= 2, "{refresh:?}: RFM commands {}", rfm_at.len());
        // number of activations before the first RFM, and between consecutive RFM commands
        let mut prev = 0;
        for (j, &i) in rfm_at.iter().enumerate() {
            let acts = seq[prev..i].iter().filter(|&&r| !r).count();
            assert_eq!(acts, imt, "{refresh:?}: activations before RFM {j}");
            prev = i;
        }
        assert!(rig.device_rules().is_empty() && rig.dfi_rules().is_empty(), "{:?} {:?}", rig.device_rules(), rig.dfi_rules());
    }
}

#[test]
fn rfm_off_issues_no_rfm_command() {
    let spec = Spec { rfm: false, fault: Fault::RefSkip { after: 0 }, ..Spec::default() };
    let mut rig = init_rig(&spec);
    thrash_one_bank(&mut rig, 70);
    assert_eq!(rig.mc.stats.rfmabs + rig.mc.stats.rfmsbs, 0);
    assert_eq!(rig.mc.stats.acts, 70);
}

#[test]
fn the_user_interface_checks_addresses_and_back_pressure_exactly() {
    let cfg = Config::new(Width::X8, 16, 4800, 'B').unwrap();
    let g = cfg.geometry();
    let rig = Rig::new(&Spec::default());
    let mut mc = Ddr5Mc::new(McConfig::new(cfg), &rig.phy.link());
    let ok = |bg: u8, ba: u8, row: u32, col: u32| Request { id: 1, write: true, bg, ba, row, col, data: [0; 16] };
    // the last valid address of every field is accepted, one past it is not
    let (lbg, lba, lrow, lcol) = (g.bank_groups as u8 - 1, g.banks_per_group as u8 - 1, (1u32 << g.row_bits) - 1, g.cols - 16);
    assert!(mc.submit(ok(lbg, lba, lrow, lcol)).is_ok());
    assert!(mc.submit(ok(lbg + 1, 0, 0, 0)).is_err(), "bank group out of range");
    assert!(mc.submit(ok(0, lba + 1, 0, 0)).is_err(), "bank address out of range");
    assert!(mc.submit(ok(0, 0, lrow + 1, 0)).is_err(), "row out of range");
    assert!(mc.submit(ok(0, 0, 0, g.cols)).is_err(), "column out of range");
    assert!(mc.submit(ok(0, 0, 0, 8)).is_err(), "column not a multiple of 16");
    assert!(mc.submit(ok(0, 0, 0, 1)).is_err(), "column not a multiple of 16");
    assert_eq!(mc.queued(), 1);
    // queue depth: McConfig::new defaults to 8 per bank; the ninth request of one bank is refused, another bank still takes it
    let c = McConfig::new(cfg);
    assert_eq!((c.queue_depth, c.max_postpone, c.max_open_trefi, c.rfm, c.refresh), (8, 2, 2, true, RefreshMode::AllBank));
    assert!(matches!(c.fault, Fault::None));
    for k in 0..8 {
        assert!(mc.submit(ok(1, 1, 5, 16 * k)).is_ok(), "request {k}");
    }
    assert!(mc.submit(ok(1, 1, 5, 0)).is_err(), "ninth request of one bank");
    assert!(mc.submit(ok(1, 2, 5, 0)).is_ok(), "another bank has its own queue");
    assert_eq!(mc.queued(), 10);
    assert!(!mc.idle());
}

#[test]
fn idle_means_nothing_queued_in_flight_or_scheduled() {
    let spec = Spec::default();
    let mut rig = init_rig(&spec);
    assert!(rig.mc.idle());
    // a read: issued from the queue, data still to come back
    let w = Request { id: 1, write: true, bg: 2, ba: 1, row: 9, col: 0, data: [0x5a; 16] };
    rig.mc.submit(w).unwrap();
    let mut seen_wr_window = false;
    let mut n = 0;
    while rig.mc.stats.writes == 0 && n < 5000 {
        assert!(!rig.mc.idle(), "queued write");
        rig.step();
        n += 1;
    }
    // the write command is out: the queue is empty but the data enable window is still scheduled
    if !rig.mc.idle() {
        seen_wr_window = true;
    }
    assert!(seen_wr_window, "a write whose data windows are scheduled is not idle");
    rig.drain(50_000);
    assert!(rig.mc.idle());
    let r = Request { id: 2, write: false, bg: 2, ba: 1, row: 9, col: 0, data: [0; 16] };
    rig.expect_read(2, [0x5a; 16]);
    rig.mc.submit(r).unwrap();
    let mut n = 0;
    while rig.mc.stats.reads == 0 && n < 5000 {
        rig.step();
        n += 1;
    }
    assert!(!rig.mc.idle(), "a read in flight is not idle");
    rig.drain(50_000);
    assert!(rig.mc.idle());
    assert_eq!((rig.reads_ok, rig.reads_bad), (1, 0));
}

#[test]
fn the_address_map_puts_the_bank_group_in_the_lowest_bits() {
    let cfg = Config::new(Width::X8, 16, 4800, 'B').unwrap();
    let g = cfg.geometry();
    let m = AddrMap::new(&cfg);
    assert_eq!((m.bank_groups, m.banks_per_group, m.bursts_per_row, m.rows), (g.bank_groups, g.banks_per_group, g.cols / 16, 1 << g.row_bits));
    let (bgs, bpg, bpr) = (m.bank_groups as u64, m.banks_per_group as u64, m.bursts_per_row as u64);
    assert_eq!(m.capacity_bursts(), bgs * bpg * bpr * m.rows as u64);
    assert_eq!(m.decode(0), (0, 0, 0, 0));
    assert_eq!(m.decode(1), (1, 0, 0, 0));
    assert_eq!(m.decode(bgs - 1), (bgs as u8 - 1, 0, 0, 0));
    assert_eq!(m.decode(bgs), (0, 0, 0, 16));
    assert_eq!(m.decode(bgs * (bpr - 1)), (0, 0, 0, 16 * (bpr as u32 - 1)));
    assert_eq!(m.decode(bgs * bpr), (0, 1, 0, 0));
    assert_eq!(m.decode(bgs * bpr * (bpg - 1) + 3), (3, bpg as u8 - 1, 0, 0));
    assert_eq!(m.decode(bgs * bpr * bpg), (0, 0, 1, 0));
    assert_eq!(m.decode(bgs * bpr * bpg * 5 + bgs * 2 + 1), (1, 0, 5, 32));
    // modulo the capacity
    assert_eq!(m.decode(m.capacity_bursts()), (0, 0, 0, 0));
    assert_eq!(m.decode(m.capacity_bursts() + 1), (1, 0, 0, 0));
    assert_eq!(m.decode(m.capacity_bursts() - 1), (bgs as u8 - 1, bpg as u8 - 1, m.rows - 1, 16 * (bpr as u32 - 1)));
}

#[test]
fn the_counters_and_the_bookkeeping_match_what_went_on_the_bus() {
    for refresh in [RefreshMode::AllBank, RefreshMode::SameBank] {
        let spec = Spec { refresh, ..Spec::default() };
        let cfg = Config::new(spec.width, spec.density, spec.grade, spec.bin).unwrap();
        let mut rig = Rig::new(&spec);
        assert_eq!(rig.mc.now(), 0);
        let mut tr = Traffic::new(21, spec.width, &cfg);
        tr.rows = 40;
        run_traffic(&mut rig, &mut tr, 6000, 6_000_000);
        let mut c = [0u64; 10];
        for &(_, w) in &rig.cmd_log {
            match decode_first(w) {
                First::Act { .. } => c[0] += 1,
                First::Rd { .. } => c[1] += 1,
                First::Wr { .. } => c[2] += 1,
                First::PrePb { .. } => c[3] += 1,
                First::PreAb => c[4] += 1,
                First::PreSb { .. } => c[5] += 1,
                First::RefAb { .. } => c[6] += 1,
                First::RefSb { .. } => c[7] += 1,
                First::RfmAb => c[8] += 1,
                First::RfmSb { .. } => c[9] += 1,
                _ => {}
            }
        }
        let s = &rig.mc.stats;
        assert_eq!(c, [s.acts, s.reads, s.writes, s.pres, s.preabs, s.presbs, s.refabs, s.refsbs, s.rfmabs, s.rfmsbs], "{refresh:?}: stats vs the command words");
        assert!(c.iter().filter(|&&x| x > 0).count() >= 7, "{refresh:?}: the run exercises the command kinds: {c:?}");
        assert_eq!(rig.mc.refreshes_issued() as u64, s.refabs + s.refsbs);
        // reads and writes the user asked for are the ones issued, and every request was answered exactly once
        assert_eq!(rig.resp_log.len() as u64, s.reads + s.writes);
        assert_eq!(rig.write_acks, s.writes);
        assert_eq!((rig.reads_ok, rig.reads_bad), (s.reads, 0));
        assert!(rig.device_rules().is_empty() && rig.dfi_rules().is_empty());
    }
}

#[test]
fn responses_carry_their_clocks_and_a_write_acknowledge_carries_no_data() {
    let spec = Spec::default();
    let mut rig = init_rig(&spec);
    let w = Request { id: 7, write: true, bg: 3, ba: 2, row: 40, col: 32, data: [0xa5; 16] };
    let r = Request { id: 8, write: false, bg: 3, ba: 2, row: 40, col: 32, data: [0; 16] };
    rig.mc.submit(w).unwrap();
    rig.mc.submit(r).unwrap();
    rig.expect_read(8, [0xa5; 16]);
    rig.drain(100_000);
    assert_eq!(rig.resp_log.len(), 2);
    let (_, wr) = rig.resp_log.iter().find(|(_, x)| x.write).copied().unwrap();
    assert_eq!((wr.id, wr.write, wr.data), (7, true, [0; 16]));
    let (step, rd) = rig.resp_log.iter().find(|(_, x)| !x.write).copied().unwrap();
    assert_eq!((rd.id, rd.data), (8, [0xa5; 16]));
    // a write is acknowledged at the memory clock its command goes out; a read at the first memory clock of the DFI clock that delivered its last word
    let wr_cmd = rig.cmd_log.iter().find(|&&(_, w)| matches!(decode_first(w), First::Wr { .. })).unwrap().0;
    assert_eq!(wr.at, wr_cmd);
    assert_eq!(rd.at, 2 * (step as i64 - 1));
}

#[test]
fn a_row_left_open_is_closed_at_the_open_time_limit() {
    // the refresh is stopped, so only the open-time guard (max_open_trefi x tREFI1) can close the row of a lone request
    let spec = Spec { fault: Fault::RefSkip { after: 0 }, ..Spec::default() };
    let mut rig = init_rig(&spec);
    let p = params(&spec, &rig);
    rig.mc.submit(Request { id: 1, write: true, bg: 1, ba: 1, row: 3, col: 0, data: [1; 16] }).unwrap();
    for _ in 0..(4 * p.trefi1) / 2 {
        rig.step();
    }
    let act = rig.cmd_log.iter().find(|&&(_, w)| matches!(decode_first(w), First::Act { .. })).unwrap().0;
    let pre = rig.cmd_log.iter().find(|&&(_, w)| matches!(decode_first(w), First::PrePb { .. })).unwrap().0;
    assert_eq!(pre - act, 2 * p.trefi1, "the row is closed exactly max_open_trefi x tREFI1 after it was opened");
    assert!(rig.device_rules().is_empty(), "tRAS(max) is not reached: {:?}", rig.device_rules());
}

#[test]
fn is_x4_follows_the_device_width() {
    for (w, x4) in [(Width::X4, true), (Width::X8, false), (Width::X16, false)] {
        let cfg = Config::new(w, 16, 4800, 'B').unwrap();
        let rig = Rig::new(&Spec { width: w, ..Spec::default() });
        assert_eq!(Ddr5Mc::new(McConfig::new(cfg), &rig.phy.link()).is_x4(), x4, "{w:?}");
    }
}

#[test]
fn a_phy_initiated_update_at_any_moment_of_busy_traffic_is_handled_cleanly() {
    // 64 runs, the PHY raises its update request one DFI clock later each: every phase of the controller's command and data windows meets one. The acknowledge
    // must come once the scheduled data enables have gone out (DFI6-UPD-6), and the controller must carry on afterwards.
    let spec = Spec::default();
    let cfg = Config::new(spec.width, spec.density, spec.grade, spec.bin).unwrap();
    let mut worst = 0;
    let mut p = None;
    for k in 0..64u64 {
        let mut rig = init_rig(&spec);
        p = Some(params(&spec, &rig));
        let base = rig.steps + 300;
        rig.phy.phyupd_at = Some(base + k);
        let mut tr = Traffic::new(0xb0 + k, spec.width, &cfg);
        tr.write_pct = 50;
        let mut pending: Option<(Request, Option<[u16; 16]>)> = None;
        let stop = base + 600;
        while rig.steps < stop {
            if pending.is_none() {
                pending = Some(tr.next());
            }
            let (r, e) = pending.take().unwrap();
            match rig.mc.submit(r) {
                Ok(()) => {
                    if let Some(d) = e {
                        rig.expect_read(r.id, d);
                    }
                }
                Err(r) => pending = Some((r, e)),
            }
            rig.step();
        }
        rig.drain(100_000);
        assert_eq!(rig.phyupd_lat.len(), 1, "run {k}: one update, one acknowledge");
        worst = worst.max(rig.phyupd_lat[0]);
        assert!(rig.device_rules().is_empty() && rig.dfi_rules().is_empty(), "run {k}: {:?} {:?}", rig.device_rules(), rig.dfi_rules());
        assert_eq!(rig.reads_bad, 0, "run {k}");
        assert!(rig.mc.idle() && rig.outstanding_reads() == 0, "run {k}: the controller carried on to the end");
    }
    // the acknowledge is always decided by the data windows having drained, never by the response deadline (tphyupd_resp less the two clocks of the registered
    // round trip): the deadline arm of the controller is a safety net that traffic cannot reach
    let p = p.unwrap();
    assert!(worst + 2 < p.tphyupd_resp, "worst drain {worst} DFI clocks, deadline {}", p.tphyupd_resp);
    assert!(worst > 0, "some update waited for a window to drain");
}

/// Measures of the scheduler's preferences over a saturated mixed run: (column commands, direction switches, columns on the same bank group as the one before,
/// ACTs, ACTs on the same bank group as the one before).
fn preferences(refresh: RefreshMode, rows: u64, seed: u64) -> (u64, u64, u64, u64, u64) {
    let spec = Spec { refresh, ..Spec::default() };
    let cfg = Config::new(spec.width, spec.density, spec.grade, spec.bin).unwrap();
    let mut rig = Rig::new(&spec);
    rig.mc.trace = Some(Vec::new());
    let mut tr = Traffic::new(seed, spec.width, &cfg);
    tr.rows = rows;
    run_traffic(&mut rig, &mut tr, 6000, 6_000_000);
    let bpg = rig.mc.p.banks_per_group as usize;
    let t = rig.mc.trace.take().unwrap();
    let (mut cols, mut sw, mut same_bg, mut acts, mut act_same) = (0, 0, 0, 0, 0);
    let (mut lastdir, mut lastbg, mut lastactbg) = (None, None, None);
    for (_, s) in &t {
        let num = |s: &str| s.trim_start_matches(|c: char| !c.is_ascii_digit()).split(|c: char| !c.is_ascii_digit()).next().unwrap().parse::<usize>().unwrap();
        if s.starts_with("Col(") {
            let wr = s.ends_with("WR");
            let bg = num(s) / bpg;
            cols += 1;
            if lastdir.is_some_and(|d| d != wr) {
                sw += 1;
            }
            if lastbg == Some(bg) {
                same_bg += 1;
            }
            lastdir = Some(wr);
            lastbg = Some(bg);
        } else if s.starts_with("Act(") {
            let bg = num(s) / bpg;
            acts += 1;
            if lastactbg == Some(bg) {
                act_same += 1;
            }
            lastactbg = Some(bg);
        }
    }
    (cols, sw, same_bg, acts, act_same)
}

#[test]
fn the_scheduler_batches_directions_and_alternates_bank_groups() {
    // preferences, not rules (every order is legal; the limits are enforced by the earliest-legal-clock functions): same direction as the last column command first,
    // a different bank group from the last column command (tCCD_S instead of tCCD_L) first, a different bank group for the next ACT (tRRD_S) first
    for (rows, seed) in [(3u64, 5u64), (40, 6)] {
        let (cols, sw, same_bg, acts, act_same) = preferences(RefreshMode::AllBank, rows, seed);
        assert!(sw * 100 < cols * 8, "rows {rows}: {sw} direction switches in {cols} column commands");
        assert!(same_bg * 100 < cols * 5, "rows {rows}: {same_bg} same-bank-group successions in {cols} column commands");
        assert!(act_same * 100 < acts * 10, "rows {rows}: {act_same} same-bank-group successions in {acts} activations");
    }
}

#[test]
fn the_open_time_guard_closes_a_busy_row_at_the_first_legal_clock() {
    // a stream of row hits keeps one row busy past the open-time limit: the precharge then goes out as soon as the last write's recovery allows
    let spec = Spec { fault: Fault::RefSkip { after: 0 }, ..Spec::default() };
    let mut rig = init_rig(&spec);
    let p = params(&spec, &rig);
    let mut i = 0u32;
    let stop = rig.steps + (5 * p.trefi1 / 4) as u64;
    while rig.steps < stop {
        let r = Request { id: i + 1, write: true, bg: 0, ba: 0, row: 9, col: 16 * (i % 8), data: [3; 16] };
        if rig.mc.submit(r).is_ok() {
            i += 1;
        }
        rig.step();
    }
    let act = rig.cmd_log.iter().find(|&&(_, w)| matches!(decode_first(w), First::Act { .. })).unwrap().0;
    let (pre, _) = rig.cmd_log.iter().find(|&&(_, w)| matches!(decode_first(w), First::PrePb { .. })).map(|&(m, w)| (m, w)).unwrap();
    let last_wr = rig.cmd_log.iter().rfind(|&&(m, w)| m < pre && matches!(decode_first(w), First::Wr { .. })).unwrap().0;
    assert!(pre - act >= 2 * p.trefi1);
    assert_eq!(pre, (act + 2 * p.trefi1).max(last_wr + p.wl + 8 + p.nwr), "the guard waits for the write recovery of the last write, no longer");
    assert!(rig.device_rules().is_empty() && rig.dfi_rules().is_empty());
}

#[test]
fn the_open_time_guard_waits_for_the_write_recovery_of_a_late_write_with_nothing_queued() {
    // one row hit arrives just before the limit and is the last request: the queue is empty when the guard fires, so only the guard (not the conflict
    // precharge) can close the row, and it must wait for exactly that write's recovery
    let spec = Spec { fault: Fault::RefSkip { after: 0 }, ..Spec::default() };
    let mut rig = init_rig(&spec);
    let p = params(&spec, &rig);
    rig.mc.submit(Request { id: 1, write: true, bg: 1, ba: 1, row: 3, col: 0, data: [1; 16] }).unwrap();
    while rig.cmd_log.is_empty() || !rig.cmd_log.iter().any(|&(_, w)| matches!(decode_first(w), First::Act { .. })) {
        rig.step();
    }
    let act = rig.cmd_log.iter().find(|&&(_, w)| matches!(decode_first(w), First::Act { .. })).unwrap().0;
    while (rig.steps as i64) * 2 < act + 2 * p.trefi1 - 40 {
        rig.step();
    }
    rig.mc.submit(Request { id: 2, write: true, bg: 1, ba: 1, row: 3, col: 16, data: [2; 16] }).unwrap();
    for _ in 0..400 {
        rig.step();
    }
    let pre = rig.cmd_log.iter().find(|&&(_, w)| matches!(decode_first(w), First::PrePb { .. })).unwrap().0;
    let last_wr = rig.cmd_log.iter().rfind(|&&(m, w)| m < pre && matches!(decode_first(w), First::Wr { .. })).unwrap().0;
    assert!(last_wr > act + 2 * p.trefi1 - 100 && last_wr < act + 2 * p.trefi1, "the late write goes out before the limit: {last_wr}");
    assert_eq!(pre, last_wr + p.wl + 8 + p.nwr);
}
