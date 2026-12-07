// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! One-step faults of the Physical Layer scenario: a fault is injected once (the first time its trigger occurs) by the host program
//! (`host`) or by the card model (`card`) and must be reported by exactly one rule ([`PFault::rule`]). The negative unit tests
//! (`tests/phys_rules.rs`) and the Carcilator fault runs (`+SDX_FAULT=<name>`, `tools/sdx/phys_negs.txt`) are built on this table.

use crate::rules::Rule;

macro_rules! faults {
    ($En:ident; $($v:ident => ($name:literal, $side:literal, $rule:ident)),* $(,)?) => {
        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        pub enum $En { None, $($v),* }
        impl $En {
            pub const ALL: &'static [$En] = &[$($En::$v),*];
            pub fn name(self) -> &'static str { match self { $En::None => "none", $($En::$v => $name),* } }
            /// `host` or `card`: which model injects it.
            pub fn side(self) -> &'static str { match self { $En::None => "", $($En::$v => $side),* } }
            pub fn rule(self) -> Option<Rule> { match self { $En::None => None, $($En::$v => Some(Rule::$rule)),* } }
            pub fn parse(s: &str) -> Option<$En> { match s { "none" => Some($En::None), $($name => Some($En::$v),)* _ => None } }
        }
    };
}

