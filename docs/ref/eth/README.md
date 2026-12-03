<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. -->
# Ethernet (IEEE 802.3): what the models implement

Written from **IEEE Std 802.3-2022** with **Cor 1-2024** (the PDFs are licensed; the text extraction stays outside git in `/mnt/ssd/carc-models-specs/ethernet/`), **IEEE Std 802.1Q-2022**
(VLAN tag format, clause 9; PFC, clause 36) and **IEEE Std 1588-2019**. Clause numbers below are 802.3-2022's unless a standard is named. Everything is paraphrased; only short
quotes are cited. The rule catalogue is [rules.md](rules.md) (generated from the `Rule` enums by `crates/eth/tests/catalogue.rs`).

Scope of this lane: MAC frame rules, the reconciliation sublayers at the pins (MII, GMII, XGMII) with MDIO, the 10GBASE-R PCS, IEEE 1588 timestamping at the xMII, and a Corundum NIC
run with real Ethernet. **Half-duplex operation is out of scope** (CSMA/CD: deference, collision, jam, backoff, carrier extension, frame bursting; 4.2.3.2.1 and 4.2.3.2.3,
4.2.8 `halfDuplex`): every rule here is the full-duplex one, and the half-duplex encodings (GMII carrier extend 0x0F / 0x1F, COL, CRS timing) are not accepted. The 25G and faster sublayers, auto-negotiation, link training, EEE, MAC merge and peer delay are in section 7.

Layout: `crates/eth` (pure Rust models and checkers), `crates/eth-carc` (Carcilator foreign modules), `rtl/eth_ref` (SystemVerilog reference partner), `tools/eth` (build, run, mutation,
schedule), this directory.

## 1. MAC frame (Clause 3, 4.4.2, Annex 4A, Clause 31, Annexes 31A / 31B / 31D)

Frame (3.1.1, 3.2): 7 preamble octets `10101010` (3.2.1; 0x55 as an octet sent LSB first), the SFD `10101011` (3.2.2; 0xD5), DA, SA, Length/Type, client data, pad, FCS. Octets go
LSB first (3.3); the FCS is the CRC-32 of 3.2.9 (the first 32 bits complemented, the remainder complemented, the x31 term first: in the reflected octet form this is the little-endian
`crc32` value; the receiver register ends at the residue 0xDEBB20E3 before the final complement).

* Length/Type (3.2.6): up to 1500 is a length, 1536 and up an EtherType, **1501 .. 1535 is not defined (rule ETH-M6)**. A length-field frame carries at least that many client octets
  (3.4 a)); the pad makes the frame exactly `max[minFrameSize, header + length + FCS]` (3.2.8: ETH-M8).
* Sizes (4.4.2 Table 4-2, 3.2.7): minFrameSize 512 bits = 64 octets from DA through FCS. Maximum **1518** (basic), **1522** (Q-tagged: basic + qTagPrefixSize 4) or **2000**
  (envelope, 1982 octets of client data). The checker is configured for one of the three; a Q-tagged configuration holds an untagged frame to 1518 and a one-tag frame to 1522.
  **QinQ** (S-tag outer 0x88A8, C-tag inner 0x8100: 802.1Q Table 9-1) with a full 1500-octet payload is 1526 octets and so needs the envelope configuration.
* The VLAN tag is TPID + TCI (PCP 3 bits, DEI 1, VID 12; 802.1Q 9.6). VID 0xFFF is reserved (Table 9-2: ETH-M17). A C-tag followed by an S-tag is wrong: the S-tag is the outer one (ETH-M18).
  The tags are part of the MAC client data (3.2.7), so the pad counts them.
* Interpacket gap (4.4.2: `interPacketGap` = 96 bits at every full-duplex rate; 1.4.362): time based, measured from the end of one frame to the first preamble octet of the next at
  the observation plane (ETH-M9). 1.4.362 allows the gap to change between transmitting and receiving MAC, so the receive-side parameter is configurable (the Table 4-2 notes give
  64 BT at a GMII receiver and 47 BT at a 10 Mb/s AUI). At the XGMII the gap is judged by the XGMII rules instead (the deficit idle count, ETH-X*).
* MAC Control (31.4.1): EtherType 88-08, fixed length minFrameSize (ETH-M10), the Reserved field transmitted as zeros (31.4.1.6: ETH-M11), the opcode a 2-octet field (31.4.1.4).
  **Defined here:** only the PAUSE (0x0001, Annex 31B) and PFC (0x0101, Annex 31D) opcodes are supported (ETH-M12); the other Annex 31A opcodes (MPCP, EPON) are not.
