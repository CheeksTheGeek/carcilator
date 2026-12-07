<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. -->
# Serial ATA rule catalogue

Generated from the rule enum by `crates/sata/tests/catalogue.rs` (`SATA_WRITE_CATALOGUE=1`); the test fails if this file and the enum disagree.
`ID` is stable. `Source` is a clause, table or figure of Serial ATA Revision 3.2 (Gold, 7 August 2013); `defined here` marks a number or reading the specification leaves open. ACS-3, AHCI and the SATA-IO test documents are not on disk.

Groups: O = OOB signalling and the power-on sequence, E = encoding and frame shape, L = Link layer handshakes, P = power states, T = transport (FIS layouts and context), C = command protocols, D = IDENTIFY DEVICE and SET FEATURES.
Every row has a negative test, an at-limit test and a picosecond-exact test (the time stamp of the violation is asserted) in `crates/sata/tests/rules_*.rs`, and a fault in `tools/sata/faults.tsv` that the end-to-end runs must catch with exactly this rule.

| ID | Name | Source | Rule |
|----|------|--------|------|
| SATA-O1 | BurstLength | SATA 3.2 Table 59 (COMINIT/COMRESET and COMWAKE transmit burst length), 7.7.1.1 | every OOB burst lasts 103.5 ns to 109.9 ns |
| SATA-O2 | ResetGap | SATA 3.2 Table 59 (COMINIT/COMRESET transmit gap length), 7.7.1.3 | the gaps of a COMRESET / COMINIT signal last 310.4 ns to 329.6 ns |
| SATA-O3 | WakeGap | SATA 3.2 Table 59 (COMWAKE transmit gap length), 7.7.1.5 | the gaps of a COMWAKE signal last 103.5 ns to 109.9 ns |
| SATA-O4 | SignalBursts | SATA 3.2 7.7.1.3, 7.7.1.5; 8.4.2 HP1 b | every OOB signal has at least six bursts (a COMRESET a multiple of six) |
| SATA-O5 | IdleAfterReset | SATA 3.2 7.7.1.3 | the interface is held inactive at least 525 ns after the last burst of a COMRESET / COMINIT |
| SATA-O6 | IdleAfterWake | SATA 3.2 7.7.1.5 | the interface is held inactive at least 175 ns after the last burst of a COMWAKE |
| SATA-O7 | DeviceWakeIdle | SATA 3.2 7.7.1.5; 8.4.3 DP6 e | the device holds the interface inactive no more than 228.3 ns (175 ns + two Gen1 Dwords) after a COMWAKE |
| SATA-O8 | ComInitResponse | SATA 3.2 8.4.3 DP2 b; 13.1 | the device sends COMINIT within 10 ms of the de-qualification of a received COMRESET |
| SATA-O9 | HostD102Start | SATA 3.2 8.4.2 HP6 b | the host starts transmitting D10.2 within 533 ns (20 Gen1 Dwords) after COMWAKE is negated |
| SATA-O10 | AlignDwell | SATA 3.2 8.4.3 DP6; 7.7.1.3 step 6 | the device sends ALIGNP at each speed for 54.6 us (2 048 Gen1 Dword times) before it steps down |
| SATA-O11 | HostAlignWait | SATA 3.2 8.4.2 HP6 2; 7.7.1.3 step 7 | the host waits 873.8 us (32 768 Gen1 Dwords) for the first ALIGNP before it restarts the power-on sequence (without reset speed negotiation) |
| SATA-O12 | SpeedOrder | SATA 3.2 8.4.3 DP6, DP10 | the device starts at its highest speed and only steps down, one speed at a time |
| SATA-O13 | WakeSpeed | SATA 3.2 8.4.3 DP6 a; 8.4.4.3 | after Partial / Slumber the device sends ALIGNP at the speed negotiated at power-on |
| SATA-E1 | CodeValid | SATA 3.2 9.2.3.6.1 (Tables 87, 88), 9.2.5.2 | every transmitted character is a valid 8b/10b code for the running disparity |
| SATA-E2 | ControlPlacement | SATA 3.2 9.2.3.6.3 (Table 88), 9.6.1 d C, D | K28.3 / K28.5 occur only in byte 0 of a Dword and the Dword is a primitive of Table 92 |
| SATA-E3 | FrameCrc | SATA 3.2 9.5.1, 9.5.3, Appendix A.1 | the CRC Dword of a frame is the CRC (initial value 52325032h) of the FIS Dwords before scrambling |
| SATA-E4 | FrameLength | SATA 3.2 9.5.1 | a frame holds no more than 2 064 Dwords between SOFP and EOFP, including the FIS type and the CRC |
| SATA-E5 | AlignPair | SATA 3.2 Table 91 (ALIGNP), 9.4.8 | ALIGNP primitives are sent in pairs: an even number of consecutive ALIGNP |
| SATA-E6 | AlignInterval | SATA 3.2 9.4.7.3 (interval of at most 256 Dwords); defined here: 254 other Dwords between pairs | two ALIGNP are sent at an interval of at most 256 Dwords |
| SATA-E7 | ContRepeat | SATA 3.2 9.4.7.1 | a primitive is transmitted at least twice before CONTP follows it |
| SATA-E8 | ContPrimitive | SATA 3.2 9.4.7.1 a - k | CONTP follows only HOLDP, HOLDAP, PMREQ_PP, PMREQ_SP, R_ERRP, R_IPP, R_OKP, R_RDYP, SYNCP, WTRMP or X_RDYP |
| SATA-E9 | ContStartup | SATA 3.2 9.4.7.1; 9.6.2 L1 d | no CONTP is used until 10 non-ALIGNP primitives have been transmitted after the link came up |
| SATA-L1 | SofAfterRdy | SATA 3.2 9.6.3 LT1:1, LT2:1, LT3 | SOFP is sent only after R_RDYP answered the X_RDYP |
| SATA-L2 | XrdyFirst | SATA 3.2 9.6.3 LT1, LT2 | a frame is announced with X_RDYP before SOFP |
| SATA-L3 | DataInFrame | SATA 3.2 9.1.1, 9.6.3 LT3 - LT8 | data Dwords are sent only between SOFP and EOFP (and as CONTP filler) |
| SATA-L4 | HoldaLatency | SATA 3.2 9.4.9.1 | HOLDAP answers HOLDP within 20 Dword times at Gen1 / Gen2 and 24 at Gen3 |
| SATA-L5 | FrameShape | SATA 3.2 9.1.1, 9.5.1 | a frame holds at least the FIS type Dword and the CRC Dword |
| SATA-L6 | WtrmAfterEof | SATA 3.2 9.6.3 LT8, LT9 | after EOFP the sender transmits WTRMP until R_OKP or R_ERRP arrives, and WTRMP is sent only then |
| SATA-L7 | StatusMatchesCrc | SATA 3.2 9.6.4 LR6, LR7, LR8, LR9 | the receiver answers R_OKP only to a frame whose CRC was good |
| SATA-L8 | SyncAfterStatus | SATA 3.2 9.6.3 LT9:1, LT9:2; 9.6.4 LR8, LR9 | the sender returns to SYNCP after R_OKP / R_ERRP (within 8 Dwords, defined here) |
| SATA-L9 | SyncEscape | SATA 3.2 9.6.3 LT4:5, LT5:7, LT6:5 | a SYNCP from the receiver ends the frame: the sender answers with SYNCP (within 8 Dwords, defined here) |
| SATA-L10 | IdleSync | SATA 3.2 9.6.2 L1, 9.6.4 LR3 - LR9 | receiver primitives (R_IPP, R_OKP, R_ERRP, HOLDAP) are sent only while the other end has a frame in progress (grace of 8 Dwords, defined here) |
| SATA-P1 | PmAckCount | SATA 3.2 9.6.5 LPM3 | a power mode request is acknowledged with 4 to 16 PMACKP primitives |
| SATA-P2 | PmNakDeny | SATA 3.2 9.6.2 L1:6; 9.6.5 LPM4 | an end that does not accept power management requests answers PMREQ_xP with PMNAKP, not PMACKP |
| SATA-P3 | PmAfterReset | SATA 3.2 9.6.2 L1 note e | the host does not request Partial / Slumber between a reset and the device signature |
| SATA-P4 | PartialExit | SATA 3.2 Table 78 (Partial); 8.4.4.3 | the far end answers a COMWAKE from Partial within 10 us |
| SATA-P5 | SlumberExit | SATA 3.2 Table 78 (Slumber); 8.4.4.3 | the far end answers a COMWAKE from Slumber within 10 ms |
| SATA-P6 | DevslpMinAssert | SATA 3.2 8.5.1.1; Table 79 (MDAT) | DEVSLP stays asserted at least 10 ms once asserted |
| SATA-P7 | DevslpHostQuiet | SATA 3.2 8.5.1.1 b | the host initiates no communication while DEVSLP is asserted (10 us debounce, defined here) |
| SATA-P8 | DevslpExit | SATA 3.2 8.5.1.2 a, b; Table 79 (DETO); a device in DR_Reset sends COMINIT (8.4.3 DP2), defined here as the readiness to detect OOB | the device sends COMINIT within 20 ms (DETO) of the negation of DEVSLP |
| SATA-P9 | DevslpEnableGate | SATA 3.2 8.5.1.2 (enable, DMDT, idle conditions); 13.3.10 | the device enters DevSleep (goes quiet on DEVSLP) only when the Device Sleep feature is enabled, and does so when it is enabled and idle |
| SATA-P10 | DevslpReducedReturn | SATA 3.2 8.5.1.2 c A, B; 13.7.9.2.23 | a device that supports DevSleep_to_ReducedPwrState and saw DEVSLP asserted in Partial / Slumber returns there: it sends no COMINIT after the negation |
| SATA-T1 | FisTypeDefined | SATA 3.2 10.5.2.1 (Figure 274) | the FIS type is one the specification defines |
| SATA-T2 | FisLength | SATA 3.2 10.5.5 - 10.5.12 (FIS layouts) | the length of a FIS fits its type (27h 5, 34h 5, 39h 1, 41h 7, 58h 3, 5Fh 5, A1h 2 Dwords) |
| SATA-T3 | ReservedZero | SATA 3.2 10.4 / 10.5.4 | reserved fields of a FIS are transmitted as zero |
| SATA-T4 | FisDirection | SATA 3.2 10.5.2.1 (Figure 274) | a FIS type is sent only in the direction Figure 274 gives it |
| SATA-T5 | PmPortZero | SATA 3.2 10.5.6 - 10.5.12 (PM Port) | an endpoint device sets PM Port to 0 in device to host FISes |
| SATA-T6 | DataFisSize | SATA 3.2 10.5.12.2 | a Data FIS carries 1 to 2 048 Dwords |
| SATA-T7 | DmaSetupAlign | SATA 3.2 10.5.9.1 | DMA Buffer Offset bits 1:0 and DMA Transfer Count bit 0 are zero |
| SATA-T8 | BistModes | SATA 3.2 10.5.10.2 (Table 99) | the F, L and T bits of a BIST Activate FIS are mutually exclusive and A, S, P are used only with T |
| SATA-T9 | AutoActivateEnabled | SATA 3.2 10.5.9.4.2; 13.3.3 | the DMA Setup auto-activate bit is set only after the host enabled the optimization |
| SATA-T10 | NonZeroOffset | SATA 3.2 13.3.2 | a non-zero DMA Buffer Offset is used only after the host enabled non-zero offsets |
| SATA-T11 | DataContext | SATA 3.2 10.5.12.3 | a Data FIS follows the context a PIO Setup, DMA Activate, DMA Setup or DMA command gives it |
| SATA-T12 | PioDataCount | SATA 3.2 10.5.12.3 | the Data FIS after a PIO Setup holds the number of bytes of its Transfer Count |
| SATA-T13 | FpdmaAtomic | SATA 3.2 10.5.9.5 | no FIS other than data is sent between a DMA Setup and the exhaustion of its transfer count (unless ERR) |
| SATA-T14 | CommandWhileBusy | SATA 3.2 10.5.5.3 | the host sends no command FIS while BSY or DRQ is set in the shadow Status register (except DEVICE RESET) |
| SATA-T15 | CrcErrorStatus | SATA 3.2 10.5.3 | after a CRC error on a Data FIS the device's Register FIS has ERR set, BSY and DRQ clear and ABRT set |
| SATA-C1 | NonDataStatus | SATA 3.2 11.7 DND1 | a non-data command ends with a Register Device to Host FIS with I set and BSY, DRQ clear |
| SATA-C2 | PioInSequence | SATA 3.2 11.8 DPIOI1 | PIO Setup of a data-in block: D = 1, I = 1, DRQ = 1 and BSY = 0 first, E_Status BSY = 0 / DRQ = 0 on the last block and BSY = 1 / DRQ = 0 on the others |
| SATA-C3 | PioOutSequence | SATA 3.2 11.9 DPIOO1, DPIOO3 | PIO Setup of a data-out block: D = 0, DRQ = 1, E_Status BSY = 1 / DRQ = 0, I = 0 on the first block and 1 on the others; the final Register FIS has I = 1 |
| SATA-C4 | DmaInStatus | SATA 3.2 11.10 DDMAI2 | a DMA data-in command ends with a Register Device to Host FIS with I set and BSY, DRQ clear |
| SATA-C5 | DmaOutStatus | SATA 3.2 11.11 DDMAO3 | a DMA data-out command ends with a Register Device to Host FIS with I set and BSY, DRQ clear |
| SATA-C6 | NcqIssueAck | SATA 3.2 11.15 DFPDMAQ2 | a queued command is acknowledged with a Register Device to Host FIS with BSY, DRQ and I clear |
| SATA-C7 | NcqTag | SATA 3.2 13.6.4.1 (TAG), 13.2.2.16 | the TAG of a queued command is unique among outstanding commands and not above IDENTIFY word 75 |
| SATA-C8 | NcqSetup | SATA 3.2 11.15 DFPDMAQ3, DFPDMAQ5, DFPDMAQ6 | the DMA Setup of a queued command carries its TAG as buffer identifier, D matching the direction and I = 0 |
| SATA-C9 | NcqStatus | SATA 3.2 11.15 DFPDMAQ10; 13.6.4.2 | a Set Device Bits FIS returning queued status has I = 1 and ACT bits only for outstanding tags |
| SATA-C10 | NcqErrorFlow | SATA 3.2 11.15 DFPDMAQ13; 12.2 HFPDMAQ8 | after a queued command error the host reads the NCQ Command Error log before it issues another command |
| SATA-C11 | SoftResetFlow | SATA 3.2 11.4; 13.1.2 | the device sends its signature after the FIS that clears SRST and not before |
| SATA-C12 | Signature | SATA 3.2 11.2 (Figures 307, 308) | the device signature has Count 01h, LBA 01h and 00h 00h (14h EBh with PACKET), Error 01h and Status bits 7, 3:0 clear |
| SATA-C13 | PacketSequence | SATA 3.2 11.12 | the PIO Setup that follows the PACKET command receives the command packet: D = 0, Transfer Count 12 or 16 |
| SATA-C14 | NcqReadAutoActivate | SATA 3.2 13.6.2.2 (field A), 10.5.9.1 (A) | the DMA Setup of a queued command with direction device to host (D = 1) has the Auto-Activate bit clear |
| SATA-C15 | NcqSetupCount | SATA 3.2 13.6.2.2 (DMA Transfer Count) | the DMA Transfer Count of the DMA Setup of a queued command is not zero |
| SATA-D1 | IdSataCaps | SATA 3.2 13.2.2.17 - 13.2.2.20 | IDENTIFY word 76 bit 0 is 0 and a speed bit (3:1) is set; bit 0 of words 77, 78 and 79 is 0 |
| SATA-D2 | IdQueueDepth | SATA 3.2 13.2.2.16 | IDENTIFY word 75 is at most 31 (NCQ supports at most 32 queued commands) |
| SATA-D3 | IdMajorRev | SATA 3.2 13.2.2.26 | IDENTIFY word 222 bits 15:12 are 1h |
| SATA-D4 | IdUdma | SATA 3.2 13.2.2.22 | IDENTIFY word 88 bits 5:0 are set (Ultra DMA modes 0 to 5) |
| SATA-D5 | IdHwConfig | SATA 3.2 13.2.2.24 | IDENTIFY word 93 is 0000h |
| SATA-D6 | IdEnabledSubset | SATA 3.2 13.2.2.20 | a feature enabled in word 79 is supported in word 78 |
| SATA-D7 | SetFeaturesCode | SATA 3.2 13.3.1 (Tables 102, 103) | SET FEATURES 10h / 90h names a feature value 01h to 0Ah in Count |
| SATA-D9 | DevsleepEnabledWord | SATA 3.2 13.3.10; 13.2.2.20 (word 79 bit 8) | IDENTIFY word 79 bit 8 is the Device Sleep setting of the last successful SET FEATURES 10h / 90h Count 09h (disabled at power on) |
| SATA-D10 | DevsleepUnsupportedAbort | SATA 3.2 13.3.10 | SET FEATURES enable / disable Device Sleep is aborted when IDENTIFY word 78 bit 8 is clear |
| SATA-D11 | DevsleepReducedNeedsSupport | SATA 3.2 13.7.9.2.23 b; 13.2.2.18, 13.2.2.19 | IDENTIFY word 77 bit 7 (DevSleep_to_ReducedPwrState) is set only with word 78 bit 8 (Device Sleep supported) |
| SATA-D8 | IdSpeed | SATA 3.2 13.2.2.18 | IDENTIFY word 77 bits 3:1 hold the negotiated signaling speed |
