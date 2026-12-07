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
* Gen 4 Link Recovery (4.4.7) with the ECN timing (tRecoveryResponse, tRecoveryTxOff, tRecoveryAbort), raised by the Port itself on an RS-FEC Decoder Error or a De-skew Buffer Error (`port/rec.rs`),
  with tRecoveryRxErr (150 us) and tRecoveryTLPause (13 us) checked (`U4L-R4`, `U4L-R5`, section 15).
* Gen 4 CL0s (TX alone, RX alone), the CL_OFF series of a Link with Re-timers (Index 1 .. N), the CL0s exit flow (24 CL0s_EXIT Ordered Sets per phase, TS1 .. TS4, `port/clx4.rs`), the Gen 4 CLx exit timers
  (tWarmupCL1 / CL2, tTrainingError; `U4L-H3 .. H10`, `checker/lp4.rs`).
* Gen 4 asymmetric Link transitions, the four flows Symmetric to 3 receivers / 3 transmitters and back (UNBOND, CL_OFF of the switching lane, LT_SwitchRx2Tx / LT_SwitchAck, tSwitchAck, tActivateNewTx,
  the training of the new lane, the De-skew Block over all lanes, register 12 after the transition; `port/asym.rs`, `checker/asym.rs`, `U4L-A1 .. A7`, section 14).
* SET_RX_COMPLIANCE (`port/rxc.rs`, `checker/rxc.rs`, `U4L-K2 .. K5`, section 16) including the Re-timer Completion Data of the ECN (`lane_rt.rs`).
* The lane behaviour of on-board Re-timers (`lane_rt.rs`: forwarding with tLatency, the shutdown on the CL_OFF Index, the own per-Port LFPS / TS1 / TS2 / clock-switch handshake of the Gen 4 CL1 / CL2 exit `rt_exit.rs`, of the
  CL0s exit and of the new lane of an asymmetric transition `rt_one.rs`; `LaneRtChk`, `rt_exit_chk.rs`, `U4L-X3 .. X10`, sections 17, 18) on Links with one and two Re-timers.
* Gen 2 / Gen 3 training timers (tTrainingAbort1 / 2, tTrainingError; `U4L-D3`, `U4L-D4`) and lane-to-lane skew at the transmitter and receiver (`skew.rs`, `U4L-D1`, `U4L-D2`, CTS TD 4.020, 4.043).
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
  (`port::fault`, ids 1 .. 71), one local defect each; the same ids are the Carcilator `+U4L_FAULT` / `+U4L_FAULTB` plusargs.
* `checker.rs`: both directions of the line; the rules of `rules.md` (96). The limits come from `t.rs` (Table 4-73, Table 3-33, Table 3-32), each constant names its source.
* **Time scale (defined here)**: the timers of 1 ms and above (tLTPhase4 25 ms, tLaneParams 1 .. 5 ms, tATTimeout 100 ms, tCmdResponse 50 ms, tRecoveryAbort 10 ms, tTrainingAbort ...) are divided by `Cfg::tscale` /
  `CheckCfg::tscale`; the specification values run with `tscale 1`. A Broadcast RT takes 80 us on the wire, so its interval never goes below 250 us (max 300 us): defined here.
  Timers below 1 ms (every limit of the lane datapath) are never scaled.
* **Tests** (`crates/usb4-ll/tests/`): known answers (`rs`, `scr23`, `gen4`, `enc23`, `sb`), clean links (`init`, `gen4_init`, `clean`, `clx23`, `iface`, `clx4_lp`, `asym`, `skew_rx`), one negative per rule (`neg`, `neg_sb`,
  `neg_clx`, `neg_clx4`, `neg_clx4b`, `neg_rec`, `neg_rec2`, `neg_comp`, `neg_rt`, `neg_rtlane`, `neg_rtasym`, `neg_train`, `neg_asym`, `neg_rxc`; a fault run counts only when exactly its rule appears), the boundary tests that pin every
  field value and limit one step either side (`boundary_sb`, `boundary_g23`, `boundary_order`, `boundary_clx`, `boundary_g4`, `boundary_g4b`, `boundary_init`, `boundary_rt`, `boundary_lp4`, `boundary_train`,
  `boundary_asym`, `boundary_rec2`, `boundary_rtexit`: synthetic streams built with the codecs or the event interface of the checker, so a case costs microseconds), `boundary_port` (the Port's own timers at the picosecond and the conditions that gate its flows, on a Port whose state is set through `test_*` hooks), `sv_vectors` (the
  SystemVerilog Gen 4 engine against the Rust codec, `tools/usb4-ll/sv_vectors.sh`), and the gates `catalogue` (rules.md equals the enum, every
  rule id is quoted by a negative test) and `cts_map`. The mutation report is `docs/ref/usb4-ll/mutation-report.md` (checker: `tools/mutate/mutate.py`; Port timer and state code: `tools/usb4-ll/mutate_port.py`).
