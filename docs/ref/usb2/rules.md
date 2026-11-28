<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. -->
# USB rule catalogue

Generated from the `Rule` / `UtmiRule` enums by `tests/catalogue.rs` (`USB_WRITE_CATALOGUE=1`); the test fails if this file and the enums disagree.
`ID` is stable. `Source` is the document and section, or `defined here` (see README.md for the reasoning behind each such choice).
Every row has a negative test (`tests/negatives.rs`) that must report exactly that ID; what the models do not check is listed in README.md under "Not checked".

## USB 2.0 protocol rules

`usb::Rule`: P = packet fields, X = transactions and data toggle, D = standard requests and descriptors, L = line signalling and timing. Source: `usb_20.pdf` (USB 2.0 base text, 2025-06-03 package; errata applied: README section 0) by section / table; `defined here` marks a choice the specification leaves open.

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
| USB-D1 | DeviceDescriptor | USB 2.0 9.6.1, Table 9-8 | a device descriptor is 18 bytes long with bDescriptorType 1 and bMaxPacketSize0 of 8, 16, 32 or 64 (64 at high speed) |
| USB-D2 | ConfigTotalLength | USB 2.0 9.6.3, Table 9-10 | a configuration descriptor has bLength 9, bDescriptorType 2, bmAttributes with D7 set and D4..0 clear, and a wTotalLength equal to the length of the descriptor set the device returns |
| USB-D3 | EndpointDescriptor | USB 2.0 9.6.6, Tables 9-13 and 9-14, 5.6.3 | an endpoint descriptor has bLength 7, bDescriptorType 5, bEndpointAddress with bits 6..4 zero, bmAttributes with bits 7..6 zero (bits 5..2 zero unless isochronous; usage type 11 reserved), wMaxPacketSize with bits 15..13 zero and bits 12..11 (additional transactions, Table 9-14) only on a high-speed isochronous or interrupt endpoint, bInterval 1..16 for isochronous and high-speed interrupt endpoints and 1..255 for full-/low-speed interrupt endpoints, and no isochronous endpoint with a non-zero wMaxPacketSize in alternate setting 0 (5.6.3) |
| USB-D4 | GetDescriptorLength | USB 2.0 9.4.3 | the data returned to a GET_DESCRIPTOR request is the descriptor truncated to wLength bytes (never longer than wLength) |
| USB-D5 | SetAddressStatus | USB 2.0 9.4.6 | a SET_ADDRESS request has wValue (the device address) of at most 127, wIndex 0 and wLength 0 (no data stage) |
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
