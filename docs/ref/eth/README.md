<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. -->
# Ethernet (IEEE 802.3): what the models implement

Written from **IEEE Std 802.3-2022** with **Cor 1-2024** (the PDFs are licensed; the text extraction stays outside git in `/mnt/ssd/carc-models-specs/ethernet/`), **IEEE Std 802.1Q-2022**
(VLAN tag format, clause 9; PFC, clause 36) and **IEEE Std 1588-2019**. Clause numbers below are 802.3-2022's unless a standard is named. Everything is paraphrased; only short
quotes are cited. The rule catalogue is [rules.md](rules.md) (generated from the `Rule` enums by `crates/eth/tests/catalogue.rs`).

Scope of this lane: MAC frame rules, the reconciliation sublayers at the pins (MII, GMII, XGMII) with MDIO, the 10GBASE-R PCS, IEEE 1588 timestamping at the xMII, and a Corundum NIC
run with real Ethernet. **Half-duplex operation is out of scope** (CSMA/CD: deference, collision, jam, backoff, carrier extension, frame bursting; 4.2.3.2.1 and 4.2.3.2.3,
4.2.8 `halfDuplex`): every rule here is the full-duplex one, and the half-duplex encodings (GMII carrier extend 0x0F / 0x1F, COL, CRS timing) are not accepted. 25G and faster
(RS-FEC, Clause 73 auto-negotiation, link training, 25GBASE-R PCS) belong to a later lane.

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
  transfers (defined here: the specification gives none); these two are covered by unit tests only, not by a Carcilator run.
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
