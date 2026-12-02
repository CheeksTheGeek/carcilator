<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. -->
# ECN audit of the USB 3.2 package

Generated from `usb3::rev::{AUDIT, R11_CHANGES}` by `crates/usb3/tests/catalogue.rs` (`USB3_WRITE_CATALOGUE=1`); `tests/ecn_audit.rs` checks every quotation against the specification extracts, that every page of the R1.1 redline with red text is covered, and that every rule ID named exists.

**Base.** The text the rules were written from is USB 3.2 Revision 1.1 (June 2022): `/mnt/ssd/carc-models-specs/usb3/usb32.txt` is byte-identical to `r1.1/USB_3.2_Revision_1.1.txt`, so every rule cites R1.1 and the R1.1 text is not a change *against* the model's base; it is the base. R1.1 is Revision 1.0 (2017-09-22) with errata and ECNs folded in, and the ECN documents say `Applied to: USB 3.2 R1.0`. The revisions of `usb3::rev::Rev` therefore run **backwards** from the base: `Rev::BASE` is R1.0 (no ECN), `Rev::R1_1` is R1.1 as printed (the documents it folds in), `Rev::LATEST` (the default of every checker) is R1.1 plus the documents it does not carry.

Not in the printed R1.1: *NRDY / ERDY Behavior* (no sentence of it is in R1.1), *System RFI spec add CP0* (no section 6.14), the placement bullet of *Gen 1x2 SKP OS Correction* (6.4.3.1 still reads "after each transmitted TS1, TS2 Ordered Set, LMP, TP Data Packet Payload, or Logical idle"), and the E.3.4.2.1 wording "Gen 2x2" -> "Gen 1x2". Partly folded: *TxEQ* (the table, not the sentence).

**Applied** = the document changes a rule or a timing of a model and is a versioned rule or a rule of its own; **not applicable** = no rule can be written from it (electrical, editorial, repeater), with the reason.

## Documents of the package

