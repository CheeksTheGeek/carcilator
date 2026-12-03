<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. -->
# USB 2.0 reference extraction

What `crates/usb` is written from. Rule catalogue (stable IDs, one row per checker rule, each with a negative test): `rules.md`
(generated from `crates/usb/src/rules.rs` and `utmi_rules.rs`, gated by `crates/usb/tests/catalogue.rs`).

## 0. Sources (downloaded to `/mnt/ssd/carc-models-specs/usb/`, outside git)

| Short name | Document | Status |
|---|---|---|
| USB 2.0 | `usb_20.pdf` from usb.org `usb_20_20250603.zip` (Universal Serial Bus Specification Revision 2.0, 2000-04-27, the base text; text copy `usb_20.txt`). The errata and ECNs are separate PDFs in the same zip and are **not** folded into it (8.5.1 still says a PING is answered "with a NAK or an ACK handshake"). Applied here: errata-092800 (a PING may also be answered STALL: rule USB-X9) and 2002_05_28 (bcdUSB 0200 also for full-/low-speed-only devices, 9.6.1: the device models, and a full-speed device answers GET_DESCRIPTOR(device_qualifier) with a request error). Folded in this pass (section 8 lists everything that was read and what each changed): the Phase-locked SOFs ECN (rule USB-L10). | primary, cited by section / table / figure |
| LPM ECN | `USB2_LinkPowerMangement_ECN[final].pdf` (in the same zip) | read for PID 0000B only: the LPM ECN names the one remaining reserved PID **EXT** (0000B, 2.1.1 / Table 2-1), so this library treats 0000B as a valid, unsupported PID and has **no** "reserved PID" rule |
| UTMI 1.05 | USB 2.0 Transceiver Macrocell Interface (UTMI) Specification v1.05, Intel, 2001-03-29 (`utmi.pdf`) | primary for the UTMI signals, 8/16-bit data path, LineState, OpMode, inter-packet budgets |
| USB3500 | Microchip / SMSC USB3500 datasheet DS00002103A (`usb3500.pdf`) | **secondary**, UTMI+ additions: 2-bit XcvrSelect, OpMode table, UTMI+ levels 0-3, chirp / reset / suspend sequences with UTMI+ signal settings (Tables 5-1, 6-3 to 6-7) |
| USB3300 | SMSC USB3300 datasheet rev 1.08 (`ulpi_phy_datasheet.pdf`) | **secondary**, ULPI 1.1 8-bit: TXD CMD / RXD CMD encodings (Tables 6.4, 6.5), register map |

