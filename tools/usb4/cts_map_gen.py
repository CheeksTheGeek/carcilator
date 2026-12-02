#!/usr/bin/env python3
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
"""Write docs/ref/usb4/cts-map.tsv: every test description (TD) of the Protocol, TMU, Host Interface, PCIe, USB3 and DP tunneling compliance test specifications and what covers
it here: a rule of the catalogue (`rule:U4-..`), a Rust test of crates/usb4/tests (`test:<fn>`), an E2E run of tools/usb4/run_all.sh (`run:<plusargs>`), or `na:<reason>` for what a
model of the Transport / Configuration layers cannot check (reasons in README section 11). tools/usb4/cts_check.py gates the file.

Usage: cts_map_gen.py [--dir DIR] > docs/ref/usb4/cts-map.tsv
"""
import argparse
import os
import sys

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import cts_extract  # noqa: E402


def R(*a):
    return ';'.join('rule:' + x for x in a)


def T(*a):
    return ';'.join('test:' + x for x in a)


def RUN(*a):
    return ';'.join('run:' + x for x in a)


def NA(x):
    return 'na:' + x.replace(';', ',')


def J(*a):
    return ';'.join(a)


BASE = '+USB4_PKTS=40'
HOT = '+USB4_SCEN=1 +USB4_PKTS=10'
ROUTER = '+USB4_SCEN=2'
NOTIF = '+USB4_SCEN=3 +STIM=2 +USB4_PKTS=10'
RETRY = '+USB4_SCEN=3 +STIM=1 +USB4_NOACK +USB4_RETRY=2 +USB4_PKTS=10'
ALL = '+USB4_TUN=all +USB4_PKTS=24'
BURST = '+USB4_BURST +USB4_CREDITS=2 +USB4_PKTS=60'
LONGRUN = '+USB4_PKTS=40'

LL = 'Logical Layer (symbols, ordered sets, LTSSM, sideband): the crate under test stops at the Transport Layer; the stream interface (README section 4) is where the Logical Layer plugs in'
SIDEBAND = 'Sideband Channel register access belongs to the Logical Layer (USB4 4.1.1)'
RETIMER = 'Re-timers are outside the Transport / Configuration layers'
EXERC = 'needs a protocol exerciser / analyzer that injects or measures at the connector'
PCIEPORT = 'behaviour of the internal PCIe port / PCIe link layer (USB4 11.2), the PCIe stack of this repository, not of the tunnel'
POSTI = J(R('U4-T8', 'U4-T9', 'U4-T10', 'U4-T11'), T('time_posting_updates_the_local_time_immediately_or_when_the_host_router_time_arrives', 'time_posting_is_late_2_s_after_the_host_router_time_reached_the_post_time', 'local_time_after_time_posting_is_within_100_ms_of_the_post_local_time_plus_the_time_since', 'a_router_that_applies_time_posting_at_once_is_early'), RUN(BASE, '+FAULT=22 +USB4_PKTS=10', '+FAULT=24 +USB4_PKTS=10', '+USB4_CMFAULT=2 +USB4_PKTS=10'))
POSTF = J(POSTI, T('time_posting_10_seconds_ahead_completes_between_8_and_12_seconds_as_in_cts_time_posting_3'))
IDTIME = 'the time accuracy these TDs measure with the Time Measurement Equipment of the compliance device (Time Calculation #1, Stat Subs) and the IDTI / IDTR handshake machinery of a Router Port are not simulated: the equations of USB4 7.4.2 are verified against known clocks (crates/usb4/src/tmu_id.rs), the Inter-Domain Time Stamp Packet format is rule U4-T1'
IDT = T('inter_domain_equations_recover_the_inter_domain_host_router_time', 'a_wrong_sign_in_the_frequency_correction_is_visible', 'frequency_ratio_and_offset_are_the_2_pow_minus_41_fixed_point_values')
LANECFG = 'single-lane / aggregated Link configuration is a Logical Layer matter (USB4 4.2)'
DEPR = 'deprecated or reserved test'
HIREG = 'the PCIe Host Interface memory BAR registers (USB4 12.6) are not modelled; rings are programmed through the Rust API (`nhi::Nhi`)'

M = {}


def put(suite, ids, disp):
    for i in ids:
        M[(suite, i)] = disp


