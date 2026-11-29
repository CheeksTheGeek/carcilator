// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Per bit training against devices with a DQ data eye (JESD79-4C 13.6 Table 171; `ddr4::eye`) on a board with per bit skew: the PHY's
//! calibration engine (`ddr4_dfi::train`) finds a delay for every DQ bit of write and read, the VrefDQ and (per rank) all of them again for
//! the other ranks. The same board and eye without training fail (unknown bits, wrong data, Rx mask violations); with training the traffic
//! is clean and identical to the DFI-level memory (the fast path). At DDR4-2400 and DDR4-3200.

#![allow(clippy::field_reassign_with_default)]

use ddr4::{Density, EyeCfg, Uninit, Width};
use ddr4_dfi::dfi::{CtlCycle, DfiCfg, PhyCycle};
use ddr4_dfi::tb::{Board, FastBench, Op, PinBench, Player, Script};
use ddr4_dfi::traffic::random_traffic;
use ddr4_dfi::{Data, DramParams, TrainReport};

const LANES: usize = 8;
const TRAIN_CYCLES: u64 = 30_000;
const SEED: u64 = 5;
const ROUNDS: usize = 12;

fn params(grade: &str, tck: u32) -> DramParams {
    DramParams::new(Width::X8, Density::Gb4, grade, tck, true).unwrap()
}

/// How much later DQ `b` of lane `l` reaches the component than its DQS: 20..153 ps at DDR4-2400, 15..99 ps at DDR4-3200 (the write delay lines
/// advance a bit by at most 24 taps = a quarter clock minus half its data window).
fn wr_sk(tck: u32, l: usize, b: usize) -> u64 {
    let k = ((b * 5 + l * 3) % 8) as u64;
    if tck > 700 { 20 + 19 * k } else { 15 + 12 * k }
}

/// How much later DQ `b` of lane `l` reaches the PHY than the lane's read data: 0..77 ps at DDR4-2400, 0..35 ps at DDR4-3200 (the lane's data
/// must still fit one of the four quarter clock capture points of the read gate).
fn rd_sk(tck: u32, l: usize, b: usize) -> u64 {
    ((b * 3 + l) % 8) as u64 * if tck > 700 { 11 } else { 5 }
}

fn board(tck: u32) -> Board {
    Board::flyby(LANES, 156, 6, 215, 12).with_bit_skew(move |l, b| if b < 8 { wr_sk(tck, l, b) } else { 30 }, move |l, b| rd_sk(tck, l, b))
}

/// The component's eye: receiver offsets of +-16 ps (tDQS2DQ), read data final 0..35 ps after the strobe edge and valid until 0.8 UI.
fn eye(tck: u32) -> impl Fn(usize, usize) -> EyeCfg {
    move |_rank, l| {
        let mut e = EyeCfg::default();
        for b in 0..8 {
            e.rx_offset_ps[b] = (((7 * b + 3 * l) % 5) as i32 - 2) * 8;
            e.rd_late_ps[b] = if tck > 700 { 5 } else { 2 } * b as u32;
            e.rd_hold_ps[b] = tck * 4 / 10;
        }
        e.rx_offset_ps[16] = 8;
        e
    }
}

struct Out {
    rep: Option<TrainReport>,
    failure: Option<String>,
    log: Vec<String>,
    dfi_viol: usize,
    dev_viol: Vec<String>,
    reads: Vec<(u64, Data)>,
    /// The DFI cycle at which the traffic began.
    n0: u64,
    /// Rx mask hits inside the training sweeps (the probes of the delay and VrefDQ sweeps, by design) and device violations of the traffic.
    probe_hits: usize,
    cycles: u64,
}

fn is_sweep(v: &str) -> bool {
    // the write leveling sweep crosses the CK edge (WL-SWEEP-EDGES in the shell), those hits are not violations of the traffic
    v.contains("tWLS") || v.contains("tWLH")
}

/// Run the DFI cycles of a controller: init, (the three leveling handshakes when `train`), then the random traffic of `Script` s2.
fn run(p: &DramParams, train: bool, board: Board, e: &dyn Fn(usize, usize) -> EyeCfg, ranks: usize) -> Out {
    run_to(p, train, board, e, ranks, 0)
}

