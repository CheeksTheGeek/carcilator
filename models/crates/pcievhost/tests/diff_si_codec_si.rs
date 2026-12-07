// SPDX-License-Identifier: GPL-3.0-or-later
//! G2 differential test of `si::codec_si` against the C `codec_si.c` (which drives `si_channel.c`, `si_eq.c` and `si_noise.c`):
//! random symbol streams through the SI datapath, per lane, with channel loss, noise, jitter, PAM4, EQ and margining knobs
//! set. Every recovered symbol is compared as it is produced, and the eye / BER / RNG / margin / channel / EQ accumulators are
//! compared bit for bit (`f64::to_bits`).
#![allow(clippy::needless_range_loop)]
#[path = "common_si/mod.rs"]
mod common;

use common::*;
use pcievhost::si::codec_si::*;
use pcievhost::si::eq::*;
use pcievhost_cref::si_codec_si as csi;
use pcievhost_cref::si_eq as ceq;

fn rand_lane(r: &mut Rng) -> usize {
    if r.chance(1, 25) { SI_MAX_LANES + r.below(4) as usize } else { r.below(SI_MAX_LANES as u64) as usize }
}

/// A lane that mostly stays in a small working set so each lane sees a long stream (ISI history, RNG, DJ phase).
fn working_lane(r: &mut Rng, set: &[usize]) -> usize {
    if r.chance(1, 8) { rand_lane(r) } else { r.pick(set) }
}

fn random_eq_setter(r: &mut Rng, sn: &mut SiNodeState) {
    let node = sn.node;
    let lane = r.below(SI_MAX_LANES as u64 + 1) as usize;
    match r.below(3) {
        0 => {
            let (a, b, c) = (r.range_f(-0.4, 0.1), r.range_f(0.5, 1.2), r.range_f(-0.3, 0.3));
            // SAFETY: plain value arguments.
            unsafe { ceq::SiTxFfeSetCoeffs(lane as i32, node as i32, a, b, c) };
            si_tx_ffe_set_coeffs(&mut sn.eq, lane, a, b, c);
        }
        1 => {
            let db = if r.chance(1, 4) { 0.0 } else { r.range_f(-6.0, 14.0) };
            // SAFETY: plain value arguments.
            unsafe { ceq::SiCtleSetPeaking(lane as i32, node as i32, db) };
            si_ctle_set_peaking(&mut sn.eq, lane, db);
        }
        _ => {
            let nt = r.below(6) as i32 - 1;
            let taps = [r.range_f(0.0, 0.2), r.range_f(-0.1, 0.1), r.range_f(-0.05, 0.05), r.range_f(-0.05, 0.05)];
            // SAFETY: `taps` holds 4 doubles.
            unsafe { ceq::SiDfeSetTaps(lane as i32, node as i32, nt, taps.as_ptr()) };
            si_dfe_set_taps(&mut sn.eq, lane, nt, Some(&taps[..(nt.clamp(0, 4)) as usize]));
        }
    }
}

fn random_margin(r: &mut Rng) -> (f64, f64) {
    let t = match r.below(4) {
        0 => 0.0,
        1 => r.range_f(-0.15, 0.15),
        _ => r.range_f(-1.3, 1.3),
    };
    let v = match r.below(4) {
        0 => 0.0,
        1 => r.range_f(-0.3, 0.3),
        _ => r.range_f(-1.4, 1.4),
    };
    (t, v)
}

