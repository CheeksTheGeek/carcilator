<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. -->
# HDMI 2.0 / 2.1 rule catalogue

Generated from the rule enums by `tests/catalogue2.rs` (`HDMI_WRITE_CATALOGUE=1`); the test fails if this file and the enums disagree.
`ID` is stable; `Since` is the specification revision that introduced the rule (`HDMI2-*`: 2.0, `HDMI21-*`: 2.1); `Source` is a section of the HDMI Specification Version 2.1 (which contains the 2.0 text; the 2.0 document is cited as `H20`) or `defined here`; `History` is how the rule's text or limit differs between revisions (`all`: identical).

## TMDS scrambling and clock ratio

Link checker `hdmi::link20::Link20` (rules of `hdmi::rules20::ScrRule`): scrambling (6.1.2), scrambler status and the TMDS bit clock ratio (6.1.3).

| ID | Name | Since | Source | Rule | History |
|----|------|-------|--------|------|---------|
| HDMI2-R1 | ScramblingRequired | 2.0 | 6.1.2 (introduction), 6.1.3.1 | when the TMDS character rate is more than 340 Mcsc (bit rate above 3.4 Gbps) Scrambling_Enable is set | all |
| HDMI2-R2 | RatioWrong | 2.0 | 6.1.3.2 | TMDS_Bit_Clock_Ratio is 1 (1/40) when the TMDS character rate is more than 340 Mcsc and 0 (1/10) at or below it (exactly 340 Mcsc: defined here as 0) | all |
| HDMI2-R3 | ScrambledWhileOff | 2.0 | 6.1.3.1 | scrambled control codes (Table 6-17) are not sent before Scrambling_Enable was written 1 | all |
| HDMI2-R4 | ScrambleStartLate | 2.0 | 6.1.3.1 | scrambled video follows the write of Scrambling_Enable within 100 ms | all |
| HDMI2-R5 | SscpLength | 2.0 | 6.1.2.4 | an unscrambled control sequence (SSCP) is exactly eight characters | all |
| HDMI2-R6 | SscpChannels | 2.0 | 6.1.2.4 | the unscrambled control characters of an SSCP are sent on all three data channels simultaneously | all |
| HDMI2-R7 | SscpPerField | 2.0 | 6.1.2.4 | at least one SSCP per video field while scrambling | all |
| HDMI2-R8 | ControlLane | 2.0 | 6.1.2.5, Table 6-16 | a scrambled control code carries the number of the channel it is sent on | all |
| HDMI2-R9 | IToggle | 2.0 | 6.1.2.5, Table 6-15 | the IToggle bit of every scrambled control code follows the ScrmblrCnt algorithm | all |
| HDMI2-R10 | VideoBalance | 2.0 | 6.1.2.3 (Cnt zero in control periods, Figure 5-7 in video) | scrambled video characters are those of the Figure 5-7 encoder with Cnt zero at the leading guard band | all |
| HDMI2-R11 | ScramblerDesync | 2.0 | 6.1.2.2, 6.1.2.3, Tables 6-13, 6-14 | guard bands and control codes decode with the receiver's LFSR state: scrambler and descrambler are in step after an SSCP | all |
| HDMI2-R12 | RatioResumeEarly | 2.0 | 6.1.3.2 step 3 | after a change of TMDS_Bit_Clock_Ratio the clock and data resume no earlier than 1 ms after the write | all |
| HDMI2-R13 | RatioResumeLate | 2.0 | 6.1.3.2 step 3 | after a change of TMDS_Bit_Clock_Ratio the clock and data resume no later than 100 ms after the write | all |
| HDMI2-R14 | StatusEarly | 2.0 | 6.1.3.1, 10.4.1.5 | TMDS_Scrambler_Status is not set before scrambled control codes were received | all |
| HDMI2-R15 | StatusMissing | 2.0 | 6.1.3.1 | TMDS_Scrambler_Status is set once scrambled control codes and two SSCPs were received | all |
| HDMI2-R16 | StatusStale | 2.0 | 6.1.3.1 | TMDS_Scrambler_Status is cleared when no scrambled control codes and no SSCP arrived for two field periods | all |
| HDMI2-R17 | StatusWhileOff | 2.0 | 6.1.3.1, 10.4.1.5 | TMDS_Scrambler_Status is 0 whenever Scrambling_Enable is 0 | all |

## SCDC

`hdmi::link20::Link20` (rules of `hdmi::rules20::ScdcRule`) on the register file `hdmi::scdc::Scdc` (10.4.1 .. 10.4.3).

