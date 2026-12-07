// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Known-answer tests: the limits of the models against LITERAL values transcribed from the spec tables (so that a mutated limit cannot
//! drag its own expectation along): RCD Table 190 / 191 per generation and speed band, the ALERT_n pulse width, the hub / PMIC / TS / CKD / DB
//! constants.

use ddr5mod::ckd::Ckd;
use ddr5mod::db::{DbCfg, cl_of};
use ddr5mod::pmic::{MS, PmicKind, TOV_DISABLE_MAX, TVIN_TO_EN_MIN, US};
use ddr5mod::rcd::generation::{BAND_FMAX_MHZ, Gen, alert_pulse_nck, band_of, cw_times};
use ddr5mod::spd5118::TWC_PS;
use ddr5mod::ts5111::TSENSE_SA_PS;

#[test]
fn control_word_spacing_per_band_and_mode() {
    // (tMRD, tMRD_L, tMRD_L2, tMRC) DDR; (tMRD2N, tMRD2N_L, tMRD2N_L2, tMRC2N) SDR: JESD82-511..516 Table 190 columns
    let ddr = [(8, 16, 32, 32), (8, 16, 32, 32), (10, 20, 40, 40), (12, 24, 48, 48), (14, 28, 56, 56), (16, 32, 64, 64), (18, 36, 72, 72)];
    let sdr = [(16, 24, 50, 40), (16, 24, 50, 40), (20, 30, 65, 50), (24, 36, 75, 60), (28, 42, 85, 70), (32, 48, 95, 80), (36, 54, 105, 90)];
    for b in 0..7 {
        let t = cw_times(b, false);
        assert_eq!((t.tmrd, t.tmrd_l, t.tmrd_l2, t.tmrc), ddr[b], "DDR band {b}");
        let t = cw_times(b, true);
        assert_eq!((t.tmrd, t.tmrd_l, t.tmrd_l2, t.tmrc), sdr[b], "SDR band {b}");
    }
    assert_eq!(BAND_FMAX_MHZ, [2030, 2436, 2842, 3248, 3654, 4060, 4669]);
    // the band of a clock period (fCLOCK = 1e6 / period MHz)
    assert_eq!(band_of(416), Some(1));
    assert_eq!(band_of(493), Some(0)); // 2028 MHz
    assert_eq!(band_of(492), Some(1)); // 2032 MHz
    assert_eq!(band_of(200), None); // 5000 MHz
}

#[test]
fn tpdm_window_per_generation() {
    for g in Gen::ALL {
        let want = if g <= Gen::R02 { (950, 1250) } else { (900, 1200) };
        assert_eq!(g.tpdm_ps(), want, "{}", g.name());
    }
    assert_eq!(Gen::R03.max_band(), 3);
    assert_eq!(Gen::R06.max_rate(), 9200);
}

#[test]
fn alert_pulse_width_per_data_rate() {
    // Tables 100~103: 96 / 192 nCK at DDR5-3200, 144 / 288 at 4800, 168 / 336 at 5600, 192 / 384 at 6400, 276 / 552 at 9200
    for (rate, min) in [(3200, 96), (3600, 108), (4000, 120), (4400, 132), (4800, 144), (5200, 156), (5600, 168), (6400, 192), (9200, 276)] {
        assert_eq!(alert_pulse_nck(rate), (min, 2 * min), "DDR5-{rate}");
    }
}

#[test]
fn constants_of_the_other_devices() {
    assert_eq!(TVIN_TO_EN_MIN, 6_500 * US);
    assert_eq!(TOV_DISABLE_MAX, 20 * US);
    assert_eq!(PmicKind::P5100.t18_max(), 2_500 * US);
    assert_eq!(PmicKind::P5000.t18_max(), 3_500 * US);
    assert_eq!(MS, 1_000_000_000);
    assert_eq!(TSENSE_SA_PS, 5 * MS);
    assert_eq!(TWC_PS, 5 * MS);
    assert_eq!(Ckd::tstab_ps(), 5_000_000);
    assert_eq!(DbCfg::new(416).tpdm_ps(), (1100 + 104, 1620 + 104));
    assert_eq!(cl_of(0x08), 26);
    assert_eq!(cl_of(0x00), 22);
    assert_eq!(cl_of(0x7c), 22 + 2 * 31);
}
