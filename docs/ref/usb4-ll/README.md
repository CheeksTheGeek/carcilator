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
absorb (they are 970 ns .. 1030 ns). The electrical layer (voltage levels, rise times, TxFFE values, CDR, SSC) is out of scope: SSC activation is an event on the `ssc` pin, not a waveform.

## 2. Interface the transport / router layer sits on

The other lane (`crates/usb4`) builds the Transport Layer on `usb4_ll::line` and `usb4_ll::port` of this crate; `tests/iface.rs` is a working example of the whole exchange.

```rust
pub trait LogicalLayer {
    fn push_tx(&mut self, bytes: &[u8]);   // Transport Layer bytes to send, in order
    fn take_rx(&mut self) -> Vec<u8>;       // every byte received since the last call (Idle Packets included)
    fn link_state(&self) -> LinkState;      // Active / LowPower / Inactive (USB4 4.2.3)
    fn drain_events(&mut self) -> Vec<LlEvent>;
}
impl LogicalLayer for usb4_ll::port::Port { .. }
```

* **Symbols / packets.** The Transport Layer hands over the bytes of its packets, B0 first (`USB4 Figure 4-20`). At Gen 2 / Gen 3 the Logical Layer sends them as Symbols alternating between the lanes
  of a Symmetric Link (`4.3.1.1`); at Gen 4 it is one bit stream, MSB of byte 0 first, grouped into 11-bit Data Symbols (`4.3.2.2`). When no byte is queued the Logical Layer sends Idle Packets
  (`IDLE_PACKET = [08 01 00 11]`, `4.3.1.2` note, `5.1.3.3.1`) so the received stream is the sent bytes in order with Idle Packets between them; the Transport Layer discards those.
* **What the Logical Layer consumes and reports.** `LlConfig` (inside `port::Cfg::ll`): Lane Disable, CL0s / CL1 / CL2 Enable, PM Secondary, Target Link Width, Lane Bonding, Target Asymmetric
  Link, Start Asymmetric Flow, `enable_gen4_recovery` (PORT_CS_19 Enable Gen 4 Link Recovery), `initiate_gen4_recovery` (Initiate Gen 4 Link Recovery, self-clearing), objections to CL1 / CL2 entry.
  `LlEvent` carries `HotPlug{lane, upg}`, `ErrLink(kind)`, `LinkRecovery`, `AdapterState{lane, state}`.
* **Sideband and time.** The Port owns the local SB register space (`Port::regs`, `sb::SbRegs`) and the sideband engine (`Port::sb`); Lane Initialization reads and writes the partner's registers 12 / 13 / 14 itself.
  Time is advanced by `Port::step(t_ps, &rx_pins) -> tx_pins` once per line unit (`Port::tick_ps()`).

## 3. Scope

In (each has named rules, negative tests, at-limit tests and ps-exact limits where timed; section 11 lists what is only partly covered):

* Codecs of Gen 2 / 3 (64b/66b, 128b/132b, 23-bit scrambler, RS(198,194)) and Gen 4 (PAM3 Symbols to trits, control Symbols, PRBS11 / PRTS7 / PRTS19, scrambler, pre-coder, RS(504,480), De-skew Block), with every known answer of the specification.
* Sideband channel: Symbol / Transaction encoding, LT / ELT / AT / RT, DLE stuffing, CRC-16, the receive state machine of Table 4-14, the SB register space incl. Link Configuration register 12 with the Gen 4
  asymmetric mapping, TxFFE registers 13 / 14; Broadcast RT parameters; Table 4-30 decisions.
* Lane Initialization phases 1 - 5 at Gen 2 / 3 / 4, the Lane Adapter state machine (CLd, Training with its sub-states, CL0, Lane Bonding), CL0s / CL1 / CL2 entry and exit at Gen 2 / 3, CL1 / CL2 at Gen 4.
* Gen 4 Link Recovery (4.4.7) with the ECN timing (tRecoveryResponse, tRecoveryTxOff, tRecoveryAbort).
* Compliance patterns of SET_TX_COMPLIANCE (`comp.rs`: PRBS31 / 15 / 9 / 7, SQ2 .. SQ128, PRBS11, PRTS7, PRTS19, STAIRS112, SQ224) and their checker.
* The sideband behaviour of a Re-timer (Index assignment, Addressed RT handling) at Transaction level (`retimer.rs`).