| ID | Name | Since | Source | Rule | History |
|----|------|-------|--------|------|---------|
| HDMI2-S1 | AccessWithoutScdc | 2.0 | 10.4, 10.4.3 | a Source accesses the SCDC only when the sink's HF-VSDB has SCDC_Present set; a sink without SCDC does not acknowledge 0xA8 / 0xA9 | all |
| HDMI2-S2 | SinkVersion | 2.0 | 10.4.1.2, Table 10-16 | Sink_Version (offset 0x01) reads 1 | all |
| HDMI2-S3 | SourceVersionValue | 2.0 | 10.4.1.2 | a Source that writes Source_Version (offset 0x02) writes 1 | all |
| HDMI2-S4 | ReservedRead | 2.0 | 10.4.1.1, Table 10-15 | every reserved offset reads 0x00 | 2.0: offsets 0x01, 0x02, 0x10, 0x20, 0x21, 0x30, 0x40, 0x50 .. 0x56, 0xC0, 0xD0 .. 0xFF are defined; every other offset reads 0 (H20 Table 10-15); 2.1: also defined: 0x11, 0x31, 0x35, 0x41, 0x42 and 0x57 .. 0x5A (Table 10-15) |
| HDMI2-S5 | VersionReset | 2.0 | 10.4.1.2 | Source_Version reads 0 after Hot Plug Detect was low for 100 ms or more | all |
| HDMI2-S6 | FlagClear | 2.0 | 10.4.1.3 | writing 1 to a bit of the Update Flags clears it (unless the sink raised it again) | 2.0: the Update Flags are Status_Update, CED_Update and RR_Test (offset 0x10); a 1 written to a flag clears it (H20 10.4.1.3); 2.1: adds Source_Test_Update, FRL_start, FLT_update and RSED_Update; all flags clear on a written 1 (10.4.1.3) |
| HDMI2-S7 | PollingRate | 2.0 | 10.4.1.3.1 | without Read Request the Source reads the Update Flags at least once per 250 ms while video is active | 2.0: polling: at least once per 250 ms when video is active (H20 10.4.1.3.1); 2.1: or when the Source intends to start FRL |
| HDMI2-S8 | FlagsWriteBack | 2.0 | 10.4.1.3 | a Source that read a set Update Flag clears it by writing back the value read before it reads the flags again | all |
| HDMI2-S9 | ResetOnHpd | 2.0 | 10.4.1.2 .. 10.4.1.9 | TMDS_Configuration, Update Flags and the other registers of 10.4.1.3 .. 10.4.1.9 read 0 after Hot Plug Detect was low for 100 ms or more | all |
| HDMI2-S10 | ResetOn5v | 2.0 | 10.4.1.3 .. 10.4.1.9, 10.4.4 | the same registers (and RR_Enable) read 0 after the +5 V power was lost | all |
| HDMI2-S11 | CedChecksum | 2.0 | 10.4.1.8 | the one-byte sum of registers 0x50..0x56 (0x50..0x58 in 4-lane FRL) is zero | 2.0: the one-byte sum of the 7 CED registers 0x50..0x56 is zero (H20 10.4.1.8); 2.1: in 4-lane FRL mode the sum of the 9 registers 0x50..0x58 is zero (the Reed-Solomon counter registers follow) |
| HDMI2-S12 | CedClearOnRead | 2.0 | 10.4.1.8 | the Character Error Detection counters are cleared by a read | all |
| HDMI2-S13 | CedUpdate | 2.0 | 10.4.1.8 | CED_Update is set when a counter increments by more than 4 in one second or reaches its maximum | 2.0: CED_Update is set when any channel error counter increments by more than 4 in one second or reaches its maximum (H20 10.4.1.8); 2.1: lanes (FRL) as well as channels; the Reed-Solomon corrections counter raises RSED_Update on the same rule |
| HDMI2-S14 | StatusUpdate | 2.0 | 10.4.1.3 | Status_Update is set when offset 0x40 changes | all |
| HDMI2-S15 | RrEnableWithoutCapable | 2.0 | 10.4.4, 10.4.1.6 | a Source sets RR_Enable only when the HF-VSDB has RR_Capable set | all |
| HDMI2-S16 | TestOnlyBit | 2.0 | 10.4.1.6 | a Source that is not test equipment does not set FLT_no_retrain | all |

## SCDC Read Request

`hdmi::link20::Link20::bus` (rules of `hdmi::rules20::RrRule`), driver `hdmi::scdc::ReadRequest` (10.4.4).

| ID | Name | Since | Source | Rule | History |
|----|------|-------|--------|------|---------|
| HDMI2-Q1 | StartBusy | 2.0 | 10.4.4 | the sink pulls SDA low to request a read only when the bus has been free (SCL and SDA high) for the minimum bus free time tBUF = 4.7 us (Standard-mode) | all |
| HDMI2-Q2 | ReleaseLate | 2.0 | 10.4.4 | the sink releases SDA within tVD;ACK = 3.45 us after SCL goes low | all |
| HDMI2-Q3 | TimeoutLate | 2.0 | 10.4.4 case 4 | when SCL does not go low within 1 ms the sink releases SDA at 1 ms | all |
| HDMI2-Q4 | RetryEarly | 2.0 | 10.4.4 | after a Read Request that timed out the sink retries for the same flag no sooner than 10 ms later | all |
| HDMI2-Q5 | RequestDisabled | 2.0 | 10.4.4, 10.4.5 | the sink issues a Read Request only while RR_Enable is set and +5 V is present | all |
| HDMI2-Q6 | TestRequestEarly | 2.0 | 10.4.4, 10.4.1.9 | a test Read Request comes no earlier than TestReadRequestDelay - 0.5 ms after the write that set TestReadRequest completed | all |
| HDMI2-Q7 | TestRequestLate | 2.0 | 10.4.4, 10.4.1.9 | a test Read Request comes before TestReadRequestDelay + MAX(1.0, 20 % of TestReadRequestDelay) ms have elapsed | all |
| HDMI2-Q8 | NoRequest | 2.0 | 10.4.4, 10.4.1.3 | with RR_Enable set, a 0 to 1 transition of an update flag is followed by a Read Request (within 20 ms: defined here) | all |

## YCbCr 4:2:0

`hdmi::link20::Link20` (rules of `hdmi::rules20::YccRule`) (7.1).

| ID | Name | Since | Source | Rule | History |
|----|------|-------|--------|------|---------|
| HDMI2-Y1 | PixelClock | 2.0 | 7.1 | YCbCr 4:2:0 is sent only for video formats with a pixel clock of 590 MHz or more | all |
| HDMI2-Y2 | NoRepetition | 2.0 | 7.1 | with YCbCr 4:2:0 the AVI Pixel Repeat field is 0 | all |
| HDMI2-Y3 | Signalling | 2.0 | 7.1.2 | YCbCr 4:2:0 is signalled in the AVI InfoFrame with Y2 Y1 Y0 = 0 1 1 (and only then) | all |
| HDMI2-Y4 | DeepColor | 2.0 | 7.1.1 | Deep Color 4:2:0 is sent only when the HF-VSDB sets the matching DC_xxbit_420 bit | all |
| HDMI2-Y5 | DepthAccurate | 2.0 | 7.1.1 | with Deep Color 4:2:0 the CD field of the General Control packet is the colour depth in use | all |
| HDMI2-Y6 | Progressive | 2.0 | 7.1 | 4:2:0 is not used for interlaced video formats | all |

## HF-VSDB (E-EDID)

