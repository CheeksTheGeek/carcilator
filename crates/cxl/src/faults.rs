// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Named fault configurations of a port (fault runs under Carcilator and the port tests): each name arms one knob of the port's endpoints.

use crate::flex::FlexFaults;
use crate::port::{Port, PortCfg};

/// Knobs that live in the port configuration (read when the port is built).
pub fn apply_cfg(name: &str, cfg: &mut PortCfg) -> bool {
    match name {
        "fb_bad_vendor" => cfg.faults = FlexFaults { up_bad_vendor: true, ..cfg.faults },
        _ => return false,
    }
    true
}

/// Knobs of the running endpoints.
pub fn apply_port(name: &str, p: &mut Port) -> bool {
    match name {
        "fb_bad_vendor" => {}
        "am_up_first" => p.pf.am.up_first = true,
        "am_flits_early" => p.pf.am.flits_early = true,
        "am_unprompted_status" => p.pf.am.unprompted_status = true,
        "am_dp_pm_request" => p.pf.am.dp_pm_request = true,
        "ll_no_retry_req" => p.pf.ll.no_retry_req = true,
        "ll_no_retry_ack" => p.pf.ll.no_retry_ack = true,
        "ll_replay_wrong" => p.pf.ll.replay_wrong = true,
        "ll_no_timeout_resend" => p.pf.ll.no_timeout_resend = true,
        "ll_req_stuck" => p.pf.ll.req_stuck = true,
        "fl_proto_id_half" => p.pf.proto_id_half = true,
        "ll_ak_early" => p.pf.ll.ak_early = true,
        "ll_ignore_credits" => p.pf.ll.ignore_credits = true,
        "ll_rsvd_bit" => p.pf.ll.rsvd_bit = true,
        "ll_init_twice" => p.pf.ll.init_twice = true,
        "ll_protocol_before_init" => p.pf.ll.protocol_before_init = true,
        "ll_bad_sz" => p.pf.ll.bad_sz = true,
        "ll_never_force" => p.pf.ll.never_force = true,
        "ll_ack_wrong_eseq" => p.pf.ll.ack_wrong_eseq = true,
        "ll_bad_crc" => p.pf.ll.bad_crc_next = true,
        "ll_viral_no_crc" => p.pf.ll.viral_no_crc = true,
        "ll_viral_ack_missing" => p.pf.ll.viral_ack_missing = true,
        "x2_ignore_credits" => p.pf.l2.ignore_credits = true,
        "x2_bad_crd" => p.pf.l2.bad_crd = true,
        "x2_empty_with_crd" => p.pf.l2.empty_with_crd = true,
        "x2_bad_prior" => p.pf.l2.bad_prior = true,
        "x2_bad_type" => p.pf.l2.bad_type = true,
        "x2_no_data_slots" => p.pf.l2.no_data_slots = true,
        "x2_over_max" => p.pf.l2.over_max = true,
        "x2_dh_in_h" => p.pf.l2.dh_in_h_overload = true,
        "x2_bad_crc" => p.pf.crc256_bit = true,
        "x2_bad_fec" => p.pf.fec256_bit = true,
        "x2_crc_invert" => p.pf.crc256_invert = true,
        "dll_bad_frame_crc" => p.pf.dll.bad_frame_crc = Some(2),
        "dll_bad_lcrc" => p.pf.dll.bad_lcrc = Some(2),
        "dll_skip_seq" => p.pf.dll.skip_seq = Some(2),
        "dll_bad_dllp_crc" => p.pf.dll.bad_dllp_crc = Some(8),
        "dll_ack_ahead" => p.pf.dll.ack_ahead = true,
        "dll_replay_wrong_order" => p.pf.dll.replay_wrong_order = true,
        "dll_no_nak" => p.pf.dll.no_nak = true,
        "dll_no_ack" => p.pf.dll.no_ack = true,
        "rt2_skip_seq" => p.pf.retry.skip_seq = Some(12),
        "rt2_no_ack" => p.pf.retry.no_ack = true,
        "rt2_no_nak" => p.pf.retry.no_nak = true,
        "rt2_ack_stale" => p.pf.retry.ack_stale = true,
        "rt2_replay_wrong_order" => p.pf.retry.replay_wrong_order = true,
        _ => return false,
    }
    true
}

/// Every name `apply_port` / `apply_cfg` knows.
pub const NAMES: &[&str] = &[
    "fb_bad_vendor",
    "am_up_first",
    "fl_proto_id_half",
    "am_flits_early",
    "am_unprompted_status",
    "am_dp_pm_request",
    "ll_no_retry_req",
    "ll_no_retry_ack",
    "ll_replay_wrong",
    "ll_no_timeout_resend",
    "ll_req_stuck",
    "ll_ak_early",
    "ll_ignore_credits",
    "ll_rsvd_bit",
    "ll_init_twice",
    "ll_protocol_before_init",
    "ll_bad_sz",
    "ll_never_force",
    "ll_ack_wrong_eseq",
    "ll_bad_crc",
    "ll_viral_no_crc",
    "ll_viral_ack_missing",
    "x2_ignore_credits",
    "x2_bad_crd",
    "x2_empty_with_crd",
    "x2_bad_prior",
    "x2_bad_type",
    "x2_no_data_slots",
    "x2_over_max",
    "x2_dh_in_h",
    "x2_bad_crc",
    "x2_bad_fec",
    "x2_crc_invert",
    "dll_bad_frame_crc",
    "dll_bad_lcrc",
    "dll_skip_seq",
    "dll_bad_dllp_crc",
    "dll_ack_ahead",
    "dll_replay_wrong_order",
    "dll_no_nak",
    "dll_no_ack",
    "rt2_skip_seq",
    "rt2_no_ack",
    "rt2_no_nak",
    "rt2_ack_stale",
    "rt2_replay_wrong_order",
];
