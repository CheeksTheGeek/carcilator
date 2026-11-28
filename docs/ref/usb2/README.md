<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. -->
# USB 2.0 reference extraction

What `crates/usb` is written from. Rule catalogue (stable IDs, one row per checker rule, each with a negative test): `rules.md`
(generated from `crates/usb/src/rules.rs` and `utmi_rules.rs`, gated by `crates/usb/tests/catalogue.rs`).

## 0. Sources (downloaded to `/mnt/ssd/carc-models-specs/usb/`, outside git)

| Short name | Document | Status |
|---|---|---|
| USB 2.0 | `usb_20.pdf` from usb.org `usb_20_20250603.zip` (Universal Serial Bus Specification Revision 2.0, 2000-04-27, with all ECNs and errata folded in; the zip also holds the individual ECN PDFs); text copy `usb_20.txt` | primary, cited by section / table / figure |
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
* **Split transactions** (8.4.2, ch. 11): token formats and the transaction-translator (TT) rules are recorded for reference only (SPLIT
  token 8.4.2.2: PID 1000B, hub address 7, SC, port 7, S, E, ET 2, CRC5; the start-split / complete-split sequences of 8.5 and 11.17-11.21).
  They are **not modelled and not checked** (gap).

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
* Interface rules for the pins are `UTMI-U*` in `rules.md`.
* **ULPI** (USB3300 datasheet 6.1.5, 6.1.6, secondary): 12 pins (CLK, DATA[7:0], DIR, NXT, STP); the link sends TXD CMD bytes (Table 6.4):
  00 idle, 01 + 00PPPP transmit with PID PPPP (NOPID 01000000), 10 + addr register write, 11 + addr register read; the PHY sends RXD CMD (Table
  6.5: [1:0] LineState, [3:2] VBUS state, [5:4] RxActive/RxError, [6] ID) when DIR is low and LineState changes, or during receive when NXT is
  low. The ULPI attach is optional in this delivery; see STATUS in the commit log.

## 6. What is checked, and what is not

Checked: everything in `rules.md`. **Not checked / not modelled (gaps):** split transactions and transaction translators (TT) as sequences
(8.4.2, 8.5, ch. 11); hubs and their repeater / babble / LOA behaviour (7.1.14, 8.7.4, 11.2.5); electrical characteristics (7.1.1-7.1.7.3,
7.3: rise / fall times, eye masks, DC levels, TDDIS / TDCNN connect and disconnect timing, test modes 7.1.20); high-bandwidth isochronous
DATA2 / MDATA sequencing (5.9.1, only the PID speed rule); LPM / EXT transactions; device power states and the 3 ms suspend entry (the
models implement suspend / resume signalling timing rules only); the 50 ms / 500 ms request-processing limits (9.2.6, models respond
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
6. Reset / chirp / suspend timing parameters have the spec values as defaults; shortened values exist only as explicit parameters (the
   `fast_reset` knob of the models) and every run that uses them says so: see the run report in the commit log.
7. The checker's address tracking: it follows SET_ADDRESS (status stage ACKed) of the one device it watches; tokens to other addresses are
   ignored.
8. PHY model timing (UTMI): HS TX start delay 2 CLKs, RX end delay 4 CLKs, FS TX start delay 2 CLKs, RX end delay 3 CLKs, TXReady
   low for stuffed bits (one CLK per stuffed bit in FS, none in HS 8-bit; see `utmi.rs`).
9. The mass-storage-like function is a bulk loopback (OUT data is returned by IN) with a 1 KiB FIFO; the CDC-ACM-like function echoes.