* **PAUSE** (31B): DA 01-80-C2-00-00-01 (31B.1), SA the individual address (31.4.1.2; ETH-M13), `pause_time` 2 octets, unit `pause_quanta` = 512 bit times (31B.2). Reception of a valid
  PAUSE with a non-zero time starts the pause timer, a new PAUSE overrides the earlier one, time zero ends it (31B.3.3). The PAUSE inhibits **data frames only**, never MAC Control
  frames (31B.1). ETH-M15 checks the transmit side against the received PAUSE: no data frame may START in `[end + reaction, end + time x 512 BT)` (the reaction time of **one
  pause quantum** is defined here: the specification gives no reaction bound, the Transmit state diagram of 31B.3.2 only says transmission stops while paused).
* **PFC** (31D; the 802.1Qbb operation lives in 802.1Q-2022 clause 36 and 802.3 Annex 31D, both in hand): DA as PAUSE, opcode 0x0101, `priority_enable_vector` (the most significant octet is
  reserved and sent as zero, 31D.2: ETH-M14), eight `time[n]` fields, pad to 64 octets. Inhibition is per priority and happens in the MAC Control client: a frame of priority
  n (the PCP of its first VLAN tag; untagged is priority 0, defined here) must not start while `time[n]` of an enabled bit runs (ETH-M16).
* The frame checker works on `WireFrame` records (octet times, preamble, SFD, DA..FCS, an error flag) that the interface monitors build, so the rules are the same at MII, GMII and
  XGMII. A frame the PHY flagged as errored (TX_ER, RX_ER, XGMII Error) is invalid by 3.4 and is not a violation of the sender (only its preamble / SFD / gap are judged).

### Schedule and reference

`tools/eth/sched.txt` is the single list of frames the stations A and B send in the end-to-end runs; `crates/eth/src/sched.rs` and the generated `eth_sched.svh` read it. The
SystemVerilog reference MAC (`rtl/eth_ref/eth_mac.sv`, `eth_frame.svh`) builds the frames (FCS included), implements the Clause 46 start alignment (always-insert idles, or the
Deficit Idle Count) and obeys PAUSE / PFC; a numbered fault (`+FAULT=n`, listed in `rtl/eth_ref/tb_link.sv`) breaks exactly one rule.

## 2. Reconciliation sublayers at the pins (Clauses 22, 35, 46) and MDIO (Clauses 22.2.4.5, 45)

All four monitors reconstruct `WireFrame` records (octet times, preamble, SFD, DA..FCS, error flag) and hand them to the MAC checker, so Section 1 applies at every interface. The
pin monitors are **combinational foreign modules** (evaluated on every input change with `io.time()`), so clock edges and the instants data pins move are known to the picosecond.
X / Z on a monitored pin after the interface left reset is rule ETH-U1 and the values are never used (defined here: IEEE 1800 four-state values).

* **XGMII** (Clause 46) is modelled as 64-bit columns (two 32-bit transfers, lanes 0..3 and 4..7: the 156.25 MHz single-data-rate form MACs and PCSs use); octet k of a column
  is placed at the column time + k x 800 ps. Table 46-3: control characters Idle 0x07, Sequence 0x9C, Start 0xFB, Terminate 0xFD, Error 0xFE; every other C = 1 value is
  reserved (ETH-X1; 0x06 LPI needs EEE: not supported, defined here). Start and Sequence only on lane 0 of a transfer (lane 0 or 4 of a column: ETH-X2, X3). The Start character
  replaces the first preamble octet and the SFD is the 8th octet (46.2.2); a stray control character inside a frame, or data outside one, is ETH-X4; the lanes after a Terminate are
  control characters (ETH-X5). The ordered set of Table 46-5 is checked (ETH-X6). **Deficit idle count** (46.3.1.4 method 2): IFG = octets from Terminate through the last Idle (the Terminate
  counts, 46.2.1), DIC = max(0, DIC + 12 - IFG) must stay at most 3 (ETH-X7); a receiving RS accepts a gap of 5 octets (ETH-X8). The reference RS implements both alignment methods
  (always insert idles, or DIC). **Link fault signalling** (46.3.4, Figure 46-11) is the `LinkFaultFsm` (four same-type sequence sets set link_fault, 128 columns without a fault sequence
  clear it) with the transmit response rules ETH-X9 (Local Fault: continuous Remote Fault sets) and ETH-X10 (Remote Fault / Link Interruption: idles only), after a reaction window of 8
  transfers (defined here: the specification gives none); the Carcilator runs `lf`, `lf127`, `lf128` (rtl/eth_ref/tb_lf.sv, eth_rs_lf.sv, crate eth-carc `EthLfMon`) drive Local Fault, Remote Fault and Link Interruption windows into a reference RS and catch +FAULT=70 as ETH-X9 and 71 / 72 as ETH-X10; GAPT = 127 transfers keeps link_fault, 128 clears it (46.3.4 the 128-column limit).
