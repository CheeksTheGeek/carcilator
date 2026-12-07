// SPDX-License-Identifier: GPL-3.0-or-later
//! Port of `test/kat/test_altproto_semantics.c`: pins the semantic difference between the legacy alternate-protocol AND
//! (`gen6_nego`) and the spec's Modified TS request/answer exchange (`mod_ts`), so the two can never be silently
//! "harmonised". Same vectors, same expected values.

use pcievhost::gen6_nego::{gen6_alt_proto_negotiate, ALTP_PCIE};
use pcievhost::mod_ts::*;

/// Run one full Modified TS1/TS2 negotiation between a Downstream Port requesting `dp_details` and an Upstream Port that
/// supports `up_details`. Returns 1 if a protocol was SELECTED, 0 if the link fell back to PCIe.
fn spec_negotiate(vendor: u32, dp_details: u32, up_vendor: u32, up_details: u32) -> i32 {
    let mut dp = ModTsApCtx::default();
    let mut up = ModTsApCtx::default();
    let mut ts = ModTs::default();

    mod_ts_ap_init(&mut dp, 1, 1, vendor, dp_details);
    mod_ts_ap_init(&mut up, 0, 1, up_vendor, up_details);

    // Modified TS1 phase: DP requests, UP evaluates and answers. The UP may not answer until it has seen two consecutive
    // identical requests (Table 4-30).
    for _ in 0..8 {
        mod_ts_ap_build_ts1(&dp, &mut ts);
        mod_ts_ap_observe_ts1(&mut up, &ts);

        mod_ts_ap_build_ts1(&up, &mut ts);
        mod_ts_ap_observe_ts1(&mut dp, &ts);
    }

    // Modified TS2 phase: both confirm, or decline.
    for _ in 0..4 {
        mod_ts_ap_build_ts2(&mut dp, &mut ts);
        mod_ts_ap_observe_ts2(&mut up, &ts);

        mod_ts_ap_build_ts2(&mut up, &mut ts);
        mod_ts_ap_observe_ts2(&mut dp, &ts);
    }

    if mod_ts_ap_resolve(&mut dp) == ModTsApOutcome::Selected && mod_ts_ap_resolve(&mut up) == ModTsApOutcome::Selected {
        1
    } else {
        0
    }
}

const VID: u32 = 0x1E98;

#[test]
fn matched_legacy_yields_cxl_all_with_cxl_io_implied() {
    // The legacy function is not a plain AND: it strips ALTP_PCIE and force-sets ALTP_CXL_IO, so 0x0f & 0x0f -> 0x0e.
    assert_eq!(gen6_alt_proto_negotiate(0x0f, 0x0f), 0x0e);
}

#[test]
fn matched_spec_exchange_selects_the_protocol() {
    assert_eq!(spec_negotiate(VID, 0x0f, VID, 0x0f), 1);
}

#[test]
fn mismatch_legacy_invents_a_partial_protocol() {
    assert_eq!(gen6_alt_proto_negotiate(0x0f, 0x07), 0x06);
}

#[test]
fn mismatch_spec_exchange_does_not_select() {
    assert_eq!(spec_negotiate(VID, 0x0f, VID, 0x07), 0);
}

#[test]
fn the_divergence_legacy_selects_cxl_0x06_where_the_spec_selects_nothing() {
    assert!(gen6_alt_proto_negotiate(0x0f, 0x07) == 0x06 && spec_negotiate(VID, 0x0f, VID, 0x07) == 0);
}

#[test]
fn vendor_mismatch_spec_exchange_does_not_select() {
    assert_eq!(spec_negotiate(VID, 0x0f, VID ^ 0x1, 0x0f), 0);
}

#[test]
fn up_echoes_the_dps_vendor_id_and_details_rather_than_advertising_its_own() {
    let mut dp = ModTsApCtx::default();
    let mut up = ModTsApCtx::default();
    let mut ts = ModTs::default();

    mod_ts_ap_init(&mut dp, 1, 1, VID, 0x0f);
    mod_ts_ap_init(&mut up, 0, 1, VID, 0x0f);

    for _ in 0..4 {
        mod_ts_ap_build_ts1(&dp, &mut ts);
        mod_ts_ap_observe_ts1(&mut up, &ts);
    }

    mod_ts_ap_build_ts1(&up, &mut ts);

    assert_eq!(ts.vendor_id, VID);
    assert_eq!(mod_ts_ap_details(ts.info1), 0x0f);
}

#[test]
fn non_vacuity_legacy_result_is_not_the_pcie_fallback_the_spec_gives() {
    assert_ne!(gen6_alt_proto_negotiate(0x0f, 0x07), ALTP_PCIE);
}