Out, with reasons (section 11): sleep and wake (4.5; the Router-level Enter Sleep / Sleep Ready flow is a Configuration-Space protocol of the transport lane and the CM), Scrambler Re-Synchronization debug
(4.4.8, vendor-defined sampling), lane margining and BER Port Operations beyond the pattern generators, TBT3-compatible mode, USB3 / PCIe / DP tunneling (the objections are config bits).

## 4. Gen 2 / Gen 3 coding (USB4 4.3.1)

* **Symbols** (4.3.1.2): Gen 2 64b/66b (2 sync bits `01` data / `10` Ordered Set + 64 payload bits), Gen 3 128b/132b (`0101` / `1010` + 128 bits); an Ordered Set Symbol of Gen 3 holds two copies of the 64-bit Ordered Set.
  Payloads are kept in **wire order** (bit 0 = first bit on the wire, `scr23` module doc), a spec value `v` (B0 in 63:56) is `v.swap_bytes()`. Rule `U4L-C1`.
* **Scrambler** (4.3.1.5, App. A.4): the 23-bit LFSR `G(X) = X^23 + X^21 + X^16 + X^8 + X^5 + X^2 + 1`; seed 1FEEDDh at LOCK2 to TS1 and at the start of CL0s exit; 1DBFBCh / 0607BBh per lane after the
  de-skew Ordered Set of a Symmetric Link; Ordered Sets scramble bits 63:10 only (SCR is never scrambled but the LFSR advances over it), SLOS never. The rows of Table A-4 are known answers
  (`tests/scr23.rs`). `U4L-C2` (SLOS), `U4L-C3` (TS1 / TS2), `U4L-C4` (every other Ordered Set, OSE), `U4L-C10` (de-skew).
* **SLOS** (4.2.1.3.4.1, Tables 4-35 .. 4-38): `0b` + 2047 bits of PRBS11 (`G(x) = x^11 + x^9 + 1`, initial state 400h; the pattern is the feedback bit), SLOS2 is its complement; 32 Symbols at Gen 2, 16 at Gen 3, never partial.
* **Ordered Sets** (Tables 4-47 .. 4-56, 4-68, 4-69): CL1_REQ, CL2_REQ, CL1_ACK, CL2_ACK, CL0s_ACK, CL_NACK, CL_OFF, TSNOS, SKIP, DESKEW as 64-bit constants (`enc23::Os`), CL_WAKE1.X / CL_WAKE2.X (Figure 4-17).
* **RS-FEC** (4.3.1.6, App. A.5.1): RS(198,194) over GF(2^8), `p(x) = x^8 + x^4 + x^3 + x^2 + 1`, `g(x) = x^4 + 15x^3 + 54x^2 + 120x + 64` (Table A-5 Example 1 redundancy 196, 215, 142, 109 is a known answer);
  12 Symbol payloads + 2 sync bytes (type bits XOR 333h) + 4 redundancy bytes; START_RS_FEC (0F0F0F0Fh) before activation; pre-coding. Two byte errors are corrected, three are an RDE (`rs.rs` tests).
  The line unit of a block is 25 chunks (24 x 64 + 48 bits). `U4L-C6`, `U4L-C7`.

## 5. Gen 4 coding (USB4 4.3.2)

* **Symbols** are 11 bits, a **Set** is four Symbols = 28 trits (one line unit); binary to ternary per Tables 4-59 .. 4-63 (the whole 2048-value table round-trips, both worked examples hold), control Symbols
  (trits 6:4 = 111t) of App. F Table F-1 (all 39 rows are known answers). `U4L-G12`, `U4L-E3`.
