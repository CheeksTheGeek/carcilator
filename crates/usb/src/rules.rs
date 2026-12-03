// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The USB 2.0 rule catalogue. `P` rules: packet fields (USB 2.0 ch. 8.3, 8.4). `X` rules: transactions and data toggle
//! (8.4.6, 8.5, 8.6). `D` rules: standard requests and descriptors (ch. 9). `L` rules: line signalling and timing (ch. 7).
//! `docs/ref/usb2/rules.md` is generated from this enum by `tests/catalogue.rs` and gated against it.
//!
//! "USB 2.0" below is `usb_20.pdf` of the 2025-06-03 USB-IF package (revision 2.0 of 2000-04-27, the base text; the errata applied are
//! listed in `docs/ref/usb2/README.md` section 0), cited by section / table; "defined here" marks a number or a choice the
//! specification leaves open.

use periph::rule_enum;

rule_enum! {
    /// A USB 2.0 protocol rule (packet, transaction, descriptor and line layers).
    pub enum Rule {
        // ---- P: packet fields ------------------------------------------------------------------------------------------
        PidCheck => ("USB-P1", "USB 2.0 8.3.1, Table 8-1", "the four PID check bits are the one's complement of the four packet-type bits"),
        PidSpeed => ("USB-P2", "USB 2.0 Table 8-1, 8.4.5", "DATA2, MDATA, NYET, PING, SPLIT and ERR are high-speed PIDs and are not sent on a low- or full-speed bus"),
        TokenFromDevice => ("USB-P3", "USB 2.0 8.4.1, 8.4.3, 8.5.1", "token packets (OUT, IN, SETUP, SOF, PING, SPLIT, PRE) are sent by the host only"),
        HostNakStall => ("USB-P4", "USB 2.0 8.4.5", "the host never sends NAK, STALL or NYET"),
        TokenLength => ("USB-P5", "USB 2.0 8.4.1, Figure 8-12; 8.4.3, Figure 8-13", "a token packet is exactly three bytes: PID, 7+4 bit address and endpoint (or 11-bit frame number), CRC5"),
        Crc5 => ("USB-P6", "USB 2.0 8.3.5.1 (G = x^5+x^2+1, residual 01100B)", "the CRC5 of a token packet is correct (a bad token is ignored by receivers; a bad SOF CRC only loses the frame number)"),
        HandshakeLength => ("USB-P7", "USB 2.0 8.4.5", "a handshake packet is exactly one byte (the PID)"),
        DataLength => ("USB-P8", "USB 2.0 8.4.4, Figure 8-15", "a data packet is at least three bytes: PID and CRC16"),
        Crc16 => ("USB-P9", "USB 2.0 8.3.5.2 (G = x^16+x^15+x^2+1, residual 1000000000001101B)", "the CRC16 of a data packet is correct"),
        MaxPayload => ("USB-P10", "USB 2.0 8.4.4, 5.5.3, 5.7.3, 5.8.3 (wMaxPacketSize, 9.6.6)", "the data payload is at most 8 bytes at low speed, 1023 at full speed, 1024 at high speed, and at most the endpoint's wMaxPacketSize when its descriptor has been seen"),
        PreambleMissing => ("USB-P11", "USB 2.0 8.6.5, rule 2", "every downstream packet to a low-speed device behind a full-speed hub is preceded by a PRE packet"),
        PreambleGap => ("USB-P12", "USB 2.0 8.6.5 (hub setup interval)", "the idle between the PRE packet and the low-speed packet is at least four full-speed bit times"),
        SofNumber => ("USB-P13", "USB 2.0 8.4.3, 8.4.3.1", "the SOF frame number increments by one (modulo 2048) every frame; at high speed it is constant for the eight microframes of a frame"),
        // ---- X: transactions and toggles -------------------------------------------------------------------------------
        MissingHandshake => ("USB-X1", "USB 2.0 8.4.6.3 Table 8-6, 8.4.6.4, 7.1.19, 8.7.2", "after an error-free OUT / SETUP / PING token and error-free data on a non-isochronous endpoint the function answers with a handshake before the host's timeout (18 full-speed bit times, 816 high-speed bit times)"),
        MissingData => ("USB-X2", "USB 2.0 8.4.6.1 Table 8-4, 7.1.19, 8.7.2", "after an error-free IN token to the function's address the function answers (data, NAK or STALL) before the host's timeout"),
        HostNoAck => ("USB-X3", "USB 2.0 8.4.6.2 Table 8-5", "after an error-free data packet from the function on a non-isochronous IN transaction the host answers ACK before the function's timeout"),
        DataToggle => ("USB-X4", "USB 2.0 8.6.1, 8.6.2, 8.6.3, 8.6.4", "the data PID of a transaction is the complement of the previous one when that one was acknowledged, and the same as the previous one when it was not (NAK, STALL, timeout, lost ACK); a SETUP resets the sequence so that the data stage starts with DATA1"),
        IsoHandshake => ("USB-X5", "USB 2.0 8.5.5", "an isochronous transaction has no handshake phase"),
        IsoPid => ("USB-X6", "USB 2.0 8.5.5 note", "a full-speed isochronous data packet is DATA0 (a single-transaction high-speed isochronous endpoint also sends DATA0 only)"),
        SetupData => ("USB-X7", "USB 2.0 8.5.3, 8.6.1, 9.3", "the data phase of a SETUP transaction is a DATA0 packet with exactly eight data bytes"),
        SetupHandshake => ("USB-X8", "USB 2.0 8.4.6.4", "a function answers the data of a SETUP transaction with ACK only (never NAK or STALL)"),
        HandshakeKind => ("USB-X9", "USB 2.0 8.4.5, 8.4.6, Tables 8-4 to 8-6, 8.5.1, 8.5.2, 8.5.4", "the handshake is one the sender may return in that phase: function after OUT data ACK, NAK, STALL, and NYET only at high speed on a bulk or control endpoint (not an interrupt endpoint); after PING ACK, NAK, STALL (PING and NYET exist at high speed only); after IN token data, NAK, STALL; host after IN data ACK only"),
        StatusStage => ("USB-X10", "USB 2.0 8.5.3, Table 8-7", "the status stage of a control transfer is a zero-length DATA1 packet in the direction opposite to the data stage (device to host when there is no data stage)"),
        NakRate => ("USB-X11", "USB 2.0 8.5.1.1, Table 9-13; errata 2000-12-07 and 2002-05-28 (versioned: docs/ref/usb2/versions.md)", "a high-speed bulk or control OUT endpoint NAKs an OUT at most once per bInterval microframes and never when bInterval is 0 (before the errata a NAK to a PING counted too; windows slide, counted in SOFs, defined here)"),
        ZlpTermination => ("USB-X12", "USB 2.0 5.8.3 (a bulk transfer is complete when the endpoint transfers exactly the amount of data expected, or a packet shorter than wMaxPacketSize, or a zero-length packet), 5.5.3", "a bulk transfer that is not delimited by its length consists of maximum-size packets and a last packet shorter than wMaxPacketSize: when its length is a multiple of wMaxPacketSize (zero included) the last packet is a zero-length packet (host transfer log, `usb::xfer`)"),
        // ---- D: requests and descriptors -------------------------------------------------------------------------------
        DeviceDescriptor => ("USB-D1", "USB 2.0 9.6.1, Table 9-8", "a device descriptor is 18 bytes long with bDescriptorType 1 and bMaxPacketSize0 of 8, 16, 32 or 64 (64 at high speed)"),
        ConfigTotalLength => ("USB-D2", "USB 2.0 9.6.3, Table 9-10", "a configuration descriptor has bLength 9, bDescriptorType 2, bmAttributes with D7 set and D4..0 clear, and a wTotalLength equal to the length of the descriptor set the device returns"),
        EndpointDescriptor => ("USB-D3", "USB 2.0 9.6.6, Tables 9-13 and 9-14, 5.6.3; Audio 1.0 4.6.1.1 and MIDI 1.0 (the 9-byte form of an isochronous or bulk endpoint descriptor)", "an endpoint descriptor has bLength 7 (9 for the audio-class form of an isochronous or bulk endpoint, whose two extra bytes are not judged), bDescriptorType 5, bEndpointAddress with bits 6..4 zero, bmAttributes with bits 7..6 zero (bits 5..2 zero unless isochronous; usage type 11 reserved), wMaxPacketSize with bits 15..13 zero and bits 12..11 (additional transactions, Table 9-14) only on a high-speed isochronous or interrupt endpoint, bInterval 1..16 for isochronous and high-speed interrupt endpoints and 1..255 for full-/low-speed interrupt endpoints, and no isochronous endpoint with a non-zero wMaxPacketSize in alternate setting 0 (5.6.3)"),
        GetDescriptorLength => ("USB-D4", "USB 2.0 9.4.3", "the data returned to a GET_DESCRIPTOR request is the descriptor truncated to wLength bytes (never longer than wLength)"),
        SetAddressStatus => ("USB-D5", "USB 2.0 9.4.6", "a SET_ADDRESS request has wValue (the device address) of at most 127, wIndex 0 and wLength 0 (no data stage)"),
        BcdUsb => ("USB-D6", "USB 2.0 9.6.1, 9.6.2; errata 2002-05-28; LPM ECN section 3; Double Isochronous IN ECN (Table 9-1); USB CV 1.2.3, 1.2.4, 1.2.10, 1.2.120, TD 9.1, TD 9.18", "bcdUSB is a BCD number; a device operating at high speed reports 0200H (0201H / 0210H with the LPM ECN, 0220H for a directly connected inbox native eUSB2 device with Double Isochronous IN); a full- or low-speed device may report a USB 1.x value (0100H, 0101H, 0110H: a 1.1 device is not required to report 0200H, which the errata ask only of a device designed to 2.0); a device that answers GET_DESCRIPTOR(device_qualifier or other_speed_configuration) reports at least 0200H and its device_qualifier carries bcdUSB 02xxH; a BOS descriptor is returned only with bcdUSB of at least 0201H"),
        IadDescriptor => ("USB-D7", "Interface Association Descriptor ECN (descriptor type 0BH)", "an interface association descriptor is 8 bytes with a non-zero bInterfaceCount, and a device that uses one has device class / subclass / protocol EFH / 02H / 01H"),
        StringDescriptor => ("USB-D8", "Unicode ECN of 2005-02-21 (UTF-16LE), USB 2.0 9.6.7", "a string descriptor is of type 3 with bLength 2 + 2n and carries well-formed UTF-16LE (no unpaired surrogate)"),
        SetInterfaceRequest => ("USB-D9", "USB 2.0 9.4.10, Table 9-4; 9.1.1.5", "a SET_INTERFACE request has bmRequestType 01H, the alternate setting in wValue (at most 255), the interface in wIndex (at most 255) and wLength 0 (no data stage)"),
        // ---- L: line signalling and timing -----------------------------------------------------------------------------
        Sync => ("USB-L1", "USB 2.0 7.1.10", "a packet starts with the SYNC pattern: KJKJKJKK (low- and full-speed) or fifteen KJ pairs and KK (high-speed, 32 symbols as sent by the source)"),
        DataRate => ("USB-L2", "USB 2.0 7.1.11", "the data rate measured over the SYNC pattern is within the tolerance of the nominal rate: 1.5 Mb/s, 12 Mb/s, 480 Mb/s (tolerances defined here, see README)"),
        BitStuff => ("USB-L3", "USB 2.0 7.1.9, 7.1.9.1, 7.1.9.2", "no more than six consecutive ones in the NRZ data of a packet (a zero is stuffed after six), except in the high-speed EOP"),
        FsEop => ("USB-L4", "USB 2.0 7.1.13.2.1", "the SE0 of a low-/full-speed EOP lasts 160 to 175 ns (full-speed) or 1.25 to 1.5 us (low-speed); the J bit after it is not checked"),
        HsEop => ("USB-L5", "USB 2.0 7.1.13.2.2", "a high-speed EOP is eight identical symbols (NRZ 01111111, no stuffing), forty for an SOF, then the high-speed idle state"),
        ByteAlign => ("USB-L6", "USB 2.0 8.1, 8.3.4", "a packet contains a whole number of bytes after the stuffed bits are removed"),
        IpdMin => ("USB-L7", "USB 2.0 7.1.18.1, 7.1.18.2", "inter-packet delay at least 2 bit times (low-/full-speed, from the EOP J to the next SYNC) or 8 bit times (high-speed) between packets"),
        IpdResponse => ("USB-L8", "USB 2.0 7.1.18.1, 7.1.18.2", "a response (function or host) starts within 6.5 bit times (full-/low-speed function), 7.5 bit times (host) or 192 bit times (high-speed) after the packet it answers"),
        IpdHostPair => ("USB-L9", "USB 2.0 7.1.18.2 (THSIPDSD)", "a high-speed host sending two packets in a row leaves at least 88 bit times between them"),
        SofInterval => ("USB-L10", "USB 2.0 7.1.12; Phase-locked SOFs ECN (7.1.7.7, 10.2.3)", "SOF packets are 1.000 ms +- 500 ns (full-speed) or 125.0 us +- 62.5 ns (high-speed) apart, measured SYNC start to SYNC start; after a selective suspend the SOFs resume on the same frame grid (the gap is a whole number of intervals, each allowed its +- tolerance)"),
        ResetLength => ("USB-L11", "USB 2.0 7.1.7.5 (TDRST)", "reset signalling (SE0) lasts at least 10 ms"),
        DeviceChirp => ("USB-L12", "USB 2.0 7.1.7.5 step 4 (TUCH, TUCHEND)", "the device chirp K lasts at least 1.0 ms and ends at most 7.0 ms after the start of reset"),
        HostChirpWidth => ("USB-L13", "USB 2.0 7.1.7.5 step 6 (TDCHBIT)", "each host chirp K and J lasts 40 to 60 us, with no idle state between them"),
        HostChirpStart => ("USB-L14", "USB 2.0 7.1.7.5 step 6 (TWTDCH)", "the host starts its K-J chirp sequence within 100 us after the device chirp ends"),
        HostChirpEnd => ("USB-L15", "USB 2.0 7.1.7.5 step 6 (TDCHSE0)", "the host chirp sequence ends 100 to 500 us before the end of reset"),
        ResetRecovery => ("USB-L16", "USB 2.0 7.1.7.5 (TRSTRCY), 9.2.6.2", "the host does not address the device (non-SOF packet) until 10 ms after the end of reset"),
        ResumeHost => ("USB-L17", "USB 2.0 7.1.7.7 (TDRSMDN)", "host resume signalling (K) lasts at least 20 ms"),
        ResumeDevice => ("USB-L18", "USB 2.0 7.1.7.7 (TDRSMUP)", "device remote-wakeup resume signalling (K) lasts 1 to 15 ms, until the host takes over or it ends"),
        WakeIdle => ("USB-L19", "USB 2.0 7.1.7.7 (TWTRSM)", "a device generates remote-wakeup resume only after the bus has been idle for 5 ms"),
        ResumeRecovery => ("USB-L20", "USB 2.0 7.1.7.7 (TRSMRCY), 9.2.6.2", "the host does not address the device until 10 ms after the end of resume signalling"),
        HostGaveUp => ("USB-L21", "USB 2.0 7.1.19.1, 7.1.19.2, 8.7.2", "after a packet that expects a response the host waits at least 18 bit times (full-/low-speed) or 736 bit times (high-speed) before it sends anything else"),
    }
}
