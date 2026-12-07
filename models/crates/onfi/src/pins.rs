// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Pin values. Interface meaning of the shared pins: SDR `we_n`=WE_n `re_n`=RE_n; NV-DDR `we_n`=CLK `re_n`=W/R_n;
//! NV-DDR2/3 `we_n`=WE_n `re_n`=RE_n (RE_t; the complement pins RE_c / DQS_c are not modelled).

/// What the bus carries (host drive resolved with the target's drive) plus which side drives.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PinsIn {
    pub ce_n: bool,
    pub cle: bool,
    pub ale: bool,
    pub we_n: bool,
    pub re_n: bool,
    pub wp_n: bool,
    pub dq: u8,
    pub dqs: bool,
    /// DQ bits whose value is unknown (X / Z with nobody driving).
    pub dq_x: u8,
    pub dqs_x: bool,
    /// Bit i set: control pin i is unknown. 0 ce_n, 1 cle, 2 ale, 3 we_n, 4 re_n, 5 wp_n.
    pub ctl_x: u8,
    /// The host drives DQ / DQS in this instant.
    pub host_dq_oe: bool,
    pub host_dqs_oe: bool,
}

impl Default for PinsIn {
    /// Idle bus: deselected, all strobes high.
    fn default() -> Self {
        PinsIn { ce_n: true, cle: false, ale: false, we_n: true, re_n: true, wp_n: true, dq: 0, dqs: true, dq_x: 0, dqs_x: false, ctl_x: 0, host_dq_oe: false, host_dqs_oe: false }
    }
}

/// What the target drives.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PinsOut {
    pub dq: u8,
    /// Driven DQ bits that are not yet valid (the access window): four-state X.
    pub dq_x: u8,
    pub dq_oe: bool,
    pub dqs: bool,
    pub dqs_x: bool,
    pub dqs_oe: bool,
    /// R/B_n (SR[6]); low = busy.
    pub rb_n: bool,
}

impl Default for PinsOut {
    fn default() -> Self {
        PinsOut { dq: 0, dq_x: 0, dq_oe: false, dqs: true, dqs_x: false, dqs_oe: false, rb_n: true }
    }
}