faults! { PFault;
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

faults! { SFault;
    CccrRevReserved => ("cccr_rev_reserved", "card", CccrVersions),
    CccrRfuSet => ("cccr_rfu_set", "card", RfuReadZero),
    ResetNonzero => ("reset_nonzero", "card", ResetZero),
    IorNever => ("ior_never", "card", IorTimeout),
    IrqDisabled => ("irq_disabled", "card", IntEnable),
    IrqReleasedEarly => ("irq_released_early", "card", IntHeld),
    IrqClearSlow => ("irq_clear_slow", "card", IntClear),
    AccessSlow => ("access_slow", "card", AccessTime),
    AccessBusyLong => ("access_busy_long", "card", AccessTime),
    R5Rfu => ("r5_rfu", "card", R5Flags),
    R5RawWrong => ("r5_raw_wrong", "card", R5Raw),
    FnErrorMissing => ("fn_error_missing", "card", FnError),
    R4Stuff => ("r4_stuff", "card", R4Fields),
    Cmd5Stuff => ("cmd5_stuff", "host", Cmd5Fields),
    Cmd52Stuff => ("cmd52_stuff", "host", Cmd52Fields),
    Cmd53BlockNoSize => ("cmd53_block_nosize", "host", Cmd53Block),
    CisBadChain => ("cis_bad_chain", "card", CisChain),
    CisNoFuncid => ("cis_no_funcid", "card", CisTuples),
    SuspendIgnored => ("suspend_ignored", "card", SuspendHalt),
    Fn0Suspended => ("fn0_suspended", "card", Fn0Suspend),
    AbortIgnored => ("abort_ignored", "card", AbortHalt),
}

faults! { IFault;
    NoIdle => ("spi_no_idle", "card", SpiEntry),
    R1Rfu => ("spi_r1_rfu", "card", SpiR1Format),
    NcrLong => ("spi_ncr_long", "card", SpiNcr),
    R4Stuff => ("spi_r4_stuff", "card", SpiR4),
    R5Data => ("spi_r5_data", "card", SpiR5),
    NoIllegal => ("spi_no_illegal", "card", SpiIllegal),
    NoFnError => ("spi_no_fn_error", "card", SpiFnError),
    NoToken => ("spi_no_token", "card", SpiData),
    BadRespToken => ("spi_bad_resp_token", "card", SpiData),
    IrqNoCs => ("spi_irq_no_cs", "card", SpiIrq),
    CrcIgnored => ("spi_crc_ignored", "card", SpiCrc),
}

faults! { UFault;
    HdrTypReserved => ("hdr_typ_reserved", "host", HeaderFields),
    Broadcast => ("broadcast_dcmd", "host", Broadcast),
    MsgCtgReserved => ("msg_ctg_reserved", "card", MsgFormat),
    MsgNotDup => ("msg_not_dup", "card", MsgDup),
    CcmdLenMismatch => ("ccmd_len_mismatch", "host", CcmdLen),
    ResEchoWrong => ("res_echo_wrong", "card", ResFormat),
    NackEcodeReserved => ("nack_ecode_reserved", "card", NackEcode),
    BadCrc => ("bad_crc", "host", FrameCrc),
    FramingInside => ("framing_inside", "host", Framing),
    EnumWrongSid => ("enum_wrong_sid", "card", EnumNodeId),
    DormantTraffic => ("dormant_traffic", "card", DormantQuiet),
    EidlShort => ("eidl_short", "host", EidlLength),
    DataBeforeFcrdy => ("data_before_fcrdy", "host", DataFlow),
    PlenWrong => ("plen_wrong", "host", CmdPlen),
    P2pEnumerate => ("p2p_enumerate", "host", CmdCategory),
    RoWriteApplied => ("ro_write_applied", "card", RoRegWrite),
    RoWriteNack => ("ro_write_nack", "card", RoRegWrite),
    InitInActive => ("init_in_active", "card", InitState),
}

faults! { HFault;
    CmdWhileInhibit => ("cmd_while_inhibit", "host", CmdInhibit),
    AdmaIgnoresValid => ("adma_ignores_valid", "card", AdmaValid),
    AdmaTotalMismatch => ("adma_total_mismatch", "host", AdmaLen),
    AdmaMisaligned => ("adma_misaligned", "host", AdmaAlign),
    IntClearsOnZero => ("int_clears_on_zero", "card", HcIntClear),
    ResetStuck => ("reset_stuck", "card", ResetSelf),
    ClockEarly => ("clock_early", "host", ClockStable),
    InhibitStuck => ("inhibit_stuck", "card", InhibitClear),
    PioWriteEarly => ("pio_write_early", "host", BufWrEnable),
    BwrAfterLast => ("bwr_after_last", "card", BufWrReady),
    BufWrStays => ("bufwr_stays", "card", BufWrFull),
    Auto23Sdma => ("auto23_sdma", "host", Auto23Use),
    AutoCmd11b => ("auto_cmd_11b", "host", AutoCmdRsvd),
    Auto23ArgBit => ("auto23_arg_bit", "card", Auto23Arg),
    Auto23InhibitEarly => ("auto23_inhibit_early", "card", Auto23Inhibit),
    Auto23RespLost => ("auto23_resp_lost", "card", AutoRespReg),
    Auto23ErrIssues => ("auto23_err_issues", "card", Auto23Issue),
    Auto23ErrUnflagged => ("auto23_err_unflagged", "card", Auto23Err),
    A64NoCap => ("a64_no_cap", "host", A64Cap),
    DmaSel01 => ("dmasel_01", "host", DmaSel01),
    V410OnV400 => ("v410_on_v400", "host", Ver410Feat),
    A3Unselected => ("a3_unselected", "host", A3Select),
    A3Infinite => ("a3_infinite", "host", A3Infinite),
    A3Count16 => ("a3_count16", "host", A3Count),
    A3Bsize0 => ("a3_bsize0", "host", A3NoData),
    A3Auto12 => ("a3_auto12", "host", A3AutoSel),
    A3RespCheckOff => ("a3_resp_check_off", "host", A3RespChk),
    A3NoDataLast => ("a3_nodata_last_v410", "host", A3Last),
    V4SdmaOldReg => ("v4_sdma_old_reg", "card", V4Sdma),
    V4BlkCntSel => ("v4_blkcnt_sel", "card", V4BlkCnt),
    V4Desc96 => ("v4_desc96", "card", V4Desc128),
    V4Len16Only => ("v4_len16only", "card", V4Len26),
    AutoSelectInverted => ("auto_select_inverted", "card", AutoSelect),
    V4Auto12Count16 => ("v4_auto12_count16", "card", V4Auto12),
    A3TriggerEarly => ("a3_trigger_early", "card", A3Trigger),
    A3CmdStaleArg => ("a3_cmd_stale_arg", "card", A3CmdWrite),
    A3Adma2AddrOff => ("a3_adma2_addr_off", "card", A3Adma2Addr),
    A3IgnoresValid => ("a3_ignores_valid", "card", A3Valid),
    A3XferEach => ("a3_xfer_each", "card", A3Complete),
    A3CdendContinues => ("a3_cdend_continues", "card", A3Cdend),
    RespIntNotDisabled => ("resp_int_not_disabled", "card", RespIntDis),
    RespErrMissed => ("resp_err_missed", "card", RespErr),
    InhibitReleasedEarly => ("inhibit_released_early", "card", InhibitHold),
    SubCmdStatusStuck => ("subcmd_status_stuck", "card", SubCmd),
}

impl HFault {
    /// The Host Controller Version a fault of Version 4 mode / ADMA3 is run on (`None`: a Version 3.00 fault of the earlier program). The faults that need an older
    /// controller: a 4.10 field on a 4.00 controller, and the no-data last Command Descriptor on a 4.10 controller (allowed from 4.20).
    pub fn v4_version(self) -> Option<&'static str> {
        use HFault::*;
        match self {
            V410OnV400 => Some("4.00"),
            A3NoDataLast => Some("4.10"),
            A64NoCap | DmaSel01 | A3Unselected | A3Infinite | A3Count16 | A3Bsize0 | A3Auto12 | A3RespCheckOff | V4SdmaOldReg | V4BlkCntSel | V4Desc96 | V4Len16Only
            | AutoSelectInverted | V4Auto12Count16 | A3TriggerEarly | A3CmdStaleArg | A3Adma2AddrOff | A3IgnoresValid | A3XferEach | A3CdendContinues | RespIntNotDisabled
            | RespErrMissed | InhibitReleasedEarly | SubCmdStatusStuck => Some("4.20"),
            _ => Option::None,
        }
    }

    /// Does the controller of the fault run report 64-bit System Address Support for V4 (`false` only for the fault that sets 64-bit Addressing without it)?
    pub fn cap_a64(self) -> bool {
        self != HFault::A64NoCap
    }
}