/// Point every operation of a script at rank `rank`.
fn retarget(s: &mut Script, rank: usize) {
    for op in s.ops.values_mut() {
        match op {
            Op::Cmd(c) | Op::Rd(c) | Op::Wr(c, _) => {
                if c.cs != 0 {
                    c.cs = 1 << rank;
                }
            }
        }
    }
}

/// As [`run`] with the traffic addressed to rank `trank`.
fn run_to(p: &DramParams, train: bool, board: Board, e: &dyn Fn(usize, usize) -> EyeCfg, ranks: usize, trank: usize) -> Out {
    let cfg = DfiCfg::new(4, LANES, p.wl(), p.rl()).with_ranks(ranks);
    let mut pb = if train {
        PinBench::with_training(cfg, p, p.train_cfg(ranks), 2_000_000, 2_000_000)
    } else {
        PinBench::new(cfg, p, 2_000_000, 2_000_000)
    };
    pb.set_board(board);
    pb.set_eye(e);
    let mut script = Script::default();
    let reset = 2_000_000u64.div_ceil(p.tck_ps as u64);
    let end = script.init(p, reset, reset);
    // every rank gets the initialization (the script's mode register sets and ZQ go to rank 0: the same one clock later to the others)
    let rank0: Vec<(u64, Op)> = script.ops.iter().map(|(g, o)| (*g, o.clone())).collect();
    for rk in 1..ranks {
        for (g, op) in &rank0 {
            if let Op::Cmd(c) = op {
                let mut c = *c;
                c.cs = 1 << rk;
                script.ops.insert(g + rk as u64, Op::Cmd(c));
            }
        }
    }
    let mut s2 = Script::default();
    s2.levels.push((0, true, true));
    let tend = random_traffic(&mut s2, p, LANES, 8, SEED, ROUNDS);
    retarget(&mut s2, trank);
    let mut player = Player::new(script, cfg);
    let mut traffic: Option<Player> = None;
    let start = end / 4 + 8;
    let mask = 0xffu16;
    let mut step = 0u8;
    let mut cnt = 0u32;
    let mut n0 = 0u64;
    let cycles = if train { start + TRAIN_CYCLES + tend / 4 + 4 } else { start + tend / 4 + 4 };
    pb.run_with(cycles, &mut |n, rsp: &PhyCycle| {
        if let Some(t) = traffic.as_mut() {
            return t.cycle(rsp);
        }
        let mut c: CtlCycle = player.cycle(rsp);
        if n >= start {
            if !train {
                n0 = n;
                traffic = Some(Player::new(s2.clone(), cfg));
                return traffic.as_mut().unwrap().cycle(rsp);
            }
            let (w, g, r) = (step == 0, step == 1, step == 2);
            c.wrlvl_en = w;
            c.rdlvl_gate_en = g;
            c.rdlvl_en = r;
            let done = cnt >= 2 && ((w && rsp.wrlvl_resp == mask) || ((g || r) && rsp.rdlvl_resp == mask));
            cnt += 1;
            if done && step < 3 {
                step += 1;
                cnt = 0;
                if step == 3 {
                    n0 = n + 1;
                    traffic = Some(Player::new(s2.clone(), cfg));
                }
            }
        }
        c
    });
    // violations before the traffic began are the probes of the sweeps (a delay beyond the window, a VrefDQ beyond the passing codes)
    let t_traffic = n0 * 4 * p.tck_ps as u64;
    let at = |v: &String| -> u64 { v.split(" violated at ").nth(1).and_then(|s| s.split(" ps").next()).and_then(|s| s.parse().ok()).unwrap_or(u64::MAX) };
    let all: Vec<String> = pb.log.device_violations.iter().filter(|v| !is_sweep(v)).cloned().collect();
    let probe_hits = if train { all.iter().filter(|v| at(v) < t_traffic && (v.contains("TdIVW") || v.contains("TdIPW"))).count() } else { 0 };
    let dev_viol: Vec<String> = if train { all.into_iter().filter(|v| at(v) >= t_traffic || !(v.contains("TdIVW") || v.contains("TdIPW"))).collect() } else { all };
    let (rep, failure, log) = match pb.phy.trainer_mut() {
        Some(t) => (Some(t.report.clone()), t.failure().map(|s| s.to_string()), t.take_log()),
        None => (None, None, Vec::new()),
    };
    Out {
        rep,
        failure,
        log,
        dfi_viol: pb.log.dfi_violations.len(),
        dev_viol,
        reads: pb.log.reads.clone(),
        probe_hits,
        n0,
        cycles,
    }
}