**Not obtainable (gap, reported):** the UTMI+ specification (rev 1.0, 2004) and the ULPI specification (rev 1.1, 2004) themselves: the
usb.org / ulpi.org / Intel download URLs return 404 or are blocked; only a Scribd copy exists, which cannot be fetched or verified. Every
UTMI+ / ULPI statement below and in the code cites the datasheets above and says so. UTMI+ Level 0 (USB3500 Figure 1-2: "USB 2.0
peripherals only") is the UTMI of rev 1.05 plus the 2-bit XcvrSelect; this library follows UTMI 1.05 for Level 0 and the USB3500 datasheet
for what UTMI+ added.

The spec PDF's text extraction garbles figures; every number below comes from running text or tables, not from a figure.

## 1. Packets (chapter 8)

* Bit and byte order: fields go on the wire LSb first (8.1). A packet is SYNC, PID, fields, CRC, EOP.
* **SYNC** (7.1.10): low-/full-speed KJKJKJKK (3 KJ pairs and 2 K, 8 symbols); high-speed 15 KJ pairs and 2 K (32 symbols). In NRZ it is
  00000001 (FS/LS) and 31 zeros, 1 (HS). Hubs may shorten the HS SYNC by 4 bits per hub (not modelled: the library has no hubs).
* **PID** (8.3.1, Table 8-1): 4-bit type then its one's complement, bits PID0..PID3 first. Table 8-1 values (PID<3:0>):

  | Group | PID | Value | | Group | PID | Value |
  |---|---|---|---|---|---|---|
  | Token | OUT | 0001 | | Handshake | ACK | 0010 |
  | Token | IN | 1001 | | Handshake | NAK | 1010 |
  | Token | SOF | 0101 | | Handshake | STALL | 1110 |
  | Token | SETUP | 1101 | | Handshake | NYET | 0110 |
  | Data | DATA0 | 0011 | | Special | PRE / ERR | 1100 |
  | Data | DATA1 | 1011 | | Special | SPLIT | 1000 |
  | Data | DATA2 | 0111 | | Special | PING | 0100 |
  | Data | MDATA | 1111 | | Special | EXT (LPM ECN) | 0000 |

  The first two PID bits give the group (token 01, data 11, handshake 10, special 00 in PID<1:0>). A PID whose check field fails is
  ignored with the rest of the packet (8.3.1, Table 8-8). A valid PID for a transaction type the function does not support gets no
  response (8.3.1).
* **Token** (8.4.1, Figure 8-12): PID, ADDR 7 bits, ENDP 4 bits, CRC5 (IN, OUT, SETUP, PING); SOF (8.4.3, Figure 8-13): PID, 11-bit frame
  number, CRC5. SPLIT and the split-transaction tokens (8.4.2) are listed under "not modelled".
* **Data** (8.4.4, Figure 8-15): PID, 0..N bytes, CRC16. Maximum payload 8 (LS), 1023 (FS), 1024 (HS) bytes.
* **Handshake** (8.4.5, Figure 8-16): PID only; a handshake that does not end after one byte is invalid.
* **CRC5** (8.3.5.1): G = x^5+x^2+1 (00101B), seed all ones, the remainder is inverted and sent MSb first; residual 01100B. **CRC16**
  (8.3.5.2): G = x^16+x^15+x^2+1 (1000000000000101B), seed all ones, inverted, MSb first, residual 1000000000001101B. CRCs cover only the
  non-PID fields and are computed before bit stuffing (8.3.5).
* No worked CRC vectors appear in the specification; the KATs (`crates/usb/tests/kats.rs`) therefore use (a) the specification's residuals,
  (b) the generator polynomials computed bit-serially versus a table-driven form, and (c) vectors labelled "widely published" (not cited
  to a section): token 2D 00 10 (SETUP addr 0 ep 0), GET_DESCRIPTOR packet CRC16.

## 2. Line signalling (chapter 7)

* States (7.1.7): J, K, SE0 (and SE1, illegal). LS/FS idle is J; HS idle is both lines near 0 V (7.1.7.4.2). K starts a packet.
* **NRZI** (7.1.8): a 0 is a change of level, a 1 is no change. **Bit stuffing** (7.1.9): a 0 is inserted after six consecutive ones, from
  the start of SYNC (the final 1 of SYNC counts as the first one), also before the EOP if needed; seven ones in a received FS/LS packet are
  a stuff error (7.1.9.1). HS stuffs everywhere except the intentional errors in the EOP (7.1.9.2).
* **EOP** (7.1.7.4.1, 7.1.13.2.1): LS/FS: SE0 for two bit times then J for one bit time, then the drivers turn off; SE0 width from a
  transmitter 160-175 ns (FS) or 1.25-1.50 us (LS); a receiver accepts down to 82 ns (FS, TFEOPR) / 670 ns (LS, TLEOPR). HS (7.1.13.2.2):
  a bit stuff error is the EOP: NRZ byte 01111111 without stuffing (8 identical symbols after a transition), 5 bytes of 40 symbols for
  an SOF; then HS idle.
* **Rates** (7.1.11): HS 480.00 Mb/s +-500 ppm; FS 12.000 Mb/s, +-0.25 % for an FS-only function, +-500 ppm for HS-capable hosts / hubs /
  functions; LS 1.50 Mb/s +-1.5 %. Frame 1.000 ms +-500 ns, microframe 125.0 us +-62.5 ns (7.1.12).
* **Inter-packet delay** (7.1.18): LS/FS measured from the end of EOP (SE0 to J) to the next J to K: at least 2 bit times for a device and
  for the host; a function answers within 6.5 bit times (detachable cable, TRSPIPD1) or 7.5 (captive, TRSPIPD2), a host within 7.5 bit
  times. HS measured from the return to HS idle to the next leaving of idle: at least 8 bit times (THSIPDOD) when answering, 88 bit times
  host-to-host in a row (THSIPDSD), at most 192 bit times (THSRSPIPD1; +52 ns captive).
* **Timeouts** (7.1.19, 8.7.2): FS/LS: a device does not time out before 16 bit times and does before 18; the host waits at least 18 bit
  times before a new transaction. HS: no timeout below 736 bit times, must time out at 816 bit times.
* **Reset** (7.1.7.5): SE0 for at least 10 ms (TDRST); root-port resets 50 ms total (TDRSTR, not checked); a device treats SE0 above 2.5 us as
  reset (TDETRST); recovery 10 ms (TRSTRCY) before addressing. **HS detection handshake**: the HS-capable device drives chirp K for at
  least 1.0 ms (TUCH) ending no later than 7.0 ms (TUCHEND) after reset start; the host starts alternating chirp K/J within 100 us
  (TWTDCH), each 40-60 us (TDCHBIT), ending 100-500 us (TDCHSE0) before the end of reset; the device needs K-J-K-J-K-J (each at least
  2.5 us) and then enters HS within 500 us (TWTHS), otherwise falls back to FS 1.0-2.5 ms after its chirp (TWTFS). From a non-suspended HS
  state the device reverts to FS after 3.0-3.125 ms of idle (TWTREV) and samples the line 100-875 us later (TWTRSTHS).
* **Suspend / resume** (7.1.7.6, 7.1.7.7): suspend after 3.0 ms of idle; host resume K for at least 20 ms (TDRSMDN) ended by a LS-style EOP
  (FS) or a transition to HS idle (HS); device remote wakeup only after 5 ms idle (TWTRSM) for 1-15 ms (TDRSMUP); 10 ms resume recovery
  (TRSMRCY).
* **Low speed** (8.6.5): downstream LS packets are preceded by a PRE packet sent at full speed, then at least four FS bit times (hub setup
  interval) of idle; LS payload is limited to 8 bytes; interrupt and control only; no SOF.

## 3. Transactions and transfers (8.4.6, 8.5, 8.6)

* **Responses** (Tables 8-4, 8-5, 8-6): function on IN: corrupted token none; halted STALL; cannot send NAK; else data. Host on IN data:
  corrupted or cannot accept none; else ACK. Function on OUT in precedence: corrupted data none; halted STALL; sequence mismatch ACK (data
  discarded); accepted ACK; cannot accept NAK. SETUP (8.4.6.4): the function must accept and ACK, never NAK / STALL; a non-control endpoint
  ignores SETUP.
* **Bulk** (8.5.2) and **control** (8.5.3): token, data, handshake; control = SETUP (DATA0, 8 bytes, ACK), optional data stage starting with
  DATA1 and alternating, status stage zero-length DATA1 in the opposite direction (Table 8-7). **HS PING** (8.5.1): bulk OUT / control data
  endpoints answer NYET when they accepted data but have no room for another packet, and the host then polls with PING (answers ACK / NAK /
  STALL). **Interrupt** (8.5.4): like bulk with toggles (LS allowed). **Isochronous** (8.5.5): token and data only, no handshake, no retry;
  FS sends only DATA0.
* **Data toggle** (8.6): the transmitter toggles only on ACK, the receiver toggles only when it accepts data with the matching PID; a lost ACK
  makes the transmitter resend the same PID and the receiver ACKs and discards it (Figure 8-47). SETUP initialises both to DATA1 for the
  data stage (8.6.1).
* **Error recovery** (8.7): corrupted packets are ignored and cause a timeout at the other end; after a corrupted FS data packet the host
  waits 16 bit times for idle (false EOP, 8.7.3).
* **Split transactions** (8.4.2, ch. 11), recorded as rules only: a SPLIT special token (PID 1000B, 8.4.2) precedes the normal token of the
  full-/low-speed transaction and has fields Hub Addr (7 bits, the hub's USB address), SC (0 start-split SSPLIT, 1 complete-split CSPLIT),
  Port (7 bits), S (0 full speed, 1 low speed; for full-speed isochronous OUT start-splits S and E give Table 8-2: 10 beginning, 00 middle,
  01 end, 11 all of the payload), E / U (E must be 0 for bulk / control / interrupt and isochronous IN; U is reserved zero in a CSPLIT),
  ET (2 bits, Table 8-3: 00 control, 01 isochronous, 10 bulk, 11 interrupt), CRC5 (Figures 8-10 to 8-12). Rules a split checker would
  hold (not implemented): the SPLIT token is followed by a token with the full-/low-speed device address and endpoint; a CSPLIT follows
  an SSPLIT of the same hub / port / ET in a later microframe; ERR is returned only by a high-speed hub; NYET is the hub's answer while the
  full-/low-speed transaction is not complete; MDATA marks a split data packet that continues. They are **not modelled and not checked**
  (gap): the PIDs SPLIT / ERR / MDATA are decoded (SPLIT as "unsupported") and only the high-speed-only PID rule USB-P2 applies.

### 3.1 Zero-length packet termination and SET_INTERFACE of any interface (added with the class device work)

* **ZLP (5.8.3).** A bulk transfer ends when the endpoint has moved the expected amount, a packet shorter than wMaxPacketSize, or a zero-length
  packet. `Host::bulk_out_term` / `bulk_in_term` send / read a transfer that is ended by a short packet (a zero-length packet when the length is a
  multiple of wMaxPacketSize, zero included) and write a `usb::xfer::XferRec` (the packet sizes) to `Host::xfer_log`; **USB-X12** (`usb::xfer::check`)
  judges that log (the bus alone cannot tell a transfer of 512 bytes from the first half of a longer one). The loopback device model echoes a
  zero-length packet after a message that ended with one (`Device`, and `usb_dev_utmi.sv` for the RTL); `HostCfg::zlp_omit` is the negative.
  `PhyBus::report` / `Bus::report` hand the violations to the bus checker, so `tools/usb/run_all.sh` has the runs `+USB_ZLP` (PASS, counter `zlp`)
  and `+USB_ZLP +USB_HFAULT=4` (`FAIL:USB-X12`).
* **SET_INTERFACE (9.4.10, 9.1.1.5).** `Descriptors::two_if` gives the device model a second interface (the isochronous endpoints are alternate setting 1
  of interface 1); `Host::set_interface_n(interface, alt)` restarts the data toggles of that interface setting's endpoints and rebuilds the endpoint
  table from the active alternate settings (`desc::parse_interfaces`); the checker resets exactly those endpoints (the other interfaces' sequences
  continue: a device that initialises another interface's toggles is USB-X4, as is one that keeps its own). **USB-D9** judges the request itself
  (bmRequestType 01H, wLength 0, wValue and wIndex one byte).
* **USB-D3** accepts the 9-byte audio-class form of an isochronous or bulk endpoint descriptor (Audio 1.0 4.6.1.1, MIDI 1.0: bRefresh and bSynchAddress
  follow); the two extra bytes are not judged.
* `DevExt` (`usb::device`): a packet-level device behind the `Device` shell, used by the class device models of `crates/usbclass` (`PktDev`).

## 4. Standard requests and descriptors (chapter 9)

* Setup data (Table 9-2): bmRequestType (bit 7 direction, bits 6..5 type, 4..0 recipient), bRequest, wValue, wIndex, wLength (8 bytes).
* Table 9-4 request codes: GET_STATUS 0, CLEAR_FEATURE 1, SET_FEATURE 3, SET_ADDRESS 5, GET_DESCRIPTOR 6, SET_DESCRIPTOR 7,
  GET_CONFIGURATION 8, SET_CONFIGURATION 9, GET_INTERFACE 10, SET_INTERFACE 11, SYNCH_FRAME 12. Table 9-5 descriptor types: DEVICE 1,
  CONFIGURATION 2, STRING 3, INTERFACE 4, ENDPOINT 5, DEVICE_QUALIFIER 6, OTHER_SPEED_CONFIGURATION 7, INTERFACE_POWER 8. Feature
  selectors (Table 9-6): ENDPOINT_HALT 0, DEVICE_REMOTE_WAKEUP 1, TEST_MODE 2.
* Descriptors: device (9.6.1, Table 9-8, 18 bytes), configuration (9.6.3, Table 9-10, 9 bytes + wTotalLength covers everything returned),
  interface (9.6.5, Table 9-12, 9), endpoint (9.6.6, Table 9-13, 7), string (9.6.7), device_qualifier (9.6.2, 10 bytes).
* GET_DESCRIPTOR returns at most wLength bytes (9.4.3). SET_ADDRESS (9.4.6): the address takes effect after the status stage; the device has
  a 2 ms recovery (9.2.6.3) and must complete the status stage within 50 ms; other no-data requests 50 ms, first data packet 500 ms
  (9.2.6.4); 10 ms reset / resume recovery (9.2.6.2).
* Device states (9.1.1, Table 9-1): Attached, Powered, Default, Address, Configured, Suspended. Enumeration: reset, GET_DESCRIPTOR(device, 8
  bytes at 64 / 8 max packet), SET_ADDRESS, GET_DESCRIPTOR(device, 18), GET_DESCRIPTOR(configuration), SET_CONFIGURATION (9.1.2).

## 5. UTMI / UTMI+ (UTMI 1.05; UTMI+ from USB3500, secondary)

* Clock (4.1.1): 60 MHz with the 8-bit data path, 30 MHz with the 16-bit path (DataBus16_8 sampled on the negation of Reset, Table 7).
  The PHY drives CLK; "defined here": in this library CLK is an input the testbench generates (the foreign module is clocked by it).
* System signals (Table 1): Reset, XcvrSelect (UTMI+: 2 bits: 00 HS, 01 FS, 10 LS, 11 LS preamble), TermSelect (0 HS, 1 FS), SuspendM (low =
  suspend), LineState[1:0] (00 SE0, 01 J, 10 K, 11 SE1), OpMode[1:0] (00 normal, 01 non-driving, 10 disable bit stuffing and NRZI, 11
  reserved). LineState in HS: idle reads SE0 / squelch, packet activity reads J (4.1.4.2, 4.1.4.3).
* Transmit (Table 4): DataIn[7:0] (+ [15:8] and TXValidH in 16-bit mode), TXValid (assert starts SYNC, negate starts EOP), TXReady (load data
  on the CLK where TXValid and TXReady are high; hold DataIn while TXReady is low). The link sends the PID as the first byte and the CRC as the
  last data bytes: **the PHY adds SYNC, bit stuffing, NRZI and EOP; the CRC comes from the link**. Max TX start delay: HS 8-16 bit times,
  FS 10 CLKs (8-bit, 60 MHz), 5 CLKs (16-bit, 30 MHz).
* Receive (Table 5): DataOut, RXValid (+RXValidH), RXActive (set at SYNC detection, cleared at idle: HS 3-8 CLKs after idle, FS within 2 CLKs
  of the FS idle; negated at least 1 CLK (HS) / 4 CLKs (FS) between packets), RXError (forces RXValid low on the next CLK). The PHY strips
  SYNC and EOP, the first byte is the PID, CRC bytes are passed up.
* Timing budgets (6.4): HS receive end delay 22-63 bit times (3-8 CLKs); FS: 40 CLKs per byte at 60 MHz (5 per FS bit), RX end delay 17-18
  CLKs, TX start 1-10 CLKs, link decision 7-19 CLKs for the 6.5-bit-time limit.
* Speed negotiation as seen at the pins (USB3500 6.5-6.9, Tables 6-5 to 6-7, Table 5-1 modes): reset detected as LineState SE0; HS device:
  XcvrSelect/TermSelect go to FS then, for the chirp, XcvrSelect = HS, TermSelect = FS, OpMode = 10, TXValid with DataIn 0x00 for the chirp K
  (the link counts 66000 CLKs for 1 ms at 60 MHz); chirp K-J-K-J-K-J seen as LineState alternating K / J; then TermSelect = HS and OpMode =
  normal. A host PHY in HS mode drives chirp K / J with OpMode 10 and TXValid.
* Interface timing of the PHY pins (USB3500 Table 4-6, secondary): output delay (DATA, RXValid, RXActive, RXError, LineState, TXReady) 2-5 ns
  after the rising CLK, setup of the link outputs before the edge 5 ns (minimum), hold 0 ns. The models are cycle-based and do not simulate
  these analog-style delays.
* Interface rules for the pins are `UTMI-U*` in `rules.md`.
* **ULPI** (USB3300 datasheet 6.1.5, 6.1.6, secondary): 12 pins (CLK, DATA[7:0], DIR, NXT, STP); the link sends TXD CMD bytes (Table 6.4):
  00 idle, 01 + 00PPPP transmit with PID PPPP (NOPID 01000000), 10 + addr register write, 11 + addr register read; the PHY sends RXD CMD (Table
  6.5: [1:0] LineState, [3:2] VBUS state, [5:4] RxActive/RxError, [6] ID) when DIR is low and LineState changes, or during receive when NXT is
  low. USB3300 Table 6.1 (ULPI signals): CLKOUT (PHY output, 60 MHz), DATA[7:0] (bidirectional, owner set by DIR), DIR (PHY output: high = the PHY
  drives DATA), NXT (PHY output: throttles TX data / marks RX data), STP (link input, one cycle: end of a transmit, or stop); each DIR change
  inserts one turn-around cycle. Table 6.2 timing: setup (control, data in) 5.0 ns, hold 0 ns, output delay 2.0-5.0 ns, all to the rising
  CLKOUT. **The ULPI attach was not delivered** (optional; the ULPI specification could not be obtained, the datasheet above is the only
  source and was only read for the command encodings).

## 6. What is checked, and what is not

Checked: everything in `rules.md`. **Not checked / not modelled (gaps):** split transactions and transaction translators (TT) as sequences
(8.4.2, 8.5, ch. 11); hubs and their repeater / babble / LOA behaviour (7.1.14, 8.7.4, 11.2.5); electrical characteristics (7.1.1-7.1.7.3,
7.3: rise / fall times, eye masks, DC levels, TDDIS / TDCNN connect and disconnect timing; the test modes 7.1.20 are event-checked in section 9); high-bandwidth isochronous
DATA2 / MDATA sequencing (5.9.1, only the PID speed rule); the global-suspend / VBUS power states (the selective suspend, host and remote-wakeup resume and a bus reset from the
high-speed state are modelled and checked, section 7.12; LPM / L1 is event-checked in section 9); the 50 ms / 500 ms request-processing limits (9.2.6, models respond
immediately); root-port 50 ms total reset (TDRSTR); receiver tolerances (dribble, 82 ns SE0).

## 7. Defined here (choices the specification leaves open)

1. Time base: bit times are rational (LS 1e12/1.5e6 ps, FS 1e12/12e6, HS 1e12/480e6; the 60 MHz clock 1e12/60e6 ps); the edge of bit n is
   `n * 1e12 / rate` rounded once, never an accumulated rounded period (so the HS edge error stays under 0.5 ps).
2. Data-rate tolerances of rule L2 (7.1.11 gives them per device class, the checker cannot know the class): HS +-500 ppm, FS +-2500 ppm,
   LS +-15000 ppm; measured over the SYNC pattern.
3. Rule L1 (SYNC) checks the 32-symbol HS SYNC as sent by the source (hubs may shorten it).
4. Rule L21 uses the *minimum* no-timeout bound (18 FS / 736 HS bit times) as the earliest moment a host may give up; the host model itself
   waits 18 FS / 816 HS bit times; X1 / X2 use the 18 / 816 maximum (the response window): a response between the minimum and maximum
   bound is a late response (L8), not a missing one.
5. Rule L8's 6.5 bit time (function) / 7.5 (host) / 192 (HS) are measured at the connector of a directly attached device (no cable, no hubs).
6. No timer is shortened: reset is 10 ms (TDRST), the device chirp 1.5 ms (>= 1.0 ms), the host chirps 50 us (40-60 us), the host's reset
   recovery 10 ms (TRSTRCY), SET_ADDRESS recovery 2 ms: every run reports the spec values (the Carcilator E2E runs ~25 ms of bus time).
7. The checker's address tracking: it follows SET_ADDRESS (status stage ACKed) of the one device it watches; tokens to other addresses are
   ignored. It also learns endpoint types and wMaxPacketSize from the configuration descriptor it sees.
8. PHY model timing (UTMI, `utmi.rs`): TX start delay 2 CLKs at 60 MHz (1 CLK at 30 MHz); RXActive rises 3 CLKs after the SYNC has ended
   and falls 4 CLKs (HS, 60 MHz) / 2 CLKs (HS 30 MHz, FS) after the end of the packet; RXValid per byte (word) from the exact stuffed bit
   timeline, so RXValid has gaps where bits were stuffed; TXReady is low while the serializer holds more than 8 bits (the SYNC and the
   stuffed bits), so the link sees realistic stalls; LineState: J at FS idle, SE0 in reset and at HS idle, J while an HS packet is on the
   wire, the waveform (2 CLKs late) during an FS packet, K / J during chirps. CLK is an input of the foreign module.
9. The device functions: the Rust `Device` and the RTL device controller (`rtl/usb_ref/usb_dev_utmi.sv`) have the same function: a bulk
   loopback (OUT 1 -> FIFO -> IN 1: 1 KiB in the Rust model, 2 KiB in the RTL; NAK when full / empty, at high speed PING and NYET), an
   interrupt IN endpoint (2, an 8-byte counter that advances with every acknowledged poll), an isochronous loopback (OUT 3 / IN 3, only
   in alternate setting 1 of the interface: 5.6.3 forbids isochronous endpoints with a payload in the default setting), per-direction
   endpoint halt with the toggle reset of CLEAR_FEATURE, GET_STATUS of the device (remote wakeup) and of an endpoint (halt),
   SET_FEATURE(DEVICE_REMOTE_WAKEUP), SET / GET_INTERFACE, and a vendor register file (OUT request 0x10 with a multi-packet data stage,
   IN request 0x11 reads it back; vendor request 0x13 arms the remote wakeup). The RTL FIFO takes a packet only when it has room for a
   maximum-size one plus the two CRC bytes it writes speculatively and answers NYET at high speed when it no longer has room for the
   next one; a CDC-ACM-like echo function was not built.
10. Host model gaps (defined here): FS 4 bit times between host packets and before the host's ACK; HS 100 bit times between host packets
    (>= 88) and 24 before the ACK; 3 retries on timeout / corrupted response; 400 NAKs per transaction; the host waits 18 FS / 816 HS bit
    times for a response (the maxima); the 20 us start-up pause of the E2E program.
11. The reference link's reset / chirp timing (`RustLink`, the RTL): reset recognised after 3 us of SE0, chirp K 120 us later for 1.5 ms,
    listens 2 ms for K-J-K-J-K-J, full-speed fallback otherwise.
12. Suspend and resume (7.1.7.6, 7.1.7.7): the host stops its SOFs and leaves the bus idle (the frame timer keeps running); the devices
    (the Rust `RustLink`, the RTL) suspend after 3.1 ms of idle: a high-speed device first reverts to full speed (TWTREV 3.0 - 3.125 ms) and
    samples the line 100 us later (J: suspend, SE0: reset); SuspendM goes low. Host resume: K for 22 ms (>= 20 ms), a low-speed EOP
    (SE0 for two low-speed bit times), then idle (a high-speed device returns to the HS termination at the end of K), the SOFs restart on
    the old grid and the host leaves the device alone for 10.1 ms. Remote wakeup (enabled by SET_FEATURE, armed by vendor request 0x13):
    after 6 ms of idle the device drives K for 3 ms (the chirp-K mechanism of UTMI: XcvrSelect 00, TermSelect 1, OpMode 10, TXValid with
    DataIn 0; UTMI-U5 accepts this combination) and the host takes over after 2 ms of it, driving K for 22 ms; so rules L17 (host K >= 20 ms),
    L18 (device K 1 - 15 ms), L19 (idle >= 5 ms before the wake K) and L20 (10 ms recovery) run on generated signalling; the checker counts
    the K segments it judged (`resumes_host`, `resumes_dev`) and the end-to-end runs print them. A K segment of 20 us or more outside a bus
    reset is resume signalling (no packet has a K state longer than a 7-bit run). The reset from the high-speed state needs the 3.1 ms of
    idle before the device chirps (chirp start 3.22 ms after the reset began, still before the 7.0 ms limit of L12).
13. The `Phy` presents HS idle as SE0 only while the link has the HS configuration (XcvrSelect 00 and TermSelect 0); after the link
    reverted to full speed for a suspend it reads J.

## 8. Errata and ECNs of the 2025-06-03 package: what was read and what it changed

The zip holds the base text (`usb_20.pdf`) and separate errata / ECN PDFs, none folded into the base text. Every PDF below was converted
with `pdftotext -layout` and read (the summary and the specification-change section); "changes a rule" means a checker rule, a model or
this reference changed because of it.

| Document | Subject | Changes a rule? |
|---|---|---|
| `errata-092800-1207001.pdf` | PING may be answered STALL (8.5.1); a NAK to an OUT is "unusual" while a NAK to a PING is not (8.5.1.1); Figure 8-27 corrected; hub-class bInterval values | yes, before this pass: USB-X9 allows STALL after PING. The 8.5.1.1 clarification: no rule (the NAK rate limit of a bInterval is not checked, README section 6) |
| `2002_05_28_errata.pdf` | bcdUSB 0200 for full-/low-speed-only devices; a full-speed device answers GET_DESCRIPTOR(device_qualifier) with a request error (9.6.1); bulk / control OUT bInterval is the maximum NAK rate (Table 9-13); hub / TT items | yes, before this pass: the device models. USB-D3 does not check the HS bulk OUT bInterval (0 .. 255, any value) |
| `USB 2.0 Phase-Locked SOFs ECN.pdf` | after a selective suspend the SOFs continue on the frame grid they had before (7.1.7.7, 10.2.3); not required across a global suspend | **yes: USB-L10** now also checks that the gap between the last SOF before a suspend and the first after it is a whole number of intervals (each interval allowed its tolerance); the host model keeps its frame timer running across `suspend()` / `resume()`; a bus reset restarts the grid (the checker forgets the SOF history at the end of reset) |
| `USB2_LinkPowerMangement_ECN[final].pdf`, `USB2-LPM-Errata-final.pdf` | LPM: EXT token (PID 0000B), L1 sleep / resume, BESL, the USB 2.0 Extension descriptor | PID 0000B is valid and unsupported (README section 0); L1 itself is not modelled (gap, section 6) |
| `USB 2.0 Double Isochronous IN ECN.pdf` | directly connected inbox eUSB2 devices: up to 6 transactions per microframe on a high-bandwidth isochronous IN endpoint, DATA2 / DATA1 / DATA0 sequencing | no: eUSB2 only; high-bandwidth DATA2 / MDATA sequencing is not modelled (section 6) |
| `InterfaceAssociationDescriptor_ecn.pdf` | descriptor type 0BH, device class EF / 02 / 01 | no: the descriptor walk of USB-D2 accepts any descriptor length, no IAD is generated |
| `ECN for Core Spec TEST_MODE selector values.pdf` | TEST_MODE selectors 06H, 07H (OTG / embedded host) | no: test modes are not modelled (section 6) |
| `UnicodeECN.pdf` | string descriptors are UTF-16LE | no: the device models use UTF-16LE (`Descriptors::string`), string contents are not checked |
| `Suspend Current ECN.pdf`, `Connect Timing ECN.pdf`, `USB 2.0 DCR ECN.pdf`, `5V Short Circuit Withstand ECN.pdf`, `USB 2.0 ECN VBUS Max Limit.pdf`, `Device Capacitance ECN.pdf`, `resistor_ecn.pdf`, `USB 2 0 Material Change ECN.pdf` | electrical limits, attach timing, suspend current (2.5 mA), cable / connector materials | no: electrical; the models have no analog layer (section 6) |
| `ecn1-usb20-miniB-revd.pdf`, `rnd_chmfr_ECNFINAL.pdf`, `Micro-USB_final/*` | mini-B / micro connectors and cables | no: mechanical |
| `HSIC_ECN_21May2012.pdf`, `Disconnect_Supplement_HSIC_v1.0_18Sep2013.pdf`, `High Speed Inter-Chip_1_0 final.pdf`, `Inter-Chip USB Supplement to the USB 2.0 Specification_1.0.pdf`, `USB 2.0 eUSB2 Repeater ECN.pdf` | HSIC, IC_USB, eUSB2 repeaters: other physical layers | no: out of scope (UTMI+ Level 0 USB 2.0 only) |
| `USB OTG and Embedded Host/*` | OTG 2.0 / embedded host supplements | no: not modelled |

## 9. The extension protocols (2025 bundle, second pass)

`ecn-audit.md` (generated by `cargo test --release -p usb --test catalogue` with `USB_WRITE_CATALOGUE=1`) lists every document of the bundle as
applied (A) or not applicable (N) with the rules each one produced; `versions.md` lists every rule whose limit moved between revisions
(`crates/usb/src/rev.rs`: `Rev` is a set of `Ecn` flags, `HISTORY` the base text and each change, like the DFI version history). This supersedes the
"Changes a rule?" column of section 8 where they differ.

| Module (`crates/usb/src`) | Rules | Source | Twin / bench (mode) | RTL (`rtl/usb2x_ref`) |
|---|---|---|---|---|
| `connect.rs` | USB-C1 - C6 | Connect Timing ECN + Update, Suspend Current ECN | through the BC bench | `bc_pd.sv` |
| `lpm.rs`, `lpm_sim.rs` | LPM-1 - 21 | LPM ECN + errata (BESL, HIRD table X-X1) | `LpmBench` (1) | `lpm_dev.sv` |
| `tm.rs` | TM-1 - 13 | USB 2.0 7.1.20, 9.4.9, errata 2000 / 2002, TEST_MODE selectors ECN, EHSET 1.01 | `TmBench` (2), `EhsetBench` (7) | `tm_dev.sv`, `ehset_host.sv` |
| `hsic.rs`, `hsic_sim.rs` | HSIC-1 - 20 | HSIC 1.0, HSIC ECN, Disconnect Supplement | `HsicBench` (3) | `hsic_dev.sv` |
| `bc.rs` | BC-1 - 12 | Battery Charging 1.2 + errata | `BcBench` (5) | `bc_pd.sv` |
| `otg.rs`, `otg_sim.rs` | OTG-1 - 19 | OTG and EH supplement 2.0 (1.1a), Device Capacitance ECN | `OtgBench` (6) | `otg_b.sv` |
| `eusb2.rs`, `eusb2_sim.rs`, `eusb2_hs.rs` | EUSB-1 - 29 | eUSB2 1.2, its two ECNs, the eUSB2 repeater effects ECN, Double Isochronous IN ECN, eUSB2 V2.0 | `EusbBench` (4), `EusbHsBench` (8) | `eusb2_port.sv`, `eusb2_hs.sv` |
| `eusb2_rsm.rs`, `eusb2x_bench.rs` | EUSB-30 - 37 | eUSB2 1.2 chapter 5 (5.2 - 5.4: 31 states, 36 events, `TABLE`) | `RsmBench` (9) | `eusb2_rep.sv` + generated `eusb2_rep_tbl.svh` |
| `eusb2_l0.rs`, `eusb2_l0_bench.rs` | EUSB-38 - 44 | eUSB2 1.2 4.2.3 (digital ping, disconnect detect), 3.3.3 (glitch filtering), 3.2.1 / 3.3.1 (EOP forms) | `L0Bench` (10) | `eusb2_l0.sv` |
| `eusb2_hsw.rs`, `eusb2_hsw_bench.rs` | EUSB-45 - 49 | eUSB2 1.2 3.2, 4.2.3.3 (HS packets as waveforms, analog ping); USB 2.0 7.1.8 - 7.1.13, 8.1 - 8.3 | `HswBench` (11) | `eusb2_hsw.sv` |
| `eusb2_v2.rs`, `eusb2_v2_bench.rs` | EUSB-50 - 53 | eUSB2 V2.0 3.7.5, 3.8.5, 3.8.6, 3.9.3, 3.9.4 (compliance mode, Table 3-19) | `V2Bench` (13) | `eusb2_tp.sv` |
| `otg_a.rs`, `otg_a_sim.rs`, `otg_a_bench.rs` | OTG-20 - 27 | OTG and EH 3.0 supplement 6.1 - 6.4, 5.4; OTG 2.0 7.1, 5.2.3 (the A-device machine) | `OtgABench` (12) | `otg_a.sv` |

Run everything with `tools/usb2x/run_all.sh` (one Carcilator build per configuration, 20-seed sweep included, `FAIL:<rule>` fault runs pass only when the
run's own rule id is the one reported and nothing else); `cargo test --release -p usb` runs the negatives (one clean twin and one defective twin per
rule, exhaustive over the rule enum), the ps-exact limit tests and the same benches against the Rust twins.

Gate of the third pass (final tree): `tools/usb2x/run_all.sh` (20 seeds): 501 of 501 runs match, 14 configurations (the new ones: `otga` mode 12, `eusb2rep` 9, `eusb2l0` 10, `eusb2hsw` 11,
`eusb2tp` 13; every new rule has a `FAIL:<rule>` run that reports exactly its ID); `tools/usb/run_all.sh`: 34 of 34; mutation: `mutation-report.md` (1288 mutants, 0 unexplained).

Defined here (the digital-event interfaces of the analog / unspecified parts):

* LPM, TM, HSIC, BC: as listed in the module headers; the BC comparator outputs (D+ below VLGC, D- / D+ above VDAT_REF) and the sources are events.
* OTG (`otg.rs`): VBUS valid (VOTG_SESS_VLD), SE0, the pull-ups, bus idle and the ADP capacitance (nF) are events. SRP by VBUS pulsing stays out
  of the model because the supplement says so: OTG 2.0 5.1.4 "The VBUS pulsing method of SRP defined in previous revisions of the supplement is no
  longer supported."; the OTG 3.0 supplement 2.4.2 points to the data-line pulsing SRP of OTG 2.0 only.
* OTG A-device machine (`otg_a.rs`): the OTG and EH 3.0 supplement 6.1 - 6.2 as the pair (USB 2.0 state, USB 3.0 state) with 9 + 16 states, the
  timers of 6.4.6 and the Role Swap Protocol of 5.4; the checker holds the transition function `next` (the reference), the twin `ADevice` and
  `rtl/usb2x_ref/otg_a.sv` are two implementations of the supplement's text that the scenarios and a random sweep compare cycle by cycle. **TA_BCON_SDB
  is 2.5 microseconds**: the text of the package loses the Greek mu ("2.5 s"; the previous pass read 2.5 ms), the rendered PDF page of
  `USB_OTG_and_EH_2-0-version 1_1a.pdf` (page 41, Table 5-1) shows "2.5 us", consistent with TB_ACON_DBNC 2.5 us. Defined here: the priorities between
  transitions whose conditions can hold together (all-states transitions, exits to a_wait_vfall / a_vbus_err, then the state's own list in the
  order of the supplement), the choice of the LTSSM timer sub-state (`POLL_SUB`, `REC_SUB`), the recovery timer running only in Recovery, a_wait_bcon held
  (and its timer restarted) while a SuperSpeed session is active, one percent after a single timer value, a3_ds_resetting conn_stat not judged (Figure 6-2
  shows TRUE, 6.2.9 says FALSE).
* eUSB2 repeater state machines (`eusb2_rsm.rs`): the decoded digital events are defined here (Port Reset, Repeater Configuration, control messages,
  SOResume / SOWake, the pull-up and SE0 at the USB 2.0 port, the chirps, EOReset, packet start / end, the wake / resume timers); an event that is not in
  the exit list of a state leaves it; Reset.Chirp is four stages (device chirp, device chirp ended, host chirp, chirp done) as Figures 5-7 and 5-13 show.
  The RTL transition function is generated from `TABLE` (`eusb2_rep_tbl.svh`, checked by `tests/eusb2_rsm.rs`).
* eUSB2 L0 (`eusb2_l0.rs`): the pulse widths allow the 0.25 percent data rate tolerance of USB 2.0 for the UI; the ping window is measured from the pin edges
  (EOP edges E, t0, t1, t2); an EOResume of an FS link has LS EOP timing (3.3.6.1) so its pulses are 1 LS UI.
* eUSB2 HS waveforms (`eusb2_hsw.rs`): the levels J / K / eSE0 driven / idle of the differential pair stand for the HS port pair; widths are whole HS UI within
  500 ppm; the EOP is a run of 8 UI (the trailing run of equal symbols); the entry strobe is judged by EUSB-15, the eSE0 drive by EUSB-13.
* eUSB2 V2.0 compliance (`eusb2_v2.rs`): the wire bits are those before NRZI; TP(1)'s 3 million bits are counted after stuffing; TP(0) alternates 0, 1 from 0;
  PRBS7 is G(X) = X7 + X6 + 1 with seed 7Fh; a read of d7 / Error Count follows the PHY's update within 4 bit times; the SYNC of a pattern is the 40 bit HSx SYNC and
  its EOP 8 bit times. The analog parts of 3.7 / 3.8 (swing, de-emphasis, CTLE, the eye, jitter tolerance, the margining offsets "vendor specific") are not digital.
* eUSB2: one tick of the port bench is a quarter of a FS UI (20.833 ns; the bench computes its times as n * 62500 / 3 ps, exact), the HS bench a half HS UI. The
  response of the RTL starts one tick after the clock edge (20.8 ns, inside TD = 25 ns). `Intent` events mark what a pin pattern is where the pins alone do not
  say (Configuration, strobe, a CM corrupted on the line); SOResume / SOWake are recognised from the eSE1 followed by K. HS packets of the repeater (mode 8), HSx packets,
  HS disconnect reports and HS entry of mode 8 are structured events; the native HS path of mode 11 is a waveform. The first forwarded SYNC bit "of any UI" is a partial bit of one tick;
  a partial J is a violation with the Repeater HS SYNC ECN. The HS disconnect eSE1 minimum of 50 HS UI (the receive-window maximum) is the transmit
  minimum chosen here. The HSx rules apply only with eUSB2 V2.0 (`Ecn::Eusb2V2`); `scramble` reproduces the sequence FF 17 C0 14 B2 E7.

HSIC electrical table (HSIC 1.0 section 4), what is digital and what is not:

| Parameter | Digital-checkable? | Where |
|---|---|---|
| FSTROBE 239.988 - 240.012 MHz (240.12 with the ECN) | yes: measured over a packet | HSIC-6 |
| receiver DATA setup / hold 300 ps (365 ps setup with the ECN) | yes: edge times at the pins | HSIC-7 |
| Tslew 0.60 * VDD min, 1.2 V/ns max (30 % - 70 %) | yes: the 30 % / 70 % crossing times of an edge | HSIC-19 |
| VDD 1.1 - 1.3 V | yes, as the voltage an edge is judged with | HSIC-20 |
| keepers (disabled / enabled one strobe period after non-IDLE / IDLE) | yes | HSIC-8 |
| VIL / VIH / VOL / VOH, drive strength 40 - 60 ohm, keeper current 20 - 70 uA, input impedance, CL 3 - 14 pF, TI 45 - 55 ohm, TL 10 cm | no: static analog quantities of the driver, the pad and the board: the digital model has no voltage / current / impedance domain, and a bench that invented values would test its own invention |
| TS 15 ps trace propagation skew between STROBE and DATA | no: a property of the board (the lengths of two traces), not an event; its effect on the receiver is HSIC-7 |
| jitter and duty cycle | no: "not separately specified parameters, they are incorporated into the values in the table above" (Note 2): setup, hold and FSTROBE carry them |

Gaps: the analog electrical chapters of eUSB2 (7: eye, jitter, rise / fall times, 7.1 - 7.3) and of V2.0 (3.7 - 3.8: swing, de-emphasis, CTLE, eye test,
jitter transfer, the margining offsets) are not digital behaviour and are not modelled; only the register encodings (EUSB-23) and the compliance-mode behaviour
(EUSB-50 - 53) are. The hybrid repeater (Appendix B) is checked only as the 8-bit SYNC consumption of EUSB-24. The per-state eUSB2 repeater machines are
checked at the digital-event level (EUSB-30 - 37): the pin-level decode of those events from the single-ended signalling is EUSB-1 - 23 and the HS path EUSB-24 - 29, 45 - 49.
