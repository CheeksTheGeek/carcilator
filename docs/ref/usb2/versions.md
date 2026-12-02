<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. -->
# USB 2.0 rule revisions

Generated from `usb::rev::HISTORY` by `tests/catalogue.rs`. A checker holds the bus to a `Rev` (`CheckerCfg::rev`, `LpmChecker::new(rev)`, ...): `Rev::BASE` is the
unamended text of 2000-04-27, `Rev::LATEST` (the default) applies every errata / ECN of the 2025-06-03 package; one document at a time can be added with `Rev::with`.
The table lists the rules whose text or limit differs between revisions, oldest first; every other rule is identical in all of them.
Each row has a test that runs the same bus under the revision that accepts it and the one that does not (`tests/versions.rs`, `tests/lpm.rs`).

| Rule | Revision history |
|------|------------------|
| USB-X9 | base: after PING the function answers ACK or NAK (8.5.1, 8.5.1.1); errata-2000-12-07: STALL is also allowed after PING |
| USB-X11 | base: a high-speed bulk / control OUT endpoint NAKs at most once per bInterval period, any NAK counts, PING NAKs included (8.5.1.1); errata-2000-12-07: only a NAK to an OUT counts; a NAK to a PING does not; errata-2002-05-28: Table 9-13: bInterval is the spacing of the OUT retry after a NAK to an OUT |
| USB-D6 | base: bcdUSB is BCD and a high-speed device reports 0200H; a full- or low-speed device is not otherwise constrained; errata-2002-05-28: a peripheral designed to 2.0 should report 0200H even when full- / low-speed only (not observable: a USB 1.x value 0100H / 0101H / 0110H stays legitimate, other values are flagged; a device that answers device_qualifier / other_speed reports 0200H or more); LPM-ECN: a device that returns a BOS descriptor reports 0201H or more; 0201H and 0210H are defined values; Double-Isochronous-IN-ECN: 0220H for a directly connected inbox native eUSB2 device with Double Isochronous IN |
| USB-D7 | base: no interface association descriptor (type 0BH is reserved); IAD-ECN: type 0BH, 8 bytes, device class EFH / 02H / 01H |
| USB-D8 | base: string descriptors carry 'UNICODE' (encoding unspecified); Unicode-ECN: UTF-16LE |
| USB-L10 | base: SOF packets 1.000 ms (FS) / 125.0 us (HS) apart; Phase-locked-SOFs-ECN: SOFs after a selective suspend (or L1) stay on the frame grid of the SOFs before |
| USB-C1 | base: TSIGATT: 100 ms from internal power good to pulling D+ / D- (7.1.7.3, Table 7-14); Connect-Timing-ECN: TSVLD_CON_PWD: 1 s from VBUS crossing VSESS_VLD |
| USB-C2 | base: no dead / weak battery provision: connect within TSIGATT; Connect-Timing-ECN: TSVLD_CON_WKB: 45 minutes (BC 1.2 Table 5-5); Connect-Timing-Update: TSVLD_CON_WKB maximum 2 minutes (Table 7-14); five unit loads for the short time after connect |
| USB-C3 | base: no pre-connect current rule; Connect-Timing-ECN: TUNIT_CON 100 ms of unit load before connecting; ISUSP before that |
| USB-C5 | base: a device drops to suspend current within T2SUSP of bus idle, also right after connect; Connect-Timing-ECN: TCON_ISUSP: unit load (five for dead / weak battery with the Update) for 1 s after the connect |
| USB-C6 | base: suspend current 500 uA (low power) / 2.5 mA (high power with remote wake enabled), Table 7-7 ICCSL / ICCSH; Connect-Timing-ECN: the suspend rules bind only TCON_ISUSP after the connect; Suspend-Current-ECN: 2.5 mA for all devices (12.5 mA configured bus-powered hub) |
| TM-1 | base: Test_SE0_NAK: the upstream port NAKs any IN token with a good CRC (7.1.20); errata-2000-12-07: must NAK an IN directed to the device (a supported endpoint); optionally any other IN; errata-2002-05-28: the host addresses the device with endpoint zero |
| TM-2 | base: selectors 06H - 3FH reserved for standard test selectors (Table 9-7); TEST_MODE-selectors-ECN: 06H - 07H are the OTG / embedded host test functions |
| TM-4 | base: Test_Packet: a gap of at least the minimum inter-packet gap (7.1.18) and at most 125 us; errata-2000-12-07: an upstream facing port keeps at least 8 bit times |
| HSIC-2 | base: CONNECT: 2 strobe-periods (Table 3-1); HSIC-ECN-2012: a minimum of 2 strobe periods from the peripheral; a host must detect CONNECT seen for a minimum of 1 strobe period |
| HSIC-6 | base: FSTROBE 239.988 - 240.012 MHz (+-50 ppm, section 4); HSIC-ECN-2012: 239.88 - 240.12 MHz (+-500 ppm: the original values were incorrectly calculated) |
| HSIC-7 | base: receiver DATA setup 300 ps, hold 300 ps (section 4); HSIC-ECN-2012: receiver setup 365 ps (35 percent of the 1.042 ns budget), hold 300 ps |
| HSIC-8 | base: keepers disabled 1 strobe-period after non-IDLE and enabled 1 strobe-period after IDLE (3.5); HSIC-ECN-2012: an implementation that cannot do this keeps the keepers always enabled; keeper resistors RK 20 - 50 kohm, RPU-ALT, RPD-ALT |
| HSIC-14 | base: n/a (no AUX sideband); HSIC-Disconnect-Supplement: AUX deasserted until CONNECT |
| EUSB-5 | base: CM encodings 0 (CM.FS / CM.L1), 1, 2, 7 and 15 are defined, the others reserved; eUSB2-V2.0: CM.14 (parity 0, start of re-driver register access) and CM.15 (host / peripheral register access) |
| EUSB-16 | base: eDSPn that cannot start Resume within TURSM (1 ms) of a Remote Wake may remain in L2; eUSB2-1.2-ECN-auto-resume: it shall remain in L2 and prepare for the system exit; eUSPn may return to L2 or start a new Remote Wake |
| EUSB-22 | base: RAP defines a 64-byte register space and four operations; no register is assigned; eUSB2-V2.0: registers 0 - 3 are read-only (vendor / product ID), 4 and 7 - 10 survive Port Reset, 5 - 12 are the HSx configuration registers |
| EUSB-23 | base: n/a (no register definitions); eUSB2-V2.0: reserved Data Rate, Mode, TP, Vswing, CTLE and VGA encodings (Tables 3-15 - 3-26) |
| EUSB-24 | base: a repeater may consume up to 4 SYNC bits; the first forwarded bit may have a random UI duration; eUSB2-1.2-ECN-HS-SYNC: the first forwarded bit is a K of any amplitude or UI, or a J compliant to waveform template 5 (a full UI) |
| EUSB-25 | base: up to 4 UI of random K / J EOP dribble without SE0; eUSB2-repeater-ECN: the dribble may include partial UI toggles (receivers ignore them) |
| EUSB-26 | base: a high-bandwidth isochronous endpoint has up to three transactions per microframe (DATA2 / DATA1 / DATA0); Double-Isochronous-IN-ECN: up to six for a directly connected inbox native eUSB2 isochronous IN endpoint: DATA2 DATA1 DATA0 repeating, ending with DATA0; bcdUSB 0220H |
| EUSB-27 | base: n/a (no HSx); eUSB2-V2.0: HSx SYNC of 40 bits: 24 K, seven KJ pairs, two K |
| EUSB-28 | base: n/a (no HSx); eUSB2-V2.0: scrambling after the PID with G(X) = X16 + X5 + X4 + X3 + 1, seed FFFFh; bit stuffing from the first J of SYNC |
| EUSB-29 | base: n/a (no HSx); eUSB2-V2.0: THSXIPDSD / THSXIPDOD 32 bit times, THSXRSPIPD1 1920 HS10 bit times |
| OTG-17 | base: a device's VBUS capacitance is not constrained (an A-device has CA_VBUS 1 uF minimum); Device-Capacitance-ECN: CRPB 1.0 - 10.0 uF; the capacitance step ADP detects (CADP_THR 200 - 900 nF) |
| LPM-2 | base: n/a (no LPM); LPM-ECN: no constraint on the ENDP of the EXT token; LPM-errata-2011-09-28: ENDP of the EXT token is zero |
| LPM-14 | base: n/a (no LPM); LPM-ECN: TL1HubDrvResume1 50 - 1200 us, HIRD = 50 + 75 n us (4.1); LPM-errata-2011-09-28: TL1HubDrvResume1 75 - 9960 us, HIRD per Table X-X1 (75 - 9950 us) |
| LPM-19 | base: n/a (no LPM); LPM-ECN: no service-latency bound (the field is HIRD, the resume duration); LPM-errata-2011-09-28: BESL: transactions resume within BESL plus two microframes |
| LPM-21 | base: n/a (no LPM); LPM-ECN: USB 2.0 Extension descriptor: only the LPM bit; LPM-errata-2011-09-28: BESL / baseline / deep bits (Table 3-1); eUSB2-repeater-ECN: bit 16: the device includes an eUSB2 repeater (diagnostics, optional) |
| LPM-20 | base: n/a (no LPM); Phase-locked-SOFs-ECN: the SOFs after L1 stay in phase with those before |
