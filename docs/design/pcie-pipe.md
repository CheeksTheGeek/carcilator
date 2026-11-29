# PCIe PIPE layer (PLAN.md section 2 / D1: lane symbols, **PIPE**, transaction)

License: **GPL-3.0-or-later** for `crates/pcie-pipe`, `crates/pcie-pipe-carc` and the generator/check scripts of `tools/pipe` (they
belong to that crate set): the PHY model drives a pcieVhost node as the link partner, so the crates link the GPL pcieVhost crates (PLAN.md
section 7). The SystemVerilog MAC and testbench (`rtl/pipe_ref`) and `tools/pipe/*.sh` are proprietary (no pcieVhost code in them); the combined Carcilator binary is a combined work (internal use, owner's decision before any
distribution).

Ground truth: Intel PIPE Rev 7.1 (September 2025), extracted in `docs/ref/pipe/` (`README.md` signals and behaviour, `rules.md` rule IDs).

## What users attach where

A user whose RTL is a PCIe MAC / controller (or a soft controller) instantiates the generated shell `pipe_phy` (tools/pipe/gen_shell.py:
x1/x4/x8/x16, 8/16/32-bit data path, PCLK as PHY input or output) and wires its PIPE MAC-side ports to it. Behind the shell: a PIPE PHY
model, the Rust pcieVhost as the link partner (an endpoint that trains the link and serves memory requests from its RAM), and the PIPE checker.
The same crate also holds a reference MAC (Rust) used as the self-test of the PHY and the checker.

## Layers

```
user MAC RTL (or rtl/pipe_ref/pipe_mac.sv)  --PIPE-->  pcie-pipe::phy::Phy  --10-bit code groups-->  pcievhost Node (endpoint)
                                                 |  pcie-pipe::rules::Checker (every lane, every PCLK)
```

* `enc.rs`: 8b/10b with the pcieVhost's tables (scrambling off: PIPE puts scrambling in the MAC, Rev 7.1 Figure 2-1 p.17), decode errors and
  disparity errors (RxStatus 100/111).
* `phy.rs`: reset, power states, rate/width change with PhyStatus (and the PclkChangeOk/PclkChangeAck handshake in PCLK-as-input mode), receiver
  detect, electrical idle in both directions, TxCompliance, RxPolarity, elastic-buffer SKP add/remove (RxStatus 001/010), TxDataValid/RxDataValid
  strobing per Table 3-1, message-bus slave (registers, write_ack, read completion; RxPolarity takes effect), faults for the matrix.
* `mbus.rs`: the message-bus framing (Table 6-10..6-14).
* `rules.rs`: 30 rules, `docs/ref/pipe/rules.md`; one `negative_*` unit test each plus the catalogue gate.
* `mac.rs`, `harness.rs`: the reference MAC and the bench (MAC <-> PHY with a checker per lane).
* `partner.rs`: the pcieVhost endpoint program (options `CONFIG_TL_SPEED_EI`, `CONFIG_TL_NEGOTIATE_WIDTH`, `CONFIG_TL_LANE_REVERSAL`, skips on; none
  changes a default of the pcieVhost, G3 is untouched: `crates/pcievhost` has no change in this work).

## Timing conventions (the one decision everything else follows from)

All PIPE signals are registered at PCLK. At edge k the MAC samples the PHY's outputs registered at edge k-1, the PHY samples the MAC's outputs
registered at edge k-1, both update; **the checker watches the wires of cycle k = (MAC outputs registered at k, PHY outputs registered at k)**.
In the Carcilator foreign module the inputs it reads at an edge are the MAC's registered outputs and the checker pairs them with the PHY's outputs
before the update, which is the same pairing. A MAC that reacts to a PhyStatus pulse in the cycle after it was visible is legal; reacting in the same
cycle is not possible in hardware.

The PHY owns the symbol time base. The data-path word is `W` symbols (8/16/32-bit), PCLK runs at a fixed frequency, `N` of Table 3-1
(= PCLK x W / symbol rate) says how many PCLKs a word takes: 500 MHz x 8 bit is 1 in 2 at 2.5 GT/s and every PCLK at 5.0 GT/s, so a rate change
changes N and restarts the cadence at the completing PhyStatus. The MAC's TxDataValid pulses fill a small queue; every N PCLKs the PHY pops a word,
steps the partner once per symbol, and returns the partner's symbols (RxDataValid cadence, RxValid after COM symbol lock).

## Scrambling and the partner (an honest limit)