* **Carcilator** (`tools/usb4-ll/run_all.sh`): the Rust Port A with the checker and a partner on the pins of a generated SV testbench. Partners: the SystemVerilog link partner `rtl/usb4_ll_ref/usb4_ll_ref.sv`
  (Gen 2 and Gen 3, one lane, no RS-FEC, CL1 / CL2 responder; configs `sv`, `svclx`, `svcl2`, `svg2` with `+FAULT=1..10` defects of its own, each caught by its own rule; Gen 4 on two lanes with RS-FEC and the CL0s responder, `usb4_ll_g4.sv`, configs `sv4`, `sv4cl0s`, `+FAULT=11..18`) and a second Rust Port (configs `g3 g3fec g3x2 g2 g2x2 g4 cl1 cl1fec cl2 cl0s clx2 g4clx g4rec g4cl0s g4asym
  g4rxc g3rxc g4err g3skew g3train g4rt1 g4rt2 g3rt2 g2rt1 g4rtx1 g4rtx2 g4rtas1 g4rtas2`, the SystemVerilog partner at Gen 4 `sv4 sv4cl0s`, faults by `+U4L_FAULT` / `+U4L_FAULTB`; Re-timers `+U4L_RTFAULT`, `+U4L_RTFAULT2`). The host instance applies the Re-timer chain (`RTS`), lane skew (`SKEW_NS`),
  one injected uncorrectable block (`ERR_US`) or illegal sync header (`SYNC_ERR_US`), SET_RX_COMPLIANCE (`RXC_US`) and the asymmetric transition (`ASYM`, `ASYM_US`) to its own Port. Every run is PASS or `FAIL:<rule ids>` and must match exactly; `run_all.sh sweep` repeats every PASS config with 20 seeds (`+U4L_SEED`, start skew and CLx timing jitter).

## 8. "defined here"

Lane interface and its clock (6600 ps / 1094 ps per unit, section 1); payload wire order; the first-Set marker `f`; SSC as an event pin; the START_RS_FEC marker as a RAW unit; time scale `tscale`; Broadcast RT interval floor;
tolerance `tol` of the checker (0 = ps-exact; the Rust Pair tests use 2 ticks because the line quantises edges to the tick); `tCLxRequest` counted from the first request of a run; the Transport Layer of the tests sends Idle
Packets only (rule C11); preset 7 as the TxFFE request; tEnterLFPS3 read as microseconds (the unit is lost in the text dump); the Gen 4 CLx entry sends all 126 CL_OFF (the specification lets a transmitter replace the last 102
by Data Sets) and each Port initiates the entry of its own transmitters (CL1 / CL2 = both did; CL0s TX / RX alone: one Port initiates, the other stays in CL0s); a Link Recovery response is measured to the first bit of the ELT_Recovery (three Symbols = 30 UI,
as the table says "first bit"); a Disconnect is an SBTX low longer than 10 UI; the Re-timer model works on Transactions, not on pins; a Gen 4 recovery test runs the timers of 1 ms and above at `tscale 5`.

## 9. ECNs (all read; "folded" = the "To" text is in the November 2025 CLEAN text and the rule follows it)