* **GMII** (Clause 35, full duplex): Table 35-8 gives tPERIOD 7.50 .. 8.50 ns (ETH-G1), fFREQ 125 MHz +- 100 ppm (ETH-G2: judged on a window of 256 periods so a ps-resolution clock
  can express 100 ppm), tHIGH / tLOW 2.50 ns (G3), tSETUP 2.50 ns (G4), tHOLD 0.50 ns (G5). TX_ER with TX_EN low is never used: the reserved codes, LPI (EEE) and carrier extend
  (half duplex) are all out of scope (ETH-G6, defined here).
* **MII** (Clause 22): TX_CLK is 25% of the data rate +- 100 ppm (I1, window of 64 periods) with 35% .. 65% duty (I2); TXD / TX_EN / TX_ER change at most 25 ns after the rising edge
  (I3, Figure 22-16; the 0 ns minimum cannot be violated at the pins because a change before the next edge is a change after the previous one); nibbles go low first, a frame is a whole
  number of octets (I4); TX_ER with TX_EN low is not used (I5: EEE / PLCA out of scope). Receive side: RXD / RX_DV / RX_ER stable 10 ns before and after the rising edge (I6, I7).
  The receive path may shorten the preamble (22.2.3.2.2), the monitor takes the first 0xD5 among the first 8 octets as the SFD (else the 8th octet).
* **MDIO**: Clause 22 frames `PRE ST OP PHYAD REGAD TA DATA` (32 ones, ST 01, OP 10 read / 01 write) and the Clause 45 extension (ST 00; OP 00 address, 01 write, 11 read, 10
  post-read-increment-address, never incremented past 65535). A PHY answers only after 32 ones (22.2.4.5.2). ST = 10 / 11 cannot be sent as such (the first zero IS the first ST bit), so
  there is no ST rule; OP 00 / 11 with ST = 01 is ETH-D2. Turnaround (D3), station setup / hold 10 ns (D4, D5, 22.3.4), PHY clock-to-output 0 .. 300 ns (D6), MDC period 400 ns (D7) and
  high / low time 160 ns (D8, 22.2.2.13). The Clause 45 timing (45.4.2) repeats the Clause 22 numbers. `MdioPhy` models the Clause 22 registers 0..15 (control with the self-clearing
  reset 0.15 and restart AN 0.9, status with the latching-low link bit 1.2, PHY identifier, AN advertisement, 16 vendor registers) and the Clause 45 PMA/PMD (device 1) and PCS (device 3)
  registers (control, status with latching-low link, identifier, speed ability, devices in package, 3.32 / 3.33 with the latched block lock / high BER and the BER and errored block
  counters). The PHY identifier `0x4554 4801` is a **defined here** placeholder, not a registered OUI.

The SystemVerilog references: `eth_xmii_tx.sv` (GMII / MII transmitter, launch delay by plusarg), `eth_mdio_sta.sv` (the station), `eth_mac.sv` (RS with both start alignment methods); each fault
(`+FAULT=n`, `+TX_DLY_PS`, `+CLK_HI_PS`, `+STA_D_PS`, ...) is listed at the head of its testbench and broken by exactly one rule in `tools/eth/run_all.sh`.

## 3. 10GBASE-R PCS (Clause 49)

The PCS is modelled at the PMA service interface as one 66-bit block per clock (156.25 MHz x 66 = 10.3125 Gb/s, the ratio of 49.2.5 without rate adaptation; the 16-bit gearbox of 49.2.7
is a bit queue in the testbench source). `Block { hdr, payload }`: `hdr` holds the two sync header bits with bit 0 the first on the wire, so a data block (`01`) is 0b10 and a control
block (`10`) is 0b01; `payload` bit 0 is the first payload bit sent (a field is placed with its least significant bit lowest, 49.2.4.3).

