// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! One-step protocol faults of the host driver and the card model. A fault is injected once (or, for the clock and timing ones, for the
//! rest of the run) and must be caught by exactly one checker rule: `Fault::rule` is that rule, the negative tests of `tests/sd_rules.rs`
//! and the end-to-end runs (`+SD_FAULT=<name>`) are built on it.

use super::rule::Rule;

macro_rules! faults {
    ($($v:ident => ($name:literal, $side:literal, $rule:ident)),* $(,)?) => {
        /// An injectable fault.
        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        pub enum Fault { None, $($v),* }
        impl Fault {
            pub const ALL: &'static [Fault] = &[$(Fault::$v),*];
            /// Name used by `+SD_FAULT=`.
            pub fn name(self) -> &'static str { match self { Fault::None => "none", $(Fault::$v => $name),* } }
            /// `host` or `card`: which model injects it.
            pub fn side(self) -> &'static str { match self { Fault::None => "", $(Fault::$v => $side),* } }
            /// The rule that must report it.
            pub fn rule(self) -> Option<Rule> { match self { Fault::None => None, $(Fault::$v => Some(Rule::$rule)),* } }
            pub fn parse(s: &str) -> Option<Fault> { match s { "none" => Some(Fault::None), $($name => Some(Fault::$v),)* _ => None } }
        }
    };
}

faults! {
    // ---- SD bus host
    CmdTxBit0 => ("cmd_txbit", "host", CmdTxBit),
    CmdEndBit0 => ("cmd_endbit", "host", CmdEndBit),
    CmdBadCrc => ("cmd_crc", "host", CmdCrc7),
    NccShort => ("ncc", "host", Ncc),
    NrcShort => ("nrc", "host", Nrc),
    NoPowerUpClocks => ("powerup", "host", PowerUpClocks),
    SetupShort => ("tisu", "host", Tisu),
    HoldShort => ("tih", "host", Tih),
    ClkLowShort => ("twl", "host", Twl),
    ClkHighShort => ("twh", "host", Twh),
    FastIdentClk => ("fod", "host", FreqOd),
    FastClk => ("fpp", "host", FreqPp),
    ClockStop => ("clk8", "host", Clk8),
    HostDatStartSkew => ("h_datstart", "host", DatStart),
    HostDatEndBit0 => ("h_datend", "host", DatEnd),
    HostDatBadCrc => ("h_datcrc", "host", DatCrc16),
    NwrShort => ("nwr", "host", Nwr),
    WriteWhileBusy => ("wrbusy", "host", WriteWhileBusy),
    HostDatIdle => ("h_datidle", "host", HostDatIdle),
    HostDat1Drive => ("h_dat1", "host", DatLanes),
    // ---- SD bus card
    RespTxBit1 => ("r_txbit", "card", RespTxBit),
    RespEndBit0 => ("r_endbit", "card", RespEndBit),
    RespBadCrc => ("r_crc", "card", RespCrc7),
    RespWrongIndex => ("r_index", "card", RespIndex),
    R3BadFixed => ("r3_fixed", "card", R3Fixed),
    NcrLong => ("ncr_long", "card", Ncr),
    IdentNcr => ("nid", "card", Ncr),
    RespToCmd0 => ("r_cmd0", "card", RespToNoRespCmd),
    DropResp => ("r_drop", "card", MissingResponse),
    AcceptIllegal => ("r_illegal", "card", RespToIllegal),
    RespOnBadCrc => ("r_badcrc", "card", RespToBadCrc),
    WrongStateField => ("s_state", "card", StateField),
    AppBitClear => ("s_appbit", "card", AppCmdBit),
    CrcErrBitMissing => ("s_crcbit", "card", CrcErrorBit),
    IllegalBitMissing => ("s_illbit", "card", IllegalBit),
    RcaZero => ("s_rca0", "card", RcaNonZero),
    OcrDrift => ("s_ocr", "card", OcrConstant),
    CardDatStartSkew => ("c_datstart", "card", DatStart),
    CardDatEndBit0 => ("c_datend", "card", DatEnd),
    CardDatBadCrc => ("c_datcrc", "card", DatCrc16),
    NacShort => ("nac", "card", Nac),
    ReadNoData => ("rd_nodata", "card", ReadTimeout),
    CrcStatusLate => ("crcst_pos", "card", CrcStatusPos),
    CrcStatusWrong => ("crcst_val", "card", CrcStatusValue),
    BusyForever => ("busy_forever", "card", BusyTimeout),
    IgnoreStop => ("stop_ignored", "card", StopRead),
    SlowOut => ("todly", "card", Todly),
    CmdGlitch => ("contention", "card", Contention),
    CardDat1Drive => ("c_dat1", "card", DatLanes),
    // ---- SPI host
    SpiCmdStart0 => ("p_cmdstart", "host", SpiCmdStart),
    SpiCmdEnd0 => ("p_cmdend", "host", SpiCmdEnd),
    SpiCmdBadCrc => ("p_cmdcrc", "host", SpiCmdCrc),
    SpiIdleCmd => ("p_idlecmd", "host", SpiIdleCommands),
    SpiCmdWhileRead => ("p_cmdread", "host", SpiCmdWhileRead),
    SpiCmdWhileBusy => ("p_cmdbusy", "host", SpiCmdWhileBusy),
    SpiNwrShort => ("p_nwr", "host", SpiNwr),
    SpiWrongToken => ("p_token", "host", SpiWriteToken),
    SpiCsMisaligned => ("p_csalign", "host", SpiCsAligned),
    // ---- SPI card
    SpiNoEntry => ("p_noentry", "card", SpiEntry),
    SpiExecBadCrc => ("p_execbadcrc", "card", SpiRejectsBadCrc),
    SpiR1Msb1 => ("p_r1msb", "card", SpiR1Msb),
    SpiNcrLong => ("p_ncr", "card", SpiNcr),
    SpiIdleBitWrong => ("p_idlebit", "card", SpiIdleBit),
    SpiNoIllegalFlag => ("p_noillegal", "card", SpiIllegalFlag),
    SpiOcrReadyWrong => ("p_ocrready", "card", SpiOcrReady),
    SpiBadToken => ("p_badtoken", "card", SpiToken),
    SpiReadBadCrc => ("p_readcrc", "card", SpiReadCrc),
    SpiReadNoToken => ("p_readnotok", "card", SpiReadTimeout),
    SpiRespBadFormat => ("p_respfmt", "card", SpiDataResp),
    SpiRespWrongValue => ("p_respval", "card", SpiDataRespValue),
    SpiBusyForever => ("p_busy_forever", "card", SpiBusyTimeout),
    SpiNbrLate => ("p_nbr", "card", SpiNbr),
}

impl Fault {
    /// Is it an SPI-mode fault?
    pub fn is_spi(self) -> bool {
        self.rule().is_some_and(Rule::is_spi)
    }
    /// A fault of the clock or of the line timing: it stays in force for the rest of the run instead of firing once.
    pub fn persistent(self) -> bool {
        matches!(
            self,
            Fault::SetupShort
                | Fault::HoldShort
                | Fault::ClkLowShort
                | Fault::ClkHighShort
                | Fault::FastIdentClk
                | Fault::FastClk
                | Fault::SlowOut
                | Fault::NacShort
                | Fault::NcrLong
                | Fault::IdentNcr
        )
    }
}