| ECN | status |
|---|---|
| SLOS1 Pattern in SET_TX_COMPLIANCE to Optional (V1, V2) | folded (Table 8-66, pattern 1111b optional); `comp.rs` has no SLOS1 pattern |
| Adding Minimum SLOS time on CLx Exit (V1, V2) | folded (tTxSLOS in Table 4-73); not checked, section 11 |
| Adding Timing Requirements for CLx Exit | folded (4.2.1.3.2.2 tLFPStoTS3); the Gen 2 / 3 exit LFPS counts are checked (`U4L-L9`), tLFPStoTS3 itself is not |
| CLx Exit Timeouts | folded and checked: Gen 2 / 3 tTrainingError / tTrainingAbort (`U4L-D3`, `U4L-D4`), Gen 4 tTrainingError of a CLx exit ends in a Link Recovery 480 .. 700 us after the exit began (`U4L-H10`) |
| LFPS Handshake on CLx Exit Flow | folded (4.2.1.6.5.4): the Gen 4 exit uses the LFPS handshake of Lane Initialization (16 cycles after detection), checked by `U4L-I7 .. I9` |
| Gen4 Link Recovery Timing Constraints | folded and checked (`U4L-R1`, `U4L-R2`, and with errors injected into a running link `U4L-R4` tRecoveryRxErr, `U4L-R5` tRecoveryTLPause) |
| Updating Sideband Register 12 on Asymmetric Transitions | folded (Table 4-20 Asymmetric Decision text); the decisions are computed (`decide`) and checked (`U4L-I5`); after a transition the Port updates Asymmetric Decision (Tx) / (Rx) from the Negotiated Link Width and the checker reads it (`U4L-A6`); the TxFFE mapping switch is tested (`SbRegs::set_map14`) |
| SET_RX_COMPLIANCE Operation Data for Re-timer | modelled: Receiver State 010b is "ready for Clock Switch" at a Re-timer (`LaneRt::set_rx_compliance`, the Clock Switch field moves the Channel to Forwarding), "ready for SSC activation" at a Router; checked by `U4L-K3`, `U4L-K4` |
| Error Cases and Recovery | folded (Table 4-67); a Gen 4 Port raises Link Recovery by itself on an RDE and a DBE (`link_error4`, `deskew_note`) and on a Timeout Error of a CLx exit; the Gen 4 OSE is optional and only counted (`err_log`) |
| Change the conditions to clear Start TxFFE bit | folded (Table 4-23); the Gen 4 flow of `port.rs` clears it after Request Done = 0 |
| Removing Requirement to Check Return/Bounce Bit (+ Update) | the checker checks the transmitter field only (Table 4-7: shall be 0), never a receiver |
| CLx Latency Tolerance Enhancement, TMU ECNs, Notification Packet Retry Limit, Gen T ECNs, PCIe Segment, DP Clock Sync, NVM / Reset Router Operation, Receiver Multi Error-Bursts | Transport / Configuration / electrical layer: out of scope |

## 10. CTS

`docs/ref/usb4-ll/cts-map.tsv` maps every test of the Logical Layer CTS Rev 2.9 (TD 4.001 .. 4.144) to rules and test files with a status (covered / partial / gap / n/a) and a reason for every gap.
`tests/cts_map.rs` fails on an unmapped TD, a rule or test file that does not exist, or a "covered" row naming a rule that none of its test files quotes.

## 11. Not modelled or only partly covered, with reasons

* **Re-timers**: a Gen 4 Re-timer runs its own LFPS and TS1 / TS2 handshake per Port and the clock switch on a CL1 / CL2 exit, a CL0s exit and the new lane of an asymmetric transition (section 18); what stays a
  forwarder: Lane Initialization (the Ports' training runs end to end through the delay line, the sideband Transactions go direct and through the Transaction-level model `retimer.rs`; the LT_SwitchRx2Tx /
  LT_SwitchAck forwarding time tForwardSwitch is instantaneous on the direct sideband wire), the Gen 2 / 3 exits (CL_WAKE1 / CL_WAKE2 Symbols and the Gen 2 / 3 clock switch of 4.2.4.3.1 are not modelled: a Gen 2 / 3 Re-timer
  is transparent in every state), the receiver shutdown of the switching lane within tRxShut (not observable on the pins), CL1 / CL2 exits and Link Recovery of a Link that is asymmetric.
* **SET_RX_COMPLIANCE**: the Port enters and leaves RX Compliance mode, skips the LFPS handshake at Gen 4 and reports the Receiver State; the Receiver State 001b / 010b are derived from the Port's own progress (defined here),
  not from a test equipment that sends PRBS11 / PRTS7 / PRTS19, and no BER is counted. The operation itself is a Configuration Layer Port Operation: the harness delivers it through `Port::set_rx_compliance`.