| Document | Title | Status | In R1.1 | Flag | Rules | What it changes / why not applicable |
|---|---|---|---|---|---|---|
| `USB_3.2_ECN_Gen1_Passthrough_Loopback.txt` | Requirement relaxation on datapath in Gen 1 pass-through loopback | applied | yes | Gen1-Passthrough-Loopback | U3-B8 | 7.5.11.3.1: in Gen 1 the loopback slave retransmits the received 10b groups exactly (10b domain) or the decoded 8b symbols with every invalid group replaced by K28.4 and its own running disparity (8b domain); Gen 2 retransmits whole blocks; R1.0: the slave shall not modify the received symbols |
| `USB_3.2_ECN_Gen1_SSCdf_dt_Limit.txt` | Gen1 SSCdf/dt Limit | not applicable | yes | Gen1-SSCdf/dt-Limit | - | electrical: Table 6-18 SSC df/dt 1250 ppm/us applies to Gen 1 as well; the models have no frequency modulation (README section 8, item 2) |
| `USB_3.2_ECN_Gen2_SKP_OS_Insertion_in_PollingRxEQ.txt` | Gen 2 SKP OS Insertion in Polling.RxEQ | applied | yes | Gen2-SKP-OS-in-Polling.RxEQ | U3-G9 | 6.8.1: R1.0 a port shall transmit a SKP OS once every 128 TSEQ OS; the ECN: no more frequent than once every 128 TSEQ OS, and a port may insert none |
| `USB_3.2_ECN_NRDY_ERDY_Behavior.txt` | NRDY / ERDY Behavior | applied | no | NRDY-ERDY-Behavior | U3-X10 | 8.12.1.2, 8.12.1.4.2.6, 8.12.1.4.2.8, 8.12.4.1: an NRDY (or the Deferred bit) answering an ACK with the Retry bit set has priority; the host ends the retry and the next transaction has no Retry bit. Not in R1.1: R1.1 and R1.0 have no such rule |
| `USB_3.2_ECN_Re-timer_tPollingSCDLFPSTimeout_Timer_Update.txt` | tPollingSCDLFPSTimeout Timer Definition Update | applied | yes | Re-timer-tPollingSCDLFPSTimeout-Update | U3-R1 | E.3.4.1.1 / E.3.4.1.2: a timer at both ports, started when the Polling.LFPS handshake completes at its receiver, disabled on a successful SCD2 handshake; Polling.RxEQ on a timeout of either port's timer (R1.0: one timer, both ports, exit on the timeout) |
| `USB_3.2_ECN_Remove_WiMax_Friendly_SSC.txt` | Remove WiMax Friendly SSC | not applicable | yes | Remove-WiMax-Friendly-SSC | - | electrical: the -1700 to -5300 ppm radio-friendly profile leaves 6.4.3, Tables 6-17, 6-18, 6-22 and Figure 6-16; the models have no frequency modulation, and the elasticity buffer of the models never sees a frequency offset |
| `USB_3.2_ECN_RetimerEditorial.txt` | Retimer editorial | not applicable | yes | Retimer-Editorial | - | editorial: E.3.11.2.1 names the tRecoveryActiveTimeout timer where the subject was missing; the behaviour (reset and disabled on the exit handshake) is the same in both texts |
| `USB_3.2_ECN_Retimer_Gen1_Clock_Switch_SSCdf_dt.txt` | BLR Gen1 SSCdf/dt Clock Switch Limit | not applicable | yes | Retimer-Gen1-Clock-Switch-SSCdf/dt | - | electrical: Table E-x SSCdf/dt_A < 1400 ppm in 0.2 us and SSCdf/dt_B < 2200 ppm in 1.0 us at the clock switching point of a bit-level re-timer; the ECN calls it informative; a frequency step is not a digital event |
| `USB_3.2_ECN_Retimer_tPollingSCDLFPSTimeout_timer.txt` | tPollingSCDLFPSTimeout timer definition change | applied | yes | Retimer-tPollingSCDLFPSTimeout | U3-R1 | E.3.4.1.1 / E.3.4.1.2: the same change as the update ECN without the SCD2 disable: a timer at each port, Polling.RxEQ on the timeout of either |
| `USB_3.2_ECN_SSP_Partially_Nullified_DPP_CRC32.txt` | SSP partially nullified DPP CRC-32 | applied | yes | SSP-Partially-Nullified-DPP-CRC32 | U3-G7 | 7.2.1.2.2: R1.0 a port may invalidate the CRC-32 of a partially nullified DPP; the ECN: it shall (a valid CRC-32 makes a DPPABORT DPP look like a good one) |
| `USB_3.2_ECN_System_RFI_spec_add_CP0.txt` | System RFI spec: add CP0 | not applicable | no | System-RFI-CP0 | - | electrical: a new section 6.14, radiated RFI of a Type C port measured with a test fixture in a shielded chamber with a spectrum analyser; CP0 itself is unchanged (rule U3-Q1). Not in R1.1 |
| `USB_3.2_ECN_TSx_Symbols14_15_No_Check.txt` | TSx Symbols 14 & 15 No Check | applied | yes | TSx-Symbols-14-15-No-Check | U3-T7 | 6.4.1.2.2: R1.0 receivers may check symbols 14 and 15 of a TS ordered set (identifier or DC balance symbol); the ECN: receivers shall not, so a SRIS re-timer's odd DC balance pair never makes a TS invalid |
| `USB_3.2_ECN_TxEQ_Equalization_Settings.txt` | TxEQ Equalization Settings | not applicable | in part | TxEQ-Equalization-Settings | - | electrical: Table 6-21 pre-shoot 1.2 - 3.2 dB and de-emphasis 2.1 - 7.0 dB become a range (R1.1 carries the table, not the sentence 'provides the normative range'); a transmitter equalizer is not modelled |
| `USB_3.2_ECN_UFP_Exit_Condition_Clarification.txt` | UFP Exit Condition Clarification | applied | yes | UFP-Exit-Condition | U3-P16 | 7.5.1.1.2, 7.5.1.2.3: an upstream port leaves eSS.Disabled for Rx.Detect when VBUS becomes valid or when directed (R1.0: VBUS valid or a USB 2.0 bus reset, no 'directed'; a peripheral's eSS.Disabled.Default also 'when directed', for a PD Data Reset) |
| `USB_3.2_ECN_USB_FW_Update.txt` | USB FW Update | applied | yes | USB-FW-Update | U3-X11 | 9.4.14, 9.4.15, Table 9-5, 9-10, 9-14, 9.6.2.8: SET_FW_STATUS (1BH, wValue 0 disallow / 1 allow), GET_FW_STATUS (1AH, wValue 0 state in one byte, wValue 1 SHA256 hash in 32 bytes), FWStatus capability 11H in the BOS; R1.0: the request codes and the capability type are reserved |
| `USB_3.2_ECN_VCM_&_TXDetect.txt` | VCM and TxDetect | not applicable | yes | VCM-and-TXDetect | - | electrical: V TX-DC+AC-CONN -0.5 to 1.0 V at the connector side of the AC capacitors (200 kohm / 50 ohm load) and the V Tx-CM-IDLE-DELTA minimum -300 mV; the models have no voltages |
| `USB_3_2_ECN_Gen_1x2_SKP_OS_Correction.txt (6.4.3.2, first bullet)` | Gen 1x2 SKP OS Correction: count | applied | yes | Gen1x2-SKP-OS-count | U3-C7 | 6.4.3.2: the Gen 1x2 transmitter inserts the integer result of Y/354 multiplied by one plus the number of re-timers detected in the presence announcement (R1.0 printed: multiplied by the number of re-timers, which is zero without one). E.3.4.2.1 'Gen 2x2' -> 'Gen 1x2' is wording and stays 2x2 in R1.1 |
| `USB_3_2_ECN_Gen_1x2_SKP_OS_Correction.txt (6.4.3.1 / 6.4.3.2, padding)` | Gen 1x2 SKP OS Correction: padding and lane alignment | applied | yes | Gen1x2-SKP-OS-padding | - | 6.4.3.1, 6.4.3.2: a transmitter may pad up to 8 idle symbols before a scheduled SKP OS; at Gen 1x2 the SKP OS is inserted on both lanes simultaneously, idle symbols padding the shorter lane. Logical idle is a legal predecessor of a SKP OS in every revision, so the padding is not a line-level difference; the lane alignment is rule U3-W3 |
| `USB_3_2_ECN_Gen_1x2_SKP_OS_Correction.txt (6.4.3.1, first bullet)` | Gen 1x2 SKP OS Correction: placement | applied | no | Gen1x2-SKP-OS-placement | U3-C6 | 6.4.3.1: a SKP OS directly after each TS1, TS2, header packet, data packet, link command or idle symbol (R1.0 and R1.1 print: TS1, TS2, LMP, TP Data Packet Payload, or Logical idle). Not in R1.1 |
| `USB_3.2_ECN_BLR_JTF_-_Jitter_Gain_limit_change_.txt` | BLR JTF - Jitter Gain limit change | not applicable | yes | BLR-JTF-Jitter-Gain | - | electrical: Table E-3 jitter gain below 500 kHz 0.1 dB -> 0.15 dB; a jitter transfer function is not a digital event |
| `USB_3.2_Updated_Appendix_E_REDLINE.txt` | Updated Appendix E (redline) | applied | yes | Updated-Appendix-E | - | Appendix E as printed in R1.1 (the redline against R1.0): re-driver scope (E.1), re-timer wording (E.2, E.3), the re-timer ECNs above, and the new section E.6 on re-drivers (analog and an internal state machine with no link-level behaviour of its own; not modelled) |
| `superspeed_inter-chip_supplement_1_02_19may2014.txt` | SuperSpeed Inter-Chip (SSIC) supplement 1.02 | not applicable | (supplement) | - | - | M-PHY based physical layer; only the digital link behaviour it specifies is modelled |
| `usb_otg_and_eh_3-0_release_1_1_10may2012.txt` | On-The-Go and Embedded Host supplement 3.0 (1.1) | not applicable | (supplement) | - | - | the OTG 3.0 additions to USB 3.x are the OTG field of the Port Capability LMP and the SuperSpeed OTG descriptors, plus HNP / SRP / ADP over USB 2.0 signalling |

23 documents / parts: 13 applied, 10 not applicable; 21 revision flags (`Ecn::ALL`), 18 of them in the printed R1.1.

## Changes of the R1.1 redline against R1.0

`USB 3.2 Revision 1.1 Redline against 3.2 R1.0.pdf` (571 pages): every group of red text, from `r11-redline-runs.txt` (`tools/usb3/redline_runs.py`; 57 pages carry red text, 270 runs). Changes with no ECN document behind them are the editorial rows.

| Redline pages | R1.1 section | Document | Status | Rules | Change |
|---|---|---|---|---|---|
| 1-2 | cover, revision history | (none) | not applicable | - | editorial: revision 1.1, June 2022, 'Incorporated errata and ECNs' |
| 99 | 6.4.1.2.2 | TSx-Symbols-14-15-No-Check | applied | - | receivers shall not check TS symbols 14 and 15 |
| 101 | 6.4.3 | Remove-WiMax-Friendly-SSC | not applicable | - | electrical: the radio-friendly clock mode leaves the frequency delta text |
| 102 | 6.4.3.2 | Gen1x2-SKP-OS-count | applied | - | Gen 1x2 SKP count multiplied by one plus the number of re-timers |
| 102 | 6.4.3.1, 6.4.3.2 | Gen1x2-SKP-OS-padding | applied | - | padding of up to 8 idle symbols before a scheduled SKP OS; the SKP OS on both lanes together |
| 108 | 6.5.3, Table 6-17 | Remove-WiMax-Friendly-SSC | not applicable | - | electrical: SSC deviation row 4 and notes 3, 4 (radio friendly) removed |
| 113 | 6.7.1, Table 6-18 (UI) | Remove-WiMax-Friendly-SSC | not applicable | - | electrical: the 200.34 / 200.46 ps alternate UI limits removed |
| 113 | 6.7.1, Table 6-18 (SSC df/dt) | Gen1-SSCdf/dt-Limit | not applicable | - | electrical: SSC df/dt 1250 ppm/us for Gen 1 and Gen 2 |
| 113-114 | 6.7.1, Table 6-18 (V Tx-DC+AC_CONN, V TX-DC-CM) | VCM-and-TXDetect | not applicable | - | electrical: connector-side DC+AC window -0.5 / -0.3 to 1.0 V, notes 2 and 3, V TX-DC-CM row |
| 119 | 6.7.5.2, Table 6-21 | TxEQ-Equalization-Settings | not applicable | - | electrical: pre-shoot / de-emphasis as a Min / Max range, the tap coefficient rows become informative |
| 121 | 6.8.1 | Gen2-SKP-OS-in-Polling.RxEQ | applied | U3-G9 | a port sends a SKP OS in Polling.RxEQ no more often than once every 128 TSEQ OS and may send none |
| 125 | 6.8.3, Table 6-22 (UI) | Remove-WiMax-Friendly-SSC | not applicable | - | electrical: the alternate UI limits removed |
| 127 | 6.8.3, Table 6-22 (V RX-CM-DC_CONN) | VCM-and-TXDetect | not applicable | - | electrical: receiver-side connector common mode window and its notes 1, 2 |
| 154 | 7.2.1.2.2 | SSP-Partially-Nullified-DPP-CRC32 | applied | U3-G7 | a partially nullified DPP shall invalidate its CRC-32 field |
| 189-199 | 7.5 (Z RX-HIGH-IMP-DC-POS references) | (none) | not applicable | - | editorial: the references to Table 6-21 become Table 6-22 (the receiver parameters), the tables having been renumbered by the TxEQ ECN |
| 194-195 | 7.5.1.1.2, 7.5.1.2.3 | UFP-Exit-Condition | applied | - | an upstream port leaves eSS.Disabled when VBUS becomes valid or when directed |
| 232 | 7.5.11.3.1 | Gen1-Passthrough-Loopback | applied | - | Gen 1 loopback slave: 10b domain or 8b domain (K28.4 for an invalid group); Gen 2: whole blocks |
| 250, 251, 260 | ch. 8 PTM figures | (none) | not applicable | - | editorial: figure captions of the Precision Time Measurement figures (Timestamp Exchange, ITP Transaction, Timestamp Measurement Planes) re-set |
| 277 | ch. 8 figure notes | (none) | not applicable | - | editorial: Note 1 / Note 2 below the DPH / DPP figure (framing symbols and the SSP length replica are omitted) |
| 364 | Table 9-5 | USB-FW-Update | applied | - | GET_FW_STATUS 26 and SET_FW_STATUS 27 (1AH, 1BH) |
| 377-379 | 9.4.14, 9.4.15, Table 9-10 | USB-FW-Update | applied | - | Set Firmware Status, Get Firmware Status (allowed state, SHA256 image hash), events that reset the state |
| 383 | Table 9-14 | USB-FW-Update | applied | - | FWStatus capability type 11H; reserved codes now start at 12H |
| 391-392 | 9.6.2.8, Table 9-22 | USB-FW-Update | applied | - | FWStatus capability descriptor (bmAttributes bit 0 hash, bit 1 disallow update) |
| 521-524, 527 | E.1, E.2 (wording) | Updated-Appendix-E | not applicable | - | scope and wording: the sentence 'Re-drivers are beyond the scope of this document' is deleted (E.6 now specifies them), 'USB 3.1' naming |
| 534 | E.3.4.1.1, E.3.4.1.2 | Re-timer-tPollingSCDLFPSTimeout-Update | applied | - | tPollingSCDLFPSTimeout at both ports, disabled on SCD2, Polling.RxEQ on either port's timeout |
| 534 | E.3.4.1.1, E.3.4.1.2 | Retimer-tPollingSCDLFPSTimeout | applied | - | the same lines as the update ECN: a timer at each port, Polling.RxEQ on the timeout of either |
| 539-540 | E.3.4.4.1, Table E-x, Figure E-10 | Retimer-Gen1-Clock-Switch-SSCdf/dt | not applicable | - | electrical: short-term clock switching SSCdf/dt_A / SSCdf/dt_B |
| 551 | E.3.11.2.1 | Retimer-Editorial | not applicable | - | editorial: the subject of the timer sentence |
| 552 | E.3.12.1 | Gen1-Passthrough-Loopback | applied | - | a Gen 1 re-timer in pass-through loopback forwards all data as is, or replaces an error symbol with K28.4 and keeps its own running disparity |
| 557 | Table E-3 | BLR-JTF-Jitter-Gain | not applicable | - | electrical: jitter gain below 500 kHz 0.15 dB |
| 557-571 | E.6 (new) | Updated-Appendix-E | not applicable | - | re-driver architecture, link topology, power management, the re-driver logic state machine (Disabled, Connect, Active, Slumber) and its electrical requirements: a repeater that is protocol agnostic, driven by 'directed' inputs from the system; no host, device or hub behaviour at the link pins |

31 change groups; 14 applied, 17 not applicable.
