<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. -->
# USB rule catalogue

Generated from the rule enums by `tests/catalogue.rs` (`USB_WRITE_CATALOGUE=1`); the test fails if this file and the enums disagree.
`ID` is stable. `Source` is the document and section, or `defined here` (see README.md for the reasoning behind each such choice).
Every row has a negative test (`tests/negatives.rs` and the per-protocol test files) that must report exactly that ID; what the models do not check is listed in README.md under "Not checked".

## USB 2.0 protocol rules

`usb::Rule`: P = packet fields, X = transactions and data toggle, D = standard requests and descriptors, L = line signalling and timing. Source: `usb_20.pdf` (USB 2.0 base text, 2025-06-03 package; errata applied: README section 0) by section / table; `defined here` marks a choice the specification leaves open. Rules whose text depends on the revision are in `versions.md`.

| ID | Name | Source | Rule |
|----|------|--------|------|
| USB-P1 | PidCheck | USB 2.0 8.3.1, Table 8-1 | the four PID check bits are the one's complement of the four packet-type bits |
| USB-P2 | PidSpeed | USB 2.0 Table 8-1, 8.4.5 | DATA2, MDATA, NYET, PING, SPLIT and ERR are high-speed PIDs and are not sent on a low- or full-speed bus |
| USB-P3 | TokenFromDevice | USB 2.0 8.4.1, 8.4.3, 8.5.1 | token packets (OUT, IN, SETUP, SOF, PING, SPLIT, PRE) are sent by the host only |
| USB-P4 | HostNakStall | USB 2.0 8.4.5 | the host never sends NAK, STALL or NYET |
| USB-P5 | TokenLength | USB 2.0 8.4.1, Figure 8-12; 8.4.3, Figure 8-13 | a token packet is exactly three bytes: PID, 7+4 bit address and endpoint (or 11-bit frame number), CRC5 |
| USB-P6 | Crc5 | USB 2.0 8.3.5.1 (G = x^5+x^2+1, residual 01100B) | the CRC5 of a token packet is correct (a bad token is ignored by receivers; a bad SOF CRC only loses the frame number) |
| USB-P7 | HandshakeLength | USB 2.0 8.4.5 | a handshake packet is exactly one byte (the PID) |
| USB-P8 | DataLength | USB 2.0 8.4.4, Figure 8-15 | a data packet is at least three bytes: PID and CRC16 |
| USB-P9 | Crc16 | USB 2.0 8.3.5.2 (G = x^16+x^15+x^2+1, residual 1000000000001101B) | the CRC16 of a data packet is correct |
| USB-P10 | MaxPayload | USB 2.0 8.4.4, 5.5.3, 5.7.3, 5.8.3 (wMaxPacketSize, 9.6.6) | the data payload is at most 8 bytes at low speed, 1023 at full speed, 1024 at high speed, and at most the endpoint's wMaxPacketSize when its descriptor has been seen |
| USB-P11 | PreambleMissing | USB 2.0 8.6.5, rule 2 | every downstream packet to a low-speed device behind a full-speed hub is preceded by a PRE packet |
| USB-P12 | PreambleGap | USB 2.0 8.6.5 (hub setup interval) | the idle between the PRE packet and the low-speed packet is at least four full-speed bit times |
| USB-P13 | SofNumber | USB 2.0 8.4.3, 8.4.3.1 | the SOF frame number increments by one (modulo 2048) every frame; at high speed it is constant for the eight microframes of a frame |
| USB-X1 | MissingHandshake | USB 2.0 8.4.6.3 Table 8-6, 8.4.6.4, 7.1.19, 8.7.2 | after an error-free OUT / SETUP / PING token and error-free data on a non-isochronous endpoint the function answers with a handshake before the host's timeout (18 full-speed bit times, 816 high-speed bit times) |
| USB-X2 | MissingData | USB 2.0 8.4.6.1 Table 8-4, 7.1.19, 8.7.2 | after an error-free IN token to the function's address the function answers (data, NAK or STALL) before the host's timeout |
| USB-X3 | HostNoAck | USB 2.0 8.4.6.2 Table 8-5 | after an error-free data packet from the function on a non-isochronous IN transaction the host answers ACK before the function's timeout |
| USB-X4 | DataToggle | USB 2.0 8.6.1, 8.6.2, 8.6.3, 8.6.4 | the data PID of a transaction is the complement of the previous one when that one was acknowledged, and the same as the previous one when it was not (NAK, STALL, timeout, lost ACK); a SETUP resets the sequence so that the data stage starts with DATA1 |
| USB-X5 | IsoHandshake | USB 2.0 8.5.5 | an isochronous transaction has no handshake phase |
| USB-X6 | IsoPid | USB 2.0 8.5.5 note | a full-speed isochronous data packet is DATA0 (a single-transaction high-speed isochronous endpoint also sends DATA0 only) |
| USB-X7 | SetupData | USB 2.0 8.5.3, 8.6.1, 9.3 | the data phase of a SETUP transaction is a DATA0 packet with exactly eight data bytes |
| USB-X8 | SetupHandshake | USB 2.0 8.4.6.4 | a function answers the data of a SETUP transaction with ACK only (never NAK or STALL) |
| USB-X9 | HandshakeKind | USB 2.0 8.4.5, 8.4.6, Tables 8-4 to 8-6, 8.5.1, 8.5.2, 8.5.4 | the handshake is one the sender may return in that phase: function after OUT data ACK, NAK, STALL, and NYET only at high speed on a bulk or control endpoint (not an interrupt endpoint); after PING ACK, NAK, STALL (PING and NYET exist at high speed only); after IN token data, NAK, STALL; host after IN data ACK only |
| USB-X10 | StatusStage | USB 2.0 8.5.3, Table 8-7 | the status stage of a control transfer is a zero-length DATA1 packet in the direction opposite to the data stage (device to host when there is no data stage) |
| USB-X11 | NakRate | USB 2.0 8.5.1.1, Table 9-13; errata 2000-12-07 and 2002-05-28 (versioned: docs/ref/usb2/versions.md) | a high-speed bulk or control OUT endpoint NAKs an OUT at most once per bInterval microframes and never when bInterval is 0 (before the errata a NAK to a PING counted too; windows slide, counted in SOFs, defined here) |
| USB-X12 | ZlpTermination | USB 2.0 5.8.3 (a bulk transfer is complete when the endpoint transfers exactly the amount of data expected, or a packet shorter than wMaxPacketSize, or a zero-length packet), 5.5.3 | a bulk transfer that is not delimited by its length consists of maximum-size packets and a last packet shorter than wMaxPacketSize: when its length is a multiple of wMaxPacketSize (zero included) the last packet is a zero-length packet (host transfer log, `usb::xfer`) |
| USB-D1 | DeviceDescriptor | USB 2.0 9.6.1, Table 9-8 | a device descriptor is 18 bytes long with bDescriptorType 1 and bMaxPacketSize0 of 8, 16, 32 or 64 (64 at high speed) |
| USB-D2 | ConfigTotalLength | USB 2.0 9.6.3, Table 9-10 | a configuration descriptor has bLength 9, bDescriptorType 2, bmAttributes with D7 set and D4..0 clear, and a wTotalLength equal to the length of the descriptor set the device returns |
| USB-D3 | EndpointDescriptor | USB 2.0 9.6.6, Tables 9-13 and 9-14, 5.6.3; Audio 1.0 4.6.1.1 and MIDI 1.0 (the 9-byte form of an isochronous or bulk endpoint descriptor) | an endpoint descriptor has bLength 7 (9 for the audio-class form of an isochronous or bulk endpoint, whose two extra bytes are not judged), bDescriptorType 5, bEndpointAddress with bits 6..4 zero, bmAttributes with bits 7..6 zero (bits 5..2 zero unless isochronous; usage type 11 reserved), wMaxPacketSize with bits 15..13 zero and bits 12..11 (additional transactions, Table 9-14) only on a high-speed isochronous or interrupt endpoint, bInterval 1..16 for isochronous and high-speed interrupt endpoints and 1..255 for full-/low-speed interrupt endpoints, and no isochronous endpoint with a non-zero wMaxPacketSize in alternate setting 0 (5.6.3) |
| USB-D4 | GetDescriptorLength | USB 2.0 9.4.3 | the data returned to a GET_DESCRIPTOR request is the descriptor truncated to wLength bytes (never longer than wLength) |
| USB-D5 | SetAddressStatus | USB 2.0 9.4.6 | a SET_ADDRESS request has wValue (the device address) of at most 127, wIndex 0 and wLength 0 (no data stage) |
| USB-D6 | BcdUsb | USB 2.0 9.6.1, 9.6.2; errata 2002-05-28; LPM ECN section 3; Double Isochronous IN ECN (Table 9-1); USB CV 1.2.3, 1.2.4, 1.2.10, 1.2.120, TD 9.1, TD 9.18 | bcdUSB is a BCD number; a device operating at high speed reports 0200H (0201H / 0210H with the LPM ECN, 0220H for a directly connected inbox native eUSB2 device with Double Isochronous IN); a full- or low-speed device may report a USB 1.x value (0100H, 0101H, 0110H: a 1.1 device is not required to report 0200H, which the errata ask only of a device designed to 2.0); a device that answers GET_DESCRIPTOR(device_qualifier or other_speed_configuration) reports at least 0200H and its device_qualifier carries bcdUSB 02xxH; a BOS descriptor is returned only with bcdUSB of at least 0201H |
| USB-D7 | IadDescriptor | Interface Association Descriptor ECN (descriptor type 0BH) | an interface association descriptor is 8 bytes with a non-zero bInterfaceCount, and a device that uses one has device class / subclass / protocol EFH / 02H / 01H |
| USB-D8 | StringDescriptor | Unicode ECN of 2005-02-21 (UTF-16LE), USB 2.0 9.6.7 | a string descriptor is of type 3 with bLength 2 + 2n and carries well-formed UTF-16LE (no unpaired surrogate) |
| USB-D9 | SetInterfaceRequest | USB 2.0 9.4.10, Table 9-4; 9.1.1.5 | a SET_INTERFACE request has bmRequestType 01H, the alternate setting in wValue (at most 255), the interface in wIndex (at most 255) and wLength 0 (no data stage) |
| USB-L1 | Sync | USB 2.0 7.1.10 | a packet starts with the SYNC pattern: KJKJKJKK (low- and full-speed) or fifteen KJ pairs and KK (high-speed, 32 symbols as sent by the source) |
| USB-L2 | DataRate | USB 2.0 7.1.11 | the data rate measured over the SYNC pattern is within the tolerance of the nominal rate: 1.5 Mb/s, 12 Mb/s, 480 Mb/s (tolerances defined here, see README) |
| USB-L3 | BitStuff | USB 2.0 7.1.9, 7.1.9.1, 7.1.9.2 | no more than six consecutive ones in the NRZ data of a packet (a zero is stuffed after six), except in the high-speed EOP |
| USB-L4 | FsEop | USB 2.0 7.1.13.2.1 | the SE0 of a low-/full-speed EOP lasts 160 to 175 ns (full-speed) or 1.25 to 1.5 us (low-speed); the J bit after it is not checked |
| USB-L5 | HsEop | USB 2.0 7.1.13.2.2 | a high-speed EOP is eight identical symbols (NRZ 01111111, no stuffing), forty for an SOF, then the high-speed idle state |
| USB-L6 | ByteAlign | USB 2.0 8.1, 8.3.4 | a packet contains a whole number of bytes after the stuffed bits are removed |
| USB-L7 | IpdMin | USB 2.0 7.1.18.1, 7.1.18.2 | inter-packet delay at least 2 bit times (low-/full-speed, from the EOP J to the next SYNC) or 8 bit times (high-speed) between packets |
| USB-L8 | IpdResponse | USB 2.0 7.1.18.1, 7.1.18.2 | a response (function or host) starts within 6.5 bit times (full-/low-speed function), 7.5 bit times (host) or 192 bit times (high-speed) after the packet it answers |
| USB-L9 | IpdHostPair | USB 2.0 7.1.18.2 (THSIPDSD) | a high-speed host sending two packets in a row leaves at least 88 bit times between them |
| USB-L10 | SofInterval | USB 2.0 7.1.12; Phase-locked SOFs ECN (7.1.7.7, 10.2.3) | SOF packets are 1.000 ms +- 500 ns (full-speed) or 125.0 us +- 62.5 ns (high-speed) apart, measured SYNC start to SYNC start; after a selective suspend the SOFs resume on the same frame grid (the gap is a whole number of intervals, each allowed its +- tolerance) |
| USB-L11 | ResetLength | USB 2.0 7.1.7.5 (TDRST) | reset signalling (SE0) lasts at least 10 ms |
| USB-L12 | DeviceChirp | USB 2.0 7.1.7.5 step 4 (TUCH, TUCHEND) | the device chirp K lasts at least 1.0 ms and ends at most 7.0 ms after the start of reset |
| USB-L13 | HostChirpWidth | USB 2.0 7.1.7.5 step 6 (TDCHBIT) | each host chirp K and J lasts 40 to 60 us, with no idle state between them |
| USB-L14 | HostChirpStart | USB 2.0 7.1.7.5 step 6 (TWTDCH) | the host starts its K-J chirp sequence within 100 us after the device chirp ends |
| USB-L15 | HostChirpEnd | USB 2.0 7.1.7.5 step 6 (TDCHSE0) | the host chirp sequence ends 100 to 500 us before the end of reset |
| USB-L16 | ResetRecovery | USB 2.0 7.1.7.5 (TRSTRCY), 9.2.6.2 | the host does not address the device (non-SOF packet) until 10 ms after the end of reset |
| USB-L17 | ResumeHost | USB 2.0 7.1.7.7 (TDRSMDN) | host resume signalling (K) lasts at least 20 ms |
| USB-L18 | ResumeDevice | USB 2.0 7.1.7.7 (TDRSMUP) | device remote-wakeup resume signalling (K) lasts 1 to 15 ms, until the host takes over or it ends |
| USB-L19 | WakeIdle | USB 2.0 7.1.7.7 (TWTRSM) | a device generates remote-wakeup resume only after the bus has been idle for 5 ms |
| USB-L20 | ResumeRecovery | USB 2.0 7.1.7.7 (TRSMRCY), 9.2.6.2 | the host does not address the device until 10 ms after the end of resume signalling |
| USB-L21 | HostGaveUp | USB 2.0 7.1.19.1, 7.1.19.2, 8.7.2 | after a packet that expects a response the host waits at least 18 bit times (full-/low-speed) or 736 bit times (high-speed) before it sends anything else |

