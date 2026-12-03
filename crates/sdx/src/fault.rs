// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! One-step faults of the Physical Layer scenario: a fault is injected once (the first time its trigger occurs) by the host program
//! (`host`) or by the card model (`card`) and must be reported by exactly one rule ([`PFault::rule`]). The negative unit tests
//! (`tests/phys_rules.rs`) and the Carcilator fault runs (`+SDX_FAULT=<name>`, `tools/sdx/phys_negs.txt`) are built on this table.

use crate::rules::Rule;

macro_rules! faults {
    ($($v:ident => ($name:literal, $side:literal, $rule:ident)),* $(,)?) => {
        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        pub enum PFault { None, $($v),* }
        impl PFault {
            pub const ALL: &'static [PFault] = &[$(PFault::$v),*];
            pub fn name(self) -> &'static str { match self { PFault::None => "none", $(PFault::$v => $name),* } }
            /// `host` or `card`: which model injects it.
            pub fn side(self) -> &'static str { match self { PFault::None => "", $(PFault::$v => $side),* } }
            pub fn rule(self) -> Option<Rule> { match self { PFault::None => None, $(PFault::$v => Some(Rule::$rule)),* } }
            pub fn parse(s: &str) -> Option<PFault> { match s { "none" => Some(PFault::None), $($name => Some(PFault::$v),)* _ => None } }
        }
    };
}

faults! {
    SducReadyNoHost => ("sduc_ready_nohost", "card", AcmdSducReady),
    Co2tNoCcs => ("co2t_no_ccs", "card", Co2tCcs),
    Ho2tNoHcs => ("ho2t_no_hcs", "host", Ho2tHcs),
    Cmd22ArgRsvd => ("cmd22_arg_rsvd", "host", Cmd22Arg),
    Cmd22Busy => ("cmd22_busy", "card", Cmd22Busy),
    Cmd22Missing => ("cmd22_missing", "host", Cmd22Missing),
    Cmd22AfterCmd23 => ("cmd22_before_cmd23", "host", Cmd22Order),
    NoAddrErrAfter22 => ("no_addr_err_after22", "card", AddrErrAfter22),
    Acmd22Short => ("acmd22_short", "card", Acmd22Block),
    Acmd23Error => ("acmd23_error", "card", Acmd23Sduc),
    Cmd12TranIgnored => ("cmd12_tran_ignored", "card", Cmd12Tran),
    CsdV2ForSduc => ("csd_v2_for_sduc", "card", CsdV3),
    NoOutOfRange => ("no_out_of_range", "card", OutOfRange),
    ExtRsvdBit => ("ext_rsvd_bit", "host", ExtRsvd),
    ExtIoFnoBit => ("ext_io_fno_bit", "host", ExtIoFno),
    ExtCrossPage => ("ext_cross_page", "host", ExtPage),
    ExtMaskLen => ("ext_mask_len", "host", ExtMask),
    ExtReadSlow => ("ext_read_slow", "card", ExtReadTime),
    ExtBusyLong => ("ext_busy_long", "card", ExtWriteBusy),
    Q44Respond => ("q44_respond", "card", Q44Invalid),
    Q45Respond => ("q45_respond", "card", Q45NotImmediate),
    Q46Respond => ("q46_respond", "card", Q4647Invalid),
    QDisabledRespond => ("q_disabled_respond", "card", QDisabled),
    QEnabledRespond => ("q_enabled_respond", "card", QEnabledIllegal),
    QStateWrong => ("q_state_wrong", "card", QState),
    QNeverReady => ("q_never_ready", "card", QReady),
    QReadSlow => ("q_read_slow", "card", QReadStart),
    QWriteBusyLong => ("q_write_busy_long", "card", QWriteBusy),
    QAbortNoError => ("q_abort_noerror", "card", QAbortOp),
    CqWithoutCache => ("cq_without_cache", "host", QNeedsCache),
    Cmd20Rsvd => ("cmd20_rsvd", "host", Cmd20Fields),
    Cmd20BusyLong => ("cmd20_busy_long", "card", Cmd20Busy),
    SdStatusWidth => ("sdstatus_width", "card", SdStatus),
    Cmd8Rsvd => ("cmd8_rsvd", "host", Cmd8Rsvd),
    Cmd8NoEcho => ("cmd8_no_echo", "card", Cmd8Echo),
    FlushSlow => ("flush_slow", "card", FlushTime),
    CacheReadback => ("cache_readback", "card", CfgReadback),
}
