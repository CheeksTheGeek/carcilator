# v9-xsched: where the four-state scheduler-side code spends, and the copy network it did not share

Base ec0538d2 (= v9-eh1: integ/v79 + v9-e902 + v9-chgst + v9-eh1 trigsplit/fwfuse). VeeR-EH1 asic dhry `+iterations=1500` on the TRST-fixed testbench (`work3`), E902 cmark `+iterations=2`,
EL2 dhry `+iterations=1000` (`work2`). `instructions:u` is exact (`perf stat`), classes are `perf record -c 1000003` on `+iterations=300` scaled to the totals; cycles are min of N
interleaved runs on CPU 1 with other lanes running (noisy), Verilator two-state re-measured in the same set. stdout md5 is identical to the base's in every build.

## 1. Where the x0-vs-two-state gap sits (EH1, G instructions, 1 500 iterations)

| class | `--two-state` | `--x-initial 0` base | `--x-initial 0` now |
|---|---:|---:|---:|
| `static_eval` (trigger sampling, flags, `fw`) | 5.44 | 13.19 | 6.62 |
| `crun*`/`ccm*` (clocked units) | 2.65 | 7.83 | 4.98 |
| `u*_f` (fast units not inlined) | in "other" (inlined) | 6.28 | 4.61 |
| `rmv*` (round-moved checks) | 1.36 | 4.53 | 2.27 |
| `dc*` + `dw*` (comb clusters) | 28.5 | 28.4 | 30.3 |
| slow `_s`/`dc_x`, runtime, rest | 5.5 | 3.0 | 2.7 |
| **total** | **43.41** | **63.23** | **51.49** |

Per call, what the four-state build executes that the two-state text does not (counts from the disassembly of the same structures in the two binaries; "calls" are per round,
207 000 rounds per 300 iterations in both builds, so the rounds are not the difference):

| structure | extra construct per call | instructions per call (x0 / two-state) | calls per round (x0 / two-state) | verdict |
|---|---|---|---|---|
| dense trigger sample | unknown-plane test `testb $1, qx; jne` (cold branch) and the reload of the state pointer | 11 / 8 | **880 / 449** | the count is the finding (section 2); the 3 per call is the plane test, left |
| mask statement `fw[w] \|= ..` | none (same text, same 3 instructions) | 3 / 3 | 880 / 449 | follows the trigger count |
| clocked-unit arm (`crun`) | output X-present test before (`bg`), after (`xb` again, `qx` compare only if set), unit-wrapper input test, store-clear test inside `_f` | about 7-9 more | the same units; groups with one trigger now merge (fewer flags and dispatch words), which is the 2.8 G that fell | arm text not changed: v8-xfwd measured the same text at -0.8 M of 4.4 G when rewritten |
| `rmv` source | two-plane code `(qv \| qx << 1) ..` against `tp` | 6-7 / 4-5 (code size 1 888 / 1 356 bytes per 64 sources) | 220 / 110 | follows the trigger count; a one-plane form was negative (below) |
| unit wrapper `u0_N` | input X-present test selecting `_f` or `_s` | 2-3 / 0 | per unit run | already the structure's own test; `_f` is `inline(always)`, only 33 are out of line |
| state layout | the unknown planes of the 880 trigger sources sit in the cold tail, one line each | | | tried, negative (below) |

## 2. The finding: the four-state build sampled twice the triggers

`static_eval` was 13.2 G against 5.4 G, of which only 2.7 G is the 3 extra instructions per sample. The rest: x0 samples **880** triggers, `--two-state` 449. The names of the extra 488: 450 `...clk` / `...CLK` variables
(the clock ports of the BHT, ICCM, DCCM and I-cache bank macros, `bht_bank.clk`, `dccm_bank.CLK`, `ic_bank_sb_way_data.CLK`, and `rvtop.clk`), each a continuous copy of a gate output (`l1clk`) or of one bit of a bus of them. In the two-state build
`carc_schedule::bitfwd` resolves such a trigger to the gate output (25 057 bit links through 3 719 copy units on the first plan) and the clocked groups merge with it; the four-state build had **0 links**:
`bitfwd` accepted two-state variables only (`classify` returned "type" for 4 997 units). Every one of the 450 copies was a trigger of its own, with its own group flag, `fw` mask, `tp` byte, `rmv` term and copy unit.

(Second cause, found on the way: for EH1 the default wire-folding pass (`gate.rs`, `Mode::Big`: state of 64..256 KB) engages at x0 and the default, not at two-state. It folds the gate outputs into their bank copies, so
the plan after it has no one-bit source left to share: 8 857 static units instead of 12 828, and 879 triggers again. Measured: base x0 with the pass off 60.96 G against 63.23 G on; two-state with the pass forced on 51.77 G against 43.41 G off.)

## 3. Changes