## UTMI / UTMI+ interface rules

`usb::UtmiRule`: checked at the pins between link and PHY. Source: UTMI 1.05 (public); UTMI+ additions from the USB3500 datasheet (secondary; the UTMI+ and ULPI specifications were not obtainable).

| ID | Name | Source | Rule |
|----|------|--------|------|
| UTMI-U1 | TxHold | UTMI 1.05 4.4 Table 4 (TXReady) | while TXValid is high and TXReady is low the DataIn bus (and TXValidH) is held |
| UTMI-U2 | TxUnknown | defined here (four-state boundary, PLAN.md D4) | TXValid, TXValidH, DataIn (while TXValid) and the control inputs (XcvrSelect, TermSelect, OpMode, SuspendM) are never X or Z once Reset has been released |
| UTMI-U3 | TxWhileRx | UTMI 1.05 4.4.1, 6.4 | TXValid is not asserted while RXActive is high |
| UTMI-U4 | OpModeBusy | UTMI 1.05 4.1.5; USB3500 6.2 | OpMode is changed only while TXValid and RXActive are both low (the exception: OpMode 10 during a transmission to flag a transmit error) |
| UTMI-U5 | XcvrTermInvalid | UTMI 1.05 4.1.4.2 (Invalid column); USB3500 Table 5-1 | XcvrSelect and TermSelect form a defined combination: HS (00,0), FS (01,1), LS (10,1), chirp (00,1 with OpMode 10); a transceiver of FS or LS with HS termination is invalid |
| UTMI-U6 | TxWhileSuspend | UTMI 1.05 4.1 Table 1 (SuspendM) | TXValid is not asserted while SuspendM is low |
| UTMI-U7 | RxActiveGap | UTMI 1.05 4.4 Table 5 (RXActive) | RXActive is negated for at least 1 CLK (high-speed) or 4 CLKs (full-speed) between consecutive received packets |
| UTMI-U8 | RxErrorValid | UTMI 1.05 4.4 Table 5 (RXError) | RXValid is negated on the CLK after RXError is asserted |
| UTMI-U9 | ValidHWithoutValid | UTMI 1.05 4.4 Tables 4, 5, 7 (TXValidH, RXValidH) | in 16-bit mode TXValidH is high only while TXValid is high, and RXValidH only while RXValid is high |
| UTMI-U10 | BusWidthChange | UTMI 1.05 4.4 Table 7 (DataBus16_8) | the 8/16-bit selection changes only while Reset is asserted |
| UTMI-U11 | RxValidOutsidePacket | UTMI 1.05 4.4 Table 5 (RXValid, RXActive) | RXValid is high only while RXActive is high |

## Connect timing and suspend current rules

`usb::connect::ConnRule`: the Connect Timing ECN with its Update, the Suspend Current ECN. Digital events carry the analog quantities (VBUS crossing VSESS_VLD, the current in uA as a step function): defined here.

