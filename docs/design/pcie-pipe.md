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
3. Not modelled: the elastic-buffer SKP add / remove knob at 16 / 32 bit (it needs a look-ahead the word delivery does not have; `skp_adjust` is ignored when the data path is wider than 8 bit), loopback, beacon, P2 asynchronous mode (P2 is modelled as a one-pulse PhyStatus state), L1 substates and the DeepPM/Restore signals,
   RxStandby timing of a real PHY, elastic buffer overflow/underflow and drift (the SKP add/remove is a test knob, no clock-offset model), margining,
   multi-lane skew, polarity inversion at the lane (RxPolarity is a register that inverts the received code groups).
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
6. Rule coverage: MB-01..06 are proven by unit negatives only (the SystemVerilog MAC does not misuse the message bus); the other 24 are also caught in
   the Carcilator fault matrix.