* **Link Recovery triggers**: RDE and DBE start the recovery; the Gen 4 OSE (optional in Table 4-67) is only counted. The Carcilator run injects an uncorrectable block, not every error pattern.
* **Gen 2 / 3**: the CL0s exit error flow (CTS 4.038), the link-error flows 4.037 / 4.040 / 4.041 beyond what the negatives pin, tBonding expiry.
* **Compliance**: the pattern after `Cfg::comp` (SET_TX_COMPLIANCE) is generated and checked; the Port Operation handshake of SET_TX_COMPLIANCE itself and BER counting are not modelled. PRBS7 matches the example of Table 8-66.
* Sleep and wake (4.5), the Scrambler Re-Synchronization debug feature (4.4.8), lane margining, BER Port Operations other than the pattern generators: Configuration-Space protocols / debug / electrical.
* TxFFE negotiation content: one request cycle with a fixed preset; the receiver "evaluation" is immediate.
* The SystemVerilog partner (`rtl/usb4_ll_ref`) is a second, independent implementation of Lane Initialization at Gen 2 / 3 (one lane, no RS-FEC, 64b/66b and 128b/132b, SLOS / TS / CL0, the CL1 / CL2 responder) and, with
  `GEN4 = 1`, of Gen 4 on two lanes (`usb4_ll_g4.sv`, section 18): Phase 3 / 4 decision, the TxFFE register 14 flows, the LFPS handshake, TS1 .. TS4 with PRBS11 / PRTS7 bodies, SSC and the Counter, the scrambler and pre-coder,
  RS(504,480) blocks over two lanes with the De-skew Block and the CL0s (RX) responder with the CL0s_EXIT phases. Not in the SystemVerilog partner: Gen 4 CL1 / CL2, Link Recovery, asymmetric transitions, error injection
  and correction (the Rust partner covers them), and the receive side checks no RS code word (it needs only the Symbols of the Ordered Sets).

## 12. Running

```
tools/usb4-ll/test.sh                  # cargo test + clippy -D warnings (usb4-ll, usb4-ll-carc)
tools/usb4-ll/run_all.sh               # Carcilator end-to-end runs, PASS and FAIL:<rule> (CARC / CARC_SRC select the Carcilator build)
tools/usb4-ll/run_all.sh sweep         # 20 seeds of every PASS configuration
```

## 14. Asymmetric transitions (USB4 4.2.2.5, 4.2.2.6; CTS TD 4.105, 4.106)

`port/asym.rs` runs both roles of the four flows (Symmetric to 3 receivers, 3 transmitters to Symmetric, Symmetric to 3 transmitters, 3 receivers to Symmetric; `tests/asym.rs`): the initiator (the Port whose Connection
Manager set `LlConfig::start_asym_flow` with `target_asym`) sends the UNBOND block (120 UNBOND Ordered Sets + 6 Redundancy Sets, the blocks after it are distributed over one lane less), CL_OFF with CLx State 1t on the
switching lane (126 Ordered Sets, one more run per Re-timer), goes off and sends LT_SwitchRx2Tx. The partner answers LT_SwitchAck after tSwitchAck (defined here: 2 ms inside 1 ms .. 10 ms), starts LFPS on its new
transmitter tActivateNewTx (defined here 1.5 ms, minimum 1 ms) after the end of the LT_SwitchAck, and runs the CL0s exit flow on that one lane (24 CL0s_EXIT per phase, TS1 .. TS4 with Counters 0h .. Fh); the initiator
uses the new receiver from the De-skew Block, which the responder sends over all lanes. Register 12 then reports the new Asymmetric Decision (ECN). Rules: `U4L-A1` UNBOND block, `U4L-A2` CL_OFF of the switching lane,
`U4L-A3` LT_SwitchRx2Tx / LT_SwitchAck order and tSwitchAck, `U4L-A4` tActivateNewTx, `U4L-A5` De-skew Block over all lanes, `U4L-A6` register 12, `U4L-A7` tTrainingAbort1 (a transition that hangs ends in a Disconnect,
never earlier). The timer limits are at the limit and one picosecond beyond in `boundary_asym.rs` (event interface `asym_hook_*`), one faulty Port per rule in `neg_asym.rs`, the Carcilator config `g4asym`.