| ID | Name | Source | Rule |
|----|------|--------|------|
| USB-C1 | SvldToConnect | Connect Timing ECN Table 7-14 (TSVLD_CON_PWD, was TSIGATT 100 ms), 7.1.7.3 | a powered up peripheral connects (pulls D+ or D- high) within 1 s of VBUS crossing VSESS_VLD (100 ms from power good before the ECN) |
| USB-C2 | WeakBatteryConnect | Connect Timing ECN Table 7-14 (TSVLD_CON_WKB), BC 1.2 Table 5-5 | a device with a dead or weak battery connects within TSVLD_CON_WKB of VBUS valid (45 minutes; 2 minutes with the Connect Timing Update; 100 ms before the ECN) |
| USB-C3 | UnitBeforeConnect | Connect Timing ECN section 7.1.7.3 (TSVLD_UNIT, TUNIT_CON), Figure 7-29 | before it connects a device draws at most ISUSP (2.5 mA), and at most IUNIT (100 mA) for the last TUNIT_CON (100 ms) before connecting; a dead / weak battery device may draw IUNIT from VBUS valid on |
| USB-C4 | ConnectDebounce | Connect Timing ECN Table 7-14 (TCON_RST, was TATTDB), 7.1.7.3 | the host starts reset not earlier than 100 ms after the connect event (the interval restarts on a disconnect) |
| USB-C5 | PostConnectCurrent | Connect Timing ECN section 7.1.7.3 (TCON_ISUSP), Figure 7-29 | after connecting a device draws at most IUNIT (five times IUNIT for a dead / weak battery device) for TCON_ISUSP (1 s); not configured by then it draws at most ISUSP |
| USB-C6 | SuspendCurrent | Suspend Current ECN 7.2.3, Table 7-7 (ICCS); USB 2.0 7.1.7.6 (T2SUSP) | a device on an idle bus draws at most 2.5 mA (12.5 mA for a configured bus-powered hub; 500 uA before the ECN for a low-power device) 10 ms after the bus went idle, and not before TCON_ISUSP after connecting |

## Test mode and EHSET rules

`usb::tm::TmRule`: USB 2.0 7.1.20 and 9.4.9 with the errata of 2000-12-07 / 2002-05-28 and the TEST_MODE selector ECN, and the Embedded Hi-speed Host Electrical Test procedure 1.01 (`EHSET_v1.01`).

| ID | Name | Source | Rule |
|----|------|--------|------|
| TM-1 | Se0NakIn | USB 2.0 7.1.20 Test_SE0_NAK; errata 2000-12-07 and 2002-05-28 (7.1.20) | in Test_SE0_NAK an upstream facing port answers an IN token with a correct CRC directed to the device (a supported endpoint) with a NAK within the normal device response time, and never answers a token with a bad CRC (before the errata: any IN token) |
| TM-2 | Selector | USB 2.0 9.4.9, Table 9-7; TEST_MODE selector ECN (06H - 07H) | SetFeature(TEST_MODE) is accepted (ACK status) for the selectors 01H - 05H (and 06H - 07H with the ECN, when the device implements the OTG / embedded host test functions) addressed to the device, and answered with a request error (STALL) for reserved or vendor selectors, a non-zero wIndex low byte or a recipient other than the device |
| TM-3 | ForceEnable | USB 2.0 7.1.20 Test_Force_Enable | Test_Force_Enable is entered only by a downstream facing hub port; an upstream facing port or a host port that enters it violates the rule (it answers a request error) |
| TM-4 | PacketGap | USB 2.0 7.1.20 Test_Packet; errata 2000-12-07 (upstream port: 8 bit times), 7.1.18.2 (THSIPDSD 88 bit times) | in Test_Packet the inter-packet gap is at least the minimum inter-packet gap (88 high-speed bit times; 8 for an upstream facing port from the errata on) and at most 125 us |
| TM-5 | EntryTime | USB 2.0 7.1.20 (Test Mode Entry and Exit) | the port is in the test mode no later than 3 ms after the status stage of the SetFeature request |
| TM-6 | ExitAction | USB 2.0 7.1.20 (Test Mode Entry and Exit) | a port leaves a test mode only by the exit action: a power cycle of the device (upstream facing port) or a hub reset (downstream facing port) |
| TM-7 | PacketPattern | USB 2.0 7.1.20 Test_Packet (the table of the test packet) | every Test_Packet is the DATA0 packet of the 7.1.20 table: 53 data bytes (9 x 00, 8 x AA, 8 x EE, then the stuffing-stress pattern) and its CRC16 |
| TM-8 | JkState | USB 2.0 7.1.20 Test_J, Test_K | in Test_J (Test_K) the port holds the high-speed J (K) state until the exit action |
| TM-9 | EhsetMap | EHSET 1.01 3.3, 3.4 | a host that enumerates the fixture VID 0x1A0A with PID 0x0101 - 0x0108 enters the mode of the PID map (0x0105 is reserved and enters none) and no other mode |
| TM-10 | EhsetDelay | EHSET 1.01 3.4 (SINGLE_STEP_*, HS_HOST_PORT_SUSPEND_RESUME), 4.2, 4.4 | after enumeration the host issues SOFs for 15 s before the first step (single-step request, suspend); the upper bound of 20 s is defined here |
| TM-11 | EhsetSuspend | EHSET 1.01 4.4.1 (EL_39), USB 2.0 7.1.7.5 (TWTREV) | a suspending host port leaves high-speed 3.0 to 3.125 ms after its last SOF |
| TM-12 | EhsetResume | EHSET 1.01 4.4.2 (EL_41) | the host sends its first SOF less than 3 ms after the end of its ResumeK |
| TM-13 | EhsetGap | EHSET 1.01 4.2.1 (EL_23), 4.2.2 (EL_22) | the host sends the DATA packet of a SETUP 88 to 192 bit times after the SETUP token and its ACK 8 to 192 bit times after the device's data |

## HSIC rules

`usb::hsic::HsicRule`: HSIC 1.0 (`High_Speed_Inter-Chip_1_0_final`), its ECN of 2012-05-21 and the Disconnect Supplement (AUX). Pin-level events with picosecond times; the bus states of Table 3-1; durations given as per USB 2.0 are those of USB 2.0 7.1.7.5 - 7.1.7.7.