/// The fast path with the same traffic starting at DFI cycle `n0`.
fn fast(p: &DramParams, n0: u64, ranks: usize) -> Vec<(u64, Data)> {
    fast_to(p, n0, ranks, 0)
}

fn fast_to(p: &DramParams, n0: u64, ranks: usize, trank: usize) -> Vec<(u64, Data)> {
    let cfg = DfiCfg::new(4, LANES, p.wl(), p.rl()).with_ranks(ranks);
    let mut s = Script::default();
    let reset = 2_000_000u64.div_ceil(p.tck_ps as u64);
    s.init(p, reset, reset);
    let tend = random_traffic(&mut s, p, LANES, 4 * n0 + 8, SEED, ROUNDS);
    retarget(&mut s, trank);
    let mut fb = FastBench::new(cfg, Uninit::Zero);
    fb.run(tend / 4 + 4, &cfg, &mut Player::new(s, cfg));
    fb.log.reads.clone()
}

fn bad_reads(composed: &[(u64, Data)], fast: &[(u64, Data)]) -> usize {
    if composed.len() != fast.len() {
        return composed.len().max(fast.len());
    }
    composed.iter().zip(fast).filter(|(a, b)| a.0 != b.0 || a.1.v != b.1.v || a.1.x != b.1.x).count()
}