/// One random operation applied to both the C node and the Rust state; the outputs are compared on the spot.
fn random_op(r: &mut Rng, sn: &mut SiNodeState, set: &[usize], tag: &str) -> &'static str {
    let node = sn.node;
    let p = r.below(100);
    if p < 70 {
        let lane = working_lane(r, set);
        let sym = if r.chance(1, 4) { r.below(256) as u32 } else { [0u32, 0xff, 0xa5, 0x5a, 0x01, 0x80, 0x0f, 0xf0][r.below(8) as usize] };
        let sym = if r.chance(1, 3) { r.below(256) as u32 } else { sym };
        assert_eq!(c_tx(node, lane, sym), si_process_symbol_tx(sn, sym, lane), "{tag}: tx lane {lane} sym {sym:#x}");
        "tx"
    } else if p < 76 {
        let lane = working_lane(r, set);
        let sym = 0x100 + r.below(0x300) as u32;
        assert_eq!(c_tx(node, lane, sym), si_process_symbol_tx(sn, sym, lane), "{tag}: ctrl {sym:#x}");
        "ctrl"
    } else if p < 80 {
        let lane = rand_lane(r);
        let sym = r.next() as u32;
        assert_eq!(c_rx(node, lane, sym), si_process_symbol_rx(sn, sym, lane), "{tag}: rx");
        "rx"
    } else if p < 84 {
        let (lane, dir) = (rand_lane(r), r.below(3) as usize);
        // SAFETY: plain value arguments.
        unsafe { csi::SiResetLaneSignal(lane as i32, node as i32, dir as i32) };
        si_reset_lane_signal(sn, lane, dir);
        "reset_signal"
    } else if p < 87 {
        let (lane, dir) = (rand_lane(r), r.below(3) as usize);
        // SAFETY: plain value arguments.
        unsafe { csi::SiResetLaneState(lane as i32, node as i32, dir as i32) };
        si_reset_lane_state(sn, lane, dir);
        "reset_state"
    } else if p < 90 {
        let lane = working_lane(r, set);
        // SAFETY: plain value arguments.
        unsafe { csi::SiEyeReset(lane as i32, node as i32) };
        si_eye_reset(sn, lane);
        "eye_reset"
    } else if p < 93 {
        let lane = working_lane(r, set);
        // SAFETY: plain value arguments.
        unsafe { csi::SiBerReset(lane as i32, node as i32) };
        si_ber_reset(sn, lane);
        "ber_reset"
    } else if p < 97 {
        let lane = working_lane(r, set);
        let (t, v) = random_margin(r);
        // SAFETY: plain value arguments.
        unsafe { csi::SiSetMarginOffsets(lane as i32, node as i32, t, v) };
        si_set_margin_offsets(sn, lane, t, v);
        "margin"
    } else {
        random_eq_setter(r, sn);
        "eq"
    }
}

fn compare_lane_quick(sn: &SiNodeState, lane: usize, tag: &str) {
    let node = sn.node;
    let (ch, cw) = c_eye(node, lane);
    let (rh, rw) = si_get_eye(sn, lane);
    assert_eq!((bits(ch), bits(cw)), (bits(rh), bits(rw)), "{tag}: eye lane {lane}");
    let (cb, cbits, cerr) = c_ber(node, lane);
    let (rb, rbits, rerr) = si_get_ber(sn, lane);
    assert_eq!((bits(cb), cbits, cerr), (bits(rb), rbits, rerr), "{tag}: ber lane {lane}");
    // SAFETY: plain value arguments.
    let c4 = unsafe { csi::SiGetPam4Eye(lane as i32, node as i32) };
    assert_eq!(bits(c4), bits(si_get_pam4_eye(sn, lane)), "{tag}: pam4 eye lane {lane}");
    for dir in 0..2 {
        // SAFETY: plain value arguments.
        let c = unsafe { csi::SiGetRngState(lane as i32, node as i32, dir as i32) };
        assert_eq!(c, si_get_rng_state(sn, lane, dir), "{tag}: rng lane {lane} dir {dir}");
    }
}

/// Run `ncfg` random configurations of `nops` operations each. Returns the number of compared cases.
fn run(seed: u64, ncfg: usize, nops: usize, fast: bool, nodes: &[usize]) -> usize {
    let mut r = Rng::new(seed);
    let mut cases = 0;
    for cfg in 0..ncfg {
        let node = r.pick(nodes);
        let mut sn = SiNodeState::new(node);
        let mode = r.below(10);
        let params = if mode == 0 { None } else { Some(rand_params(&mut r, fast)) };
        c_configure(node, params.as_ref());
        si_configure(&mut sn, params.as_ref());
        let tag = format!("cfg {cfg} node {node} params {params:?}");

        for _ in 0..r.below(5) {
            random_eq_setter(&mut r, &mut sn);
        }
        let set = [r.below(16) as usize, r.below(16) as usize, r.below(16) as usize];
        for &l in &set {
            if r.chance(1, 3) {
                let (t, v) = random_margin(&mut r);
                // SAFETY: plain value arguments.
                unsafe { csi::SiSetMarginOffsets(l as i32, node as i32, t, v) };
                si_set_margin_offsets(&mut sn, l, t, v);
            }
        }

        for op in 0..nops {
            let what = random_op(&mut r, &mut sn, &set, &tag);
            cases += 1;
            if op % 8 == 7 {
                for &l in &set {
                    compare_lane_quick(&sn, l, &format!("{tag} op {op} ({what})"));
                }
            }
        }
        assert_node_equal(&mut sn, &tag);
    }
    cases
}