| ID | Name | Source | Rule |
|----|------|--------|------|
| HSIC-1 | ConnectAfterIdle | HSIC 1.0 3.1.3, 3.1.4 | the peripheral signals CONNECT only after it has detected an IDLE bus state (one or more strobe periods of STROBE high, DATA low) from an enabled host |
| HSIC-2 | ConnectWidth | HSIC 1.0 Table 3-1 (CONNECT: 2 strobe-periods); HSIC ECN item 7 (a minimum of 2 strobe periods) | CONNECT (STROBE low, DATA high) lasts at least 2 strobe periods |
| HSIC-3 | IdleHold | HSIC 1.0 3.3 (IDLE: "the transmitter must drive IDLE for 2 Strobe-periods" when transitioning to IDLE) | a transmitter that drives IDLE after any non-IDLE state keeps driving it for at least 2 strobe periods |
| HSIC-4 | DataStart | HSIC 1.0 3.4 (data starts when STROBE switches high to low while DATA is low) | from IDLE the bus leaves by STROBE falling (data start, CONNECT, RESUME, RESET); DATA rising while STROBE is high is not a start of anything |
| HSIC-5 | PacketEnd | HSIC 1.0 Table 3-1 (the bus states), 3.4; HSIC ECN item 8 (the last sample is at a rising STROBE edge, then IDLE) | after the last STROBE edge of a data packet DATA returns low: STROBE high with DATA high does not last a strobe period (it is no bus state) |
| HSIC-6 | StrobeFrequency | HSIC 1.0 section 4 (FSTROBE 239.988 - 240.012 MHz); HSIC ECN item 4 (239.88 - 240.12 MHz) | the STROBE frequency measured over a data packet is within the limits of the revision |
| HSIC-7 | DataTiming | HSIC 1.0 section 4 (receiver setup / hold 300 ps); HSIC ECN item 3 (setup 365 ps) | every DATA transition within a packet is at least 365 ps (300 ps before the ECN) before the STROBE edge that samples it and at least 300 ps after the previous one |
| HSIC-8 | Keepers | HSIC ECN item 6 (section 3.5: keepers disabled / enabled 1 strobe-period after non-IDLE / IDLE is detected) | the host's IDLE keepers are disabled within 1 strobe period of the bus leaving IDLE and enabled within 2 strobe periods of its return to IDLE (an implementation that cannot do this keeps them always enabled) |
| HSIC-9 | ResetWidth | HSIC 1.0 Table 3-1 (RESET per USB 2.0), USB 2.0 7.1.7.5 (TDRST) | RESET (STROBE low, DATA low) driven by the host lasts at least 10 ms |
| HSIC-10 | HostResume | HSIC 1.0 Table 3-1 (RESUME per USB 2.0), USB 2.0 7.1.7.7 (TDRSMDN) | the host drives RESUME (STROBE low, DATA high) for at least 20 ms |
| HSIC-11 | DeviceResume | HSIC 1.0 Table 3-1, USB 2.0 7.1.7.7 (TDRSMUP) | a peripheral drives remote-wake RESUME for 1 to 15 ms (until the host takes over) |
| HSIC-12 | WakeIdle | USB 2.0 7.1.7.7 (TWTRSM) | a peripheral drives remote-wake RESUME only after at least 5 ms of IDLE |
| HSIC-13 | Suspend | HSIC 1.0 Table 3-1 (SUSPEND per USB 2.0), USB 2.0 7.1.7.6 | a peripheral enters suspend only after at least 3 ms of IDLE |
| HSIC-14 | AuxIdle | Disconnect Supplement 2.1 (steps 1) | AUX stays deasserted until a CONNECT has been signalled on the link |
| HSIC-15 | AuxWidth | Disconnect Supplement Table 1 (TDISCONNECT) | AUX is asserted for at least 1 ms to signal a disconnect |
| HSIC-16 | ResetAfterAux | Disconnect Supplement Table 1 (TDISCONNECT_TO_RESET) | the host signals RESET not earlier than 1 ms after the deassertion of AUX |
| HSIC-17 | Residency | Disconnect Supplement Table 1 (TDISCONNECT_RESIDENCY) | link bring-up (AUX asserted again) is requested not earlier than 5 ms after the deassertion of AUX that ended the disconnect |
| HSIC-18 | AuxDeassert | Disconnect Supplement Table 1 (TDEASSERT) and 2.2 step 8 | after the peripheral has signalled CONNECT in a reconnect, AUX is deasserted within 3 ms |
| HSIC-19 | SlewRate | HSIC 1.0 section 4 (Tslew 0.60 * VDD min, 1.2 V/ns max, averaged from the 30 % - 70 % points, STROBE and DATA) | every STROBE / DATA edge crosses from 30 % to 70 % of VDD at a slew rate of 0.60 * VDD to 1.2 V/ns, i.e. in at most 667 ps and at least VDD / 3 ps (VDD in mV) |
| HSIC-20 | SignalVoltage | HSIC 1.0 section 4 (VDD 1.1 - 1.3 V) | the HSIC signalling voltage VDD, with which an edge is judged, is 1.1 to 1.3 V |

## Battery Charging 1.2 detection rules

`usb::bc::BcRule`: Data Contact Detect, Primary and Secondary Detection of a portable device and the charging port side (CDP), from `BC1.2_plus_errata_2012-3-15` (3.2, 3.4, Table 5-5). The analog quantities are comparator and source on / off events: defined here. The PD connect timing is `USB-C1` (Connect Timing ECN).

| ID | Name | Source | Rule |
|----|------|--------|------|
| BC-1 | DcdDebounce | BC 1.2 3.2.3.1, 3.4.1 (TDCD_DBNC 10 ms), Figures 3-16, 3-17 | after Data Contact Detect the PD starts Primary Detection (VDP_SRC) only when D+ has been low for 10 ms, or when TDCD_TIMEOUT has run out |
| BC-2 | DcdTimeout | BC 1.2 3.2.3.1, Table 5-5 (TDCD_TIMEOUT 300 - 900 ms), Figure 3-18 | when no data contact is detected the PD waits at least 300 ms and at most 900 ms from VBUS valid before Primary Detection |
| BC-3 | PrimaryOn | BC 1.2 3.2.4, 3.4.2 (TVDPSRC_ON 40 ms) | the PD checks D- no earlier than 40 ms after enabling VDP_SRC |
| BC-4 | SecondaryOn | BC 1.2 3.2.5, 3.4.2 (TVDMSRC_ON 40 ms) | the PD checks D+ no earlier than 40 ms after enabling VDM_SRC |
| BC-5 | CdpEnable | BC 1.2 3.4.2 (TVDMSRC_EN 20 ms), 3.2.4.2 | a CDP enables VDM_SRC on D- within 20 ms of D+ going above VDAT_REF |
| BC-6 | CdpDisable | BC 1.2 3.4.2 (TVDMSRC_DIS 20 ms), 3.2.4.2 | a CDP removes VDM_SRC within 20 ms of D+ going below VDAT_REF |
| BC-7 | SinkDisable | BC 1.2 3.4.2 (TCON_IDPSNK_DIS 10 ms) | a CDP disables IDP_SINK within 10 ms of detecting the connect of the PD |
| BC-8 | SourceExclusive | BC 1.2 3.2.5 ("the PD shall disable VDP_SRC, enable VDM_SRC") | the PD never drives VDP_SRC and VDM_SRC at the same time during detection |
| BC-9 | DcpKeepsDp | BC 1.2 3.2 ("when a PD is attached to a DCP, it shall maintain D+ greater than VDAT_REF while VBUS is asserted"), 3.2.4 | from the moment Secondary Detection finds a DCP, D+ stays above VDAT_REF (VDM_SRC, VDP_SRC or the D+ pull-up on, with no gap) until VBUS drops; the 1 s connect deadline of the PD is rule USB-C1 |
| BC-10 | Classify | BC 1.2 Figure 3-15 (Good Battery Algorithm) | the PD classifies the port from its comparisons: D- below VDAT_REF at Primary Detection is an SDP, D+ above VDAT_REF at Secondary Detection a DCP, below it a CDP |
| BC-11 | RestartWait | BC 1.2 4.6.3 (TCP_VDM_EN) | a PD that disconnected waits at least 200 ms before it restarts the charger detection process |
| BC-12 | SecondaryOrder | BC 1.2 3.2 (Figure 3-15: Secondary Detection after a positive Primary Detection) | Secondary Detection starts only after a Primary Detection that saw a charging port (D- above VDAT_REF) |

## eUSB2 rules (control messages, XeSE1, Configuration, RAP, Resume, HS forwarding, HSx)

`usb::eusb2::EusbRule`: eUSB2 1.2 (`eUSB2_1p2_20211217`: 3.2 - 3.3, 4.2, 5, 6, Table 7-16) with its ECNs (Native Mode Auto-Resume, Repeater HS SYNC), the USB 2.0 eUSB2 repeater effects ECN, the Double Isochronous IN ECN and the eUSB2 V2.0 supplement. The pin-level rules are decoded from the resolved eD+ / eD- levels; the HS forwarding, HSx, disconnect and entry rules are over structured events (defined here). The analog electrical chapters (7.1 - 7.3) and the hybrid repeater (Appendix B) beyond the SYNC consumption of 8 bits are not modelled; the per-state repeater machines (5.2 - 5.4), the L0 signalling of 4.2.3 / 3.3.3, the native HS waveforms and the V2.0 compliance behaviour are the sections below.