* **Blocks** (Figure 49-7): data `D0..D7`; control types 0x1E (eight 7-bit C codes), 0x2D (C0..C3 O4 D5..D7), 0x33 (C0..C3 S4 D5..D7), 0x66 (O0 D1..D3 S4 D5..D7), 0x55 (two ordered sets),
  0x78 (S0 D1..D7), 0x4B (O0 D1..D3 C4..C7) and the eight Terminate blocks 0x87 .. 0xFF (T in lane k: k data octets, 7 - k blank bits, then the C codes of the lanes after it). The blank and
  single-bit fields are sent as zero (ETH-P6). Table 49-1: Idle 0x07 <-> 0x00, Error 0xFE <-> 0x1E, the six reserved XGMII codes 0x1C 0x3C 0x7C 0xBC 0xDC 0xF7 <-> 0x2D 0x33 0x4B 0x55 0x66 0x78;
  O code 0x0 is Sequence, 0xF (signal ordered set) is invalid on an Ethernet PHY (49.2.4.6 d: ETH-P4). A column that fits no format is the error block (EBLOCK_T), an invalid
  received block decodes to eight /E/ (EBLOCK_R); /E/ inside a 0x1E block of "valid control characters" is not valid (R_BLOCK_TYPE C excludes it). **LPI / EEE is not supported** (defined
  here): 0x06 is not a valid code and T_TYPE / R_TYPE classify a vector with /LI/ as E.
* **Scrambler** (49.2.6): self-synchronising, `out(n) = in(n) ^ out(n-39) ^ out(n-58)`, payload only, run continuously; the descrambler's register takes the received bits, so a descrambler
  with any initial state is right after 58 bits. A checker that joins a stream judges from the third block on (defined here). ETH-P7 reports a scrambler that does not match: a block with a
  wrong scrambler decodes to garbage, so **8 invalid blocks within 16 consecutive blocks** are one violation and replace the individual reports (defined here; a wrong block still decodes
  in a few percent of the cases and a Start or Terminate block accepts any data, so the run need not be unbroken); fewer are reported one by one.
* **Block sequence** (ETH-P5, Figures 49-16 / 49-17 on block types): a Start block opens a frame, only data blocks follow until the Terminate block, a control block follows it; no data or
  Terminate block outside a frame, no control or Start block inside one. After an invalid block the state is unknown until the next control block.
* **Lock** (Figure 49-14, `BlockLock`): not locked, an invalid header slips at once; 64 valid headers with no invalid one give `rx_block_lock`; locked, 16 invalid headers within 64 lose it,
  fewer do not and the count restarts every 64 headers. **BER monitor** (Figure 49-15, `BerMon`): 16 invalid sync headers within the 125 us window set `hi_ber` at the 16th, it is cleared at the
  end of the first window with fewer; the window is 125 us = 19 531 blocks (6.4 ns each), the timer tolerance +1% / -25% gives 14 648 .. 19 726 (checker parameter within it). The reference
  receiver asserts `bitslip` for one clock and waits SLIP_WAIT = 4 clocks (the `slip_done` of the diagram); the source holds a cycle exact model of exactly that and compares block_lock, bitslip
  and hi_ber on every clock (ETH-P8, ETH-P9).
* **Test patterns** (49.2.8, 49.2.12): the pseudo-random pattern loads the scrambler with Seed A, Seed A inverted, Seed B, Seed B inverted in turn at the start of every 128 blocks (58-bit seeds, MDIO
  3.34 .. 3.41), the scrambler input is 64 zeros (3.42.0 = 1) or the 64-bit encoding of two Local Fault ordered sets (LBLOCK_T: 0x55, D3 = 0x01, D7 = 0x01), inverted after an inverted seed,
  with control sync headers. The checker descrambles normally and counts the blocks that differ from the pattern or its inverse, except the first mismatch of each 128-block window (that is the
  seed load: ETH-P10). The square wave (n ones, n zeros, n = 4 .. 11) is `pcs::square_wave`; PRBS9 / PRBS31 are optional in 49.2.8 and not implemented.

References: `rtl/eth_ref/eth_pcs_tx.sv` (encoder + scrambler, faults 40 .. 46), `eth_pcs_rx.sv` (lock, BER monitor, descrambler, decoder, test pattern checker, faults 50 .. 52),
`eth_pcs_fn.svh` (the block functions), testbenches `tb_pcs.sv` (transmit side against `EthPcsMon`) and `tb_pcsrx.sv` (receive side against `EthPcsSrc`). The lock / BER limits are tested at the
limit and one outside both in `crates/eth/tests/pcs.rs` (63 / 64 valid headers, 15 / 16 invalid in 64, 15 / 16 per window) and under Carcilator (`pcslose`, `pcskeep`, `pcsber`, `pcsber15`).