#[test]
fn random_streams_fast_configs_match_c() {
    let _g = c_lock();
    let cases = run(31, 320, 64, true, &[0, 1, 2, 17, 45, 62]);
    assert!(cases >= 10_000, "only {cases} cases");
}

#[test]
fn random_streams_all_oversample_factors_match_c() {
    let _g = c_lock();
    let cases = run(32, 28, 48, false, &[3, 21, 50]);
    assert!(cases >= 1_000, "only {cases} cases");
}

/// Long single-lane streams per mode: NRZ and PAM4, lossy, noise + RJ + DJ + margining all on.
#[test]
fn long_single_lane_streams_match_c() {
    let _g = c_lock();
    let mut r = Rng::new(33);
    let cases = [
        (2, 0.0, 0.2, 0.0, 0.0),
        (4, 6.0, 0.1, 0.05, 0.02),
        (4, 0.0, 0.3, 0.1, 0.1),
        (8, 12.0, 0.05, 0.0, 0.05),
    ];
    for (k, &(levels, loss, noise, rj, dj)) in cases.iter().enumerate() {
        let node = 4 + k;
        let p = SiParams {
            samples_per_ui: if levels == 4 { 8 } else { 4 },
            levels,
            rng_seed: 0x1234 + k as u32,
            ch_loss_nyquist_db: loss,
            noise_rms_v: noise,
            rj_rms_ui: rj,
            dj_pk_ui: dj,
        };
        c_configure(node, Some(&p));
        let mut sn = SiNodeState::new(node);
        si_configure(&mut sn, Some(&p));
        let lane = 3;
        let (t, v) = (0.0625, 0.05);
        // SAFETY: plain value arguments.
        unsafe { csi::SiSetMarginOffsets(lane as i32, node as i32, t, v) };
        si_set_margin_offsets(&mut sn, lane, t, v);
        for i in 0..4000 {
            let sym = r.below(256) as u32;
            assert_eq!(c_tx(node, lane, sym), si_process_symbol_tx(&mut sn, sym, lane), "case {k} sym {i}");
            if i % 500 == 499 {
                compare_lane_quick(&sn, lane, &format!("case {k} at {i}"));
            }
        }
        assert_node_equal(&mut sn, &format!("long case {k}"));
    }
}

