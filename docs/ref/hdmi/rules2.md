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
| HDMI21-L1 | LockEarly | 2.1 | 6.5.9 | a lane's locked bit (SCDC 0x40) is set only after the repeating pattern of an SSB / SR character and a Super Block of character periods has been seen 3 times | all |
| HDMI21-L2 | LockLate | 2.1 | 6.5.9, latency defined here | a lane's locked bit is set within one Super Block period after the lane has locked (the text gives no latency: defined here) | all |
| HDMI21-L3 | LockStuck | 2.1 | 6.5.9, latency defined here | a lane's locked bit is cleared (within one Super Block period, defined here) once its SR / SSB character was not detected on the required period for 2 or more sequential Super Block periods | all |
| HDMI21-L4 | CedCount | 2.1 | 6.6.1, 6.6.2, 10.4.1.8 | each lane's Character Error Counter (SCDC 0x50 .. 0x55, 0x57, 0x58) counts the characters whose running disparity had to be clamped (one per character), saturates at 0x7FFF, is cleared by the read and its Valid flag is set as soon as checking starts | all |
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