`hdmi::hf_vsdb::check` (rules of `hdmi::hf_vsdb::HfRule`) (10.3.2).

| ID | Name | Since | Source | Rule | History |
|----|------|-------|--------|------|---------|
| HDMI2-E1 | Framing | 2.0 | 10.3.2, Table 10-6 | an HF-VSDB has tag 3, a length of 7..=31 and the IEEE OUI C4-5D-D8 (bytes D8 5D C4) | all |
| HDMI2-E2 | Version | 2.0 | 10.3.2, Table 10-6 | the HF-VSDB Version byte is 1 | all |
| HDMI2-E3 | ScdcDependent | 2.0 | 10.3.2 (RR_Capable, LTE_340Mcsc_scramble) | RR_Capable and LTE_340Mcsc_scramble are 0 when SCDC_Present is 0 | all |
| HDMI2-E4 | RateConsistency | 2.0 | 10.3.2 (Max_TMDS_Character_Rate, Max_FRL_Rate), 6.1.1 | a non-zero Max_TMDS_Character_Rate needs SCDC_Present (scrambling control is SCDC, 6.1.3.1); Max_FRL_Rate 1 needs Max_TMDS_Character_Rate >= 60, 2 or more needs 120 | 2.0: a non-zero Max_TMDS_Character_Rate needs SCDC_Present (H20 10.3.2); 2.1: Max_FRL_Rate 1 needs Max_TMDS_Character_Rate >= 60, 2 or more needs 120 (10.3.2) |
| HDMI2-E5 | Table105 | 2.0 | 7.1 (Deep Color 4:2:0 only above 590 MHz pixel clock, so above 340 Mcsc), 10.3.2; defined here | the Deep Color 4:2:0 bits (DC_30bit_420, DC_36bit_420, DC_48bit_420) need a non-zero Max_TMDS_Character_Rate or Max_FRL_Rate | all |

## FRL link (HDMI 2.1 section 6.4.2, 6.5, 6.6)

Fixed Rate Link: `F` framing / packets / coding, `R` Reed-Solomon, `L` lane lock and character errors, `T` link training. `docs/ref/hdmi/README-frl.md`.