| ID | Name | Source | Rule |
|----|------|--------|------|
| EUSB-1 | ScmWidth | eUSB2 1.2 3.3.8, Table 7-16 (TCM_eSE1_1X 4 - 6 FS UI, TCM_eSE1_8X 32 - 48 FS UI), Table 3-4 note 3 | a control message starts with eSE1 of 4 - 6 FS UI; CM.Test, and CM.Reset after CM.L2 was sent, use 32 - 48 FS UI; any other eSE1 shorter than 0.45 ms is not defined |
| EUSB-2 | CmSe0Gap | eUSB2 1.2 3.3.8, Table 7-16 (TCM_eSE0 4 - 6 FS UI) | after the start of control message the bus is eSE0 for 4 - 6 FS UI before the first clock |
| EUSB-3 | CmClock | eUSB2 1.2 3.3.8, Figure 3-22, Table 7-16 (TCM_CLK 2 - 3 FS UI, 50 +- 5 percent duty, TD 0 - 25 ns, TSETUP / THOLD 25 ns) | the CM clock on eD+ has a period of 2 - 3 FS UI and 45 - 55 percent duty, data on eD- changes 0 - 25 ns after the rising edge and is stable 25 ns around the falling edge; a CM has 10 clocks |
| EUSB-4 | CmParity | eUSB2 1.2 3.3.8, Table 3-4 | the 4-bit control message, least significant bit first, is followed by an odd parity bit |
| EUSB-5 | CmEncoding | eUSB2 1.2 Table 3-4, eUSB2 V2.0 Table 2-2 | only CM.FS / CM.L1 (0), CM.L2 (1), CM.Reset (2), CM.Test (7), CM.RAP (15) and, with eUSB2 V2.0, CM.14 are defined; the other encodings are reserved |
| EUSB-6 | CmAck | eUSB2 1.2 3.3.8 | after the parity bit the transmitter drives 0 for two clocks, the receiver answers ACK (1) in the third only if the parity is correct (a peripheral repeater always ACKs) and drives 0 in the fourth |
| EUSB-7 | CmB2B | eUSB2 1.2 3.3.8, 6.1, Table 7-16 (TCMB2B 2 TCM_CLK) | back to back control messages (and RAP operations) are at least 2 CM clock periods apart, end to start |
| EUSB-8 | CmRetry | eUSB2 1.2 3.3.8.1, Table 7-16 (TCMRETRY 10 us) | after a NACK eDSPr retries once, at least 10 us after the end of the CM, then issues Port Reset; eUSPr never retries (it issues Port Reset); CM.RAP is exempt |
| EUSB-9 | XeSe1Width | eUSB2 1.2 3.3.9, Table 7-16 (TXeSE1 2 - 4 ms transmit) | an extended eSE1 (Port Reset, device disconnect announcement) lasts 2 - 4 ms |
| EUSB-10 | XeSe1Source | eUSB2 1.2 3.3.9.1, 3.3.9.2 | a peripheral repeater never transmits XeSE1; eUSPn, eUSPh do not transmit XeSE1 upon power-on (before the port was enabled) |
| EUSB-11 | ConfigCmpl | eUSB2 1.2 3.3.10, Table 7-16 (TCONFIG_CMPL 1 LS UI) | the initiator of Port / Repeater Configuration ends its logic 1 within 1 LS UI of the acknowledge on the other line |
| EUSB-12 | ConfigIdle | eUSB2 1.2 3.3.9.2, Table 7-16 (TCONFIG_IDLE 1 LS UI) | after XeSE1 or Port / Repeater Configuration the bus is idle (eSE0) for at least 1 LS UI before the next signalling |
| EUSB-13 | Se0Drive | eUSB2 1.2 3.2.2, 3.2.4, Table 7-16 (TeSE0_DR_LSFS 20 - 70 ns, TeSE0_DR_HS 1 - 4 HS UI) | a port drives eSE0 actively for 20 - 70 ns (LS / FS) or 1 - 4 HS UI (HS) before releasing the bus to the pull-downs |
| EUSB-14 | SoResume | eUSB2 1.2 3.3.6, 3.3.7, Table 7-16 (TDR_K_eSE1_1X 4 - 6, TDR_K_eSE1_8X 32 - 48 FS UI) | Resume and Remote Wake start with eSE1 of 4 - 6 FS UI (32 - 48 if CM.L2 was sent) followed immediately by K |
| EUSB-15 | Strobe | eUSB2 1.2 3.3.6.2, 3.3.7, Table 7-16 (TSTROBE 0.5 - 1.5 us) | a strobe (HS EOResume, EOWake, disconnect report) lasts 0.5 - 1.5 us |
| EUSB-16 | AutoResume | eUSB2 1.2 ECN Native Mode Auto-Resume (3.3.7.1.1), USB 2.0 TURSM | eDSPn drives Resume K in response to a Remote Wake within 1 ms (TURSM); a host that cannot shall remain in L2 (the base text: may) |
| EUSB-17 | HsDisconnect | eUSB2 1.2 4.2.3.3, Table 7-16 (TDISC_DLY 32 HS UI, THSDISC_eSE1 16 - 50 HS UI) | a high-speed disconnect report (eSE1) starts at least 32 HS UI after the end of the uSOF and lasts at least 50 HS UI (the receive window maximum; defined here as the transmit minimum) |
| EUSB-18 | HsEntry | eUSB2 1.2 3.3.5.2, 3.3.4.2.2, Table 7-16 (TPR_RESET_FROM_HS 64 - 128 us) | after CM.FS the strobe from the repeater arrives within the 4 ms HostDisconnect timer and CM.L1 / CM.L2 follows only after it; the peripheral repeater timer expires in 64 - 128 us |
| EUSB-19 | NativeCm | eUSB2 1.2 3.3.8 | in native mode only CM.RAP is used by eDSPn |
| EUSB-20 | RapFormat | eUSB2 1.2 6.1, Figure 6-2 | after CM.RAP: operand (2 bits), address (6), LSB first; write / set / clear: 8 data bits then logic 0 for two clocks; read: 3 - 64 turnaround clocks, S = 1, 8 data bits, 0 for one driven clock |
| EUSB-21 | RapDefault | eUSB2 1.2 6.1 | RAP can only be initiated in Default, before Port / Repeater Configuration |
| EUSB-22 | RapData | eUSB2 1.2 6.2, Table 6-1; eUSB2 V2.0 Table 3-11 | a read returns the value of the register: the last write, with set (OR) and clear (AND NOT) applied; the read-only registers 0 - 3 are not changed by a write |
| EUSB-23 | RapRegValue | eUSB2 V2.0 3.9.2 - 3.9.6, Tables 3-15 - 3-26 | a register is not written a reserved value: Data Rate DS / US in HS1 - HS10 and not 11H, Mode not 3, TP not 6 / 7, Vswing not 6 / 7, CTLE 0 - 8, VGA not 7 |
| EUSB-24 | HsSyncFwd | eUSB2 1.2 5.3.4.3 and the ECN Repeater HS SYNC; USB 2.0 eUSB2 repeater effects ECN | a repeater consumes at most 4 SYNC bits; the first forwarded SYNC bit is a K of any amplitude or UI, or a J of at least a full UI |
| EUSB-25 | EopDribble | eUSB2 1.2 5.3.4.3; USB 2.0 eUSB2 repeater effects ECN | a repeater adds at most 4 UI of random K / J EOP dribble without SE0; partial UI toggles are allowed by the ECN |
| EUSB-26 | DoubleIsoIn | USB 2.0 Double Isochronous IN ECN (5.9.2.1, 9.6.6) | a high bandwidth eUSB2 isochronous IN endpoint sends up to 6 transactions per microframe, DATA2 / DATA1 / DATA0 repeating and ending in DATA0, all but the last 1024 bytes, bcdUSB 0220H |
| EUSB-27 | HsxSync | eUSB2 V2.0 3.6.2 | the HSx SYNC is 40 bits: 24 K, seven KJ pairs, two K |
| EUSB-28 | HsxScramble | eUSB2 V2.0 3.6.1 | the bytes after the PID are scrambled with the LFSR G(X) = X16 + X5 + X4 + X3 + 1, seed FFFFh, eight shifts per byte, then bit-stuffed starting at the first J of the SYNC |
| EUSB-29 | HsxIpd | eUSB2 V2.0 3.6.3, Table 3-2 | HSx inter-packet delay is at least 32 bit times in the same and the opposite direction; a response comes within 1920 HS10 bit times |

## On-The-Go rules (SRP, HNP, ADP)

`usb::otg::OtgRule`: the OTG and Embedded Host Supplement 2.0 (version 1.1a, 2012-07-27): Session Request Protocol (5.1), Host Negotiation Protocol (5.2, 5.3), Attach Detection Protocol (5.4), Table 5-1 signalling timing, the OTG descriptor (6.1) and the Device Capacitance ECN. VBUS valid, SE0, the pull-ups and the ADP capacitance measurement are digital events: defined here. TA_BCON_SDB (2.5 microseconds: the Greek mu glyph is lost in the text, the unit is read from the PDF page) is part of the A-device debounce rule OTG-26.