## 4. IEEE 1588 timestamping at the xMII (1588-2019, 802.3-2022 Clause 90)

* **Timestamp point** (1588-2019 7.3.4.1): "the beginning of the first symbol after the start of frame delimiter". At every xMII that is octet 8 of the frame (Start / first preamble octet = 0, SFD = 7):
  `WireFrame::t_ts`. At the XGMII it is lane 0 of the third 32-bit transfer when Start is on lane 0 (lane 4 of the fourth when on lane 4), time column + (lane + 8) x 800 ps; at the GMII the
  sample of the 9th octet; at the MII the sample of the first nibble of the 9th octet (16 clocks after the first preamble nibble). The monitors take a column / byte / nibble at the clock
  edge that samples it (a data pin launched at edge k is seen at edge k + 1), so the observation plane is the sampling plane; `ptp::timestamp_point(frame, ref_offset_ps)` adds the constant
  between the observation plane and the reference plane (7.3.4.2: "messageTimestampPointLatency").
* **802.3 Clause 90**: the TS_TX / TS_RX indications are generated "only when the SFD is detected" (90.5.1, 90.5.2): `ptp::ts_indications` returns one time per frame whose SFD octet is the valid
  0xD5, at the SFD (a corrupt SFD gets none). MAC Merge (Clause 99, SMD-E / SMD-S) is out of scope. The data delay registers of 90.7 are in the PHY model: PCS capability 3.1800 (bits 1 and 0:
  transmit and receive delay reported) and 3.1801 .. 3.1808 (maximum then minimum, lower then upper 16 bits, transmit then receive; unit ns; read only). The values (7 ns maximum, 6 ns
  minimum: one 6.4 ns block) are **defined here** for the reference PCS.
* **Messages** (13.3 .. 13.8): the 34-octet header (Table 35: majorSdoId / messageType, minorVersionPTP / versionPTP = 2, messageLength, domainNumber, minorSdoId, flagField, correctionField, messageTypeSpecific,
  sourcePortIdentity, sequenceId, controlField, logMessageInterval) with Sync / Delay_Req (originTimestamp, 44 octets), Follow_Up (preciseOriginTimestamp, 44), Delay_Resp (receiveTimestamp +
  requestingPortIdentity, 54). A Timestamp is 48-bit seconds + 32-bit nanoseconds below 10^9 (5.3.3); the correctionField is nanoseconds x 2^16 (13.3.2.9: 2.5 ns is 0x28000). Over Ethernet
  (Annex E) the message is the whole client data, EtherType 0x88F7, destination 01-1B-19-00-00-00 (01-80-C2-00-00-0E for peer delay). Peer delay messages, Announce, Signaling and Management are not
  generated (the header rules apply to them); a message with TLVs is reported by ETH-T3 (messageLength must be the fixed length: defined here).