| ID | Name | Since | Source | Rule | History |
|----|------|-------|--------|------|---------|
| HDMI21-F1 | MarkerLanes | 2.1 | 6.5.3, 6.5.5.1, 6.5.5.2 | an SSB or SR character is transmitted simultaneously on every active lane: in the marker period either all lanes carry the same marker character or none does | all |
| HDMI21-F2 | MarkerSpacing | 2.1 | 6.5.5.1, 6.5.5.2, 6.5.9 | SSB / SR characters are sent only immediately before Character Block 0 of each Super Block, 680 (3 lanes) or 510 (4 lanes) character periods apart: no marker in the middle of a Super Block and none missing at the end | all |
| HDMI21-F3 | MarkerSchedule | 2.1 | 6.5.8, Figure 6-59 | the SSB character is sent in conjunction with 32 sequential Super Blocks followed by the SR character in conjunction with one Super Block, repeating | all |
| HDMI21-F4 | MapType | 2.1 | 6.5.1, Table 6-35 | the Map Type of every FRL packet is one of the defined types Gap (1), Active Video (2) or Video Blanking (3); the other values are reserved | all |
| HDMI21-F5 | GapLength | 2.1 | 6.5.1.1, Table 6-35 | a Gap Character has a Map Length of one (it is always a single FRL Character) | all |
| HDMI21-F6 | PacketLength | 2.1 | 6.5.1.2, 6.5.1.5, 6.5.3 | an Active Video or Video Blanking packet has a Map Length of 2 to 1023; a Map Length of 1 is only for the Gap Character | all |
| HDMI21-F7 | SuperBlockSum | 2.1 | 6.5.1, 6.5.3 | FRL packets do not span Super Blocks: the Map Lengths of one Super Block add up to its 2008 payload characters and the first payload character is a Map Character | all |
| HDMI21-F8 | GuardBand | 2.1 | 6.5.1.2, Table 6-36, Figure 6-27 | the Active Video packets of a video line begin with the 6 Video Guard Band bytes 0xAB 0x55 0xAB 0xAB 0x55 0xAB | all |
| HDMI21-F9 | BlankingEarly | 2.1 | 6.5.1.2 | no Video Blanking packet is sent until all the Active Video data of the current line (HCactivebytes plus the guard band) has been transmitted | all |
| HDMI21-F10 | ZeroPadding | 2.1 | 6.5.1.4, Figures 6-31 .. 6-36 | the last Active Video packet of a line carries exactly the zero padding of the case that HCactivebytes selects (whole Tri-Bytes, then a whole FRL Character) and the padding bytes are zero | all |
| HDMI21-F11 | BlankingChar | 2.1 | 6.5.1.5, Table 6-37 | the bits of a Video Blanking character that Table 6-37 fixes (reserved bits of the control period, the island guard band pattern, bits 4, 9, 14, 15 of island data) have their specified values | all |
| HDMI21-F12 | RepeatCount | 2.1 | 6.5.1.5, Figure 6-38 | control period Repeat Count compression is maximal: a run of K identical control characters is FLOOR(K/8) characters with RC = 7 followed by one with RC = MOD(K,8) - 1 | all |
| HDMI21-R1 | RsUncorrectable | 2.1 | 6.5.4 | every Reed-Solomon block has at most t = 2 symbol errors (RS(255,251) corrects up to two); a block that cannot be corrected means the stream is not an FRL stream with valid parity or the link is beyond the FEC | all |
| HDMI21-R2 | RsccCount | 2.1 | 6.5.4.3, 10.4.1.8 | the Reed-Solomon Corrections Counter (SCDC 0x59 / 0x5A) counts every corrected symbol (saturating at 0x7FFF) and is cleared by the Source's read | all |
| HDMI21-R3 | RsccValid | 2.1 | 6.5.4.3 | RS_C_Valid (SCDC 0x5A bit 7) is set as soon as the sink extracts Character Blocks and not before | all |
| HDMI21-N1 | LockEarly | 2.1 | 6.5.9 | a lane's locked bit (SCDC 0x40) is set only after the repeating pattern of an SSB / SR character and a Super Block of character periods has been seen 3 times | all |
| HDMI21-N2 | LockLate | 2.1 | 6.5.9, latency defined here | a lane's locked bit is set within one Super Block period after the lane has locked (the text gives no latency: defined here) | all |
| HDMI21-N3 | LockStuck | 2.1 | 6.5.9, latency defined here | a lane's locked bit is cleared (within one Super Block period, defined here) once its SR / SSB character was not detected on the required period for 2 or more sequential Super Block periods | all |
| HDMI21-N4 | CedCount | 2.1 | 6.6.1, 6.6.2, 10.4.1.8 | each lane's Character Error Counter (SCDC 0x50 .. 0x55, 0x57, 0x58) counts the characters whose running disparity had to be clamped (one per character), saturates at 0x7FFF, is cleared by the read and its Valid flag is set as soon as checking starts | all |
| HDMI21-T1 | ReadyFirst | 2.1 | 6.4.2.3 LTS:2, Table 10-23 | the Source writes FRL_Rate > 0 only after FLT_ready has been read as 1 | all |
| HDMI21-T2 | RateValue | 2.1 | 10.4.1.6, Table 10-21 | FRL_Rate is written with a defined value (0 .. 6) and FFE_Levels is at most 3 (the other values are reserved) | all |
| HDMI21-T3 | FltTimer | 2.1 | 6.4.2.1 Table 6-31, 6.4.2.3 LTS:3 | the Source leaves LTS:3 within tFLT = 200 ms of writing FRL_Rate (to LTS:P, to a new rate, or to legacy), unless FLT_no_timeout is set | all |
| HDMI21-T4 | FltPoll | 2.1 | 6.4.2.3 LTS:3 step 2, LTS:P step 2 (should) | the Source reads the update flags at most 2 ms apart while it waits for FLT_update (LTS:3) or FRL_start (LTS:P) | all |
| HDMI21-T5 | FltClear | 2.1 | 6.4.2.3 LTS:3 (should) | the Source clears FLT_update within 10 ms of the read that returned it as 1 | all |
| HDMI21-T6 | SinkResponse | 2.1 | 6.4.2.3 LTS:3 Sink | the Sink programs Ln(x)_LTP_req and sets FLT_update within 10 ms of the Stop condition of the DDC transaction that configures FRL_Rate | all |
| HDMI21-T7 | SinkStart | 2.1 | 6.4.2.3 LTS:P Sink | the Sink sets FRL_start or FLT_update within tFLT = 200 ms of entering LTS:P | all |
| HDMI21-T8 | RateFallback | 2.1 | 6.4.2.3 LTS:3 / LTS:4 | after all active Ln(x)_LTP_req were read as 0xF the Source leaves the rate: it writes a lower FRL_Rate, or 0 for legacy TMDS | all |
| HDMI21-T9 | FfeStep | 2.1 | 6.4.2.4.2, Figure 6-16 | a TxFFE update request (0xE) steps the TxFFE of that lane up by exactly one level, never above FFE_Levels, and the TxFFE changes only on such a request | all |
| HDMI21-T10 | LtpIgnored | 2.1 | 6.4.2.2 Table 6-32 (LTP3) | when FLT_no_timeout is clear the Source ignores a request for LTP3 and keeps sending the previous pattern | all |
| HDMI21-T11 | LtpRequest | 2.1 | 6.4.2.3 LTS:3 | when FLT_update is cleared each lane transmits the Link Training Pattern the Sink requested (1 .. 8); other request codes leave the pattern unchanged | all |
| HDMI21-T12 | LtpContent | 2.1 | 6.4.2.2 Tables 6-32, 6-33 | a Link Training Pattern is sent as specified: LTP1 .. LTP4 raw (not 16b18b coded), LTP5 .. LTP8 as 4 SR characters and 4092 characters of the lane's LFSR outputs, unscrambled, repeating, starting at Sequence 1 | all |
| HDMI21-T13 | FrlStartOrder | 2.1 | 6.4.2.3 LTS:P | after LTS:P is entered the Source sends only Gap Characters until it has read FRL_start = 1; active video, audio and control packets follow only then | all |

## ALLM / HF-VSIF (HDMI21-L)

Auto Low-Latency Mode and the HDMI Forum Vendor Specific InfoFrame (2.1 only).

| ID | Name | Since | Source | Rule | History |
|----|------|-------|--------|------|---------|
| HDMI21-L1 | AllmCapability | 2.1 | 10.11, 10.3.2 | a Source does not set ALLM_Mode in the HF-VSIF unless the sink's HF-VSDB has the ALLM bit set | all |
| HDMI2-L2 | HfVsifFormat | 2.0 | 10.2 Tables 10-3, 10-4 (H20 10.2, PB5 changed in 2.1) | an HF-VSIF (vendor InfoFrame with the OUI C4-5D-D8) has version 1, version 1 in PB4, Length at most 27, the reserved bits of PB5 clear (2.0: bits 7:1, 2.1: bits 3:2) and, with 3D_Valid clear, PB6..PB(Length) zero | 2.0: (1.4 has no HF-VSIF; the H14b-VSIF is HDMI-K7); 2.0: HF-VSIF PB5 = Rsvd(0) in bits 7:1 and 3D_Valid in bit 0 (H20 10.2 Table 10-4); 2.1: PB5 = CCBPC (7:4), Rsvd (3:2), ALLM_Mode (1), 3D_Valid (0): only bits 3:2 stay reserved (10.2 Table 10-4) |
| HDMI2-L3 | HfVsifChecksum | 2.0 | 10.2 Table 10-4 (H20 10.2) | the byte-wide sum of the header and the HF-VSIF contents (determined by Length) plus the checksum is zero | all |
| HDMI21-L4 | AllmSinkResponse | 2.1 | 10.11 (should) | a sink enables its low-latency mode within 1 s of an HF-VSIF with ALLM_Mode set and reverts within 1 s of one with ALLM_Mode cleared (when the user does not request it) | all |

