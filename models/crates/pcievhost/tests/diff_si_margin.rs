// SPDX-License-Identifier: GPL-3.0-or-later
//! G2 differential test of `si::margin` against the C `si_margin.c`: parameter tuning, step conversions, the BER measurement
//! at an offset, both sweeps (with every combination of caller arrays) and the command/response protocol are compared bit for
//! bit, together with the whole SI state of the node after every operation. The C library and the Rust states live through
//! the whole test, so the per-lane command state (`g_mstate`) and the process-global parameters stay in lock-step.
#![allow(clippy::needless_range_loop)]
#[path = "common_si/mod.rs"]
mod common;
#[path = "common_si5/mod.rs"]
mod common5;

use common::*;
use common5::*;
use pcievhost::si::codec_si::*;
use pcievhost::si::margin::*;
use pcievhost_cref::si_margin as cm;

const BASE: usize = 0;
const NODES: usize = 40;

fn resp_bits(r: &SiMarginResp) -> [u64; 16] {
    [
        r.valid as u32 as u64,
        r.cmd as u32 as u64,
        r.timing_step as u32 as u64,
        r.voltage_step as u32 as u64,
        r.time_offset_ui.to_bits(),
        r.volt_offset_v.to_bits(),
        r.error_count as u64,
        r.bit_count as u64,
        r.ber.to_bits(),
        r.error_limit_exceeded as u32 as u64,
        r.num_timing_steps as u32 as u64,
        r.num_voltage_steps as u32 as u64,
        r.max_timing_offset_ui.to_bits(),
        r.max_voltage_offset_v.to_bits(),
        r.step_timing_ui.to_bits(),
        r.step_voltage_v.to_bits(),
    ]
}

fn cresp_bits(r: &cm::SiMarginResp_t) -> [u64; 16] {
    [
        r.valid as u32 as u64,
        r.cmd as u32 as u64,
        r.timingStep as u32 as u64,
        r.voltageStep as u32 as u64,
        r.timeOffsetUi.to_bits(),
        r.voltOffsetV.to_bits(),
        r.errorCount as u64,
        r.bitCount as u64,
        r.ber.to_bits(),
        r.errorLimitExceeded as u32 as u64,
        r.numTimingSteps as u32 as u64,
        r.numVoltageSteps as u32 as u64,
        r.maxTimingOffsetUi.to_bits(),
        r.maxVoltageOffsetV.to_bits(),
        r.stepTimingUi.to_bits(),
        r.stepVoltageV.to_bits(),
    ]
}

fn c_command(node: usize, lane: usize, cmd: i32, payload: i32) -> cm::SiMarginResp_t {
    // SAFETY: plain value arguments.
    unsafe { cm::SiMarginCommand(lane as i32, node as i32, cmd, payload) }
}

#[test]
fn step_conversions_match_c() {
    let _g = c_lock();
    let mut cases = 0;
    let mut steps: Vec<i32> = (-300..=300).collect();
    steps.extend([i32::MIN, i32::MAX, i32::MIN + 1, i32::MAX - 1, 100_000, -100_000]);
    for s in steps {
        // SAFETY: plain value arguments.
        let (ct, cv) = unsafe { (cm::SiMarginTimingStepToUi(s), cm::SiMarginVoltageStepToV(s)) };
        assert_eq!(bits(ct), bits(si_margin_timing_step_to_ui(s)), "timing step {s}");
        assert_eq!(bits(cv), bits(si_margin_voltage_step_to_v(s)), "voltage step {s}");
        cases += 2;
    }
    assert!(cases >= 600);
}