# ---- Protocol -------------------------------------------------------------------------------------------------------
P = 'protocol'
put(P, ['5.001', '5.002'], J(R('U4-H1'), T('hec_corrects_every_single_bit_error_and_flags_every_double_bit_error')))
put(P, ['5.003'], R('U4-M2'))
put(P, ['5.004'], R('U4-M3'))
put(P, ['5.005'], J(RUN(BASE), T('default_router_and_adapter_configuration_spaces')))
put(P, ['5.006'], R('U4-H7'))
put(P, ['5.007'], J(R('U4-F2', 'U4-F3'), RUN(BURST)))
put(P, ['5.008'], J(R('U4-F1'), RUN('+FAULT=4 +USB4_BURST +USB4_CREDITS=2 +USB4_PKTS=60')))
put(P, ['5.009'], J(R('U4-F5', 'U4-F6', 'U4-F8'), RUN('+FAULT=6 +USB4_HOLD=70 +USB4_PKTS=10')))
put(P, ['5.010', '5.011'], J(R('U4-P4'), RUN(HOT)))
put(P, ['5.101'], J(R('U4-H3'), RUN('+FAULT=2 +USB4_PKTS=10')))
put(P, ['5.102'], NA('the minimum Transport Layer Packet header gap is a property of the 64 / 128 bit Data Symbols (Table 5-12): ' + LL))
put(P, ['5.103'], NA('Total Buffers across Symmetric / Asymmetric transitions: ' + LANECFG))
put(P, ['5.104', '5.105'], NA('tCGtoPkt / tPktFwd are measured at the Type-C connector in ns: ' + EXERC))
put(P, ['5.106'], T('weighted_round_robin_shares_follow_the_weights', 'a_lower_priority_group_waits_for_a_higher_one'))
put(P, ['6.001', '6.002'], J(RUN(ROUTER), R('U4-R4')))
put(P, ['6.003'], J(R('U4-R2', 'U4-R3', 'U4-R5'), T('max_length_read_and_read_write_errors')))
put(P, ['6.004'], J(R('U4-C1'), RUN('+FAULT=7')))
put(P, ['6.005'], J(R('U4-N2', 'U4-N3', 'U4-N4', 'U4-N8', 'U4-N9'), RUN(NOTIF, RETRY)))
put(P, ['6.006'], J(R('U4-N6', 'U4-N7'), RUN('+FAULT=12', '+FAULT=16 +USB4_SCEN=1 +USB4_NOACK +USB4_PKTS=10')))
put(P, ['6.007'], T('hot_plug_events_wait_for_enumeration', 'a_router_that_is_not_enumerated_answers_only_router_space_requests'))
put(P, ['6.008'], J(R('U4-C7'), RUN('+FAULT=8')))
put(P, ['6.009'], T('max_length_read_and_read_write_errors'))
put(P, ['6.101'], J(R('U4-E1', 'U4-E2', 'U4-E3'), RUN(BASE)))
put(P, ['6.102'], T('downstream_port_reset_disconnects_the_link'))
put(P, ['6.103'], J(R('U4-I10'), T('a_host_router_reset_returns_the_router_to_uninitialized_plugged_and_keeps_the_link_speed_settings', 'a_host_router_reset_restores_the_registers_and_ends_within_the_time', 'host_router_reset_bit_clears_within_500_ms'), NA('SBTX driven low for tDisconnectTx on every Downstream Facing Port (6.10#5) is a connector level measurement: ' + EXERC)))
put(P, ['6.104'], J(R('U4-E2'), RUN(BASE)))
put(P, ['8.001', '8.002'], T('default_router_and_adapter_configuration_spaces'))
put(P, ['8.003'], J(R('U4-R4', 'U4-E6'), RUN(ROUTER)))
put(P, ['8.004'], T('path_zero_only_takes_counter_fields'))
put(P, ['8.005', '8.006'], T('path_zero_only_takes_counter_fields', 'path_entry_fields_survive_a_round_trip_through_the_adapter'))
put(P, ['8.007', '8.008', '8.009', '8.010'], NA(DEPR))
put(P, ['8.011'], T('counters_count_packets_and_bytes_and_saturate'))
put(P, ['8.012'], NA(SIDEBAND))
put(P, ['8.013'], J(T('dp_tunnel_resource_operations_and_paths'), R('U4-O3')))
put(P, ['8.014'], J(T('nvm_operations_are_optional_and_work_when_present'), R('U4-O2', 'U4-O3')))
put(P, ['8.015'], J(R('U4-O4'), RUN('+FAULT=17')))
put(P, ['8.016', '8.101'], J(R('U4-O5', 'U4-N4'), RUN(RETRY, NOTIF)))
put(P, ['8.017'], T('buffer_allocation_container_id_and_block_operations'))
put(P, ['8.018', '8.019'], T('buffer_allocation_container_id_and_block_operations'))
put(P, ['8.020'], RUN(HOT))
put(P, ['8.021', '8.102'], NA(RETIMER))