## Extended Metadata Packet transport (HDMI21-M)

EMP framing, data set fields, MTW / FAPA transport (2.1 only).

| ID | Name | Since | Source | Rule | History |
|----|------|-------|--------|------|---------|
| HDMI21-M1 | Header | 2.1 | 8.8 Table 8-17 | an EMP has HB0 = 0x7F and the reserved bits 5:0 of HB1 clear | all |
| HDMI21-M2 | Sequence | 2.1 | 8.8 Table 8-17 | the first EMP of a data set has First = 1 and Sequence_Index 0, every following EMP First = 0 and the index incremented by one (255 wraps to 0); no EMP continues a data set that was never started or already ended | all |
| HDMI21-M3 | LastFlag | 2.1 | 8.8 Tables 8-18, 8-19 | Last is set exactly on the EMP that carries the final byte of the data set: 21 bytes in the first EMP, 28 in each further one, counted from Data_Set_Length | all |
| HDMI21-M4 | Fields | 2.1 | 8.8 Table 8-18 | PB0 bit 0 and PB1 are clear, DS_Type is not 3, Organization_ID is at most 3 and a vendor specific data set (Organization_ID 0) has a non-zero IEEE OUI in MD0..MD2 | all |
| HDMI21-M5 | UniqueSet | 2.1 | 8.8 (DS_Type 2) | a data set with DS_Type 2 has End = 1 and New = 1 | all |
| HDMI21-M6 | Mlds | 2.1 | 8.8 (Data_Set_Length, End, New) | a vendor specific data set has Data_Set_Length of at least 3; a Minimum Length Data Set (0 bytes, or 3 for Organization_ID 0) has End = 1 and New = 0 | all |
| HDMI21-M7 | New | 2.1 | 8.8 (New) | New is set on the first transmission of a data set and whenever its payload differs from the last one; DS_Type 0 repeats of an identical payload and DS_Type 1 duplicates clear it | all |
| HDMI21-M8 | DsTypeStable | 2.1 | 8.8 (DS_Type) | DS_Type of an EM Data Set ID does not change while its contents update | all |
| HDMI21-M9 | OncePerMtw | 2.1 | 10.10.1.2 | an Indicated EM Data Set is not transmitted more than once per MTW (the MTW is defined here: from the end of an active video region to the start of the next) | all |
| HDMI21-M10 | WholeMtw | 2.1 | 10.10.1.2 | all EMPs of an Indicated EM Data Set lie within a single MTW | all |
| HDMI21-M11 | NoInterleave | 2.1 | 10.10.1.2 | a data set is transmitted completely before the next data set is started: no EMP of another data set between its first and last EMP | all |
| HDMI21-M12 | Period | 2.1 | 8.8 (DS_Type 0 and 1), 10.10.2.1 | an EM Data Set with DS_Type 0 or 1 is transmitted at least once every 9 MTWs | all |
| HDMI21-M13 | Fapa | 2.1 | 10.10.1.1, 10.10.1.2 | an EMP of a data set with Sync = 1 is transmitted only inside the FAPA: from the first blank pixel after the last (or, with FAPA_start_location, after the first) active pixel until FAPA_End lines before the next active region | all |
| HDMI21-M14 | Support | 2.1 | 10.10.1.2, 10.10.2.1 | an EM Data Set is transmitted only if the sink's E-EDID indicates support (the Video Timing data set needs VRR or FVA; a vendor set needs its OUI) | all |
| HDMI21-M15 | VtemParams | 2.1 | 10.10.2.4 | a Video Timing EMP has DS_Type 0, Sync 0, VFR 1, AFR 0, Organization_ID 1, Data_Set_Tag 1 and Data_Set_Length 4 (0 for a Minimum Length Data Set) | all |

## eARC Common Mode Data Channel (HDMI21-A1..A37)

eARC discovery, heartbeat, transactions, registers and the Capabilities Data Structure (2.1 only).