* **Rules** ETH-T1 .. T8: transport (T1), version (T2), length (T3), header fields (T4: twoStepFlag only in Sync, reserved flag bits, controlField 0, messageTypeSpecific 0, Delay_Req interval 0x7F),
  timestamp range (T5), one-step origin timestamp (T6), two-step flag / Follow_Up pairing and precise origin (T7), Delay_Resp echo and receive timestamp (T8). The tolerance between a timestamp
  carried in a message and the time the frame passed the timestamp point is **1 ps** (defined here: the rounding of the 2^-16 ns correctionField unit); the Follow_Up window and the Delay_Resp
  window are 1 ms (defined here: the specification names none), counted between timestamp points. `delay_ps` models the wire between the two observation planes (the responder's timestamp point is that much later).
* **One-step**: the originTimestamp carries the whole nanoseconds of the time of the timestamp point and the sub-nanosecond remainder goes into the correctionField (the frame's FCS is recomputed
  after the timestamp is inserted: the reference does so, and a test checks it). **Two-step**: Sync with twoStepFlag and zero originTimestamp, then a Follow_Up of the same sequenceId carrying the
  time of the Sync's timestamp point. **Delay request-response** (11.3): the master answers a Delay_Req with its receive time, so the slave can compute meanPathDelay = ((t2 - t1) + (t4 - t3)) / 2
  and offsetFromMaster = (t2 - t1) - meanPathDelay (`ptp::offset_and_delay`, with the corrections of the messages subtracted).
* The references: `eth_mac.sv` with PTPK = 1 (master: patches the one-step Sync with `$time` + 6400 ps + (lane + 8) x 800 ps, i.e. the monitor's sampling time of octet 8; the slave's Delay_Req is
  answered with the time the master's receive side saw its octet 8), `eth_xmii_tx.sv` (GMII / MII master: one-step and two-step Sync, Follow_Up; time = `$time` + period x (1 + 8 x clocks per octet)).
  The faults 60 .. 68 break exactly one of T1 .. T8 each (see `tb_ptp.sv`); the runs `ptp` (XGMII), `ptpgmii`, `ptpmii` in `tools/eth/run_all.sh` check the timestamps to the picosecond at all
  three interfaces.

## 5. Corundum with real Ethernet (`tools/oss/corundum.sh`)

The earlier run stubbed the Ethernet of corundum's `fpga_core` (a MAC-level AXI4-Stream loopback standing in for the CMAC hard IP of the 100G design). The 100G design has no 10 / 25G MAC
in its RTL (the CMAC is vendor IP), so the run now uses the 25G design of the same repository (`fpga/mqnic/Alveo/fpga_25g`, AU250), whose `fpga_core` exposes the XGMII path
(`qsfp_txd / txc / rxd / rxc`, 64-bit per channel, `qsfp_rx_status`, `qsfp_rx_error_count`) with its own MAC (`eth_mac_10g`) inside, operated at 10 Gb/s (156.25 MHz, the
`fpga_AU250_10g` configuration, PTP clock 6.4 ns). Per channel the testbench puts corundum's own 10GBASE-R PCS (`lib/eth` `eth_phy_10g`: 64b/66b encoder, scrambler, block lock, BER
monitor, descrambler, decoder) on the XGMII and connects its `serdes_*` block interface to our link partner `EthNicPartner` (`crates/eth-carc/src/nic.rs`):

* NIC to partner: every 66-bit block is descrambled and judged by `PcsChecker` (ETH-P1 .. P7), decoded to XGMII columns, judged by `XgmiiChecker` (ETH-X*, including the deficit idle count the
  NIC's MAC uses) and `MacChecker` (ETH-M*, envelope sizes); the 1024-byte packet of the host program must arrive as 1028 octets (`octet i = i mod 256`, FCS correct).
* partner to NIC: the frame is echoed through our PCS transmitter (`PcsTx`: encoder + scrambler) as a serial bit stream cut into blocks 13 bits off the NIC's boundary; the NIC's
  frame synchroniser has to find block lock with `serdes_rx_bitslip` (the partner follows each pulse like a gearbox), after which `rx_status` goes up and the NIC's MAC receives the
  frame; the host program then checks the RX completion, the data and the RX checksum.

So both directions are judged: the packet leaving the NIC by our models bit for bit, the packet entering the NIC by the NIC's own receive path and the host program. The script
passes only when the host program and the PCIe checkers pass, no `ETH VIOLATION` and no `(FAIL)` line was printed, the packet was seen leaving (`tx frame #1: 1028 octets, FCS ok,
pattern ok`) and was echoed back (`echoed #1: 1028 octets`).

## 7. 25G and faster, auto-negotiation, training, EEE, MAC merge, peer delay (second Ethernet lane)

Sources: IEEE Std 802.3-2022 Clauses 72, 73, 74, 78, 82, 91, 99, 107, 108, 119 with Annexes 74A, 91A, 119A; IEEE Std 802.3df-2024 Clause 172 and Annex 172A; IEEE Std 1588-2019 11.4.
Known answers copied from the annexes (numbers only) are in `crates/eth/tests/kat/spec_kat.txt`, extracted by `tools/eth/extract_kat.py` and the marker tables by `tools/eth/gen_119.py`.
Every rule below is in [rules.md](rules.md) with its citation; every numeric limit is read through `lim()` / `within!` so the mutation run moves it by one picosecond (or unit).

| What | Library | Reference partner | Carcilator runs (`tools/eth/run_all.sh`) |
|------|---------|-------------------|------------------------------------------|
| Reed-Solomon over GF(2^10), 256B/257B transcoder (91.5.2.5, 91.5.3.5) | `rs.rs`, `trans257.rs`; generator polynomials of Table 91-1; Annex 91A parity and transcoded blocks, RS(528,514) and RS(544,514) bit exact; decoder corrects up to t symbols | | |
| BASE-R FEC (74): (2112,2080), T bit, PN-2112, burst decoder (11 bits), lock diagram (n = 4, m = 8) | `fec74.rs`, `fecchk.rs`; Annex 74A (parity, scrambled block, PN-2112 sequence) bit exact; ETH-F1..F6 | `eth_fec_tx.sv` (independent) | `fec`: F1, F2, F3 (F4..F6 are receive-side rules: unit tests with a receive judge) |
| 40GBASE-R / 100GBASE-R PCS (82): round-robin distribution, markers (Tables 82-2 / 82-3), BIP3 (Table 82-4), skew (Table 80-8), lane block lock / marker lock / deskew diagrams | `mlpcs.rs`; ETH-L1..L8 | `eth_ml_tx.sv` (independent: markers, BIP, rotation, skew) | `ml4`, `ml4rot`, `ml4skew`, `ml20`, `ml20rot`, `ml20skew`: L1..L5 (skew 28 / 29 blocks and 14 / 15 blocks at the limit); L6..L8 receive-side (unit tests) |
| 100GBASE-R RS-FEC (91): transcoding, marker mapping into 1285 bits (Figure 91-4), pad 00101 / 11010, RS(528,514) and RS(544,514), 4 FEC lanes | `rsfec.rs`; ETH-S1..S8 | `eth_rsfec_tx.sv` + `eth_rs_fn.svh` (independent GF arithmetic, transcoder, mapping) | `rs528` (clean 8300 codewords, S1, S2, S3, S4, S6, S7), `rs544` (clean, S1, S3), `rs528p4095` / `rs528p4097` (S5 at 4095 / 4097 codewords); S8 receive-side |
| 25GBASE-R: PCS of Clause 107 is the Clause 49 PCS at 25.78125 Gb/s; RS-FEC (108): codeword marker every 1024th codeword (BIP3 0x33, BIP7 0xCC), RS(528,514) | `rsfec25.rs`; ETH-Q1..Q5 | `eth_rs25_tx.sv` (independent) | `rs25` (clean, Q1, Q2, Q3), `rs25p1023` / `rs25p1025` (Q4); Q5 receive-side |
| 200GBASE-R / 400GBASE-R PCS (119), 800GBASE-R per flow (172): 257-bit scrambling, marker group (Tables 119-1, 119-2, 172-2, 172-3), PRBS9 pad, pre-FEC distribution, RS(544,514), codeword interleaving, 8 / 16 lanes | `pcs119.rs`, `am119.rs`; Annexes 119A and 172A (tx_scrambled_am and both codewords of 200G, 400G, 800G flow 0 and flow 1) bit exact; ETH-N1..N5 | `EthP119Src` = the Rust golden transmitter (not independent) | `p200` (clean, N1, N3, N4, N5), `p200p2047` / `p200p2049` (N2), `p400` (clean, N4, N5), `p800f0`, `p800f1` (clean) |
| Backplane auto-negotiation (73): DME pages at the pins (T1..T6 of Table 73-2), randomizer, base pages, nonce, acknowledge, next pages, priority resolution (Table 73-5), FEC resolution (73.6.5), arbitration diagram (Figure 73-11, Table 73-7) | `an.rs`; ETH-A1..A15 | `eth_dme_tx.sv` (independent pin-level DME with timing knobs) | `dme` (every T-limit at +-1 ps, A1, A8), `an` (base page exchange: A9, A10, A11); A5 (transitions), A12..A15 are unit tests (A5 cannot be violated without a structure error) |
| 10GBASE-KR link training (72.6.10): frame, DME control channel, field encodings, PRBS11, coefficient update process (Figure 72-6), frame lock (Figure 72-4), training diagram (Figure 72-5, 500 ms, wait_timer) | `train.rs`; ETH-R1..R9 | `eth_kr_train.sv` (independent; both stations, coefficient update FSM) | `train` (clean, R1..R7); R8, R9 unit tests |
| EEE LPI at the 10GBASE-R PCS (Clause 49 with 78): transmit diagram (Figure 49-12, Table 49-2), receive diagram (Figure 49-13, Table 49-3) | `eee.rs`; ETH-E1..E7 | `eth_eee_tx.sv` (independent) | `eee`: E1..E4 at the clock before / after each limit of TSL, TQL, T1U, TWL, E5, E6, early wake; E7 receive-side (unit tests) |
| MAC Merge (99): mPackets, SMD, frag_count, mCRC, 60-octet minimum, verify / respond | `merge.rs`; ETH-V1..V6 | `eth_merge_tx.sv` (independent) | `merge` (clean, V1..V5, V6 at the verifyTime +-20 % limits, 3 attempts, 100 us response window) |
| IEEE 1588 peer delay (11.4): Pdelay_Req / Resp / Resp_Follow_Up, one-step and two-step (Options A and B) responders, meanLinkDelay | `pdelay.rs`; ETH-T9..T12 | none | unit tests only (no Carcilator run: the SystemVerilog MAC reference has no peer delay responder) |
| Link fault response (46.3.4) | `xgmii.rs` (ETH-X9, X10) | `eth_rs_lf.sv` + injector `tb_lf.sv` | `lf`, `lf127`, `lf128` |
| Corundum `fpga_25g` at its native 25 Gb/s | | `tools/oss/corundum25.sh` | the packet leaves and is echoed back through the 25GBASE-R link partner |

Choices that are this library's own ("defined here" in the rule text): the `start` indication of the symbol interfaces (the first symbols of a codeword; 94.2.1.1.1 defines it only for
100GBASE-KP4), the observation of the LPI transmit state through a debug interface, scr_bypass_enable = FALSE for EEE, the response windows of the coefficient update protocol (2 frames)
and of the verify handshake (100 us), verifyTime 1 ms in the simulations (1 .. 128 ms are allowed), the 10 GBd training bit clock of 100 ps in the training run, and the interval of
the peer delay request check.

Not implemented: Clause 136 (50G / 100G-per-lane PAM4 link training) and the receive side state machines of the RS-FEC sublayers beyond the decoder judges (alignment lock, FEC degraded SER),
EEE deep sleep rapid alignment markers, next page exchange in the Carcilator run (units only), and the 100G KP4 `start` primitive timing. Clause 107 adds nothing to the 25GBASE-R PCS blocks
beyond Clause 49 that a block-level model can judge (rate and the 25GMII), so the existing Clause 49 checker is the 25GBASE-R PCS checker.

## 6. Mutation, seed sweep, gates

* **Catalogue**: `docs/ref/eth/rules.md` is generated from the rule enums (`ETH_WRITE_CATALOGUE=1 cargo test -p eth --test catalogue`) and gated; every rule has a negative in `crates/eth/tests/*.rs`
  (the per-layer files iterate `ALL` of their enum with an exhaustive match) and, where the SystemVerilog reference can break it, a fault run in `tools/eth/run_all.sh` that must fail with exactly that
  rule id (a timeout never counts). The receive-side gap of a Carcilator link that judges a transmitter (X8 with RXB) and the 1 ps / window limits of PTP are
  covered by the unit tests; `ETH-U1` (X on a pin) by `link +FAULT=30` and the unit tests.
* **Mutation** (`tools/eth/mutate.sh`, `crates/eth/src/mutation.rs`, results `docs/ref/eth/mutation-results/mutation.tsv`): every numeric limit read through `lim()` / `within!` is moved by +1 and -1 and every rule is switched off, one mutant at a time, each under `prlimit --as=8589934592 -- timeout 600`, against every test binary of the crate. 325 mutants: 319 killed, 2 survived, 4 not applicable; there are no unexplained rows. The first run of the extended crate had 10 survivors and 6 n/a rows; boundary tests were added (ack after two consistent pages, one-sided delimiter and clock gap limits, the 1024-header lock window, a judge for the frame lock and training diagrams) and the affected targets re-run (`ONLY=<regex> tools/eth/mutate.sh`), which killed 8 of the 10 and 2 of the 6. The explained rows: `lim:A5.min:-1`, `lim:A5.max:+1` and `off:ETH-A5` (the number of transitions of a DME page is 2 + 49 + the ones among 49 bits, always 51 .. 100: a page with another count is a structure error, ETH-A1, so no stream can violate ETH-A5 and the limits cannot be reached), and `off:ETH-P8`, `P9`, `P10` (reported by the foreign module `EthPcsSrc`, which compares the receiver with the lock and BER models of `eth::pcs`, not by a checker of the library; the Carcilator runs `pcsrx +FAULT=50`, `pcsber15 +FAULT=51` and `pcstp +FAULT=52` fail with exactly those rules).
* **Seed sweep** (`tools/eth/sweep.sh`): all 113 runs of `run_all.sh` for each of the seeds 1 .. 20 with `+SEED=n` (payload octets, frame gaps, start delays, the launch delay of the xMII pins inside
  the legal window, MDIO station and PHY delays and MDC shape, block misalignment of the PCS receive runs): 2260 of 2260 runs matched their expectation (clean runs pass, each fault run fails with
  exactly its rule).
* **Gates**: `tools/eth/test.sh` (cargo test + clippy `-D warnings` of `eth`, clippy of `eth-carc`, generators), `tools/eth/run_all.sh` (exits 1 when nothing ran or any run mismatched),
  `cargo test --workspace --release`, `cargo clippy --workspace -- -D warnings`, `tools/oss/*.sh`.