| ID | Name | Source | Rule |
|----|------|--------|------|
| OTG-1 | SrpInitial | OTG 2.0 5.1.2, Table 5-1 (TB_SSEND_SRP 1.5 s, TB_SE0_SRP 1 s) | a B-device starts SRP only after VBUS has been below VOTG_SESS_VLD for 1.5 s and D+ / D- have been at SE0 for 1 s |
| OTG-2 | SrpPulse | OTG 2.0 5.1.3, Table 5-1 (TB_DATA_PLS 5 - 10 ms) | the SRP data-line pulse (the D+ pull-up on) lasts 5 to 10 ms |
| OTG-3 | SrpFail | OTG 2.0 5.1.6, Table 5-1 (TB_SRP_FAIL 5 - 6 s) | a B-device waits 5 to 6 s for the A-device's response to SRP before it declares the attempt failed |
| OTG-4 | SvldBcon | OTG 2.0 5.1.5, Table 5-1 (TB_SVLD_BCON 1 s) | a B-device asserts D+ (or D-) within 1 s of VBUS rising above VOTG_SESS_VLD |
| OTG-5 | SrpResponse | OTG 2.0 5.1.6, Table 5-1 (TA_SRP_RSPNS 4.9 s) | an A-device turns on VBUS within 4.9 s of the SRP pulse |
| OTG-6 | VbusRise | OTG 2.0 4.2.2, Table 5-1 (TA_VBUS_RISE 100 ms) | after the A-device drives VBUS it reaches VOTG_SESS_VLD within 100 ms |
| OTG-7 | WaitBcon | OTG 2.0 5.2.1 (step G), Table 5-1 (TA_WAIT_BCON 1.1 - 30 s) | an A-device waits 1.1 to 30 s for the B-device to connect before it ends the session |
| OTG-8 | BIdleBdis | OTG 2.0 5.2.1 (step B), 5.2.5.1, Table 5-1 (TB_AIDL_BDIS 4 - 150 ms) | a B-device enabled for HNP turns its D+ pull-up off to request the host role only after the bus has been idle for 4 ms and within 150 ms of that |
| OTG-9 | AIdleBdis | OTG 2.0 5.3.1, Table 5-1 (TA_AIDL_BDIS 200 ms) | an A-device that enabled HNP does not resume the bus or end the session until 200 ms after it suspended the bus |
| OTG-10 | BdisAcon | OTG 2.0 5.2.1 (step C), 5.2.5.2, Table 5-1 (TA_BDIS_ACON 150 ms) | an A-device turns on its D+ pull-up within 150 ms of detecting the SE0 of the B-device's HNP request |
| OTG-11 | LdisDschg | OTG 2.0 5.2.1 (step D), 5.2.2, Table 5-1 (TLDIS_DSCHG 25 us) | a device checks the data line for the other side's pull-up no earlier than 25 us after it turned its own pull-up off |
| OTG-12 | AconReset | OTG 2.0 5.2.1 (step D), Table 5-1 (TB_ACON_DBNC 2.5 us, TB_ACON_BSE0 150 ms) | a B-device that sees the A-device's pull-up (J for 2.5 us) asserts bus reset within 150 ms of it |
| OTG-13 | BidlAdis | OTG 2.0 5.2.1 (step F), 5.2.4, Table 5-1 (TA_BIDL_ADIS 155 - 200 ms) | after the B-device (host) stopped bus activity the A-device turns its D+ pull-up off after 155 to 200 ms of idle J |
| OTG-14 | Ase0Brst | OTG 2.0 5.3.1, Table 5-1 (TB_ASE0_BRST 155 ms) | a B-device concludes that the A-device does not answer its HNP request only after SE0 has lasted 155 ms |
| OTG-15 | AdpPeriod | OTG 2.0 5.4.2, Table 5-1 (TA_ADP_PRB 1.35 - 1.85 s, TB_ADP_PRB 1.9 - 2.6 s) | successive ADP probes of an A-device are 1.35 to 1.85 s apart, those of a B-device 1.9 to 2.6 s |
| OTG-16 | AdpChange | OTG 2.0 5.4.2 (CADP_THR 200 - 900 nF, TA_VBUS_ATT 200 ms, TB_ADP_PRB_SRP 5 s) | a change of the probed capacitance between probe n and n-2 above 900 nF is an ADP change (an A-device drives VBUS within 200 ms, a B-device sends SRP within 5 s of the probe), one below 200 nF is ignored |
| OTG-17 | DeviceCapacitance | Device Capacitance ECN (CRPB 1.0 - 10.0 uF), OTG 2.0 5.4.2 | the VBUS capacitance of an attached device is 1.0 to 10.0 uF |
| OTG-18 | SsendPrb | OTG 2.0 5.4.2 (Figure 5-7 step C), Table 5-1 (TA_SSEND_PRB 100 ms) | an A-device starts ADP probing within 100 ms of VBUS going below VOTG_SESS_VLD |
| OTG-19 | OtgDescriptor | OTG 2.0 6.1, Table 6-1 | the OTG descriptor is 5 bytes of type 9; bmAttributes D7..3 are zero, HNP support and ADP support imply SRP support; bcdOTG is 0200H |

## OTG A-device state machine rules (OTG and EH 3.0 supplement)

`usb::otg_a::AdevRule`: the A-device state machines of the OTG and Embedded Host Supplement to the USB 3.0 Specification revision 1.1 (`usb_otg_and_eh_3-0_release_1_1_10may2012`: 6.1 common states, 6.2 USB 3.0 A-device states, 6.4.6 timers, 5.4 Role Swap Protocol timing) with the USB 2.0 A-device states of OTG 2.0 7.1 and the B-connect debounce of OTG 2.0 5.2.3. The machine is the pair (USB 2.0 state, USB 3.0 state); the reference transition function is `usb::otg_a::next`. The priorities where the supplement lists conditions that can hold together, the sub-state selection of the LTSSM timers and the one percent after a single timer value are defined here (see the module header).

| ID | Name | Source | Rule |
|----|------|--------|------|
| OTG-20 | Usb2States | OTG 3.0 supplement 6.1.1 - 6.1.4 (common states), OTG 2.0 7.1.1 - 7.1.6 (a_wait_bcon, a_host, a_suspend, a_peripheral) | the USB 2.0 A-device state follows its diagram: every state takes the exit its inputs call for (a_bus_drop / id to a_wait_vfall, an overcurrent condition (a_vbus_vld FALSE) to a_vbus_err, b_conn, a_bus_req, the timers) and no other |
| OTG-21 | DownstreamStates | OTG 3.0 supplement 6.2.2 - 6.2.11 (a3_ds_disconnected, training, host, rsp, swapping, compliance, loopback, resetting, error, disabled) | the downstream USB 3.0 A-device states take the transitions of their section and no other |
| OTG-22 | UpstreamStates | OTG 3.0 supplement 6.2.12 - 6.2.16.1 (a3_us_disconnected, training, peripheral, rsp, swapping, error) | the upstream USB 3.0 A-device states take the transitions of their section and no other |
| OTG-23 | AllStates | OTG 3.0 supplement 6.1.2, 6.2.1 (all states: a_wait_vfall, a_vbus_err, a3_ds_disabled, a3_ds_resetting) and 6.1 (simultaneous entry to a_wait_bcon and a3_ds_disconnected / a3_ds_disabled) | the transitions that apply to every USB 3.0 state (a_bus_drop or id to a_wait_vfall, overcurrent to a_vbus_err, a3_ss_disabled to a3_ds_disabled, a directed warm / hot reset to a3_ds_resetting) are taken, the SuperSpeed state ends with the session, and it starts together with a_wait_bcon |
| OTG-24 | Outputs | OTG 3.0 supplement 6.2.2 - 6.2.16.1 and Figure 6-2 (drv_vbus, conn_stat, super_speed of every state), OTG 2.0 7.1 (loc_conn, loc_sof) | drv_vbus, conn_stat and super_speed of every state are those the supplement gives (conn_stat of a3_ds_resetting is not judged: the figure and the text differ); loc_conn is TRUE in a_peripheral, loc_sof in a_host |
| OTG-25 | Timers | OTG 3.0 supplement 6.4.6, Table 6-7 (timers started on entry to, reset on exit from their state), tPollingLFPSTimeout 360 ms, tPollingActiveTimeout 12 ms, tPollingIdleTimeout 2 ms, tRecoveryActiveTimeout 12 ms, tRecoveryConfigurationTimeout 6 ms, tRecoveryIdleTimeout 2 ms (USB 3.2 Table 7-12), tTimeForResetError 100 - 200 ms, TRSP_CNF_ERR 150 - 200 ms, TRSP_ACK_ERR 2.5 - 3 s, TRSP_WRST_ERR 150 - 200 ms (Table 5-4); OTG 2.0 7.4.5, Table 5-1 (TA_VBUS_RISE 100 ms, TSSEND_LKG 1 s, TA_WAIT_BCON 1.1 - 30 s, TA_AIDL_BDIS 200 ms min, TA_BIDL_ADIS 155 - 200 ms) | a timer times out neither before its time since the entry to its state nor (where the source gives a maximum, or one percent after a single value: defined here) after it |
| OTG-26 | Debounce | OTG 2.0 5.2.3, Table 5-1 (TA_BCON_SDB 2.5 us, TA_BCON_LDB 100 ms, TA_BCON_SDB_WIN 100 ms) | the A-device recognises a B-connect (b_conn) only after the pull-up has been stable for TA_BCON_SDB (2.5 us); after an SRP, or when the B-device connected more than TA_BCON_SDB_WIN (100 ms) after a_wait_bcon was entered, only after TA_BCON_LDB (100 ms) |
| OTG-27 | RspTiming | OTG 3.0 supplement 5.4.1, Table 5-4 (TRSP_ENABLE 2 s, TRSP_ACK 2 s, TRSP_CNF 100 ms, TRSP_WRST 100 ms); OTG 2.0 5.2.1, Table 5-1 (TA_BCON_ARST 30 s) | SET_FEATURE enabling RSP follows the configuration within 2 s, the downstream port's SET_FEATURE (NTF_HOST_REL) follows the INITIATE notification within 2 s, the upstream port's CONFIRM notification follows that SET_FEATURE within 100 ms, the downstream warm reset follows the CONFIRM within 100 ms, and the A-device resets the bus within 30 s of the B-connect |

