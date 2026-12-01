<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. -->
# USB4 Logical Layer: cited extraction, line model and the transport-layer interface

Sources (saved in `/mnt/ssd/carc-models-specs/usb4/`, text extracted with `pdftotext -layout`, short quotes only, no spec text is committed):

* **USB4 Specification, Version 2.0, November 2025** (CLEAN), chapter 3.2-3.4 (Gen 4 mode, sideband electrical, LFPS), **chapter 4 Logical Layer**, chapter 8.3.2 (Port
  Operations used by compliance), Appendix A (CRC, scrambler, RS-FEC, pseudo-random known answers), Appendix F (Gen 4 control symbols). Cited as `USB4 <section>` / `USB4 Table n-m`.
* **USB4 Re-Timer Specification 2.0, November 2025** (CLEAN), cited as `RT <section>`.
* The V1 and V2 ECNs of the package. The November 2025 CLEAN text already contains the "To" text of the Logical Layer ECNs (tTxSLOS, tRecoveryRxErr / tRecoveryTLPause, the
  LFPS conditions of the Gen 4 CLx exit, tTrainingError / tTrainingAbort2 in the exit flows, the Register 12 mapping): the table in section 9 records, per ECN, folded or not.
* **USB4 Logical Layer CTS Rev 2.9**; the mapping of each test to a rule or run is `docs/ref/usb4-ll/cts-map.tsv` (section 10).
* "defined here" marks a number or a choice the specifications leave open.

## 1. The line model (defined here)

The Logical Layer sits between the Transport Layer (a byte stream for Gen 2 / Gen 3, a bit stream for Gen 4, `USB4 4.3.1`, `4.3.2`) and the Electrical Layer. This crate models both
the Logical Layer and the wire between two Logical Layers, so a pin interface is needed. **Choice: a word-per-clock lane interface plus real serial sideband pins**, not a bit-serial lane:
at 50 ps per UI against 25 ms - 1 s timers a bit-serial lane would not finish in bounded runs, and every rule of chapter 4 is stated on blocks, ordered sets, trits-in-sets or LFPS
cycles, never on a single bit.

One **line unit** is one clock (`lclk`) of one lane and one direction:

| Gen | unit on the wire | line time of one unit | `lclk` period (defined here) |
|---|---|---|---|
| Gen 2 (10 Gb/s per lane, UI 100 ps) | one 66-bit block (2 sync bits + 64 payload bits), or one 64-bit chunk of an RS-FEC block | 6600 ps | 6600 ps |
| Gen 3 (20 Gb/s per lane, UI 50 ps) | one 132-bit block (4 sync bits + 128 payload bits), or one 64-bit chunk of an RS-FEC block | 6600 ps | 6600 ps |
| Gen 4 (25.6 GBd, UI 39.0625 ps) | one **Set** of four 7-trit Symbols = 28 trits | 1093.75 ps | **1094 ps** (the line time quantised to 1 ps; 0.023 % long; every ps-exact limit of the checker is measured in `lclk` periods of the Gen in force and stated in ps of the period) |

Per lane and direction the pins are (a `TX` lane of one port is the `RX` lane of the other):

| pin | width | meaning |
|---|---|---|
| `k` | 3 | unit kind: 0 electrical idle (EI), 1 LFPS (one level sample per unit, `d[0]` = level), 2 `BLK` Gen 2/3 non-FEC block (`s` = sync bits, `d` = payload, bit 0 = first bit on the wire), 3 `FEC` a 64-bit chunk of a Gen 2/3 RS-FEC block (`d[63:0]`; the last chunk of a block has `s = 1` and carries 48 bits in `d[47:0]`: 198 bytes = 24 x 64 + 48 bits), 4 `SET` a Gen 4 Set (`d[55:0]` = 28 trits, 2 bits each, `00` 0t, `01` 1t, `10` 2t, `11` illegal; trit 27 (first on the wire) in bits 55:54), 5 `RAW` a pattern unit (Gen 2/3: 128 raw bits; Gen 4: a Set of raw trits) used by the compliance patterns |
| `s` | 4 | sync bits (BLK) / `last` flag (FEC) |
| `d` | 128 | payload |
| `f` | 1 | first unit of an RS-FEC block (FEC) / first Set of an RS-FEC block (SET) |