* **Training Sequences** (4.2.1.3.5): 448 trits = 16 Sets, header (Cursor 7E0h, Indication + complement, Counter 0Fh; TS4: Indication F0h, Counter + complement) in PAM2, body PRBS11 (TS1) / PRTS7 (TS2 .. TS4) advancing 448
  per sequence. Seeds of Table 4-66, A.9 known answers for PRBS11 / PRTS7 / PRTS19 (`tests/gen4.rs`). `U4L-G1 .. G5`.
* **RS-FEC** (4.3.2.3): RS(504,480) over GF(2^11), `p(x) = x^11 + x^2 + 1`; the generator coefficients of the specification are recomputed and compared; 12 symbol errors corrected, 13 an RDE. A block is 120 payload
  Sets + 6 redundancy Sets, distributed Set by Set over the active transmitters (4.3.2.4). De-skew Block (Table 4-70). `U4L-G10`, `U4L-G11`.
* **Scrambler** (4.3.2.7): PRTS19 and PRBS11 combined by function F, added modulo 3, then the pre-coder (4.3.2.8) from the first trit after TS4(Fh). `U4L-G13`.
* **LFPS** (3.4.1): 20 .. 80 ns period, 45 .. 55 % duty; Gen 4 Lane 0 handshake 4.1.2.4 step 4. `U4L-I7 .. I9`.
* **CL_OFF** (4.3.2.6.1, Figure 4-33): a control Symbol with CLx State (1t / 2t) and Index; 126 per transmitter on a CLx entry (`U4L-H1`), transmitters off within tTxOff (`U4L-H2`).

## 6. Sideband channel (USB4 4.1, 3.3)

Symbol encoding, LT / ELT / AT / RT Transactions, DLE stuffing, CRC-16 (poly 8005h reflected: App. A.3 Tables A-2 / A-3 are known answers; the prose "bit 7 to bit 0" cannot be right beside RefIn true, the
examples decide), the receive state machine of Table 4-14, the SB register space (Tables 4-18 .. 4-23: registers 0, 1, 5 .. 9, 12 .. 15, 18; Gen 4 TxFFE mapping per Table 4-21) and the processing of Table 4-17.
`U4L-S1 .. S13`. `tests/neg_sb.rs` drives the checker with waveforms on a 1 ns grid, so each sideband limit (970 / 1030 ns UI, 1 ms symbol gap, tCmdResponse, tATTimeout) is tested exactly at the limit and one step beyond.
A SBTX low longer than any Symbol can be low (more than 10 UI) is a Disconnect (tDisconnectTx), not a framing error.

## 7. State machines, timing, who tests what

* `port.rs`: Lane Initialization Phases 1 - 5 (4.1.2), the Lane Adapter (CLd, Training with its sub-states at Gen 2 / 3 and Gen 4, CL0, Lane Bonding, CL0s / CL1 / CL2 in `port/clx.rs` (Gen 2 / 3) and
  `port/clx4.rs` (Gen 4 CL1 / CL2), Link Recovery in `port/rec.rs`), the TxFFE register flows (4.1.2.5), Table 4-30 decisions (`port::decide`, shared with the checker). Fault injection by `Cfg::fault`
  (`port::fault`, ids 1 .. 39), one local defect each; the same ids are the Carcilator `+U4L_FAULT` / `+U4L_FAULTB` plusargs.
* `checker.rs`: both directions of the line; the rules of `rules.md` (68). The limits come from `t.rs` (Table 4-73, Table 3-33, Table 3-32), each constant names its source.
* **Time scale (defined here)**: the timers of 1 ms and above (tLTPhase4 25 ms, tLaneParams 1 .. 5 ms, tATTimeout 100 ms, tCmdResponse 50 ms, tRecoveryAbort 10 ms, tTrainingAbort ...) are divided by `Cfg::tscale` /
  `CheckCfg::tscale`; the specification values run with `tscale 1`. A Broadcast RT takes 80 us on the wire, so its interval never goes below 250 us (max 300 us): defined here.
  Timers below 1 ms (every limit of the lane datapath) are never scaled.
