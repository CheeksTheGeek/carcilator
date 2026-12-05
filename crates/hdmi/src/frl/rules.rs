// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Named, cited rules of the HDMI 2.1 FRL checker. Section numbers are those of the HDMI Specification Version 2.1; "defined here" marks a limit or a reading that is this
//! library's choice (`docs/ref/hdmi/README-frl.md`). `docs/ref/hdmi/rules2.md` is generated from this enum (`tests/catalogue2.rs`).
//!
//! `F` framing, packets and coding (judged on the data after Reed-Solomon correction), `R` Reed-Solomon, `L` lane lock and character error detection reported by the sink,
//! `T` link training.

use periph::rule_enum;

rule_enum! {
    /// An FRL link rule.
    pub enum Rule {
        MarkerLanes => ("HDMI21-F1", "6.5.3, 6.5.5.1, 6.5.5.2", "an SSB or SR character is transmitted simultaneously on every active lane: in the marker period either all lanes carry the same marker character or none does"),
        MarkerSpacing => ("HDMI21-F2", "6.5.5.1, 6.5.5.2, 6.5.9", "SSB / SR characters are sent only immediately before Character Block 0 of each Super Block, 680 (3 lanes) or 510 (4 lanes) character periods apart: no marker in the middle of a Super Block and none missing at the end"),
        MarkerSchedule => ("HDMI21-F3", "6.5.8, Figure 6-59", "the SSB character is sent in conjunction with 32 sequential Super Blocks followed by the SR character in conjunction with one Super Block, repeating"),
        MapType => ("HDMI21-F4", "6.5.1, Table 6-35", "the Map Type of every FRL packet is one of the defined types Gap (1), Active Video (2) or Video Blanking (3); the other values are reserved"),
        GapLength => ("HDMI21-F5", "6.5.1.1, Table 6-35", "a Gap Character has a Map Length of one (it is always a single FRL Character)"),
        PacketLength => ("HDMI21-F6", "6.5.1.2, 6.5.1.5, 6.5.3", "an Active Video or Video Blanking packet has a Map Length of 2 to 1023; a Map Length of 1 is only for the Gap Character"),
        SuperBlockSum => ("HDMI21-F7", "6.5.1, 6.5.3", "FRL packets do not span Super Blocks: the Map Lengths of one Super Block add up to its 2008 payload characters and the first payload character is a Map Character"),
        GuardBand => ("HDMI21-F8", "6.5.1.2, Table 6-36, Figure 6-27", "the Active Video packets of a video line begin with the 6 Video Guard Band bytes 0xAB 0x55 0xAB 0xAB 0x55 0xAB"),
        BlankingEarly => ("HDMI21-F9", "6.5.1.2", "no Video Blanking packet is sent until all the Active Video data of the current line (HCactivebytes plus the guard band) has been transmitted"),
        ZeroPadding => ("HDMI21-F10", "6.5.1.4, Figures 6-31 .. 6-36", "the last Active Video packet of a line carries exactly the zero padding of the case that HCactivebytes selects (whole Tri-Bytes, then a whole FRL Character) and the padding bytes are zero"),
        BlankingChar => ("HDMI21-F11", "6.5.1.5, Table 6-37", "the bits of a Video Blanking character that Table 6-37 fixes (reserved bits of the control period, the island guard band pattern, bits 4, 9, 14, 15 of island data) have their specified values"),
        RepeatCount => ("HDMI21-F12", "6.5.1.5, Figure 6-38", "control period Repeat Count compression is maximal: a run of K identical control characters is FLOOR(K/8) characters with RC = 7 followed by one with RC = MOD(K,8) - 1"),
        RsUncorrectable => ("HDMI21-R1", "6.5.4", "every Reed-Solomon block has at most t = 2 symbol errors (RS(255,251) corrects up to two); a block that cannot be corrected means the stream is not an FRL stream with valid parity or the link is beyond the FEC"),
        RsccCount => ("HDMI21-R2", "6.5.4.3, 10.4.1.8", "the Reed-Solomon Corrections Counter (SCDC 0x59 / 0x5A) counts every corrected symbol (saturating at 0x7FFF) and is cleared by the Source's read"),
        RsccValid => ("HDMI21-R3", "6.5.4.3", "RS_C_Valid (SCDC 0x5A bit 7) is set as soon as the sink extracts Character Blocks and not before"),
        LockEarly => ("HDMI21-N1", "6.5.9", "a lane's locked bit (SCDC 0x40) is set only after the repeating pattern of an SSB / SR character and a Super Block of character periods has been seen 3 times"),
        LockLate => ("HDMI21-N2", "6.5.9, latency defined here", "a lane's locked bit is set within one Super Block period after the lane has locked (the text gives no latency: defined here)"),
        LockStuck => ("HDMI21-N3", "6.5.9, latency defined here", "a lane's locked bit is cleared (within one Super Block period, defined here) once its SR / SSB character was not detected on the required period for 2 or more sequential Super Block periods"),
        CedCount => ("HDMI21-N4", "6.6.1, 6.6.2, 10.4.1.8", "each lane's Character Error Counter (SCDC 0x50 .. 0x55, 0x57, 0x58) counts the characters whose running disparity had to be clamped (one per character), saturates at 0x7FFF, is cleared by the read and its Valid flag is set as soon as checking starts"),
        ReadyFirst => ("HDMI21-T1", "6.4.2.3 LTS:2, Table 10-23", "the Source writes FRL_Rate > 0 only after FLT_ready has been read as 1"),
        RateValue => ("HDMI21-T2", "10.4.1.6, Table 10-21", "FRL_Rate is written with a defined value (0 .. 6) and FFE_Levels is at most 3 (the other values are reserved)"),
        FltTimer => ("HDMI21-T3", "6.4.2.1 Table 6-31, 6.4.2.3 LTS:3", "the Source leaves LTS:3 within tFLT = 200 ms of writing FRL_Rate (to LTS:P, to a new rate, or to legacy), unless FLT_no_timeout is set"),
        FltPoll => ("HDMI21-T4", "6.4.2.3 LTS:3 step 2, LTS:P step 2 (should)", "the Source reads the update flags at most 2 ms apart while it waits for FLT_update (LTS:3) or FRL_start (LTS:P)"),
        FltClear => ("HDMI21-T5", "6.4.2.3 LTS:3 (should)", "the Source clears FLT_update within 10 ms of the read that returned it as 1"),
        SinkResponse => ("HDMI21-T6", "6.4.2.3 LTS:3 Sink", "the Sink programs Ln(x)_LTP_req and sets FLT_update within 10 ms of the Stop condition of the DDC transaction that configures FRL_Rate"),
        SinkStart => ("HDMI21-T7", "6.4.2.3 LTS:P Sink", "the Sink sets FRL_start or FLT_update within tFLT = 200 ms of entering LTS:P"),
        RateFallback => ("HDMI21-T8", "6.4.2.3 LTS:3 / LTS:4", "after all active Ln(x)_LTP_req were read as 0xF the Source leaves the rate: it writes a lower FRL_Rate, or 0 for legacy TMDS"),
        FfeStep => ("HDMI21-T9", "6.4.2.4.2, Figure 6-16", "a TxFFE update request (0xE) steps the TxFFE of that lane up by exactly one level, never above FFE_Levels, and the TxFFE changes only on such a request"),
        LtpIgnored => ("HDMI21-T10", "6.4.2.2 Table 6-32 (LTP3)", "when FLT_no_timeout is clear the Source ignores a request for LTP3 and keeps sending the previous pattern"),
        LtpRequest => ("HDMI21-T11", "6.4.2.3 LTS:3", "when FLT_update is cleared each lane transmits the Link Training Pattern the Sink requested (1 .. 8); other request codes leave the pattern unchanged"),
        LtpContent => ("HDMI21-T12", "6.4.2.2 Tables 6-32, 6-33", "a Link Training Pattern is sent as specified: LTP1 .. LTP4 raw (not 16b18b coded), LTP5 .. LTP8 as 4 SR characters and 4092 characters of the lane's LFSR outputs, unscrambled, repeating, starting at Sequence 1"),
        FrlStartOrder => ("HDMI21-T13", "6.4.2.3 LTS:P", "after LTS:P is entered the Source sends only Gap Characters until it has read FRL_start = 1; active video, audio and control packets follow only then"),
    }
}