All pins are **four-state**: an `x` or `z` bit on a `d` / `s` / `k` pin while `k != 0` is a violation (`U4L-E1`), never silently read as 0. The sideband channel is two real serial
pins `sbtx` / `sbrx` (1 Mb/s, UI 1 us nominal, `USB4 3.3`) sampled on `lclk`; edge times are quantised to the `lclk` period (6.6 ns, 0.66 % of a UI), which the checker's sideband limits
absorb (they are 970 ns .. 1030 ns). The electrical layer (voltage levels, rise times, TxFFE values, CDR, SSC) is out of scope: SSC activation is an event (`Kind::Ssc`) not a waveform.

## 2. Interface the transport / router layer sits on

The other lane (`crates/usb4`) builds the Transport Layer; it uses `usb4_ll::line` (this crate) and nothing else of the Logical Layer:

```rust
pub trait LogicalLayer {
    /// Transport Layer bytes to send (Gen 2 / Gen 3 symbols, USB4 4.3.1.2). One call hands over one byte-stream chunk; the Logical Layer pulls bytes when it needs them (idle fill is the Transport Layer's job: an Idle Packet, 4.3.1.2 note).
    fn tx_bytes(&mut self, out: &mut dyn FnMut() -> Option<u8>);
    /// Link state as the Transport Layer sees it (USB4 4.2.3): Active / LowPower / Inactive.
    fn link_state(&self) -> LinkState;
}
```

and the plain-data types `LinkState`, `LlConfig` (the registers the Logical Layer **consumes but does not own**: Lane Disable, CL0s / CL1 / CL2 Enable, PM Secondary, Target Link Width,
Lane Bonding, Target Asymmetric Link, StartAsymmetricFlow, PORT_CS_19 Enable Gen 4 Link Recovery / Initiate Gen 4 Link Recovery, objections for CL1 / CL2 entry) and `LlEvent` (what it
**reports**: `HotPlug{lane, upg}`, `ErrLink{kind: ALE|OSE|TE|EBE|DBE|RDE|RST}`, `LinkRecovery`, `AsymLink`, `AdapterState`, `NegotiatedWidth`). Byte-stream conventions: bytes of a
Transport Layer Packet are delivered B0 first (`USB4 Figure 4-20`); in a Symmetric Link they alternate between lanes (`4.3.1.1`); Gen 4 consumes the same bytes as a bit stream, MSB of byte
0 first, grouped into 11-bit Data Symbols (`4.3.2.2`).
(The `line` module holds these types; the Port model of section 7 implements `LogicalLayer`.)

## 3. Scope

In (each has named rules, negative tests, at-limit tests and ps-exact limits where timed): the codecs of Gen 2 / 3 / 4 with every known answer of the spec; the sideband channel (LT, ELT, AT, RT transactions, the receive state machine, the SB register space, Link Configuration register 12 including the Gen 4 asymmetric mapping, TxFFE
registers 13 / 14); the lane initialization phases 1-5; the lane adapter state machine (Disabled, CLd, Training, CL0, Lane Bonding, CL0s / CL1 / CL2 entry and exit for Gen 2/3 and Gen 4, with the
tTxSLOS, tTrainingTransition, tTrainingError, tTrainingAbort ECN timing); Symmetric / Asymmetric transitions; Gen 4 Link Recovery; the error cases of 4.4.2; compliance (SET_TX_COMPLIANCE,
SET_RX_COMPLIANCE) and the BER patterns; the on-board re-timer of the Re-Timer Specification (index assignment, CL_WAKE1.X, clock switch, forwarding).

Out, with reasons (section 8): sleep and wake (4.5, the Router-level Enter Sleep / Sleep Ready flow is a Configuration-Space protocol of the transport lane and the CM; the sideband
LT_LRoff transaction and the SBTX/SBRX wake pulse timing are checked), Scrambler Re-Synchronization debug (4.4.8, a debug feature, vendor-defined sampling), lane margining and the BER
test Port Operations beyond the pattern generators, TBT3-compatible mode, USB3 / PCIe / DP tunneling objections (the objection inputs are config bits).