## 15. Link Recovery from errors, Gen 2 / 3 training timers, skew

* `U4L-R4` / `U4L-R5`: a Port that detects an uncorrectable RS-FEC block starts the recovery at once (tRecoveryRxErr 150 us to the last bit of the ELT_Recovery) and stops Transport Layer packets within tRecoveryTLPause
  (13 us = PENDING_HP_TIMER 20 us minus 7 us; the model's Transport Layer sends 4-byte packets, defined here). `Port::rx_inject` is the error channel of the tests; the Carcilator config `g4err`.
* `U4L-D1` transmit skew (26 ns), `U4L-D2` a restart needs a cause (the receiver tolerates 44 ns), `U4L-D3` tTrainingAbort1 / 2 (the Disconnect is neither earlier than the minimum nor later than 1.5 times), `U4L-D4`
  tTrainingError (Timeout Error, back to Training.LOCK1, 480 .. 700 us). Lane skew is a per-lane delay (`skew.rs`) on the line (`Pair::skew`, host `SKEW_NS`).

## 16. RX Compliance (USB4 8.3 SET_RX_COMPLIANCE, Tables 8-67 / 8-68)

`Port::set_rx_compliance(meta)` takes the Operation Metadata (`RxcMeta`: Port, Adapter RX0 .. RX2, Transmitter State, Clock Switch) and returns the Completion Data of a Gen 4 Link. In RX Compliance mode the Training to CLd
timeouts of 4.2.1.3.3 are disabled until SBRX was low for tDisconnectRx, and a Gen 4 Port enables its receivers without the LFPS handshake. Rules: `U4L-K2` (no timeout abort in the mode), `U4L-K3` (Completion Data: Receiver
State 000b .. 010b, reserved bits zero, none on a Gen 2 / 3 Link), `U4L-K4` (Receiver State follows the operations), `U4L-K5` (no LFPS). Tests `neg_rxc.rs`, Carcilator `g4rxc`, `g3rxc`.

## 17. Re-timer lanes (Re-Timer Specification 2.0, 4.2, 4.6)

`lane_rt.rs`: `LaneRt` (one Re-timer, both directions) and `LaneRtChk` (its observer). Index of direction A to B is the number of the Re-timer counted from Router A, of B to A counted from Router B. A Re-timer further
down the chain closes when the upstream transmitter stops after a CL_OFF with a smaller Index went by (defined here). `Pair::with_retimers` (tests) and the host parameter `RTS` put one or two Re-timers on the Link. Rules:
`U4L-X3` tLatency (50 ns Gen 2, 30 ns Gen 3 / 4), `U4L-X4` no bit or trit added, discarded or changed, `U4L-X5` tRtTxOff 50 .. 150 ns after the first trit of the CL_OFF with the Re-timer's Index (on Lane 1 / 2 in an
asymmetric transition too); `U4L-X6` .. `U4L-X10`, section 18. Tests `neg_rtlane.rs`
(links at Gen 2 / 3 / 4 through one and two Re-timers, Gen 2 / 3 CL0s / CL1 / CL2, Gen 4 CL0s / CL1 / CL2 with every Re-timer shutting down and waking on LFPS), Carcilator `g4rt1 g4rt2 g3rt2 g2rt1`.

## 18. Re-timer exit flows, asymmetric transitions, SystemVerilog Gen 4 (Re-Timer Specification 2.0, 4.1.3.2, 4.2.4.3.2, 4.4.1)