/// Every entry point on a node the C library has never initialised: the lazy-init paths and the zero-state getters agree.
#[test]
fn lazy_init_paths_match_c() {
    let _g = c_lock();
    for k in 0..12usize {
        let node = 30 + k;
        let mut sn = SiNodeState::new(node);
        // Getters that do not initialise read the all-zero statics.
        for lane in [0usize, 5, 15, 16] {
            compare_lane_quick(&sn, lane, &format!("pre-init node {node}"));
            let (ct, cv) = c_margin(node, lane);
            let (rt, rv) = si_get_margin_offsets(&sn, lane);
            assert_eq!((bits(ct), bits(cv)), (bits(rt), bits(rv)));
        }
        let lane = 6;
        match k {
            0 => assert_eq!(c_tx(node, lane, 0xa5), si_process_symbol_tx(&mut sn, 0xa5, lane)),
            1 => assert_eq!(c_rx(node, lane, 0x1a5), si_process_symbol_rx(&mut sn, 0x1a5, lane)),
            2 => {
                // SAFETY: plain value arguments.
                unsafe { csi::SiResetLaneState(lane as i32, node as i32, 0) };
                si_reset_lane_state(&mut sn, lane, SI_DIR_TX);
            }
            3 => {
                // SAFETY: plain value arguments.
                unsafe { csi::SiResetLaneSignal(lane as i32, node as i32, 1) };
                si_reset_lane_signal(&mut sn, lane, SI_DIR_RX);
            }
            4 => {
                // SAFETY: plain value arguments.
                unsafe { csi::SiEyeReset(lane as i32, node as i32) };
                si_eye_reset(&mut sn, lane);
            }
            5 => {
                // SAFETY: plain value arguments.
                unsafe { csi::SiBerReset(lane as i32, node as i32) };
                si_ber_reset(&mut sn, lane);
            }
            6 => {
                // SAFETY: plain value arguments.
                unsafe { csi::SiSetMarginOffsets(lane as i32, node as i32, 0.25, -0.1) };
                si_set_margin_offsets(&mut sn, lane, 0.25, -0.1);
            }
            7 => {
                // SAFETY: plain value argument.
                unsafe { csi::SiInit(node as i32) };
                si_init(&mut sn);
            }
            8 => {
                // Out-of-range lane / direction: nothing initialises the node.
                // SAFETY: plain value arguments.
                unsafe {
                    csi::SiResetLaneState(16, node as i32, 0);
                    csi::SiResetLaneSignal(3, node as i32, 2);
                    csi::SiEyeReset(99, node as i32);
                }
                si_reset_lane_state(&mut sn, 16, SI_DIR_TX);
                si_reset_lane_signal(&mut sn, 3, 2);
                si_eye_reset(&mut sn, 99);
                assert_eq!(c_tx(node, 16, 0x33), si_process_symbol_tx(&mut sn, 0x33, 16));
                compare_lane_quick(&sn, 3, "oor");
                // SAFETY: plain value arguments.
                assert_eq!(unsafe { csi::SiGetRngState(3, node as i32, 0) }, si_get_rng_state(&sn, 3, SI_DIR_TX));
            }
            9 => {
                // SiGetParams on a fresh node initialises it.
                let _ = c_get_params(node);
                let _ = si_get_params(&mut sn);
            }
            10 => {
                // Control symbol on a fresh node still initialises it.
                assert_eq!(c_tx(node, lane, 0x1bc), si_process_symbol_tx(&mut sn, 0x1bc, lane));
            }
            _ => {
                assert_eq!(c_tx(node, lane, 0xff), si_process_symbol_tx(&mut sn, 0xff, lane));
                assert_eq!(c_tx(node, lane, 0x00), si_process_symbol_tx(&mut sn, 0x00, lane));
            }
        }
        assert_node_equal(&mut sn, &format!("lazy node {node} case {k}"));
    }
}

/// `si_configure` sanitises its parameters exactly as the C does (NaN, negative, out-of-range oversample/levels).
#[test]
fn configure_sanitising_matches_c() {
    let _g = c_lock();
    let mut r = Rng::new(34);
    let node = 8;
    let mut cases = 0;
    for _ in 0..600 {
        let p = rand_params(&mut r, true);
        c_configure(node, Some(&p));
        let mut sn = SiNodeState::new(node);
        si_configure(&mut sn, Some(&p));
        let cp = c_get_params(node);
        let rp = si_get_params(&mut sn);
        assert_eq!(
            (cp.samples_per_ui, cp.levels, cp.rng_seed, bits(cp.ch_loss_nyquist_db), bits(cp.noise_rms_v), bits(cp.rj_rms_ui), bits(cp.dj_pk_ui)),
            (rp.samples_per_ui, rp.levels, rp.rng_seed, bits(rp.ch_loss_nyquist_db), bits(rp.noise_rms_v), bits(rp.rj_rms_ui), bits(rp.dj_pk_ui)),
            "{p:?}"
        );
        for lane in 0..SI_MAX_LANES {
            for dir in 0..2 {
                // SAFETY: plain value arguments.
                let c = unsafe { csi::SiGetRngState(lane as i32, node as i32, dir) };
                assert_eq!(c, si_get_rng_state(&sn, lane, dir as usize));
            }
        }
        cases += 1;
    }
    assert!(cases >= 600);
}
