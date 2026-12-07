// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Inter-Domain time synchronization (USB4 7.4.2): the equations 7-14 .. 7-20 recover the Inter-Domain Host Router Time from an Inter-Domain Time Sync Handshake between an IDTI
//! Port and an IDTR Port, checked against clocks whose true relations are known (every clock is an affine function of true time: a rate within +-100 ppm and an offset).

use usb4::tmu_id::*;

/// A clock: `reading(tau) = a * tau + b` in ns.
#[derive(Clone, Copy)]
struct Clk {
    a: f64,
    b: f64,
}

impl Clk {
    fn at(&self, tau: f64) -> f64 {
        self.a * tau + self.b
    }
}

struct World {
    hg: Clk,
    hj: Clk,
    dj: Clk,
    ui: Clk,
    hi: Clk,
}

fn world(seed: u64) -> World {
    let mut x = seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1;
    let mut r = |ppm: f64, base: f64| {
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        let u = (x >> 11) as f64 / (1u64 << 53) as f64;
        Clk { a: 1.0 + (u * 2.0 - 1.0) * ppm * 1e-6, b: base + u * 1e6 }
    };
    World { hg: r(100.0, 5e9), hj: r(100.0, 7e9), dj: r(100.0, 9e9), ui: r(100.0, 3e9), hi: r(100.0, 1e9) }
}

/// What the handshake at true time `tau1` gives, and the Inter-Domain Host Router Time computed at true time `tau_now`; returns (computed, true Host Router Time of H_g).
fn run(w: &World, tau1: f64, tau_now: f64, delay: f64) -> (f64, f64) {
    // the Domain of the IDTI Port: the last intra-Domain computation of U_i was 130 us before the handshake
    let tau_u = tau1 - 130_000.0;
    let (t_last_ui, o_ui_hi) = (w.ui.at(tau_u), w.hi.at(tau_u) - w.ui.at(tau_u));
    let f_ui_hi = offset_of_ratio(w.ui.a / w.hi.a);
    // the Domain of the IDTR Port: its Host Router knows its offset from H_g as of 2 ms before; D_j computed its offset from H_j 90 us before the handshake
    let tau_id = tau1 - 2_000_000.0;
    let (t_last_id_j, o_hj_hg) = (w.hj.at(tau_id), w.hg.at(tau_id) - w.hj.at(tau_id));
    let f_hj_hg = offset_of_ratio(w.hj.a / w.hg.a);
    let tau_d = tau1 - 90_000.0;
    let (t_last_uj, o_dj_hj) = (w.dj.at(tau_d), w.hj.at(tau_d) - w.dj.at(tau_d));
    let f_dj_hj = offset_of_ratio(w.dj.a / w.hj.a);
    // the Bi-Directional handshake: t1 at U_i, t2 at D_j after `delay`, t3 at D_j 200 ns later, t4 at U_i after another `delay`
    let (tau2, tau3, tau4) = (tau1 + delay, tau1 + delay + 200.0, tau1 + 2.0 * delay + 200.0);
    let (t1, t2, t3, t4) = (w.ui.at(tau1), w.dj.at(tau2), w.dj.at(tau3), w.ui.at(tau4));
    let tpd = ((t4 - t1) - (t3 - t2)) / 2.0;
    let o_ui_dj = t3 - t4 + tpd;
    // the Follow-Up Packet of the IDTR Port: Equation 7-17 and the Inter-Domain Time Stamp / offsets of its Domain
    let phi_j = time_offset_from_idtr(o_dj_hj, t3, t_last_uj, f_dj_hj);
    assert!((phi_j - (w.hj.at(tau3) - w.dj.at(tau3))).abs() < 1e-3, "Equation 7-17 gives H_j - D_j at t3");
    // the IDTI Port: Equations 7-18, 7-14, 7-15, 7-19, 7-20
    let o_di_hj = time_offset_di_hj(o_ui_dj, phi_j);
    let t_last_id = id_time_stamp(t_last_ui, o_ui_hi, t4, f_ui_hi);
    assert!((t_last_id - w.hi.at(tau4)).abs() < 1e-3, "Equation 7-14 gives the Host Router time of Domain i at t4");
    let f_ui_dj = w.ui.a / w.dj.a;
    let f_hi_hg = freq_offset_hi_hg(f_ui_dj, f_dj_hj, f_hj_hg, f_ui_hi);
    assert!((ratio(f_hi_hg) - w.hi.a / w.hg.a).abs() < 1e-12, "Equation 7-15 gives the ratio of the two Host Routers");
    let x = IdInputs { t4, t_last_ui, o_ui_hi, f_ui_hi, o_di_hj, o_ui_hj: o_di_hj, t_last_id: t_last_id_j, o_hj_hg, f_hj_hg };
    let o_hi_hg = time_offset_hi_hg(&x);
    let t_now = w.ui.at(tau_now);
    let t_idg = inter_domain_host_router_time(t_now, t_last_ui, o_ui_hi, f_ui_hi, t_last_id, o_hi_hg, f_hi_hg);
    (t_idg, w.hg.at(tau_now))
}

#[test]
fn inter_domain_equations_recover_the_inter_domain_host_router_time() {
    let mut worst: f64 = 0.0;
    for seed in 1..=200u64 {
        let w = world(seed);
        for (tau_now, delay) in [(1.0e9 + 300.0, 150.0), (1.0e9 + 80_000.0, 400.0), (1.0e9 + 5_000_000.0, 40.0)] {
            let (got, want) = run(&w, 1.0e9, tau_now, delay);
            worst = worst.max((got - want).abs());
        }
    }
    // the handshake delay is measured by the same clocks that run +-100 ppm apart: the error is ppm x delay and the ppm x elapsed time of the filtered terms, well below a nanosecond
    assert!(worst < 1.0, "worst error {worst} ns");
}

#[test]
fn a_wrong_sign_in_the_frequency_correction_is_visible() {
    // dropping the frequency correction of Equation 7-19 leaves an error of the elapsed time x the ppm difference
    let w = world(7);
    let tau1 = 1.0e9;
    let (got, want) = run(&w, tau1, tau1 + 5_000_000.0, 150.0);
    assert!((got - want).abs() < 1.0);
    let uncorrected = got + 5_000_000.0 * (w.hj.a - w.hg.a).abs();
    assert!((uncorrected - want).abs() > 1.0, "a 5 ms interval with a rate difference of {} ppm must show", (w.hj.a - w.hg.a) * 1e6);
}

#[test]
fn frequency_ratio_and_offset_are_the_2_pow_minus_41_fixed_point_values() {
    assert_eq!(offset_of_ratio(1.0), 0.0);
    assert!((offset_of_ratio(1.000_010) - 10e-6 * TWO41).abs() < 1.0);
    assert!((ratio(offset_of_ratio(0.999_95)) - 0.999_95).abs() < 1e-15);
}