* **Tests** (`crates/usb4-ll/tests/`): known answers (`rs`, `scr23`, `gen4`, `enc23`, `sb`), clean links (`init`, `gen4_init`, `clean`, `clx23`, `iface`), one negative per rule (`neg`, `neg_sb`, `neg_clx`, `neg_clx4`,
  `neg_rec`, `neg_comp`, `neg_rt`; a fault run counts only when exactly its rule appears), the boundary tests that pin every field value and limit one step either side (`boundary_sb`, `boundary_g23`, `boundary_order`,
  `boundary_clx`, `boundary_g4`, `boundary_g4b`, `boundary_init`, `boundary_rt`: synthetic streams built with the codecs, so a case costs microseconds), and the gates `catalogue` (rules.md equals the enum, every
  rule id is quoted by a negative test) and `cts_map`. The mutation report is `docs/ref/usb4-ll/mutation-report.md`.
* **Carcilator** (`tools/usb4-ll/run_all.sh`): the Rust Port A with the checker and a partner on the pins of a generated SV testbench. Partners: the SystemVerilog link partner `rtl/usb4_ll_ref/usb4_ll_ref.sv`
  (Gen 3, one lane, no RS-FEC, CL1 responder; configs `sv`, `svclx` with `+FAULT=1..10` defects of its own) and a second Rust Port (configs `g3 g3fec g3x2 g2 g2x2 g4 cl1 cl1fec cl2 cl0s clx2 g4clx g4rec`, faults by
  `+U4L_FAULT` / `+U4L_FAULTB`). Every run is PASS or `FAIL:<rule ids>` and must match exactly; `run_all.sh sweep` repeats every PASS config with 20 seeds (`+U4L_SEED`, start skew and CLx timing jitter).

## 8. "defined here"

Lane interface and its clock (6600 ps / 1094 ps per unit, section 1); payload wire order; the first-Set marker `f`; SSC as an event pin; the START_RS_FEC marker as a RAW unit; time scale `tscale`; Broadcast RT interval floor;
tolerance `tol` of the checker (0 = ps-exact; the Rust Pair tests use 2 ticks because the line quantises edges to the tick); `tCLxRequest` counted from the first request of a run; the Transport Layer of the tests sends Idle
Packets only (rule C11); preset 7 as the TxFFE request; tEnterLFPS3 read as microseconds (the unit is lost in the text dump); the Gen 4 CLx entry sends all 126 CL_OFF (the specification lets a transmitter replace the last 102
by Data Sets) and each Port initiates the entry of its own transmitters (CL1 / CL2 = both did; CL0s TX / RX alone is not modelled); a Link Recovery response is measured to the first bit of the ELT_Recovery (three Symbols = 30 UI,
as the table says "first bit"); a Disconnect is an SBTX low longer than 10 UI; the Re-timer model works on Transactions, not on pins; a Gen 4 recovery test runs the timers of 1 ms and above at `tscale 5`.

## 9. ECNs (all read; "folded" = the "To" text is in the November 2025 CLEAN text and the rule follows it)

| ECN | status |
|---|---|
| SLOS1 Pattern in SET_TX_COMPLIANCE to Optional (V1, V2) | folded (Table 8-66, pattern 1111b optional); `comp.rs` has no SLOS1 pattern |
| Adding Minimum SLOS time on CLx Exit (V1, V2) | folded (tTxSLOS in Table 4-73); not checked, section 11 |
| Adding Timing Requirements for CLx Exit | folded (4.2.1.3.2.2 tLFPStoTS3); the Gen 2 / 3 exit LFPS counts are checked (`U4L-L9`), tLFPStoTS3 itself is not |
| CLx Exit Timeouts | folded (tTrainingAbort2, tTrainingError in the exit flows); the Gen 4 Port restarts training without a timeout, not checked |
| LFPS Handshake on CLx Exit Flow | folded (4.2.1.6.5.4): the Gen 4 exit uses the LFPS handshake of Lane Initialization (16 cycles after detection), checked by `U4L-I7 .. I9` |
| Gen4 Link Recovery Timing Constraints | folded and checked (`U4L-R1`, `U4L-R2`); tRecoveryRxErr / tRecoveryTLPause need a Transport Layer and error injection into a running link: not checked |
| Updating Sideband Register 12 on Asymmetric Transitions | folded (Table 4-20 Asymmetric Decision text); the decisions are computed (`decide`) and checked (`U4L-I5`), the TxFFE mapping switch is tested (`SbRegs::set_map14`) |
| SET_RX_COMPLIANCE Operation Data for Re-timer | folded (Table 8-68); not modelled |
| Error Cases and Recovery | folded (Table 4-67); Link Recovery as an error response is triggered by `initiate_recovery` only, the Port does not raise it from an RDE by itself |
| Change the conditions to clear Start TxFFE bit | folded (Table 4-23); the Gen 4 flow of `port.rs` clears it after Request Done = 0 |
| Removing Requirement to Check Return/Bounce Bit (+ Update) | the checker checks the transmitter field only (Table 4-7: shall be 0), never a receiver |
| CLx Latency Tolerance Enhancement, TMU ECNs, Notification Packet Retry Limit, Gen T ECNs, PCIe Segment, DP Clock Sync, NVM / Reset Router Operation, Receiver Multi Error-Bursts | Transport / Configuration / electrical layer: out of scope |