## eUSB2 repeater state machine rules

`usb::eusb2_rsm::RsmRule`: eUSB2 1.2 chapter 5 (Default, the host repeater states of 5.3 and the peripheral repeater states of 5.4: 31 states, 36 decoded events, every transition in `usb::eusb2_rsm::TABLE` with its section). An event that is not in the exit list of a state leaves it (defined here).

| ID | Name | Source | Rule |
|----|------|--------|------|
| EUSB-30 | DefaultState | eUSB2 1.2 5.2.2 (Default), 5.2.1 Figure 5-4 | in Default the repeater leaves only on a Repeater Configuration (to Host or Peripheral mode: host mode from Host repeater configuration, peripheral mode from Peripheral repeater configuration); a control message, a connect or any other event is ignored |
| EUSB-31 | ConnectStates | eUSB2 1.2 5.3.1 (Connect.Detect: pull-up detected to Connect.Announce, CM.Test to L0; Connect.Announce: CM.Reset to CM.Reset), 5.4.1 (Connect.Announce to Connect.Acknowledge on logic 1, to Host Reset on the completed acknowledgement) | the Connect states of the host and the peripheral repeater take their transitions and no other |
| EUSB-32 | ResetStates | eUSB2 1.2 5.3.2, 5.3.3, 5.4.2, 5.4.3 (CM.Reset, Host Reset, Reset.SE0, Reset.Chirp: device chirp, wait for host chirp, host chirp, end; Reset.EOR; Figure 5-7, 5-13) | the Reset states take the transitions of 5.3.2 - 5.3.3 and 5.4.2 - 5.4.3 in the order device chirp, device chirp ended, host chirp, chirp done, EOReset, and no other |
| EUSB-33 | L0States | eUSB2 1.2 5.3.4, 5.4.4 (L0.Idle, L0.Rx, L0.Tx; Figures 5-8, 5-14) | L0.Idle goes to Tx / Rx on a packet at the eUSB2 / USB 2.0 port (swapped for the peripheral), to Lx on CM.L1 / CM.L2 / J after CM.FS / SOResume (SOWake), to Reset; L0.Rx and L0.Tx return to L0.Idle at the end of the packet; a high-speed disconnect announcement ends in Default |
| EUSB-34 | LxStates | eUSB2 1.2 5.3.5, 5.4.5 (Lx.Idle, Lx.Resume, Lx.Wake; Figures 5-10, 5-15) | Lx.Idle goes to Lx.Resume on a Resume, to Lx.Wake on a Remote Wake, to Reset; Lx.Wake goes to Lx.Resume on SOResume / the host Resume and back to Lx.Idle after the wake without Resume; Lx.Resume ends in L0.Idle at the end of the Resume |
| EUSB-35 | ResetToDefault | eUSB2 1.2 5.2.3, 5.2.4 and the exit lists of 5.3.1 - 5.3.5 and 5.4.1 - 5.4.5 ("shall transition to Default if Port Reset is received") | a Port Reset (XeSE1) received in any state of the host or the peripheral repeater ends in Default |
| EUSB-36 | Mode | eUSB2 1.2 5.1.2 (REP: packets forwarded with end to end timing; NREP: Connect, Reset, speed negotiation, Resume, Remote Wake, L1 / L2, control messages, XeSE1), 5.3.4 (L0.Idle NREP; L0.Rx / L0.Tx REP) | the repeater is in REP mode in L0.Rx and L0.Tx and in NREP mode in every other state |
| EUSB-37 | Outputs | eUSB2 1.2 5.2.2 (Default: USB 2.0 transceiver disabled, RPD, ACK of a Repeater Configuration), 5.3.1 (RPD, FS transceiver at UDSP enabled; Table 5-1: no eSE1 driven by the host repeater), 5.4.1 (UUSP transceivers disabled in Connect.Announce, enabled in Connect.Acknowledge), 5.4.5.1 (RPD in Lx.Idle), 5.3.4.1 (TSTROBE after CM.FS in HS) | the outputs of the states are those the supplement names: RPD where it is required, the USB 2.0 transceiver state of Default and of the peripheral Connect states, no eSE1 from the host repeater during Connect.Announce, an ACK for a Repeater Configuration and a TSTROBE at the HS to FS entry |

## eUSB2 LS / FS L0 rules (digital ping, disconnect detect, glitch filtering)

`usb::eusb2_l0::L0Rule`: eUSB2 1.2 4.2.3 (digital ping and disconnect detect in L0, L1 / L2 and at the end of Resume) and 3.3.3 (glitch filtering), over resolved eD+ / eD- levels with ps times. The pulse widths allow the 0.25 percent data rate tolerance of the UI (defined here).

| ID | Name | Source | Rule |
|----|------|--------|------|
| EUSB-38 | PingStart | eUSB2 1.2 4.2.3.1, 4.2.3.2, 3.3.6.1, Figure 4-2, Table 7-16 (TDPING_SU 0.75 FS UI) | the digital ping of eUSPn starts at or after the first falling edge of the EOP and early enough for eDSPn to sample it 0.75 FS UI before the second rising edge |
| EUSB-39 | PingEnd | eUSB2 1.2 4.2.3.1, 4.2.3.2, Figure 4-2 | the digital ping ends after the second rising edge of the EOP and before its last falling edge |
| EUSB-40 | PingPresent | eUSB2 1.2 4.2.3.1, 4.2.3.2 ("eUSPn shall transmit a digital ping within the window of EOP"), Figure 4-3 (no ping needed after its own packet) | an attached eUSPn answers the EOP of every packet and of every Resume / Reset from eDSPn with a digital ping, and does not need one after its own packet |
| EUSB-41 | DisconnectDeclare | eUSB2 1.2 4.2.3.1 ("eDSPn shall declare device disconnect upon detecting missing of the digital ping"), Figure 4-3 | eDSPn declares the device disconnected when the ping is missing, before it sends another packet |
| EUSB-42 | EopPulse | eUSB2 1.2 3.2.1, 3.3.1, 3.3.3, Table 3-1, Figures 3-4 to 3-7 | every pulse on the EOP line of an eUSB2 port in L0 is a crossover glitch of at most TFST (TLST) or a unit interval of the EOP form (1 - 2 UI; the EOResume of an FS link has LS EOP timing, 3.3.6.1); nothing in between and nothing longer |
| EUSB-43 | EopFilter | eUSB2 1.2 3.3.3 ("timing the SE0 duration for more than TFST or TLST", glitch filtering as per USB 2.0 on eD+ (FS) / eD- (LS)) | a receiver does not declare an EOP for a pulse of at most TFST (14 ns FS, 210 ns LS) on the EOP line and does not declare it before the pulse has lasted longer |
| EUSB-44 | EopDeclare | eUSB2 1.2 3.3.3 ("shall declare the EOP reception ... within 3 UIs upon detecting the start of the EOP", "ignore any toggling at eD- (FS) within the EOP window") | a receiver declares an EOP within 3 UI of the start of a pulse longer than TFST and reports no data bit from the toggling of the data line inside that EOP window |

## eUSB2 native HS waveform rules

`usb::eusb2_hsw::HswRule`: eUSB2 1.2 3.2, 4.2.3.3 (HS packets on the differential pair as J / K / eSE0 levels, the analog ping, the micro-SOF EOP of 8 UI) with the USB 2.0 7.1.8 - 7.1.13 and 8.1 - 8.3 packet formats; the eSE0 drive after a packet and the HS entry strobe are judged by EUSB-13 and EUSB-15. Widths are whole HS UI within 500 ppm (USB 2.0 7.1.11).

| ID | Name | Source | Rule |
|----|------|--------|------|
| EUSB-45 | SyncPattern | eUSB2 1.2 3.2.3 (HS signalling as USB 2.0), USB 2.0 7.1.10 (SYNC: 32 bit times, KJ x 15 then KK) | a native HS packet starts with the full SYNC pattern of 32 UI: K J fifteen times, then K K |
| EUSB-46 | PacketWire | USB 2.0 7.1.8 (NRZI), 7.1.9 (bit stuffing), 7.1.13 (EOP of 8 bit times: 01111111), 8.1 - 8.3 (PID check, CRC5, CRC16); eUSB2 1.2 4.2.3.3 (the EOP of a micro-SOF is 8 UI in native mode) | after the SYNC the NRZI bits are stuffed after six 1s, form whole bytes with a PID whose check nibble is right and a CRC that is right, and the packet ends with an EOP of exactly 8 UI (also a micro-SOF) |
| EUSB-47 | AnalogPing | eUSB2 1.2 4.2.3.3, Figure 4-5, Table 7-16 (TTURNAROUND 12 - 24 HS UI, TANALOGPING 8 HS UI) | the analog ping of eUSPn is a K that starts 12 - 24 HS UI after the end of the EOP of a micro-SOF and lasts 8 HS UI |
| EUSB-48 | AnalogPingPresent | eUSB2 1.2 4.2.3.3 ("eUSPn shall transmit an analog ping after detecting the end of HS EOP") | an attached eUSPn answers every micro-SOF with an analog ping |
| EUSB-49 | HsDisconnectDeclare | eUSB2 1.2 4.2.3.3 ("eDSPn shall declare device disconnect if it has not received any analog pings from the device after the end of HS EOP of a micro-SOF packet") | eDSPn declares the device disconnected when the analog ping is missing, before it sends another packet |