# ---- TMU ------------------------------------------------------------------------------------------------------------
TM = 'tmu'
bidir = T('time_sync_bidirectional_measures_the_offset_and_the_delay')
enh = T('time_sync_enhanced_switches_from_inversed_to_adaptive', 'time_sync_low_power_pauses_and_counts_missed_handshakes')
hops = T('time_sync_accumulates_over_three_hops')
put(TM, ['7.001', '7.011'], J(bidir, R('U4-T4', 'U4-T5', 'U4-T6')))
put(TM, ['7.002', '7.003', '7.012', '7.013'], J(T('time_sync_enhanced_switches_from_inversed_to_adaptive'), R('U4-T4', 'U4-T6')))
put(TM, ['7.004', '7.014', '7.026', '7.027'], T('time_sync_enhanced_switches_from_inversed_to_adaptive'))
put(TM, ['7.028', '7.029', '7.039', '7.040'], POSTI)
put(TM, ['7.005', '7.006', '7.015', '7.016', '7.030', '7.031', '7.041', '7.042'], POSTF)
put(TM, ['7.007', '7.008', '7.009', '7.010', '7.017', '7.032', '7.033', '7.034', '7.043', '7.047', '7.048'], J(R('U4-T1'), IDT, NA(IDTIME)))
put(TM, ['7.018', '7.019', '7.035'], J(bidir, hops))
put(TM, ['7.020', '7.021', '7.022', '7.023', '7.024', '7.025', '7.036', '7.037', '7.038'], hops)
put(TM, ['7.044', '7.045', '7.046'], NA(LANECFG))
put(TM, ['7.101', '7.103', '7.104', '7.105', '7.108', '7.110'], J(enh, R('U4-T2', 'U4-T3', 'U4-T7', 'U4-T1'), RUN(BASE)))
put(TM, ['7.102', '7.106', '7.107', '7.109'], NA(DEPR))

# ---- Host Interface -------------------------------------------------------------------------------------------------
H = 'hi'
put(H, ['12.001'], J(RUN(BASE), T('nhi_raw_and_frame_rings_with_e2e')))
put(H, ['12.002', '12.004', '12.009'], T('nhi_raw_and_frame_rings_with_e2e', 'nhi_frame_mode_padding_and_single_buffer'))
put(H, ['12.003'], T('nhi_raw_and_frame_rings_with_e2e'))
put(H, ['12.005'], T('nhi_interrupts_and_disabled_rings'))
put(H, ['12.006'], T('nhi_interrupts_and_disabled_rings'))
put(H, ['12.007'], NA(DEPR))
put(H, ['12.008'], NA('the Host Router has to lose a packet inside its Host Interface (a defect injected by an exerciser, TD 12.008 "Exerciser Required"): ' + EXERC))
put(H, ['12.010'], T('nhi_several_rings_in_parallel'))
put(H, ['12.011'], J(R('U4-I1', 'U4-I2', 'U4-I3'), T('nhi_raw_and_frame_rings_with_e2e')))
NHIR = J(R('U4-I4', 'U4-I5', 'U4-I6', 'U4-I7', 'U4-I8', 'U4-I9', 'U4-I10', 'U4-I11', 'U4-I12'), T('capabilities_and_register_decoding', 'rings_interrupts_moderation_and_vacancy_work_through_the_registers_and_the_checker_is_silent', 'registers_read_their_defaults_before_the_first_write_and_the_checker_says_so_when_they_do_not', 'a_host_router_reset_restores_the_registers_and_ends_within_the_time', 'host_interface_reset_bit_clears_within_10_ms'),
        RUN(BASE, '+USB4_NFAULT=1 +USB4_PKTS=10', '+USB4_NFAULT=2 +USB4_PKTS=10', '+USB4_NFAULT=3 +USB4_PKTS=10', '+USB4_NFAULT=4 +USB4_PKTS=10', '+USB4_NFAULT=5 +USB4_PKTS=10', '+USB4_NFAULT=6 +USB4_PKTS=10', '+USB4_NFAULT=8 +USB4_PKTS=10', '+USB4_NFAULT=9 +USB4_PKTS=10', '+USB4_NFAULT=12 +USB4_PKTS=10'))
