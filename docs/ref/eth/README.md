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