| # | change | EH1 default | EH1 x0 | E902 / EL2 | verdict |
|---|---|---:|---:|---|---|
| 0 | base | 67.597 G, 25.069 G cycles | 63.226 G, 20.695 G cycles | 33.825 G / 30.130 G | |
| 1 | `bitfwd` follows four-state chains (both ends of a link the same state kind), the planner aliases four-state triggers to their source (484 aliased, 544 copy units dead); gate pass alone: no change (the pass rebuilds the network) | 67.597 G (0) | 63.226 G (0) | unchanged | needs 2 |
| 2 | the default wire-folding pass stays off for a design whose clock network the planner shared (`gate::off_for_shared_xclock`) | **58.851 G (-12.9 %), 23.959 G cycles (-4.4 %)** | **51.491 G (-18.6 %), 17.513 G cycles (-15.4 %)** | 33.825 G / 30.130 G, identical to the digit (nothing aliased: E902 has 16 triggers) | **landed** |
| 3 | trigger samples and `rmv` terms test the X-present bitmap instead of the unknown-plane byte | 58.995 G (+0.2 %), L1d misses 478 M -> 312 M, cycles 23.94 -> 24.06 G | 51.633 G | | negative: -35 % L1d misses, cycles flat to +0.5 %; reverted |

`--two-state` EH1: generated source byte-identical to the base's (`cmp` of `main.rs`).

Rule 1 (`crates/carc-schedule/src/bitfwd.rs`, `stat.rs`): a bit copy unit is followed when both cells have the same state kind (`leaf_state`: plain bit vector or array of them, no view); the trigger of a chain whose every
variable is a native two-plane field samples the source (`trig_q4` = 1 bit); a copy of a four-state bit moves both planes, so the sample of the source is the sample of the copy, unknown bit included (LRM 9.4.2 table 9-2
edges are those of the source's value); a two-state copy of a four-state clock (X and Z become 0) is a different kind and keeps its own edges. The copy units leave the schedule only when nothing else reads their destination
(the existing `rd_cnt` test). Off: `CARC_NO_BITFWD_X=1` (generation time). Unsafe variant: `CARC_BITFWD_X_UNSAFE=dropall` (the four-state copy units leave although a reader remains).
Rule 2 (`gate.rs`, `design.rs`): off with `CARC_GATE_XCLOCK=1`; `CARC_GATE` set decides by itself as before.

## 4. Against Verilator (EH1 asic dhry, min of 11 interleaved on CPU 1, noisy; x0 min of 5)

| | base | now | Verilator | now / Verilator (base) |
|---|---:|---:|---:|---|
| LRM default: cycles | 25.069 G | 23.959 G | 11.471 G | **2.09x** (2.19x) |
| LRM default: instructions | 67.597 G | 58.851 G | 39.069 G | 1.51x (1.73x) |
| LRM default: branch misses | 63.2 M | 91.3 M | 5.3 M | |
| `--x-initial 0`: cycles / instructions | 20.695 / 63.226 G | 17.513 / 51.491 G | | 1.53x cycles (1.80x), 1.32x instr (1.62x) |
| `--two-state`: instructions | 43.41 G | 43.41 G (same source) | | 1.11x |
| E902 cmark: instructions | 33.825 G | 33.825 G | 30.209 G | 1.12x, unchanged |
| EL2 dhry: instructions | 30.130 G | 30.130 G | 29.796 G | 1.01x, unchanged |

Not below 1.0x. What is left of the x0 gap to two-state (8.1 G): `crun` +2.3, `dc` +1.8, `u_f` (inlined in two-state) about +2, `static_eval` +1.2 (the plane test), `rmv` +0.9. The default's own excess over x0 (7.4 G) is
X present at run time (slow clusters, dispatch words): the persistent-X lane's.

## 5. What is not done

* 441 whole-variable copies that the two-state build forwards stay in the four-state schedule: the body is `en | scan_mode` (`scan_mode` constant 0), which two-state folds to a copy and four-state cannot (`Z | 0` is X). A
  Z-freedom proof of the source would admit it (66 of them are the `rvclkhdr.enable` copies of the clock-gate cells).
* Keeping the wire-folding pass and exempting the clock-network wires from it (the pass shrinks the schedule by 31 %: it may beat "pass off" once the network is kept); the gain of a design that the planner did not
  share is untouched.
* The per-unit output tests of the clocked-unit arm (7-9 instructions per arm) and the unknown-plane test per sample (3 per trigger): a chunk-level test over packed X-present bits of the trigger sources would remove the
  second; the first needs the output bit and the input bits in one guard (the cluster form of v8-xtwin fix 2 for units). Neither was started: the trigger count was the 2x.

## 6. Verification

* `tests/xspec.rs::triggers_on_copies_of_four_state_bits_sample_the_source` (design `xbitfwd`: a clock through X and Z, a gate output copied through a bus and ports, a two-state copy of the clock, both-edge and
  negedge triggers, a data reader of the copies): native equals the interpreter with `CARC_XB_CHECK=1` with the rule and with `CARC_NO_BITFWD_X=1`; the source has fewer `let xg =` samples with the rule (red with the off switch).
* `dropping_four_state_bit_copies_that_are_read_fails_the_bit_copy_reducer`: `CARC_BITFWD_X_UNSAFE=dropall` makes native differ from the interpreter.
* stdout of EH1 (default, x0), E902 and EL2 equal to the base's (md5); EH1 `--two-state` source byte-identical.
* Builds: 1 carcilator binary (+7 incremental); generated crates (free): EH1 base x0/two-state (gen only), then 9 default/x0 variants and 3 two-state ones, E902 3, EL2 1.
