// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! One negative test per rule: a clean run (or hand-written trace) with exactly one defect must be reported by exactly that rule's ID and by nothing else. `neg` is an
//! exhaustive `match` over `Rule`, so a rule without a negative test cannot exist. The tests with the numeric limits of the rules (the last good value is clean, one
//! picosecond more is reported) are next to the negatives in `negatives/cc.rs` and `negatives/pd.rs`.

#[path = "common/mod.rs"]
mod common;
#[path = "negatives/cc.rs"]
mod cc;
#[path = "negatives/pd.rs"]
mod pd;
#[path = "negatives/ext.rs"]
mod ext;
#[path = "negatives/x.rs"]
mod x;
#[path = "negatives/alt.rs"]
mod alt;
#[path = "negatives/ka.rs"]
mod ka;
#[path = "negatives/dr.rs"]
mod dr;
#[path = "negatives/frs.rs"]
mod frs;
#[path = "negatives/tc.rs"]
mod tc;

use std::collections::BTreeSet;
use usbpd::rules::Rule;

fn neg(r: Rule) -> BTreeSet<Rule> {
    use Rule::*;
    match r {
        PinDefined => cc::neg_pin_defined(),
        SinkOnlyRd => cc::neg_sink_only_rd(),
        SourceOnlyRp => cc::neg_source_only_rp(),
        DrpPeriod => cc::neg_drp_period(),
        DrpDuty => cc::neg_drp_duty(),
        RoleGap => cc::neg_role_gap(),
        AttachDebounce => cc::neg_attach_debounce(),
        VbusOn => cc::neg_vbus_on(),
        VbusOff => cc::neg_vbus_off(),
        VconnOn => cc::neg_vconn_on(),
        VconnPin => cc::neg_vconn_pin(),
        VconnOff => cc::neg_vconn_off(),
        NoVbusUnattached => cc::neg_no_vbus_unattached(),
        RaRaNoAttach => cc::neg_ra_ra(),
        PdUnattached => cc::neg_pd_unattached(),
        UiRange => cc::neg_ui_range(),
        BitRateDrift => cc::neg_bit_rate(),
        Preamble => cc::neg_preamble(),
        BmcCoding => cc::neg_bmc_coding(),
        SymbolCode => cc::neg_symbol(),
        OrderedSet => cc::neg_ordered_set(),
        Crc32 => cc::neg_crc(),
        Eop => cc::neg_eop(),
        ResetSignalling => cc::neg_reset_payload(),
        EndDrive => cc::neg_end_drive(),
        HoldLow => cc::neg_hold_low(),
        InterFrameGap => cc::neg_inter_frame_gap(),
        Collision => cc::neg_collision(),
        GoodCrcTiming => pd::neg_good_crc_timing(),
        GoodCrcMissing => pd::neg_good_crc_missing(),
        GoodCrcId => pd::neg_good_crc_id(),
        GoodCrcForm => pd::neg_good_crc_form(),
        MessageIdSequence => pd::neg_message_id(),
        RetrySameId => pd::neg_retry_same_id(),
        RetryTiming => pd::neg_retry_timing(),
        RetryCount => pd::neg_retry_count(),
        SoftResetId => pd::neg_soft_reset_id(),
        ResetCounters => pd::neg_reset_counters(),
        DuplicateDropped => pd::neg_duplicate_dropped(),
        HeaderRoles => pd::neg_header_roles(),
        RevisionField => pd::neg_revision(),
        ChunkSize => pd::neg_chunk_size(),
        ChunkSequence => pd::neg_chunk_sequence(),
        ChunkRequestTiming => pd::neg_chunk_request_timing(),
        ChunkResponseTiming => pd::neg_chunk_response_timing(),
        UnchunkedLong => pd::neg_unchunked_long(),
        SourceSinkTx => pd::neg_source_sink_tx(),
        SinkAmsRp => pd::neg_sink_ams_rp(),
        FirstSourceCap => pd::neg_first_source_cap(),
        CapsContent => pd::neg_caps_content(),
        CapsInterval => pd::neg_caps_interval(),
        RequestResponse => pd::neg_request_response(),
        RequestValid => pd::neg_request_valid(),
        AcceptInvalid => pd::neg_accept_invalid(),
        PsRdyTiming => pd::neg_ps_rdy_timing(),
        VoltageAtPsRdy => pd::neg_voltage_at_ps_rdy(),
        RequestTiming => pd::neg_request_timing(),
        PsTransitionTimeout => pd::neg_ps_transition_timeout(),
        HardResetVbus => pd::neg_hard_reset_vbus(),
        HardResetRecover => pd::neg_hard_reset_recover(),
        SoftResetAccept => pd::neg_soft_reset_accept(),
        SwapResponse => pd::neg_swap_response(),
        PrSwapOffTiming => pd::neg_prs_off_timing(),
        PrSwapVbusOff => pd::neg_prs_vbus_off(),
        PrSwapVbusOn => pd::neg_prs_vbus_on(),
        PrSwapOnTiming => pd::neg_prs_on_timing(),
        SwapSourceStart => pd::neg_swap_source_start(),
        VconnSwapMbb => pd::neg_vconn_mbb(),
        VconnSwapTiming => pd::neg_vconn_timing(),
        AmsRepeat => pd::neg_ams_repeat(),
        NotSupported => pd::neg_not_supported(),
        EprEnterAck => pd::neg_epr_enter_ack(),
        EprEnterTiming => pd::neg_epr_enter_timing(),
        EprCaps => pd::neg_epr_caps(),
        EprRequest => pd::neg_epr_request(),
        PrSwapStandby => ext::neg_prs_standby(),
        PrSwapRpToRd => ext::neg_prs_rp_to_rd(),
        PsSourceOffTimeout => ext::neg_ps_source_off(),
        PsSourceOnTimeout => ext::neg_ps_source_on(),
        FrsSignal => frs::neg_frs_signal(),
        FrsInit => frs::neg_frs_init(),
        FrsVbus => frs::neg_frs_vbus(),
        Frs5V => frs::neg_frs_5v(),
        FrsRd => frs::neg_frs_rd(),
        FrsComplete => frs::neg_frs_complete(),
        FrsRp => frs::neg_frs_rp(),
        FrsResponse => frs::neg_frs_response(),
        FrsUnsolicited => frs::neg_frs_unsolicited(),
        DataResetResponse => dr::neg_dr_response(),
        DataResetVconnZero => dr::neg_dr_zero(),
        DataResetVconnReapplied => dr::neg_dr_reapplied(),
        DataResetVconnCycle => dr::neg_dr_cycle(),
        DataResetPsRdy => dr::neg_dr_ps_rdy(),
        DataResetComplete => dr::neg_dr_complete(),
        DataResetFailDfp => dr::neg_dr_fail_dfp(),
        DataResetFailUfp => dr::neg_dr_fail_ufp(),
        PpsKeepAlive => ka::neg_pps_keep_alive(),
        PpsTimeout => ka::neg_pps_timeout(),
        EprKeepAlive => ka::neg_epr_keep_alive(),
        EprKeepAliveAck => ka::neg_epr_ack(),
        EprSourceTimeout => ka::neg_epr_timeout(),
        AltSvidList => alt::neg_alt_svid_list(),
        AltModeList => alt::neg_alt_mode_list(),
        AltEnterPos => alt::neg_alt_enter_pos(),
        AltBusyRepeat => alt::neg_alt_busy_repeat(),
        AltExitResponse => alt::neg_alt_exit_response(),
        AltSvidCommand => alt::neg_alt_svid_command(),
        CtvpdHostRp => x::neg_ctvpd_host_rp(),
        CtvpdCtRd => x::neg_ctvpd_ct_rd(),
        CtvpdAttach => x::neg_ctvpd_attach(),
        CtvpdSwitch => x::neg_ctvpd_switch(),
        CtvpdDetach => x::neg_ctvpd_detach(),
        CtvpdDisable => x::neg_ctvpd_disable(),
        BridgeCapability => x::neg_bridge_capability(),
        BridgeEndpoint => x::neg_bridge_endpoint(),
        BridgeRequest => x::neg_bridge_request(),
        BridgeNotification => x::neg_bridge_notification(),
        BridgeBusy => x::neg_bridge_busy(),
        BridgeCancel => x::neg_bridge_cancel(),
        BridgeReset => x::neg_bridge_reset(),
        VdmResponseTime => pd::neg_vdm_response_time(),
        VdmHeader => pd::neg_vdm_header(),
        VdmResponseType => pd::neg_vdm_response_type(),
        VdmVersion => pd::neg_vdm_version(),
        VdmInitiator => pd::neg_vdm_initiator(),
        CablePlugVconn => pd::neg_cable_plug_vconn(),
        BistDeprecated => pd::neg_bist_deprecated(),
        BistInvalidIgnored => pd::neg_bist_invalid_ignored(),
        BistCarrierEntry => pd::neg_bist_carrier_entry(),
        BistCarrierDuration => pd::neg_bist_carrier_duration(),
        BistTestData => pd::neg_bist_test_data(),
        TcpciRegister => tc::neg_register(),
        TcpciReadOnly => tc::neg_read_only(),
        TcpciCommand => tc::neg_command(),
        TcpciTxBuffer => tc::neg_tx_buffer(),
        TcpciTransmit => tc::neg_transmit(),
        TcpciRoleControl => tc::neg_role_control(),
        TcpciRxRead => tc::neg_rx_read(),
    }
}

#[test]
fn every_rule_has_a_negative_that_reports_exactly_it() {
    let mut bad = vec![];
    for r in Rule::ALL {
        let got = neg(*r);
        let want: BTreeSet<Rule> = [*r].into_iter().collect();
        if got != want {
            bad.push(format!("{}: {:?}", r.id(), got.iter().map(|x| x.id()).collect::<Vec<_>>()));
        }
    }
    assert!(bad.is_empty(), "negatives that did not report exactly their rule:\n{}", bad.join("\n"));
    eprintln!("negatives: {} rules", Rule::ALL.len());
}