| ID | Name | Since | Source | Rule | History |
|----|------|-------|--------|------|---------|
| HDMI21-A1 | CommaOn | 2.1 | 9.5.3.2.6 Table 9-31 (TeARC_RX_CONN_COMMA_ON) | a COMMA ON interval sent by the eARC RX lasts 9 .. 11 ms | all |
| HDMI21-A2 | CommaOff | 2.1 | 9.5.3.2.6 Table 9-31 (TeARC_RX_CONN_COMMA_OFF) | a COMMA OFF interval of the eARC RX lasts 9 .. 11 ms | all |
| HDMI21-A3 | CommaCount | 2.1 | 9.5.3.2.6 Table 9-31 (NeARC_RX_CONN_COMMA_COUNT) | an eARC RX that gets no heartbeat sends 9 .. 11 COMMA ON / OFF intervals in one discovery attempt (fewer only when the heartbeat came first) | all |
| HDMI21-A4 | CommaPattern | 2.1 | 9.5.3.2.6 Figures 9-24, 9-25 | a COMMA ON interval is the biphase-mark coding of the alternating bits 1 0 1 0 ... | all |
| HDMI21-A5 | RxConnStart | 2.1 | 9.5.3.2 Table 9-31 (TeARC_RX_CONN_START) | the eARC RX starts its first COMMA ON at most 200 ms after HPD goes high | all |
| HDMI21-A7 | HbWindow | 2.1 | 9.5.3.2.3 Table 9-31 (TeARC_TX_CONN_EARC_VALID) | the eARC TX answers a COMMA with its first heartbeat 1 .. 7 ms after the start of the COMMA OFF interval | all |
| HDMI21-A8 | TxCommaCount | 2.1 | 9.5.3.2 Table 9-31 (NeARC_TX_CONN_COMMA_COUNT) | the eARC TX starts its heartbeat only after at least 3 consecutive valid COMMA ON periods separated by valid COMMA OFF periods | all |
| HDMI21-A9 | HpdLow | 2.1 | 9.5.3.2 | the eARC TX keeps physical HPD low for at least 100 ms | all |
| HDMI21-A10 | RxDisconn | 2.1 | 9.5.3.2 Table 9-31 (TeARC_RX_DISCONN) | 50 ms after HPD goes low the eARC RX has returned to idle: it neither drives the line nor sends COMMA | all |
| HDMI21-A11 | TxDisconn | 2.1 | 9.5.3.2 Table 9-31 (TeARC_TX_DISCONN) | 50 ms after HPD goes low the eARC TX has returned to idle: it no longer drives the line | all |
| HDMI21-A12 | Heartbeat | 2.1 | 9.5.3.4 Table 9-31 (TeARC_HEARTBEAT) | in the eARC state the eARC TX starts a heartbeat sequence at least every 55 ms (the 45 ms minimum is a recommendation) | all |
| HDMI21-A13 | LostHeartbeat | 2.1 | 9.5.3.4, 9.5.3.2.2 Table 9-31 (TeARC_LOST_HEARTBEAT) | an eARC RX that gets no heartbeat starts a new COMMA sequence 120 .. 130 ms after the last one | all |
| HDMI21-A14 | CmBitTime | 2.1 | 9.5.3.1 Table 9-30 (TeARC_BIT_CM) | a Common Mode Data Channel bit time (a logical 0 between two level changes) is 0.95 .. 1.05 us | all |
| HDMI21-A15 | CmToggle | 2.1 | 9.5.3.1 Table 9-30 (TeARC_TGL_CM) | the level of a logical 1 toggles 0.475 .. 0.525 us after the start of its bit interval | all |
| HDMI21-A16 | PktFraming | 2.1 | 9.5.3.3.1 Figure 9-26 | a packet is 26 biphase-mark bits: preamble 111111, sync 0000, C/D, Rsvd = 0, 8 payload bits, 5 ECC bits and a parity bit | all |
| HDMI21-A17 | PktEcc | 2.1 | 9.5.3.3.1 Figure 9-27 | the 5 ECC bits are the BCH(15,10) code G(x) = x5 + x4 + x2 + 1 of C/D, Rsvd and the payload | all |
| HDMI21-A18 | PktParity | 2.1 | 9.5.3.3.1 | PARITY is the parity (0 for an even number of ones) of C/D, Rsvd, payload and ECC | all |
| HDMI21-A19 | CmdOpcode | 2.1 | 9.5.3.3.2 Table 9-33 | a command packet (C/D = 1) has one of the op codes 0x01, 0x02, 0x04, 0x08, 0x10, 0x20, 0x40 | all |
| HDMI21-A20 | CmdIssuer | 2.1 | 9.5.3.3.2 Table 9-33 | <eARC_READ>, <eARC_WRITE>, <CONT>, <STOP> and <RETRY> are issued by the eARC TX (Master), <ACK> and <NACK> by the eARC RX (Slave) | all |
| HDMI21-A21 | Sequence | 2.1 | 9.5.3.3.4 Table 9-36, Figures 9-30 .. 9-33 | packets follow the read and write transaction sequences of Table 9-36 (command, device ID, offset, data, CONT / STOP / RETRY, each answered by ACK, NACK or data) | all |
| HDMI21-A22 | NackUnsupported | 2.1 | 9.5.3.3.4, Table 9-35 | an eARC Slave answers a <Device ID> other than 0x74 and 0xA0 with <NACK> | all |
| HDMI21-A23 | Turnover | 2.1 | 9.5.3.3.1 Table 9-32 (TeARC_CM_TURNOVER) | the Slave starts its response at least 7 us after the parity bit of the Master packet | all |
| HDMI21-A24 | Response | 2.1 | 9.5.3.3.1 Table 9-32 (TeARC_CM_RESPONSE) | the Slave starts a required response at most 27 us after the parity bit | all |
| HDMI21-A25 | DriveStop | 2.1 | 9.5.3.3.1 Table 9-32 (TeARC_CM_DRIVE_STOP) | the Sender stops driving the line at most 2 us after the parity bit (the 1 us is read as typical) | all |
| HDMI21-A26 | MasterQuiet | 2.1 | 9.5.3.3.1 | the Master sends no packet during the Slave response window or while the Slave responds | all |
| HDMI21-A27 | StatReserved | 2.1 | 9.5.3.4 Table 9-37 | the reserved bits of EARC_RX_STAT (7:5, 2:1) and EARC_TX_STAT (6:5, 2:1) are 0 | all |
| HDMI21-A28 | EarcValid | 2.1 | 9.5.3.4 (EARC_VALID) | every eARC Write to EARC_TX_STAT in [TX DISC2] and [TX eARC] sets EARC_VALID | all |
| HDMI21-A29 | EarcHpdLow | 2.1 | 9.5.3.4 Table 9-38 (TEARC_HPD_LOW_MIN) | after the eARC RX clears EARC_HPD it does not set it again for 100 ms | all |
| HDMI21-A30 | HdmiHpdLow | 2.1 | 9.5.3.4 Table 9-38 (THDMI_HPD_LOW_MIN) | after the eARC TX clears HDMI_HPD it does not set it again for 100 ms + TeARC_HEARTBEAT,MAX (155 ms), measured between the ends of the two eARC Writes | all |
| HDMI21-A31 | ConfCopy | 2.1 | 9.5.3.4 (CAP_CHNG_CONF, STAT_CHNG_CONF) | the eARC TX copies CAP_CHNG and STAT_CHNG to CAP_CHNG_CONF and STAT_CHNG_CONF within 200 ms of the change | all |
| HDMI21-A32 | StatUpdate | 2.1 | 9.5.3.4 Table 9-38 (TEARC_CAP_CHNG_UPD, TEARC_STAT_CHNG_UPD) | the eARC RX sets CAP_CHNG (STAT_CHNG) within 100 ms of updating the Capabilities Data Structure (ERX_LATENCY) | all |
| HDMI21-A33 | CdsRead | 2.1 | 9.5.3.4 Table 9-38 (TEARC_CDS_RD_MAX), 9.5.3.6 | an eARC TX that sends more than Basic Audio starts reading the Capabilities Data Structure within 2 s after changing CAP_CHNG_CONF from 1 to 0 | all |
| HDMI21-A34 | LatencyReq | 2.1 | 9.5.3.5 Table 9-39 | ERX_LATENCY_REQ is written with 0 .. 250, 254 or 255 (251 .. 253 are reserved) | all |
| HDMI21-A35 | CdsStructure | 2.1 | 9.5.3.6 Table 9-41 | the Capabilities Data Structure starts with version 0x01, has at most 256 bytes and ends with an End Marker (0) when the last block does not end at offset 255 | all |
| HDMI21-A36 | CdsBlocks | 2.1 | 9.5.3.6 Tables 9-42, 9-43 | a Capabilities Block has reserved bits 7:5 clear, a BLOCK_ID of 1 .. 3 used once and a PAYLOAD_LENGTH of at least 1 that fits the structure | all |
| HDMI21-A37 | CdsLayout | 2.1 | 9.5.3.6 Table 9-44 | the Audio Stream Layout block has PAYLOAD_LENGTH 1, reserved bits clear, ONE_BIT_AUDIO_LAYOUT 0 .. 1 and MULTI_CH_LPCM_LAYOUT 0 .. 2 | all |

