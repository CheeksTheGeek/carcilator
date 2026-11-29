// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Training through the pins: the DFI PHY's calibration engine against the DDR4 device models on a board with fly-by clock skew and
//! read-data flight times. The device's own write-leveling feedback and MPR data decide the result; an untrainable board is
//! reported by a named reason instead of hanging.

use ddr4::{Density, Width};
use ddr4_dfi::dfi::{CtlCycle, DfiCfg, PhyCycle};
use ddr4_dfi::tb::{Board, PinBench, Player, Script};
use ddr4_dfi::DramParams;

struct Run {
    wr_n: Vec<u8>,
    rd_r: Vec<u8>,
    wl_fb: Vec<[u8; 8]>,
    rd_window: Vec<Option<(u8, u8)>>,
    failure: Option<String>,
    wl_done: bool,
    gate_done: bool,
    centre_done: bool,
    dfi_viol: usize,
    dev_viol: Vec<String>,
    log: Vec<String>,
}

fn params(grade: &str, tck: u32) -> DramParams {
    DramParams::new(Width::X8, Density::Gb4, grade, tck, true).unwrap()
}

/// Initialise the devices, then run the three leveling handshakes of a controller (write leveling, read gate, read centring).
fn train(p: &DramParams, board: Board) -> Run {
    let cfg = DfiCfg::new(4, 8, p.wl(), p.rl());
    let mut pb = PinBench::with_training(cfg, p, p.train_cfg(1), 2_000_000, 2_000_000);
    pb.set_board(board);
    let mut script = Script::default();
    let reset = 2_000_000u64.div_ceil(p.tck_ps as u64);
    let end = script.init(p, reset, reset);
    let mut player = Player::new(script, cfg);
    let mask = 0xffu16;
    let start = end / 4 + 8;
    let mut step = 0u8;
    let mut cnt = 0u32;
    let mut log = Vec::new();
    let cycles = start + 14000;
    pb.run_with(cycles, &mut |n, rsp: &PhyCycle| {
        let mut c: CtlCycle = player.cycle(rsp);
        if n >= start {
            let (w, g, r) = (step == 0, step == 1, step == 2);
            c.wrlvl_en = w;
            c.rdlvl_gate_en = g;
            c.rdlvl_en = r;
            let done = cnt >= 2 && ((w && rsp.wrlvl_resp == mask) || ((g || r) && rsp.rdlvl_resp == mask));
            cnt += 1;
            if done && step < 3 {
                log.push(format!("step {step} done after {cnt} cycles"));
                step += 1;
                cnt = 0;
            }
        }
        c
    });
    let t = pb.phy.trainer().expect("trainer");
    let rep = t.report.clone();
    Run {
        wr_n: rep.wr_n,
        rd_r: rep.rd_r,
        wl_fb: rep.wl_fb,
        rd_window: rep.rd_window,
        failure: t.failure().map(|s| s.to_string()),
        wl_done: rep.wl_done,
        gate_done: rep.gate_done,
        centre_done: rep.centre_done,
        dfi_viol: pb.log.dfi_violations.len(),
        // tWLS / tWLH hits are the delay sweep of write leveling crossing the CK edge (the shell reports them as WL-SWEEP-EDGES, not violations)
        dev_viol: pb.log.device_violations.iter().filter(|v| !v.contains("tWLS") && !v.contains("tWLH")).cloned().collect(),
        log: {
            let mut l = log;
            l.extend(pb.phy.trainer_mut().unwrap().take_log());
            l
        },
    }
}

#[test]
fn trains_a_flyby_board() {
    let p = params("DDR4-2666U", 750);
    // clock skew 156 + 6 ps per lane (the board of tb_ddr4.sv), read data 215 + 12 ps per lane late
    let r = train(&p, Board::flyby(8, 156, 6, 215, 12));
    for l in &r.log {
        eprintln!("{l}");
    }
    assert!(r.failure.is_none(), "{:?}", r.failure);
    assert!(r.wl_done && r.gate_done && r.centre_done);
    // write leveling: the DQS edge must land within tDQSS (+-0.27 tCK) of the clock edge at the component, whose flight time is the lane's skew
    let q = 750 / 4;
    for l in 0..8usize {
        let sk = 156 + 6 * l as i64;
        let off = (r.wr_n[l] as i64 - 4) * q;
        assert!((off - sk).abs() <= 150, "lane {l}: DQS {off} ps from the PHY clock vs the component's clock at {sk} ps (fb {:?})", r.wl_fb[l]);
    }
    // read: capture phase r samples beats at (1 + r) * q and (3 + r) * q: the data window of a lane starts at its skew + read delay
    for l in 0..8usize {
        let a = 156 + 6 * l as i64 + 215 + 12 * l as i64;
        let (lo, hi) = r.rd_window[l].expect("window");
        // (the per bit stages move every lane's capture one quarter clock later: the delay lines move the bits back)
        let r_c = r.rd_r[l] as i64 - 1;
        let centre_err = ((1 + r_c) * q - (a + q)).abs();
        assert!(centre_err <= q, "lane {l}: capture {r_c} (window {lo}..{hi}) vs data at {a} ps: sample {} ps, ideal {}", (1 + r_c) * q, a + q);
    }
    assert_eq!(r.dfi_viol, 0);
    assert!(r.dev_viol.is_empty(), "{:?}", r.dev_viol);
}

#[test]
fn zero_skew_board_levels_to_the_nominal_position() {
    let p = params("DDR4-2666U", 750);
    // an ideal board: the pins are evaluated on the PHY's own grid, DQS sits on the clock crossing (X samples)
    let r = train(&p, Board::flyby(8, 1, 0, 1, 0));
    assert!(r.failure.is_none(), "{:?}", r.failure);
    for l in 0..8 {
        assert_eq!(r.wr_n[l], 4, "lane {l} {:?}", r.wl_fb[l]);
    }
}

/// An untrainable board: the read data of one lane arrives more than a clock after the nominal sampling points.
#[test]
fn late_read_data_fails_by_name() {
    let p = params("DDR4-2666U", 750);
    let mut b = Board::flyby(8, 156, 6, 215, 12);
    b.rd_sk[5] = 1500;
    let r = train(&p, b);
    let f = r.failure.expect("training must fail");
    eprintln!("{f}");
    assert!(f.starts_with("RD-GATE lane 5"), "{f}");
    assert!(r.gate_done && !r.centre_done || r.centre_done);
}

/// A lane whose DQ pins are open: write leveling gets no feedback at all (all X): named failure, the run does not hang.
#[test]
fn open_dq_lane_fails_write_leveling_by_name() {
    let p = params("DDR4-2666U", 750);
    let mut b = Board::flyby(8, 156, 6, 215, 12);
    b.open_dq = 1 << 3;
    let r = train(&p, b);
    let f = r.failure.expect("training must fail");
    eprintln!("{f}");
    assert!(f.starts_with("WL-RANGE lane 3"), "{f}");
    assert!(r.wl_done);
}