put(H, ['12.012'], NA('a Version 1 Router only (TD 12.012 "Ver. 1 Routers Only", Host Interface Version 00h); the Host Interface model is Version 2.0 (40h), its register interface is tested by TD 12.101'))
put(H, ['12.101'], NHIR)

# ---- PCIe -----------------------------------------------------------------------------------------------------------
PC = 'pcie'
put(PC, ['11.001'], J(RUN(BASE), T('pcie_encapsulation_single_and_segmented')))
put(PC, ['11.002', '11.003', '11.004', '11.005', '11.006', '11.007', '11.008', '11.009', '11.010', '11.016', '11.018', '11.019', '11.103'], NA(PCIEPORT))
put(PC, ['11.011'], J(R('U4-X1', 'U4-X2', 'U4-X3', 'U4-X4'), RUN(BURST, '+USB4_TFAULT=1 +USB4_PKTS=12')))
put(PC, ['11.012'], J(R('U4-X5', 'U4-X6', 'U4-X7', 'U4-X8'), T('response_d_is_the_28_bytes_of_figure_11_8', 'defective_response_d_are_told_apart', 'parameters_reconstruct_the_second_sample_exactly_and_the_first_within_a_nanosecond', 'a_slope_is_a_32_bit_fixed_point_number_below_2', 'generators_and_consumers_stay_silent_during_a_time_disruption'), RUN(BASE, '+USB4_TFAULT=16 +USB4_PKTS=12', '+USB4_TFAULT=17 +USB4_PKTS=12', '+USB4_TFAULT=18 +USB4_PKTS=12'), NA('the PTM Extended Capability structure of the PCIe port the TD reads is PCIe configuration space of the PCIe stack (PCI Express Base 4.0), not of the tunnel')))
put(PC, ['11.013', '11.014', '11.015'], NA(DEPR))
put(PC, ['11.017'], J(RUN(HOT), R('U4-N6', 'U4-N7')))
put(PC, ['11.020'], J(R('U4-P4'), RUN(HOT)))
put(PC, ['11.101'], J(R('U4-X4'), RUN('+USB4_TFAULT=4 +USB4_PKTS=12')))
put(PC, ['11.102'], J(R('U4-N10', 'U4-N11'), T('pcie_wake_in_the_enumerated_state_sends_a_notification_when_enabled_and_awake'), RUN('+USB4_WAKE=1 +USB4_PKTS=10', '+USB4_WAKE=2 +USB4_PKTS=10', '+FAULT=25 +USB4_WAKE=2 +USB4_PKTS=10', '+FAULT=26 +USB4_WAKE=1 +USB4_PKTS=10'), NA('the Host Router issuing a wake to the host system is outside the specification (11.1.4.2: the mechanism for waking the host system is outside its scope); the D3 state and the PCIe wake source are the PCIe port\'s')))

# ---- USB3 -----------------------------------------------------------------------------------------------------------
U = 'usb3'
put(U, ['9.001'], RUN(ALL))
put(U, ['9.002', '9.003', '9.004', '9.005', '9.006'], NA('USB3 link layer (LTSSM, LFPS, ordered sets) of the internal USB3 component, the usb3 crates of this repository; the tunnel carries their packets (rule U4-U1..U4-U4)'))
put(U, ['9.007'], J(R('U4-F1'), RUN('+USB4_TUN=usb3 +USB4_BURST +USB4_CREDITS=1 +USB4_PKTS=60')))
BWN = J(R('U4-U5', 'U4-U6', 'U4-U7', 'U4-U8'), T('usb3_bandwidth_negotiation_follows_figures_9_12_and_9_13', 'host_controller_ack_is_due_within_tsethca_plus_the_observation_skew'), RUN('+USB4_TUN=usb3 +USB4_PKTS=40', '+FAULT=19 +USB4_TUN=usb3 +USB4_PKTS=12', '+FAULT=21 +USB4_TUN=usb3 +USB4_PKTS=12', '+FAULT=20 +USB4_TUN=usb3 +USB4_PKTS=12', '+USB4_CMFAULT=1 +USB4_TUN=usb3 +USB4_PKTS=12'),
        NA('whether a connected USB 3.2 isochronous device enumerates is behaviour of the Internal USB3 Host Controller (the usb3 crates), not of the Router'))
