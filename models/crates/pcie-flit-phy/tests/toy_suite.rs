// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (c) 2026 Chaitanya Sharma. All rights reserved.
//! The scenarios of `pcie_flit_phy::suite` (flit ports of spec-mode training nodes, the spec PHY with wire errors, the Retimer data path, L0p) with the GPL test double `ToyNode`.
//! The proprietary `pcie-flit-bind` runs the same functions with the `pcie-flit` model.

use pcie_flit_phy::suite;
use pcie_flit_phy::toy::ToyNode;

#[test]
fn flit_mode_streams_ride_the_pipe_words_at_8_16_and_32_gts() {
    suite::flit_over_pipe::flit_mode_streams_ride_the_pipe_words_at_8_16_and_32_gts::<ToyNode>();
}

#[test]
fn traffic_over_the_spec_phy_x16_and_x4() {
    suite::integrated::traffic_over_the_spec_phy_x16_and_x4::<ToyNode>();
}

#[test]
fn a_symbol_error_is_corrected_by_the_fec_and_costs_no_replay() {
    suite::integrated::a_symbol_error_is_corrected_by_the_fec_and_costs_no_replay::<ToyNode>();
}

#[test]
fn an_uncorrectable_burst_is_recovered_by_replay() {
    suite::integrated::an_uncorrectable_burst_is_recovered_by_replay::<ToyNode>();
}

#[test]
fn the_data_link_layers_negotiate_l0p_and_the_lanes_follow() {
    suite::l0p::the_data_link_layers_negotiate_l0p_and_the_lanes_follow::<ToyNode>();
}

#[test]
fn l0p_resizes_both_segments_of_an_execution_mode_retimer() {
    suite::l0p_retimer::l0p_resizes_both_segments_of_an_execution_mode_retimer::<ToyNode>();
}

#[test]
fn the_data_path_fits_tables_4_66_and_4_67_at_every_width_and_the_l0p_timer_holds() {
    suite::l0p_retimer::the_data_path_fits_tables_4_66_and_4_67_at_every_width_and_the_l0p_timer_holds::<ToyNode>();
}

#[test]
fn the_flit_retimer_is_inside_tables_4_66_and_4_67_at_every_width_and_rate() {
    suite::retimer_latency::the_flit_retimer_is_inside_tables_4_66_and_4_67_at_every_width_and_rate::<ToyNode>();
}

#[test]
fn a_whole_flit_store_at_64_gts_x1_would_be_over_the_sris_limit() {
    suite::retimer_latency::a_whole_flit_store_at_64_gts_x1_would_be_over_the_sris_limit::<ToyNode>();
}

#[test]
fn a_retimer_that_does_not_line_its_framing_up_is_phy_rtf_15_at_8_gts() {
    suite::retimer_latency::a_retimer_that_does_not_line_its_framing_up_is_phy_rtf_15_at_8_gts::<ToyNode>();
}

#[test]
fn tlps_cross_a_trained_link_in_flit_mode_at_every_rate() {
    suite::trained::tlps_cross_a_trained_link_in_flit_mode_at_every_rate::<ToyNode>();
}