## eARC Differential Mode Audio Channel (HDMI21-A38..A50)

eARC audio transport: falling-edge-modulated biphase-mark, IEC 60958 framing, channel status, ECC and U-bit messages (2.1 only).

| ID | Name | Since | Source | Rule | History |
|----|------|-------|--------|------|---------|
| HDMI21-A38 | DmRate | 2.1 | 9.5.2.1 Table 9-21 (ReARC_BIT_AUDIO); outward rounding defined here | a falling-edge-modulated cell lasts between 1/98.304 MHz and 1/4.096 MHz (10172 .. 244141 ps, rounded outward) | all |
| HDMI21-A39 | DmAccuracy | 2.1 | 9.5.2.1 Table 9-21 (VarianceeARC_TX_BitRate); averaging over a sub-frame defined here | the bit rate of the eARC TX stays within 1000 ppm of the nominal rate, measured over each sub-frame (64 cells) | all |
| HDMI21-A40 | DmDuty | 2.1 | 9.5.2.1 Table 9-21 (DeARC_DM1); Figure 9-13 geometry defined here | the falling edge of a cell lies 35 .. 65 % of the cell after its rising edge (0.4 for a 0 cell, 0.6 for a 1 cell nominally) | all |
| HDMI21-A41 | DmBmc | 2.1 | 9.5.2.1 Figure 9-11 | in time slots 4 to 31 the biphase-mark code changes level at every bit boundary | all |
| HDMI21-A42 | DmParity | 2.1 | 9.5.2.1 (IEC 60958-1 parity bit); defined here | the parity bit (slot 31) makes the number of ones in slots 4 to 31 even | all |
| HDMI21-A43 | DmPreamble | 2.1 | 9.5.2.1, 9.5.2.2 (IEC 60958-1 preambles B, M, W; codes defined here) | sub-frames start with the preambles B (block start), W and M in the order B W M W M W ... with 192 frames per block | all |
| HDMI21-A44 | CsCombo | 2.1 | 9.5.2.2 Table 9-23 | channel status bits 0, 1, 3, 4, 5 of sub-frame 1 are one of the combinations of Table 9-23 | all |
| HDMI21-A45 | CsLayout | 2.1 | 9.5.2.2 Tables 9-24 .. 9-27 | channel status bits 44 .. 47 (and 32 .. 35 for One Bit Audio) carry a layout code defined for the audio type signalled in bits 0, 1, 3, 4, 5 | all |
| HDMI21-A46 | MuteLead | 2.1 | 9.5.2.5 Table 9-28 | the MUTE channel status bit is set for at least two IEC 60958-1 blocks before the audio format (any other channel status change) changes | all |
| HDMI21-A47 | FormatGap | 2.1 | 9.5.2.5 Table 9-31 (TeARC_TX_FORMAT_CHG) | the eARC TX holds the differential signal for at least 100 ms before it starts a new audio format | all |
| HDMI21-A48 | EccSyndrome | 2.1 | 9.5.2.4 Figure 9-19 | IEC 61937 audio carries the BCH(32,24) syndrome p0..p7 of each 24-bit word in bits 16..23 of the 27-bit payload, even bits of the two sub-frames interleaved | all |
| HDMI21-A49 | UbitCrc | 2.1 | 9.5.2.3 Figure 9-18 | the CRC of an ACP / ISRC1 / ISRC2 U-bit message is the CRC-8 G(x) = 1 + x2 + x3 + x4 + x8 (all ones initial) of CH7 .. PB27.0 | all |
| HDMI21-A50 | UbitFraming | 2.1 | 9.5.2.3 Table 9-29 | a U-bit message has the IU 1 constant, Count = 45, start bits 1 and the Common Header CH = 0 | all |

## VRR / FVA / Video Timing EMP (HDMI21-V)

Variable Refresh Rate, Fast Vactive and the Video Timing data set (2.1 only).

