// SPDX-License-Identifier: GPL-3.0-or-later
//! G2 differential test of `si::ssc` against the C `si_ssc.c`: the SSC frequency profile, phase amplitude, untracked fraction,
//! residual jitter and the SRIS static residual are compared bit for bit over random depths, modulation frequencies, times and
//! CDR parameters (including degenerate ones).
#[path = "common_si/mod.rs"]
mod common;

use common::*;
use pcievhost::si::ssc::*;
use pcievhost::si::stateye::SiCdrParams;
use pcievhost_cref::si_ssc as css;
use pcievhost_cref::si_stateye::SiCdrParams_t;

fn rand_depth(r: &mut Rng) -> f64 {
    match r.below(5) {
        0 => 0.0,
        1 => -0.5,
        2 => SI_SSC_DEPTH_PCT,
        _ => r.range_f(0.0, 2.0),
    }
}

fn rand_fm(r: &mut Rng) -> f64 {
    match r.below(6) {
        0 => 0.0,
        1 => -31500.0,
        2 => SI_SSC_MOD_FREQ_HZ,
        3 => f64::NAN,
        _ => 10f64.powf(r.range_f(2.0, 7.0)),
    }
}

#[test]
fn ssc_matches_c() {
    let _g = c_lock();
    let mut r = Rng::new(91);
    let mut cases = 0;
    for _ in 0..20_000 {
        let depth = rand_depth(&mut r);
        let fm = rand_fm(&mut r);
        let fm_ok = if fm.is_finite() && fm != 0.0 { fm } else { SI_SSC_MOD_FREQ_HZ };
        let t = match r.below(6) {
            0 => 0.0,
            1 => 0.5 / fm_ok,
            2 => -r.range_f(0.0, 5.0) / fm_ok,
            3 => r.range_f(0.0, 1.0),
            4 => 1e300,
            _ => r.range_f(0.0, 10.0) / fm_ok,
        };
        let baud = match r.below(4) {
            0 => 0.0,
            1 => 32.0e9,
            _ => r.range_f(1.0e9, 1.0e11),
        };
        let p = SiCdrParams {
            fn_hz: if r.chance(1, 8) { 0.0 } else { 10f64.powf(r.range_f(4.0, 8.0)) },
            zeta: if r.chance(1, 8) { -1.0 } else { r.range_f(0.1, 3.0) },
        };
        let cp = SiCdrParams_t { fnHz: p.fn_hz, zeta: p.zeta };
        // SAFETY: plain values and a valid parameter block.
        unsafe {
            assert_eq!(bits(css::SiSscFreqDeviation(depth, fm, t)), bits(si_ssc_freq_deviation(depth, fm, t)), "dev {depth} {fm} {t}");
            assert_eq!(
                bits(css::SiSscPhaseAmplitudeUi(depth, fm, baud)),
                bits(si_ssc_phase_amplitude_ui(depth, fm, baud)),
                "amp {depth} {fm} {baud}"
            );
            assert_eq!(bits(css::SiSscUntrackedFraction(&cp, fm)), bits(si_ssc_untracked_fraction(&p, fm)), "untracked {p:?} {fm}");
            assert_eq!(
                bits(css::SiSscResidualUi(&cp, depth, fm, baud)),
                bits(si_ssc_residual_ui(&p, depth, fm, baud)),
                "residual {p:?} {depth} {fm} {baud}"
            );
            assert_eq!(bits(css::SiSrisStaticResidualUi(&cp)), bits(si_sris_static_residual_ui(&p)), "sris {p:?}");
        }
        cases += 1;
    }
    assert!(cases >= 10_000);
}
