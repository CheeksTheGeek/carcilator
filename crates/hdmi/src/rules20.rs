// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The HDMI 2.0 rules of the scrambling / TMDS bit clock ratio / SCDC / Read Request / YCbCr 4:2:0 slice. Section numbers are those of the HDMI Specification Version 2.1
//! (which contains the 2.0 text; the same sections exist in the 2.0 document under the same numbers). IDs: `HDMI2-R*` scrambling and clock ratio, `HDMI2-S*` SCDC registers and
//! use, `HDMI2-Q*` Read Request, `HDMI2-Y*` YCbCr 4:2:0 (and `HDMI2-E*` in `hf_vsdb.rs`). Limits are read through `mutation::lim("V20.<key>", v)`.

use periph::rule_enum;

rule_enum! {
    /// Scrambling, scrambler status and TMDS bit clock ratio (6.1.2, 6.1.3).
    pub enum ScrRule {
        ScramblingRequired => ("HDMI2-R1", "6.1.2 (introduction), 6.1.3.1", "when the TMDS character rate is more than 340 Mcsc (bit rate above 3.4 Gbps) Scrambling_Enable is set"),
        RatioWrong => ("HDMI2-R2", "6.1.3.2", "TMDS_Bit_Clock_Ratio is 1 (1/40) when the TMDS character rate is more than 340 Mcsc and 0 (1/10) at or below it (exactly 340 Mcsc: defined here as 0)"),
        ScrambledWhileOff => ("HDMI2-R3", "6.1.3.1", "scrambled control codes (Table 6-17) are not sent before Scrambling_Enable was written 1"),
        ScrambleStartLate => ("HDMI2-R4", "6.1.3.1", "scrambled video follows the write of Scrambling_Enable within 100 ms"),
        SscpLength => ("HDMI2-R5", "6.1.2.4", "an unscrambled control sequence (SSCP) is exactly eight characters"),
        SscpChannels => ("HDMI2-R6", "6.1.2.4", "the unscrambled control characters of an SSCP are sent on all three data channels simultaneously"),
        SscpPerField => ("HDMI2-R7", "6.1.2.4", "at least one SSCP per video field while scrambling"),
        ControlLane => ("HDMI2-R8", "6.1.2.5, Table 6-16", "a scrambled control code carries the number of the channel it is sent on"),
        IToggle => ("HDMI2-R9", "6.1.2.5, Table 6-15", "the IToggle bit of every scrambled control code follows the ScrmblrCnt algorithm"),
        VideoBalance => ("HDMI2-R10", "6.1.2.3 (Cnt zero in control periods, Figure 5-7 in video)", "scrambled video characters are those of the Figure 5-7 encoder with Cnt zero at the leading guard band"),
        ScramblerDesync => ("HDMI2-R11", "6.1.2.2, 6.1.2.3, Tables 6-13, 6-14", "guard bands and control codes decode with the receiver's LFSR state: scrambler and descrambler are in step after an SSCP"),
        RatioResumeEarly => ("HDMI2-R12", "6.1.3.2 step 3", "after a change of TMDS_Bit_Clock_Ratio the clock and data resume no earlier than 1 ms after the write"),
        RatioResumeLate => ("HDMI2-R13", "6.1.3.2 step 3", "after a change of TMDS_Bit_Clock_Ratio the clock and data resume no later than 100 ms after the write"),
        StatusEarly => ("HDMI2-R14", "6.1.3.1, 10.4.1.5", "TMDS_Scrambler_Status is not set before scrambled control codes were received"),
        StatusMissing => ("HDMI2-R15", "6.1.3.1", "TMDS_Scrambler_Status is set once scrambled control codes and two SSCPs were received"),
        StatusStale => ("HDMI2-R16", "6.1.3.1", "TMDS_Scrambler_Status is cleared when no scrambled control codes and no SSCP arrived for two field periods"),
        StatusWhileOff => ("HDMI2-R17", "6.1.3.1, 10.4.1.5", "TMDS_Scrambler_Status is 0 whenever Scrambling_Enable is 0"),
    }
}