| ID | Name | Since | Source | Rule | History |
|----|------|-------|--------|------|---------|
| HDMI21-V1 | VtemReserved | 2.1 | 10.10.2.4 Table 10-31 | the reserved bits of MD0 (bits 3:2) and MD2 (bits 7:3) are clear | all |
| HDMI21-V2 | VtemDisabled | 2.1 | 10.10.2.4 | with VRR_EN = 0 the Source clears M_CONST, Base_Vfront, Base_Refresh_Rate and RB | all |
| HDMI21-V3 | VtemVic | 2.1 | 10.10.2.4 | with a non-zero VIC in the AVI InfoFrame the Source clears Base_Vfront, Base_Refresh_Rate and RB | all |
| HDMI21-V4 | VtemBaseRate | 2.1 | 10.10.2.4 (Base_Refresh_Rate) | with VIC = 0 and VRR_EN = 1 Base_Refresh_Rate is 50 Hz to 1023 Hz | all |
| HDMI21-V5 | VtemAccurate | 2.1 | 10.10.2.4 | with VIC = 0 and VRR_EN = 1 Base_Vfront, Base_Refresh_Rate (rounded to the nearest integer) and RB equal the base video timing | all |
| HDMI21-V6 | FvaFactorMax | 2.1 | 7.6.1 Table 7-13 | FVA_Factor does not exceed FVA_FactorMAX computed from the pixel clock, bits per pixel and the sink's maximum TMDS or FRL rate | all |
| HDMI21-V7 | FvaConstant | 2.1 | 7.6.1 | FVA_Factor stays constant until a context or configuration change | all |
| HDMI21-V8 | FvaAccurate | 2.1 | 7.6, 10.10.2.4 (FVA_Factor_M1), Table 7-12 | FVA_Factor_M1 + 1 equals the factor by which the transmitted Vsync and Vback exceed the base timing | all |
| HDMI21-V9 | VrrCapability | 2.1 | 10.3.2 (VRRMIN, FVA), 7.6 | VRR_EN is set only for a sink with a non-zero VRRMIN and FVA_Factor_M1 non-zero only for a sink with the FVA bit | all |
| HDMI21-V10 | MvrrMax | 2.1 | 7.6.3 | MVRR does not exceed MMAX = CEILING(fPixelClock / (Htotal x VRRMIN x 0.994) - Vtotal x FVA_Factor) | all |
| HDMI21-V11 | MvrrMin | 2.1 | 7.6.3 Table 7-15 | MVRR is not below MMIN of Table 7-15 (VRRMAX, CNMVRR and FVA dependent) | all |
| HDMI21-V12 | MvrrNegative | 2.1 | 7.6.3 | MVRR is not negative unless CNMVRR = 1 and both VRR and FVA are active | all |
| HDMI21-V13 | MDelta | 2.1 | 7.6.3 (should) | with MDelta = 1 the frame to frame change of MVRR stays within FLOOR(fPixelClock / Htotal x 0.5 / MIN(BRR, 120)) | all |
| HDMI21-V14 | MConstPair | 2.1 | 10.10.2.4, 7.6.3.4 | while M_CONST = 1 MVRR takes at most two values and they are sequential; M_CONST is cleared before MVRR leaves the pair | all |
| HDMI21-V15 | MConstError | 2.1 | 10.10.2.4 (+-0.1 %) | while M_CONST = 1 the accumulated frame period error against the target stays within 0.1 % of a frame period for no more than one frame in a row | all |
| HDMI21-V16 | CinemaVrr | 2.1 | 7.6.3.3 | with CinemaVRR and M_CONST = 1 the frame rate does not fall below 24/1.001 Hz | all |
| HDMI21-V17 | VrrBaseRate | 2.1 | 7.6 | VRR is used only with a base video timing of 50 Hz or more | all |
| HDMI21-V18 | VtemMissing | 2.1 | 10.10.2.4 | while VRR or FVA is active (the frame timing differs from the base timing) a Video Timing EMP that enables it is transmitted every MTW | all |
| HDMI21-V19 | VrrEdid | 2.1 | 10.3.2 (VRRMIN, VRRMAX, CNMVRR) | an HF-VSDB has VRRMIN at most 48, VRRMAX 0 or at least 100 (and 0 when VRRMIN is 0) and CNMVRR clear unless FVA is set and VRRMIN is non-zero | all |

## FRL rules excluded from any compliance claim

The verdict of these rules depends on a table that is in a companion spreadsheet of the specification (Table 4-1), not in the specification text, and was not available: the model's version of it is a documented construction (`README-frl.md` section 3), so nothing is claimed about a real device for these rules. They are tested against the construction only.

| ID | Needed table |
|----|--------------|
| HDMI21-F4 | 16b18b data code map: sheets 9b10b and 7b8b of HDMI_16b18b_Coding_v1.xlsx (6.5.8, Table 4-1) |
| HDMI21-F5 | 16b18b data code map: sheets 9b10b and 7b8b of HDMI_16b18b_Coding_v1.xlsx (6.5.8, Table 4-1) |
| HDMI21-F6 | 16b18b data code map: sheets 9b10b and 7b8b of HDMI_16b18b_Coding_v1.xlsx (6.5.8, Table 4-1) |
| HDMI21-F7 | 16b18b data code map: sheets 9b10b and 7b8b of HDMI_16b18b_Coding_v1.xlsx (6.5.8, Table 4-1) |
| HDMI21-F8 | 16b18b data code map: sheets 9b10b and 7b8b of HDMI_16b18b_Coding_v1.xlsx (6.5.8, Table 4-1) |
| HDMI21-F9 | 16b18b data code map: sheets 9b10b and 7b8b of HDMI_16b18b_Coding_v1.xlsx (6.5.8, Table 4-1) |
| HDMI21-F10 | 16b18b data code map: sheets 9b10b and 7b8b of HDMI_16b18b_Coding_v1.xlsx (6.5.8, Table 4-1) |
| HDMI21-F11 | 16b18b data code map: sheets 9b10b and 7b8b of HDMI_16b18b_Coding_v1.xlsx (6.5.8, Table 4-1) |
| HDMI21-F12 | 16b18b data code map: sheets 9b10b and 7b8b of HDMI_16b18b_Coding_v1.xlsx (6.5.8, Table 4-1) |
| HDMI21-R1 | RS symbol feed order and parity order: the vectors of HDMI_ReedSolomon_TestVectors_v1.xlsx (6.5.4.4, Table 4-1) |
| HDMI21-R2 | RS symbol feed order and parity order: the vectors of HDMI_ReedSolomon_TestVectors_v1.xlsx (6.5.4.4, Table 4-1) |
| HDMI21-T12 | 16b18b data code map: sheets 9b10b and 7b8b of HDMI_16b18b_Coding_v1.xlsx (6.5.8, Table 4-1) |