* **CL1 / CL2 exit** (`rt_exit.rs`, observer `rt_exit_chk.rs`): both directions of the Re-timer are off and LFPS arrives on Lane 0 of a Port. The Re-timer then does **not** forward the exit between the Routers: per Port it answers the Router
  that sent the LFPS on its own transmitter (within tWarmUpCL1 / tWarmUpCL2) and forwards the first LFPS to the other Port (within tOBCL1ForwardLFPS 10 us / tOBCL2ForwardLFPS 20 us, a recommendation in the specification and a limit
  here), stops the LFPS 16 cycles after it arrived at its own receiver (and tEnterLFPS3 after its transmitter went off), idles tPreData, sends TS1 (Indication 1h, 2h once its receivers are ready) and TS2 (3h, then 4h once a TS2 arrived on
  every lane, defined here) of its own, and on TS3 at the receiver of one Port sends TS2.clksw on the transmitter of the other for tPreClkSw (2 .. 3 us) and then forwards the receiver's stream (the Clock Switch Flow, 4.1.3.2:
  tTS3Detect 2 us, tSwitchNoSSC 10 us). Rules `U4L-X6` (LFPS answer / forward), `U4L-X7` (LFPS stop, tPreData), `U4L-X8` (TS order and conditions), `U4L-X9` (clock switch times). The checker reads what arrives at each Port
  (`Checker::feed_arrival`, `checker/arr.rs`) for U4L-I7, H7, H8 and the CL0s_EXIT phases, because the LFPS and the Training Sequences a Port receives come from the Re-timer, not from the other Port.
* **CL0s exit** and the **new lane of an asymmetric transition** (`rt_one.rs`, observer `OneObs`): the Re-timer forwards the LFPS (1 us, limit tOBCL1ForwardLFPS), keeps it up until 16 cycles and the CL0s_EXIT with Phase 00t of the other
  Port arrived, idles tPreData, sends TS1 and, once Phase 01t arrived, TS2, and switches on TS3 as above; the other lanes and the opposite direction are forwarded untouched. Same rules `U4L-X6 .. X9`.
* **Asymmetric transition** (4.4.1): on UNBOND the Re-timer watches Lane 1 / 2 for its CL_OFF Index and shuts that lane down tRtTxOff later (`U4L-X5`; a Re-timer further down closes when the upstream transmitter stops); the
  LT_SwitchRx2Tx / LT_SwitchAck Transactions reach the Re-timer through `Port::lt_log` (the harness stands in for the sideband forwarding); the new lane of the other direction carries LFPS only when its receiver detected LFPS and
  tActivateNewTx elapsed since the LT_SwitchAck (`U4L-X10`). Needs three lane pins per direction (`LaneRt::new(.., lanes = 3, ..)`). The Carcilator run of the defect (`+U4L_RTFAULT=36`, 5 us before
  tActivateNewTx) ends in exactly `U4L-X10`: the initiating Port answers the premature LFPS with CL0s_EXIT Ordered Sets at once, before the responder's own LFPS, so the Link checker opens the CL0s exit of the new lane
  from the first LFPS that arrives at the initiating Port on a new lane (`Checker::asym_arrival`, from `feed_arrival`) and does not report H5; `neg_rtasym.rs::x10_..` has both views (Re-timer observer X10 only, Link checker quiet), H5 keeps its own negatives (`neg_clx4b.rs`, `boundary_lp4.rs`).
* **Defined here**: the Re-timer's own timings (1 us / 5 us forward, 500 ns answer, 1 us to the clock switch, 2.5 us of TS2.clksw), equalization finished = a TS2 on every lane, a Re-timer works on a Link of two lanes (three pins for
  an asymmetric Link), the Ports count an OSE where the clock switch changes the pseudo-random sequence of the Training Sequences they receive (optional, Table 4-67).
* **SystemVerilog partner at Gen 4** (`usb4_ll_g4.sv`, `usb4_ll_ref.sv` with `GEN4 = 1`): written from the specification, not from the Rust code. `tools/usb4-ll/sv_vectors.sh` is a gate: 51 known answers of the Gen 4 coding (Training
  Sequence Sets of both lanes, RS blocks, De-skew Block, CL0s_EXIT block, scrambled / pre-coded Sets, Symbol coding) printed by the SystemVerilog code under iverilog are identical to the ones of the Rust codec. Faults: `+FAULT=11`
  four TS1 (`U4L-G7`), 12 TS4 Counter skip (`U4L-G8`), 13 the TS4 Counter steps 500 ns after SSC activation (`U4L-G9`), 14 no De-skew Block (`U4L-G10`), 15 LFPS of 4 cycles (`U4L-I7`), 16 tPreData 300 ns (`U4L-I8`), 17 a wrong redundancy Symbol (`U4L-G11`),
  18 a lone control Symbol behind the CL0s_EXIT Ordered Sets (`U4L-G12`).