fn grades() -> [(&'static str, u32); 2] {
    [("DDR4-2400R", 833), ("DDR4-3200AA", 625)]
}

#[test]
fn untrained_fails_and_trained_passes_at_2400_and_3200() {
    for (grade, tck) in grades() {
        let p = params(grade, tck);
        // untrained: the same board, the same eye
        let bad = run(&p, false, board(tck), &eye(tck), 1);
        let reference = fast(&p, bad.n0, 1);
        let nbad = bad_reads(&bad.reads, &reference);
        let n_mask = bad.dev_viol.iter().filter(|v| v.contains("TdIVW")).count();
        eprintln!("{grade} untrained: {} device violations ({n_mask} TdIVW), {nbad} of {} read clocks wrong / unknown", bad.dev_viol.len(), reference.len());
        assert!(n_mask > 0, "{grade}: the untrained PHY must violate the Rx mask");
        assert!(nbad > 0, "{grade}: the untrained PHY must read wrong or unknown data");
        // trained
        let good = run(&p, true, board(tck), &eye(tck), 1);
        for l in &good.log {
            eprintln!("{grade}: {l}");
        }
        assert!(good.failure.is_none(), "{grade}: {:?}", good.failure);
        let rep = good.rep.as_ref().unwrap();
        assert!(rep.centre_done && rep.rank_done[0], "{grade}: training did not finish within {TRAIN_CYCLES} cycles");
        assert!(good.n0 > 0 && good.n0 < good.cycles, "{grade}: n0 {}", good.n0);
        eprintln!("{grade} trained (traffic from DFI cycle {}): vref {:?} window {:?}, {} Rx mask hits of the sweep probes", good.n0, rep.vref[0], rep.vref_win[0], good.probe_hits);
        assert!(good.probe_hits > 0, "{grade}: the sweeps probe beyond the windows");
        assert_eq!(good.dfi_viol, 0, "{grade}: DFI violations");
        assert!(good.dev_viol.is_empty(), "{grade}: device violations after training: {:?}", &good.dev_viol[..good.dev_viol.len().min(6)]);
        let reference = fast(&p, good.n0, 1);
        assert_eq!(bad_reads(&good.reads, &reference), 0, "{grade}: composed trained traffic equals the fast path");
        assert!(good.reads.len() > 20);
        // the trained taps follow the board: write tap = centre of the bit's window, shifted by the board skew minus the receiver offset
        let tp = ddr4_dfi::phy::tap_ps(tck) as i64;
        for l in 0..LANES {
            for b in 0..8 {
                let want = 24 + ((((7 * b + 3 * l) % 5) as i64 - 2) * 8 - wr_sk(tck, l, b) as i64) / tp;
                let got = rep.wr_tap[0][l][b] as i64;
                assert!((got - want).abs() <= 6, "{grade} lane {l} bit {b}: write tap {got}, expected about {want} from the board skew {} and offset", wr_sk(tck, l, b));
            }
        }
    }
}

/// A bit whose write delay would have to be beyond the delay line: named failure.
#[test]
fn a_bit_too_late_for_the_delay_line_fails_the_write_deskew_by_name() {
    let (grade, tck) = ("DDR4-3200AA", 625);
    let p = params(grade, tck);
    let mut b = board(tck);
    b.wr_bit_sk[5][3] = 300;
    let out = run(&p, true, b, &eye(tck), 1);
    let f = out.failure.expect("training must fail");
    eprintln!("{f}");
    assert!(f.starts_with("WR-DESKEW rank 0 lane 5 bit 3"), "{f}");
}

/// A broken read trace (DQ7 reads constant 0, which the gate stage's 0x00 pattern of DQ7 cannot tell apart): the MPR pattern 0x55 never arrives on that bit.
#[test]
fn a_stuck_read_bit_fails_the_read_deskew_by_name() {
    let (grade, tck) = ("DDR4-2400R", 833);
    let p = params(grade, tck);
    let mut b = board(tck);
    b.rd_stuck[2] = 1 << 7;
    let out = run(&p, true, b, &eye(tck), 1);
    let f = out.failure.expect("training must fail");
    eprintln!("{f}");
    assert!(f.starts_with("RD-DESKEW rank 0 lane 2 bit 7"), "{f}");
}

/// One lane's eye centre (Vcent_DQ) is 20 % of VDDQ above the others': the write deskew at the initial VrefDQ (or, closer, the common VrefDQ of the
/// rank) cannot work for it: named failure. (The `VREF-COMMON` reason itself needs lanes that train at the initial value and still share no
/// code, which the passing window of the DDR4-2400 / 3200 eye leaves no room for.)
#[test]
fn a_lane_whose_eye_centre_is_far_from_the_initial_vref_fails_by_name() {
    let (grade, tck) = ("DDR4-3200AA", 625);
    let p = params(grade, tck);
    // lane 1's board centre is 20 % of VDDQ above the others': the MR6 value of a rank is common
    let e = |rank: usize, l: usize| {
        let mut c = eye(tck)(rank, l);
        if l == 1 {
            c.vcent_pct_x100 += 2000;
        }
        c
    };
    let out = run(&p, true, board(tck), &e, 1);
    let f = out.failure.expect("training must fail");
    eprintln!("{f}");
    assert!(f.starts_with("VREF-COMMON rank 0") || f.starts_with("WR-DESKEW rank 0 lane 1"), "{f}");
}

/// Two ranks: every rank is trained on its own (the components of rank 1 receive 24 ps later than rank 0's), the delays differ by that offset,
/// and traffic to rank 1 is clean and equal to the fast path.
#[test]
fn two_ranks_get_their_own_delays() {
    let (grade, tck) = ("DDR4-2400R", 833);
    let p = params(grade, tck);
    let e = move |rank: usize, l: usize| {
        let mut c = eye(tck)(rank, l);
        if rank == 1 {
            for b in 0..8 {
                c.rx_offset_ps[b] += 24;
            }
        }
        c
    };
    let out = run_to(&p, true, board(tck), &e, 2, 1);
    for l in &out.log {
        if l.contains("rank 1") || l.contains("VrefDQ") {
            eprintln!("{l}");
        }
    }
    assert!(out.failure.is_none(), "{:?}", out.failure);
    let rep = out.rep.as_ref().unwrap();
    assert!(rep.rank_done[0] && rep.rank_done[1] && rep.centre_done);
    let tp = ddr4_dfi::phy::tap_ps(tck) as i64;
    for l in 0..LANES {
        for b in 0..8 {
            let d = rep.wr_tap[1][l][b] as i64 - rep.wr_tap[0][l][b] as i64;
            assert!((d - 24 / tp).abs() <= 2, "lane {l} bit {b}: rank 1 write tap {} vs rank 0 {}: the receivers are 24 ps apart ({} taps)", rep.wr_tap[1][l][b], rep.wr_tap[0][l][b], 24 / tp);
        }
    }
    assert_eq!(out.dfi_viol, 0);
    assert!(out.dev_viol.is_empty(), "{:?}", &out.dev_viol[..out.dev_viol.len().min(4)]);
    let reference = fast_to(&p, out.n0, 2, 1);
    assert_eq!(bad_reads(&out.reads, &reference), 0, "rank 1 traffic equals the fast path");
    assert!(out.reads.len() > 20);
}
