// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
#![allow(non_snake_case, clippy::collapsible_if, clippy::single_element_loop, clippy::identity_op, clippy::needless_range_loop, clippy::field_reassign_with_default, clippy::type_complexity, clippy::manual_range_contains)]
//! U4L-R4 (tRecoveryRxErr, 150 us) and U4L-R5 (tRecoveryTLPause, 13 us) at the limit and one picosecond beyond (the event interface `rec_hook_*`; CTS TD 4.131 .. 4.134).
use usb4_ll::checker::{CheckCfg, Checker};
use usb4_ll::line::*;
use usb4_ll::t::*;

fn chk() -> Checker {
    let mut c = Checker::new(CheckCfg { tscale: 5, tol: 0, ..CheckCfg::default() });
    c.assume_gen(0, Gen::G4);
    c.assume_gen(1, Gen::G4);
    c
}

const T0: u64 = 10 * MS;

#[test]
fn r4_the_elt_recovery_follows_the_uncorrectable_block_within_150_us() {
    for (dt, bad) in [(T_RECOVERY_RX_ERR_MAX - 1, false), (T_RECOVERY_RX_ERR_MAX, false), (T_RECOVERY_RX_ERR_MAX + 1, true), (T_RECOVERY_RX_ERR_MAX * 2, true)] {
        let mut c = chk();
        c.note_line_unc(0, T0);
        c.rec_hook_elt(1, T0 + dt);
        assert_eq!(c.rule_ids().contains("U4L-R4"), bad, "dt {dt}");
    }
}

#[test]
fn r5_transport_layer_data_stops_within_13_us_of_the_recovery_start() {
    // the Link Recovery starts when the first bit of the ELT_Recovery is sent: 30 UI before its last bit
    let t_elt = T0 + 100 * US;
    let t_init = t_elt - 30 * SB_UI_NOM;
    let data = [0xDEu8, 0xAD, 0xBE, 0xEF];
    for (start, bad) in [(t_init + T_RECOVERY_TL_PAUSE_MAX - 1, false), (t_init + T_RECOVERY_TL_PAUSE_MAX, false), (t_init + T_RECOVERY_TL_PAUSE_MAX + 1, true)] {
        let mut c = chk();
        c.note_line_unc(0, T0);
        c.rec_hook_elt(1, t_elt);
        c.rec_hook_block(1, start, &data.repeat(165));
        assert_eq!(c.rule_ids().contains("U4L-R5"), bad, "start {} after the Link Recovery began", start - t_init);
    }
    // Idle Packets after the limit are fine
    let mut c = chk();
    c.note_line_unc(0, T0);
    c.rec_hook_elt(1, t_elt);
    c.rec_hook_block(1, t_init + 2 * T_RECOVERY_TL_PAUSE_MAX, &[0x08, 0x01, 0x00, 0x11].repeat(165));
    assert!(!c.rule_ids().contains("U4L-R5"));
}

/// The window in which a line anomaly of the other direction is a cause for a Gen 4 restart (defined here, README section 15).
const CAUSE_WINDOW: u64 = 20 * US;

#[test]
fn d2_a_restart_needs_an_error_of_the_other_direction_or_its_elt_recovery() {
    // nothing at all: spurious, also very early in the run (no error is recorded as time 0)
    for t in [1_000u64, T0] {
        let mut c = chk();
        c.restart_hook(0, t, false);
        assert!(c.rule_ids().contains("U4L-D2"), "t {t}");
    }
    // an error of the other direction: a cause for CAUSE_WINDOW after it, one picosecond later it is none
    for (dt, bad) in [(0u64, false), (CAUSE_WINDOW - 1, false), (CAUSE_WINDOW, false), (CAUSE_WINDOW + 1, true)] {
        let mut c = chk();
        c.note_line_error(1, T0);
        c.restart_hook(0, T0 + dt, false);
        assert_eq!(c.rule_ids().contains("U4L-D2"), bad, "dt {dt}");
    }
    // an error of the same direction is no cause
    let mut c = chk();
    c.note_line_error(0, T0);
    c.restart_hook(0, T0 + 1, false);
    assert!(c.rule_ids().contains("U4L-D2"));
    // the other Port's ELT_Recovery is a cause on its own, at any time
    let mut c = chk();
    c.restart_hook(0, T0 + 10 * CAUSE_WINDOW, true);
    assert!(!c.rule_ids().contains("U4L-D2"));
    // an old error and the ELT_Recovery: still a cause
    let mut c = chk();
    c.note_line_error(1, T0);
    c.restart_hook(0, T0 + 10 * CAUSE_WINDOW, true);
    assert!(!c.rule_ids().contains("U4L-D2"));
}