## eUSB2 V2.0 compliance mode rules

`usb::eusb2_v2::V2Rule`: the digital behaviour of the eUSB2 V2.0 supplement 3.7.5, 3.8.5, 3.8.6, 3.9.3, 3.9.4 (TP Trigger, test patterns of Table 3-19, Error Count, THSXIPDSD) as a streaming checker over bit times. The analog parts of 3.7 / 3.8 are not digital behaviour.

| ID | Name | Source | Rule |
|----|------|--------|------|
| EUSB-50 | TpTrigger | eUSB2 V2.0 3.9.3 (TP Trigger: "set to 1 whenever the selected test pattern needs to be sent ... reset back to 0 by the PHY once the transmission of the test pattern is complete"), 3.8.6.1 / 3.8.6.2 (the peripheral waits THSXIPDSD and sends the pattern, then resets d7), 3.6.3 Table 3-2 (THSXIPDSD 32 transmit bit times) | after a write that sets the trigger in Compliance or Rx Margining Mode the PHY starts the pattern no earlier than THSXIPDSD (32 bit times) later, d7 reads 1 until the pattern is complete and 0 after |
| EUSB-51 | ErrorCount | eUSB2 V2.0 3.8.5 (step 2: the PHY under test resets its error counter), 3.9.4 ("does not roll over. Once it reaches the maximum value of FFh, it does not change until being reset by the PHY or explicitly written to 0") | the Error Count register is 0 after a write of the Operational Mode register that selects Compliance or Rx Margining Mode, counts the bit errors of the received pattern, saturates at FFh and is cleared by a write of 0 |
| EUSB-52 | TpPattern | eUSB2 V2.0 3.9.3 Table 3-19 (TP(0) 3 million bits of 0 and 1; TP(1) PRBS16 + stuffing 3 million bits; TP(2) PRBS16 + stuffing 8192 bits x 1k; TP(3) PRBS7 1k bits x 10k; TP(4) PRBS7 8 bits x 100k; TP(5) 64 zeros + 64 ones x 1k; all begin with the SYNC field and end with EOP) | the burst of the selected test pattern has the SYNC (40 bits), the bits the pattern defines (PRBS16: G(X) = X16 + X5 + X4 + X3 + 1, seed FFFFh, input zero; PRBS7: G(X) = X7 + X6 + 1) and the length of its table row, and the EOP; a pattern has the number of bursts of its table row |
| EUSB-53 | TpGap | eUSB2 V2.0 3.9.3 Table 3-19 ("with THSXIPDSD inter-packet delay in between"), 3.6.3 Table 3-2 | between the bursts of TP(2), TP(3) and TP(4) the line is idle for at least THSXIPDSD (32 transmit bit times) |

## Link Power Management (L1) rules

`usb::lpm::LpmRule`: the LPM ECN (`USB2_LinkPowerMangement_ECN[final]`) and its errata (`USB2-LPM-Errata-final`, BESL), the Phase-locked SOFs ECN. Limits are the ECN's Table 4-6 unless the text says `defined here`; revisions in `versions.md`.

| ID | Name | Source | Rule |
|----|------|--------|------|
| LPM-1 | TokenFormat | LPM ECN 2.1.1 Figure 2-1, 2.2.1 Figure 2-2; USB 2.0 8.3.1, 8.3.5.1 | the EXT token and the extended token are well-formed token packets: PID check bits, exactly three bytes, CRC5 over the 11 bits between the PID and the CRC5 |
| LPM-2 | ExtEndp | LPM errata (section 2.2.1 paragraph added after Figure 2-2) | the ENDP field of the EXT token is zero |
| LPM-3 | ExtGap | LPM ECN 2.1.1 (standard back-to-back inter-packet timing), USB 2.0 7.1.18.2 (THSIPDSD) | the extended token follows the EXT token from the same host after at least 88 high-speed bit times |
| LPM-4 | SubPid | LPM ECN Table 2-2 | the SubPID of an extended token the host sends is LPM (0011B); the other values are reserved |
| LPM-5 | Attributes | LPM ECN Table 2-3 ("Reserved for future use") | bmAttributes bits 10:9 of an LPM token the host sends are zero (a bLinkState other than L1 is a legal stimulus: the device answers STALL, LPM-7) |
| LPM-6 | Handshake | LPM ECN 2.2.2 Figure 2-3; errata (STALL completion) | the answer to a good LPM token is ACK, NYET or STALL |
| LPM-7 | UnsupportedState | LPM ECN 2.2.2 | a device answers STALL when the requested link state is not supported (bLinkState other than 0001B); it never answers ACK or NYET |
| LPM-8 | ResponseTime | USB 2.0 7.1.18.2 (THSIPDOD, THSRSPIPD1); LPM ECN 2.2.2 | the handshake to an LPM token starts 8 to 192 high-speed bit times after the end of the extended token |
| LPM-9 | EntryDelay | LPM ECN 4.1.1, Figure 4-2, Table 4-6 (TL1TokenRetry) | after the ACK the device starts the transition to L1 (removes its high-speed termination) not before 8 us and not later than 10 us after the ACK |
| LPM-10 | EntryWithoutAck | LPM ECN 4.1.1 (the transition occurs only when a device responds with an ACK) | a port enters L1 only after an ACK to an LPM token (no transition after NYET, STALL or no answer) |
| LPM-11 | Residency | LPM ECN 4.1.1, Table 4-6 (TL1Residency) | resume signalling (host or device) does not start earlier than 50 us after the ACK |
| LPM-12 | RemoteWake | LPM ECN 4.2.1 (a device is not allowed to assert remote wake from L1 unless enabled in the LPM transaction), Table 2-3 bRemoteWake | a device drives resume from L1 only when the LPM token that put it into L1 had bRemoteWake set |
| LPM-13 | DeviceResume | LPM ECN 4.2.1, Table 4-6 (TL1DevDrvResume) | a device drives resume signalling for at least 50 us |
| LPM-14 | HostResume | LPM ECN 4.1, 4.2.2, Table 4-6 (TL1HubDrvResume1); errata Table X-X1 (HIRD) and Table 4-6 change | a host-initiated exit drives K for at least the time the HIRD of the LPM token encodes and within TL1HubDrvResume1 (50 - 1200 us; 75 - 9960 us with the errata) |
| LPM-15 | Reflect | LPM ECN 4.2.1, Figure 4-3, Table 4-6 (TL1HubReflect) | the host drives resume within 48 us of the start of a device-initiated resume |
| LPM-16 | ReflectDrive | LPM ECN 4.2.1, Table 4-6 (TL1HubDrvResume2) | after reflecting a device resume the host drives K for 60 to 990 us |
| LPM-17 | ExitRecovery | LPM ECN 4.2.1 ("at least TL1ExitDevRecovery before addressing any transactions"), Table 4-6 | the host sends no transaction to the device within 10 us of the end of resume signalling |
| LPM-18 | ExitLatency | LPM ECN 4.2.1, 4.2.2, Table 4-6 (TL1ExitLatency1 / 2) | the L1 to L0 latency (start of resume to end of resume plus recovery) is at most 1000 us for a device-initiated and 1210 us (errata: 9970 us, defined here) for a host-initiated exit |
| LPM-19 | BeslService | LPM errata section 4.1 ("within two micro-frames after BESL") | the first transaction to the device after a resume starts within BESL plus two microframes of the start of resume |
| LPM-20 | SofPhase | USB 2.0 Phase-Locked SOFs ECN (7.1.7.7, 10.2.3; "suspend or L1") | the SOFs after L1 stay on the 125 us grid of the SOFs before it (each interval allowed 62.5 ns) |
| LPM-21 | ExtDescriptor | LPM ECN Table 3-1; errata Table 3-1 | the USB 2.0 Extension descriptor is 7 bytes of type 10H / capability 02H; bmAttributes bit 0 and bits 31:16 are zero, the LPM bit is one when the BESL bit is, and the baseline BESL is below the deep BESL when both are valid |