put(U, ['9.011', '9.012'], BWN)
put(U, ['9.008'], J(R('U4-U1', 'U4-U2', 'U4-U3'), RUN(ALL, '+USB4_TFAULT=5 +USB4_TUN=usb3 +USB4_PKTS=12')))
put(U, ['9.009'], J(R('U4-U3'), T('usb3_segments_roundtrip'), RUN('+USB4_TFAULT=6 +USB4_TUN=usb3 +USB4_PKTS=12')))
put(U, ['9.010'], J(R('U4-U9', 'U4-U10'), T('itp_packets_are_125_us_plus_or_minus_1_us_apart'), RUN('+USB4_TUN=usb3 +USB4_PKTS=40', '+USB4_TFAULT=14 +USB4_TUN=usb3 +USB4_PKTS=12', '+USB4_TFAULT=15 +USB4_TUN=usb3 +USB4_PKTS=12'), NA('the Delta update and the Delayed bit (9.1.1.7#3, #4, #7) are made by the Upstream USB3 Adapter Layer on the way into the Internal USB3 Component, after the tunnel: not on a Link')))
put(U, ['9.013'], J(R('U4-P4'), RUN(HOT)))
put(U, ['9.014', '9.015', '9.016', '9.017', '9.018', '9.019'], NA('timers and states of the internal USB3 component / TBT3 mode: ' + PCIEPORT.replace('PCIe', 'USB3')))
put(U, ['9.020'], T('buffer_allocation_container_id_and_block_operations'))

# ---- DP -------------------------------------------------------------------------------------------------------------
D = 'dp'
put(D, ['10.001', '10.009'], J(T('dp_tunnel_resource_operations_and_paths'), RUN(ALL)))
put(D, ['10.002', '10.010'], NA('DisplayPort link layer compliance behind the adapter: the dp crate of this repository (tools/dp/run_all.sh); the tunnel carries its AUX conversation (rules U4-G1, U4-G2)'))
put(D, ['10.003', '10.011', '10.004', '10.012', '10.005', '10.013', '10.006', '10.014', '10.007', '10.016'], NA('DisplayPort protocol features behind the adapter (LTTPR, MST, sink count, MFDP, tunnel DPCD): the dp crate; the AUX conversation of the E2E runs reads DPCD through the tunnel'))
put(D, ['10.008', '10.015'], NA('HDCP: no HDCP specification is in hand (the USB4 documents only name it), so nothing of it is modelled'))
put(D, ['10.101', '10.105'], J(R('U4-G2', 'U4-G3'), RUN(ALL)))
put(D, ['10.102'], J(R('U4-G4', 'U4-G5'), T('clock_sync_roundtrip_and_figure_10_68', 'flc_table_10_23')))
put(D, ['10.103'], J(R('U4-G1'), RUN('+USB4_TFAULT=13 +USB4_TUN=dp +USB4_PKTS=12')))
put(D, ['10.104'], J(R('U4-G6', 'U4-G7', 'U4-G8', 'U4-G9'), T('bw_allocation', 'dp_bw_allocation_shares_the_bandwidth_of_two_tunnels_and_follows_the_handshake', 'dp_bw_defects_are_told_apart', 'a_dp_in_adapter_that_sends_no_notification_is_late'), RUN(LONGRUN, '+FAULT=27 +USB4_PKTS=12', '+USB4_CMFAULT=3 +USB4_PKTS=12', '+FAULT=28 +USB4_PKTS=12', '+USB4_CMFAULT=5 +USB4_PKTS=12', '+USB4_CMFAULT=4 +USB4_PKTS=12')))


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument('--dir', default='/mnt/ssd/carc-models-specs/usb4')
    a = ap.parse_args()
    rows = []
    for suite, f in cts_extract.SUITES:
        for tid, title in cts_extract.extract(os.path.join(a.dir, f)).items():
            n, m = tid.split('.')
            nid = f'{n}.{int(m):03d}'
            rows.append((suite, nid, title))
    seen = set()
    print('suite\tid\ttitle\tcovered by')
    for suite, nid, title in sorted(rows, key=lambda r: (r[0], [int(x) for x in r[1].split('.')])):
        if (suite, nid) in seen:
            continue
        seen.add((suite, nid))
        d = M.get((suite, nid))
        if d is None:
            print(f'UNMAPPED {suite} {nid} {title}', file=sys.stderr)
            d = 'na:UNMAPPED'
        print(f'{suite}\t{nid}\t{title}\t{d}')


if __name__ == '__main__':
    main()