## 10. CTS

`docs/ref/usb4-ll/cts-map.tsv` maps every test of the Logical Layer CTS Rev 2.9 (TD 4.001 .. 4.144) to rules and test files with a status (covered / partial / gap / n/a) and a reason for every gap.
`tests/cts_map.rs` fails on an unmapped TD, a rule or test file that does not exist, or a "covered" row naming a rule that none of its test files quotes.

## 11. Not modelled or only partly covered, with reasons

* **Gen 4 CL0s (TX / RX alone), the Re-timer index of CL_OFF (Index above 0t), the Gen 4 CLx exit timers (tWarmupCL1 / CL2, tTrainingError), asymmetric Links (UNBOND, LT_SwitchRx2Tx; the decision of Table 4-30
  is computed and checked), SET_RX_COMPLIANCE state machine**: not implemented; the CTS rows in `cts-map.tsv` say so.
* **Re-timer on the line**: the Re-timer model (`retimer.rs`) forwards and answers sideband Transactions and is checked against the Re-Timer Specification rules X1 / X2; the Re-timer's lane behaviour (CL_WAKE,
  clock switch, forwarding of Ordered Sets) is not modelled, and the line checker has no per-segment view of a Link with Re-timers.
* **Link Recovery triggers**: the Port enters recovery through `Cfg::ll.initiate_gen4_recovery`; detecting an RDE / OSE / DBE and the tRecoveryRxErr / tRecoveryTLPause limits are not tied to it.
* **Link errors and timers of Gen 2 / 3 training** (tTrainingError, tTrainingAbort, CL0s exit errors), receive-side error handling beyond counting (`err_log`).
* **Compliance**: the Port sends the pattern after `Cfg::comp` is set (Pattern field of SET_TX_COMPLIANCE); the Port Operation handshake itself (SET_TX_COMPLIANCE written through the sideband / configuration space), the
  lane-by-lane pattern assignment, and SET_RX_COMPLIANCE with BER counting are not modelled. PRBS7 matches the example of Table 8-66.
* Sleep and wake (4.5), the Scrambler Re-Synchronization debug feature (4.4.8), lane margining, BER Port Operations other than the pattern generators: Configuration-Space protocols / debug / electrical.
* TxFFE negotiation content: one request cycle with a fixed preset; the receiver "evaluation" is immediate.
* Skew between lanes is zero on the line model, so the receive-side de-skew (CTS 4.020, 4.043) is not exercised.
* The SystemVerilog partner is Gen 3, one lane, no RS-FEC and answers CL1 only: it is a second independent implementation of Lane Initialization, SLOS / TS / CL0 and the CL1 exchange, not of the whole Logical Layer.

## 12. Running

```
tools/usb4-ll/test.sh                  # cargo test + clippy -D warnings (usb4-ll, usb4-ll-carc)
tools/usb4-ll/run_all.sh               # Carcilator end-to-end runs, PASS and FAIL:<rule> (CARC / CARC_SRC select the Carcilator build)
tools/usb4-ll/run_all.sh sweep         # 20 seeds of every PASS configuration
```