rule_enum! {
    /// SCDC registers and their use (10.4.1 .. 10.4.3).
    pub enum ScdcRule {
        AccessWithoutScdc => ("HDMI2-S1", "10.4, 10.4.3", "a Source accesses the SCDC only when the sink's HF-VSDB has SCDC_Present set; a sink without SCDC does not acknowledge 0xA8 / 0xA9"),
        SinkVersion => ("HDMI2-S2", "10.4.1.2, Table 10-16", "Sink_Version (offset 0x01) reads 1"),
        SourceVersionValue => ("HDMI2-S3", "10.4.1.2", "a Source that writes Source_Version (offset 0x02) writes 1"),
        ReservedRead => ("HDMI2-S4", "10.4.1.1, Table 10-15", "every reserved offset reads 0x00"),
        VersionReset => ("HDMI2-S5", "10.4.1.2", "Source_Version reads 0 after Hot Plug Detect was low for 100 ms or more"),
        FlagClear => ("HDMI2-S6", "10.4.1.3", "writing 1 to a bit of the Update Flags clears it (unless the sink raised it again)"),
        PollingRate => ("HDMI2-S7", "10.4.1.3.1", "without Read Request the Source reads the Update Flags at least once per 250 ms while video is active"),
        FlagsWriteBack => ("HDMI2-S8", "10.4.1.3", "a Source that read a set Update Flag clears it by writing back the value read before it reads the flags again"),
        ResetOnHpd => ("HDMI2-S9", "10.4.1.2 .. 10.4.1.9", "TMDS_Configuration, Update Flags and the other registers of 10.4.1.3 .. 10.4.1.9 read 0 after Hot Plug Detect was low for 100 ms or more"),
        ResetOn5v => ("HDMI2-S10", "10.4.1.3 .. 10.4.1.9, 10.4.4", "the same registers (and RR_Enable) read 0 after the +5 V power was lost"),
        CedChecksum => ("HDMI2-S11", "10.4.1.8", "the one-byte sum of registers 0x50..0x56 (0x50..0x58 in 4-lane FRL) is zero"),
        CedClearOnRead => ("HDMI2-S12", "10.4.1.8", "the Character Error Detection counters are cleared by a read"),
        CedUpdate => ("HDMI2-S13", "10.4.1.8", "CED_Update is set when a counter increments by more than 4 in one second or reaches its maximum"),
        StatusUpdate => ("HDMI2-S14", "10.4.1.3", "Status_Update is set when offset 0x40 changes"),
        RrEnableWithoutCapable => ("HDMI2-S15", "10.4.4, 10.4.1.6", "a Source sets RR_Enable only when the HF-VSDB has RR_Capable set"),
        TestOnlyBit => ("HDMI2-S16", "10.4.1.6", "a Source that is not test equipment does not set FLT_no_retrain"),
    }
}

rule_enum! {
    /// The SCDC Read Request (10.4.4).
    pub enum RrRule {
        StartBusy => ("HDMI2-Q1", "10.4.4", "the sink pulls SDA low to request a read only when the bus has been free (SCL and SDA high) for the minimum bus free time tBUF = 4.7 us (Standard-mode)"),
        ReleaseLate => ("HDMI2-Q2", "10.4.4", "the sink releases SDA within tVD;ACK = 3.45 us after SCL goes low"),
        TimeoutLate => ("HDMI2-Q3", "10.4.4 case 4", "when SCL does not go low within 1 ms the sink releases SDA at 1 ms"),
        RetryEarly => ("HDMI2-Q4", "10.4.4", "after a Read Request that timed out the sink retries for the same flag no sooner than 10 ms later"),
        RequestDisabled => ("HDMI2-Q5", "10.4.4, 10.4.5", "the sink issues a Read Request only while RR_Enable is set and +5 V is present"),
        TestRequestEarly => ("HDMI2-Q6", "10.4.4, 10.4.1.9", "a test Read Request comes no earlier than TestReadRequestDelay - 0.5 ms after the write that set TestReadRequest completed"),
        TestRequestLate => ("HDMI2-Q7", "10.4.4, 10.4.1.9", "a test Read Request comes before TestReadRequestDelay + MAX(1.0, 20 % of TestReadRequestDelay) ms have elapsed"),
        NoRequest => ("HDMI2-Q8", "10.4.4, 10.4.1.3", "with RR_Enable set, a 0 to 1 transition of an update flag is followed by a Read Request (within 20 ms: defined here)"),
    }
}

rule_enum! {
    /// YCbCr 4:2:0 pixel encoding (7.1).
    pub enum YccRule {
        PixelClock => ("HDMI2-Y1", "7.1", "YCbCr 4:2:0 is sent only for video formats with a pixel clock of 590 MHz or more"),
        NoRepetition => ("HDMI2-Y2", "7.1", "with YCbCr 4:2:0 the AVI Pixel Repeat field is 0"),
        Signalling => ("HDMI2-Y3", "7.1.2", "YCbCr 4:2:0 is signalled in the AVI InfoFrame with Y2 Y1 Y0 = 0 1 1 (and only then)"),
        DeepColor => ("HDMI2-Y4", "7.1.1", "Deep Color 4:2:0 is sent only when the HF-VSDB sets the matching DC_xxbit_420 bit"),
        DepthAccurate => ("HDMI2-Y5", "7.1.1", "with Deep Color 4:2:0 the CD field of the General Control packet is the colour depth in use"),
        Progressive => ("HDMI2-Y6", "7.1", "4:2:0 is not used for interlaced video formats"),
    }
}