PIPE: scrambling is the MAC's. At 2.5 and 5.0 GT/s the pcieVhost's scrambler is the specification's (16-bit LFSR, COM resets, SKP holds), so a
spec-correct MAC and the partner interoperate over real 8b/10b code groups and the PHY never touches scrambled data. At 8 GT/s and above the pcieVhost's
lane stream is its own modelling (no 130-bit blocks on the lane, a 23-bit per-lane scrambler with seeds that are explicitly "self-consistency only,
not the specification's", framing by K-codes): see crates/pcievhost/src/codec_gen3.rs. A spec-conformant 128b/130b MAC therefore cannot train against that
partner without a block-level transcoder (sync headers, OS blocks <-> COM-based symbols, STP/SDS/EDS tokens <-> K-codes, spec scrambler <->
the model's), which is not built here (gap list below).

## Gap list

0. **Requirement 2(c) (reference MAC to Gen3-Gen5) is NOT met: the reference MAC and the SystemVerilog MAC reach Gen1 and Gen2 only.**
1. **Gen3-Gen5 (and Gen6) against the partner**: not done (first step would be a captured partner Gen3 lane trace, `b2b uc_gen3 --trace`). Needed: the transcoder above, the 128b/130b PHY half (TxStartBlock/TxSyncHeader/
   RxStartBlock/RxSyncHeader, block alignment on EIEOS with BlockAlignControl, the SKP 4-symbol add/remove, the 1-in-N block backlog strobe of section
   8.27), the equalization message-bus flows (RxEqEval, LocalFS/LF, GetLocalPresetCoefficients, TxDeemph presets) and rules PIPE-EQ-*/PIPE-BLK-*. The signals
   exist in the structures and the shells (tied), the rules are extracted in `rules.md` with status `extracted`.
2. SerDes architecture (required for 64/128 GT/s): not modelled.
3. (done, 2026-11-29) Multi-lane traffic, lane skew, polarity, elastic buffer, loopback, beacon, P2 / L1-substate handshake: see items 7-11.
   Still not modelled: RxStandby timing of a real PHY, margining, the L1-substate sideband (RxEIDetectDisable / TxCommonModeDisable),
   DeepPMReq# / DeepPMAck# / Restore#, the Nominal-Empty elastic buffer model (rule PIPE-EB-01 stays `extracted`), PCLK actually stopped in
   P2 (the model keeps the sampling grid; the PCLK-off window is "defined here" as PhyStatus held), and an SKP count drift on a lane
   that differs from another lane's inside the same ordered set at the PHY (the MAC de-skew drops the extra SKPs, see item 7).
4. (done) Every lane has its own message bus (decoder, sender, register file, RxPolarity). `tests/lanes.rs` writes different values to the
   same address on four lanes and reads them back per lane.
5. (done) The 16- and 32-bit data paths carry real traffic. The Rust `RefMac` is width-generic (`MacCfg::with_width`: symbol 0 in the low byte,
   TxDataK bit i for byte i, the state machine runs per symbol time, a word is W rows, the electrical idle ordered set is aligned to a word
   boundary as PIPE 8.19 asks) and `tests/widths.rs` links up every width x PCLK x rate (Gen1 / Gen2) x lane count (x1, x4; x8 at 16 / 32 bit):
   500 MHz at every width, 250 MHz at 16 bit and 125 MHz at 32 bit (the slowest PCLK at which Gen2 strobes every PCLK), with the checker clean
   on every lane, the memory write / read payloads equal to the 8-bit run's, and symbols and K characters counted on every byte position of the
   word (`Phy::tx_sym`, `rx_sym`, `tx_k`, `rx_k`). The SystemVerilog MAC stays 8-bit and runs behind `rtl/pipe_ref/pipe_width_adapter.sv` (packs W
   symbols into a word, splits received words; `tools/pipe/run_widths.sh`: 16-bit, 32-bit with PCLK as input and 32-bit with PCLK as output,
   Gen1 -> Gen2). x16 is shell-only. What the wide path exposed: the MAC re-anchored its TxDataValid cadence at "now" when a rate change
   completed, so the first pulses were 2 PCLK apart where Table 3-1 says N = 4 (32 bit, Gen2, 500 MHz): the cadence is now anchored on the
   last pulse; and a partner electrical idle that arrived in the middle of a word dropped the symbols already queued (the end of an
   electrical idle ordered set): they are now delivered, padded with logical idle, before RxElecIdle shows.
5b. (done) PowerDown, receiver detect (TxDetectRx and its RxStatus), TxElecIdle, TxCompliance, RxStandby / RxStandbyStatus, RxPolarity and
   the PhyStatus pulses of those requests are per lane (Table 10-1); Rate, Width, Reset#, the TxDataValid qualifier and PclkChangeAck
   (all lanes must acknowledge) are shared and read from lane 0 (a MAC drives them alike on every lane; a per-lane difference is not
   judged). Per-lane faults of the PHY (`PhyFaults`) apply to every lane. Not modelled: independent per-lane Rate / Width.
5c. Width/PCLK Rate strapped while Reset# is asserted are the initial configuration (a change afterwards is a request).
6. Rule coverage: MB-01..06, EB-02..04, LPB-02, BCN-01/02, ASY-01/02 are proven by unit negatives and Rust bench tests; the others are also caught in
   the Carcilator fault matrix (`tools/pipe/run_faults.sh`, also per lane with `FAULT_LANE`).
7. (done) Multi-lane SystemVerilog MAC (`rtl/pipe_ref/pipe_mac.sv`, parameter `NL` = 1, 4, 8; one `pipe_width_adapter` per lane): packets striped (STP /
   SDP on lane 0, PAD to the end of the row, one scrambler key per row), ordered sets replicated with the lane number in training sequences,
   per-lane FIFOs de-skewed on COM (section 10: "the MAC layer is responsible for handling lane-to-lane deskew"): a lane with COM waits for the
   others, symbols before COM on lanes that are behind are dropped, a COM that waited more than 12 symbols is stale, the SKPs after the first of an
   ordered set are dropped (one lane's buffer may have added or removed one). Lane skew and swapped lanes are line stimuli of the PHY model
   (`PhyCfg::lane_skew`, `rx_invert`; plusargs `+PIPE_LANE_SKEW=0,1,2,3`, `+PIPE_RX_INVERT=<mask>`); the MAC fixes an inverted lane (TS identifier
   D21.5 / D26.5) through that lane's own message bus (register 3h bit 1). At 16 / 32 bits a symbol of skew below the word width shows at the
   PIPE as a word (each lane locks its words at its own COM). `tools/pipe/run_multilane.sh`: x4 / x8 x 8 / 16 / 32 bit x Gen1 / Gen2, clean / skew / skew +
   polarity, and the per-lane fault matrix on lanes 1 and N-1 (8-bit builds). Found on the way: a TS2 in Recovery.RcvrLock is a legal step
   (eight TS1 *or* TS2), the Rust and SV MACs required TS1 only.
8. (done) Elastic buffer (section 8.14 half-full model, `EbCfg`): clock offset `ppm` between the recovered and the local clock moves the fill by
   one symbol per offset step, applied where the PHY can stretch / shrink the stream to the partner (inside a SKP ordered set of the MAC's transmit
   stream; the pcieVhost has no elastic buffer, so this stands in for the partner's), SKP add / remove at the write side (status 001 / 010 on the
   word that carries COM, any byte), overflow (symbol dropped, 101 at the drop point) and underflow (EDB inserted, 110), decode error with EDB
   (100), the section 8.15 priority. Rules EB-02..04. Model bound (defined here): delivery starts at nominal + one word (6 + W symbols), the
   offset steps only fire at a SKP of the MAC's own transmit stream (at most one per ordered set).
9. (done) Loopback (section 8.16): the PHY loops the partner's code groups back one symbol time later, ignores the MAC's data, sends three
   more looped symbols after TxElecIdle ends it (the electrical idle ordered set); rules LPB-01 (PHY keeps presenting received data; the 64 / 16
   PCLK bounds are defined here) and LPB-02 (MAC leaves loopback with or before TxElecIdle). The MACs (Rust, SV) enter it once the data link is up and
   resume with a SKP ordered set.
10. (done) Beacon (P2, TxElecIdle low, section 8.8; RxElecIdle deasserted in P2, section 8.11; the stimulus window is `beacon_rx`, defined here): rules
   BCN-01 (end the beacon before leaving P2) and BCN-02 (RxValid stays low in P2).
11. (done) PHY-specific PCLK-less states for L1 substates (PowerDown 4 = L1.1, 5 = L1.2, defined here; section 8.3.1 leaves 4..15 to the PHY) with the
   AsyncPowerChangeAck handshake (port `async_power_change_ack_L`), rules ASY-01 / ASY-02. Not in the SystemVerilog MAC (Rust bench and rig tests only).
12. Carcilator runs of items 8-9: `tools/pipe/run_elastic.sh` (x1, 16-bit PCLK-in and 32-bit PCLK-out: +-300 ppm for 250000 PCLK in L0 with the checker clean,
   SKP add / remove knobs, overflow and underflow with their status codes and no rule violation, loopback and a memory round trip after it, a decode
   error in a SKP). Fault matrix rows EB-02, EB-03, EB-04, LPB-01 and LPB-02 in `tools/pipe/run_faults.sh`. Known limit: at 16 / 32 bits the width adapter
   re-times TxElecIdle and TxDataValid, so three pin-level MAC faults (rate change with TxElecIdle low, detect without TxElecIdle, TxElecIdle toggle
   without TxDataValid) are only exercised on the 8-bit builds.