#[test]
fn margin_engine_matches_c() {
    let _g = c_lock();
    let mut r = Rng::new(51);
    let mut nodes = pool(BASE, NODES);
    let mut sh = MarginShared::default();

    // Cheap measurements: few symbols per offset (the engine's defaults are 4000 / 256).
    // SAFETY: plain value arguments.
    unsafe { cm::SiMarginSetParams(1.0e-3, 24, 8) };
    si_margin_set_params(&mut sh, 1.0e-3, 24, 8);

    for sn in nodes.iter_mut() {
        let p = cheap_params(&mut r);
        sync_configure(sn, Some(&p));
    }

    let mut cases = 0u32;
    for it in 0..12_000u32 {
        let ni = r.below(NODES as u64) as usize;
        let lane = rand_lane(&mut r);
        let node = BASE + ni;
        let sn = &mut nodes[ni];
        let tag = format!("op {it} node {node} lane {lane}");

        match r.below(12) {
            0..=2 => {
                let t = match r.below(4) {
                    0 => 0.0,
                    1 => r.range_f(-0.7, 0.7),
                    2 => r.range_f(-3.0, 3.0),
                    _ => r.range_f(-0.5, 0.5),
                };
                let v = match r.below(4) {
                    0 => 0.0,
                    1 => r.range_f(-1.2, 1.2),
                    2 => r.range_f(-4.0, 4.0),
                    _ => r.range_f(-0.9, 0.9),
                };
                let (mut cb, mut ce) = (-7i64, -7i64);
                let use_ptrs = r.chance(3, 4);
                // SAFETY: valid or null out-pointers.
                let cber = unsafe {
                    if use_ptrs {
                        cm::SiMarginMeasureAt(lane as i32, node as i32, t, v, &mut cb, &mut ce)
                    } else {
                        cm::SiMarginMeasureAt(lane as i32, node as i32, t, v, std::ptr::null_mut(), std::ptr::null_mut())
                    }
                };
                let (rber, rb, re) = si_margin_measure_at(&sh, sn, lane, t, v);
                assert_eq!(bits(cber), bits(rber), "{tag}: measure ber");
                if use_ptrs {
                    assert_eq!((cb, ce), (rb, re), "{tag}: measure bits/errors");
                }
            }
            3..=5 => {
                let voltage = r.chance(1, 2);
                let steps = if r.chance(1, 40) {
                    r.pick(&[1024, 1025, 1030])
                } else {
                    r.pick(&[-2, 0, 1, 1, 2, 3, 4, 5, 7, 9, 15])
                };
                let max_off = match r.below(6) {
                    0 => 0.0,
                    1 => -0.4,
                    2 => r.range_f(0.0, 0.5),
                    3 => r.range_f(0.0, 1.0),
                    _ => r.range_f(0.0, 2.0),
                };
                // 0 = no arrays, 1 = offsets only, 2 = ber only, 3 = both
                let mode = r.below(4);
                let n = steps.max(0) as usize;
                let (mut co, mut cb) = (vec![7.0f64; n.max(1)], vec![7.0f64; n.max(1)]);
                let (mut ro, mut rb) = (co.clone(), cb.clone());
                let po = |v: &mut Vec<f64>, on: bool| if on { v.as_mut_ptr() } else { std::ptr::null_mut() };
                let (want_off, want_ber) = (mode == 1 || mode == 3, mode == 2 || mode == 3);
                // SAFETY: the buffers hold `steps` elements (or are null).
                let cret = unsafe {
                    if voltage {
                        cm::SiMarginScanVoltage(lane as i32, node as i32, max_off, steps, po(&mut co, want_off), po(&mut cb, want_ber))
                    } else {
                        cm::SiMarginScanTime(lane as i32, node as i32, max_off, steps, po(&mut co, want_off), po(&mut cb, want_ber))
                    }
                };
                let (oo, bb) = (
                    if want_off { Some(&mut ro[..]) } else { None },
                    if want_ber { Some(&mut rb[..]) } else { None },
                );
                let rret = if voltage {
                    si_margin_scan_voltage(&sh, sn, lane, max_off, steps, oo, bb)
                } else {
                    si_margin_scan_time(&sh, sn, lane, max_off, steps, oo, bb)
                };
                assert_eq!(bits(cret), bits(rret), "{tag}: scan return (v={voltage} steps={steps} mode={mode})");
                assert_eq!(bits_of(&co), bits_of(&ro), "{tag}: scan offsets (mode {mode})");
                assert_eq!(bits_of(&cb), bits_of(&rb), "{tag}: scan ber (mode {mode})");
            }
            6..=9 => {
                let cmd = r.pick(&[0, 1, 2, 3, 4, 4, 5, 5, 6, 7, -1, 9]);
                let payload = match r.below(5) {
                    0 => 0,
                    1 => r.below(40) as i32 - 20,
                    2 => r.below(100_000) as i32 - 50_000,
                    3 => r.pick(&[i32::MIN, i32::MAX, -17, 16, 17, 32, 33]),
                    _ => r.below(20) as i32 - 10,
                };
                let cr = c_command(node, lane, cmd, payload);
                let rr = si_margin_command(&sh, sn, lane, cmd, payload);
                assert_eq!(cresp_bits(&cr), resp_bits(&rr), "{tag}: command {cmd} payload {payload}");
            }
            10 => {
                let bt = r.pick(&[-1.0, 0.0, 1e-4, 1e-3, 1e-2, 0.2, 0.5, 1.0]);
                let ns = r.pick(&[-5i64, 0, 12, 24, 40]);
                let wu = r.pick(&[-1, 0, 4, 8, 16]);
                // SAFETY: plain value arguments.
                unsafe { cm::SiMarginSetParams(bt, ns, wu) };
                si_margin_set_params(&mut sh, bt, ns, wu);
            }
            _ => {
                // reconfigure the node (also resets its channel / EQ / lanes) with fresh random parameters
                let p = cheap_params(&mut r);
                sync_configure(sn, Some(&p));
            }
        }
        assert_node_equal(sn, &tag);
        cases += 1;
    }
    assert!(cases >= 10_000);

    // the per-lane command state (`g_mstate`) has no getter: observe it through REPORT_STATUS on every node and lane
    for ni in 0..NODES {
        for lane in 0..SI_MAX_LANES {
            let node = BASE + ni;
            let cr = c_command(node, lane, SI_MARGIN_REPORT_STATUS, 0);
            let rr = si_margin_command(&sh, &mut nodes[ni], lane, SI_MARGIN_REPORT_STATUS, 0);
            assert_eq!(cresp_bits(&cr), resp_bits(&rr), "status node {node} lane {lane}");
        }
        assert_node_equal(&mut nodes[ni], "final");
    }
}
