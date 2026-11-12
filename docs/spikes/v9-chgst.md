# v9-chgst: change detection at the producing store, and what the four-state default really spends

Base 9454911e (integ/v79 + v9-e902 rules). Default build (LRM four-state, no PGO). Counts are `instructions:u` (exact); cycles are `cycles:u`, min of 11 interleaved runs on CPU 1
with other lanes running (noisy), Verilator two-state re-measured in the same set. E902 cmark `+iterations=2`; EH1 asic dhry `+iterations=1500`; EL2 dhry `+iterations=1000`
(TRST-fixed testbench `work2`). stdout md5 equals the base's in every build.

**EH1 needs a TRST-fixed testbench too.** RTLMeter's EH1 `tb_top.sv` ties `.jtag_trst_n(1'b0)`; at the four-state default the stock testbench never finishes (60 s for `+iterations=5`, Verilator 0.13 s):
the TAP's `always @(posedge tck or negedge trst)` never sees the X->0 edge (v8-xchain). All EH1 numbers below use a copy (`/mnt/ssd/carc-lanes/v9-chgst/work3`) with
`initial begin jtag_trst_pulse = 1; #1 jtag_trst_pulse = 0; end` wired to the port; the Verilator reference is the stock two-state build (it has no X).

## 1. Census (`CARC_CHGST_LOG=1`, one `CHGST` line per cluster; `CARC_PROF_CL` for the runs)

Static (generation, default):

| | E902 | EH1 asic | EL2 |
|---|---:|---:|---:|
| clusters | 991 | 1501 | 1224 |
| steps per cluster | 12 (all) | 12 (all) | 12 (all) |
| outputs (cluster-wide) | 4730 | 9138 | 7924 |
| of them in a tracked block / array / wide (>128 b) | 3968 / 468 / 264 | 7648 / 0 / 537 | 7089 / 111 / 334 |
| block bytes (all clusters) | 8384 | 21728 | 19408 |
| clusters with <= 2 outputs | 509 | 490 (134 with none) | 253 |
| clusters with block <= 16 B | 387 | 803 | 783 |

Dynamic (cluster runs of the benchmark, weighted by runs):

| | E902 (2 it) | EH1 (300 it) | EL2 (300 it) |
|---|---:|---:|---:|
| cluster runs | 106.0 M | 36.6 M | 42.3 M |
| runs that change nothing | 36.7 % | 52.4 % | 52.0 % |
| outputs per run | 8.98 | 5.38 | 7.31 |
| 16-byte block chunks per run | 1.27 | 0.89 | 1.18 |
| mark groups per run | 6.76 | 4.02 | 4.61 |
| runs of clusters with 1-2 outputs | 2.0 % | 15.0 % (plus 26.7 % with none) | 8.8 % |
| runs of clusters with 5+ outputs | 96.9 % | 47.6 % | 77.3 % |

Reading: the runs sit in clusters with 5-16 narrow outputs in about one 16-byte chunk. The block compare is one snapshot (2 instructions per chunk) plus one diff (about 6): about 10 instructions
per run for 9 outputs. A detection at the store costs a load, a compare and a flag update per output (3 or more, v8-wmark measured +2.4..+7.2 % instructions when forced), so 27 instructions for the same 9
outputs. Exit-compare from locals has the same per-output cost (the old value is a load, the compare a `cmp`/`setne`, the flag an `or`); it saves the 2-instruction snapshot only. What the
change detection spends is the **mapping**: 6.8 groups per E902 run, each `rm & mask != 0` then `dm |= flag << bit` at about 5 instructions, 34 per changed run (63 % of runs), 2/3 of the
detection cost (about 10 % of E902's instructions in all). A per-output form removes the `rm & mask` test (2-3 instructions per group) and adds 3 per output, so it loses whenever
outputs > groups, which holds for 96 % of E902 runs. The cost rule the brief allows ("only pays for some unit shapes") selects clusters with outputs <= chunks: 2 % of E902 runs, 15 % of EH1 runs, 9 % of EL2. **Not built, not re-measured here**: the analytic bound above plus v8-wmark's measurements (which used the same per-output cost) say it cannot win; the
archived implementation (`archive/lane/v8-wmark`) applies with 6 conflicts on this base (xouts, wtrack, xf) and was not ported.

## 2. Experiments

| # | change | E902 instr | EH1 instr | EL2 instr | verdict |
|---|---|---:|---:|---:|---|
| 0 | base | 34.330 G | 80.359 G | 30.249 G | |
| 1 | `crun`/`ccm` as `if bit` chain (`CARC_DISPATCH_SEQ=1`, already in the tree, opt-in) | 34.963 G (+1.8 %; branch misses 28.8 -> 64.4 M) | 80.646 G (+0.4 %; 62 -> 72.5 M) | 30.833 G (+1.9 %; 29.0 -> 39.7 M) | negative on all three; stays opt-in |
| 2 | exit-compare from locals / write-site marks | not built, see section 1 | | | negative by census |
| 4 | unconditional cluster marks, no any-changed test (`CARC_NO_ANY_SKIP=1`, coordinator's v9-xsplit lead; on top of 3) | 36.096 G (+5.9 % vs 3; branch misses 23.0 -> 18.3 M; one-run cycles 13.01 vs 12.64 G) | 72.208 G (+1.1 %; 74.9 -> 65.8 M; 29.56 vs 27.82 G) | 31.376 G (+4.0 %; 31.0 -> 22.9 M; 12.40 vs 12.12 G) | negative: fewer mispredicts, more instructions, cycles worse on all three (single noisy run); stays off |
| 3 | **four-state edge samples read one plane while bit 0 of the unknown plane is clear** | 34.080 G (-0.7 %) | 71.389 G (**-11.2 %**) | 30.177 G (-0.2 %) | **default on** (`CARC_NO_TRIGFAST=1` reverts) |

Experiment 3 is not change detection. The EH1 profile of the base put 31.7 % of all instructions in `static_eval`, the trigger sampling: each of EH1's edge triggers is a two-plane variable, so every sample
built a 2-bit code `(qv & 1) | (qx & 1) << 1` and evaluated the four terms of table 9-2 against the previous 2-bit sample, for every trigger on every round. With bit 0 of the unknown plane clear the code is
the value bit, and the terms reduce to `c == 1 && prev != 1` (posedge) and `c == 0 && prev != 0` (negedge) (prev in {0,1,X,Z} coded 0..3; proof by the four cases). The generated sample is
`let xg = xl((s.qx<N> & 1) != 0); let c = if xg { general } else { (s.qv<N> & 1) as u8 }; t = if xg { table 9-2 terms } else { reduced terms }`, `xl` being the existing unlikely hint. `static_eval` fell from 31.7 % to
23.1 % of EH1. The same on `--x-initial 0` EH1: 77.69 -> 68.72 G (-11.5 %). `--two-state`: the generated source of E902 is byte-identical to the base's (the sample is only two-plane under `xspec`).

Where it lives: `stat.rs` (`trig_known_parts`, `c_init` in the three sampler forms: default, sparse, `CARC_TG`).

## 3. Measured against Verilator

Filled in from `runs/cyc_*` (min of 11 interleaved, noisy):

| design (min of 11 interleaved, noisy) | base cycles | now cycles | Verilator cycles | now / Verilator | base instr / now instr / Verilator |
|---|---:|---:|---:|---:|---|
| E902 cmark | 12.835 G | 12.636 G | 10.770 G | 1.173x (base 1.192x) | 34.330 / 34.080 / 30.209 G |
| EH1 asic dhry | 30.749 G | 27.818 G | 11.563 G | 2.406x (base 2.659x) | 80.359 / 71.389 / 39.069 G |
| EL2 dhry | 12.114 G | 12.123 G | 10.880 G | 1.114x (base 1.113x) | 30.249 / 30.177 / 29.796 G |

Not below 1.0x on any design; EH1 is the outlier (branch misses 75 M against Verilator's 10.6 M).

## 4. What is left

* EH1 (1.83x Verilator's instructions after the change, from 2.06x): `static_eval` 23 %, `dw*` 26 %, `crun*` 11 %, `dc*` 12.6 %, slow four-state clusters `dc*_x`/`u*_s` 10.8 % (X present at run time: the
  persistent-X lane's area). The sampling is now about 16 instructions per trigger and round against about 14 in Verilator; rounds that re-sample every trigger after only a few sources moved are the next lever
  (`CARC_TG` lost on cycles; a source-keyed second round would keep the first round's flags).
* Change detection: the mapping (section 1) is the cost, not the compare. Fewer groups per cluster (merge reader sets that differ by one cluster: over-marking trades a cluster run against 5
  instructions) or a layout that makes every group's bytes one contiguous range (one `rm >> a & mask` per group instead of a scattered mask) are the candidates; neither was attempted.
* The `crun` arm's per-unit compare (E902: `crun*` 16 % of instructions): its marks are single `or [mem], reg` instructions, so accumulating them in locals saves cycles (a memory dependency per unit) but not instructions.

## 5. Verification

* `tests/xspec.rs::four_state_edge_samples_read_one_plane_while_the_unknown_bit_is_clear` (design `tests/sv/xtrigfast.sv`: a clock walking 0, 1, X, Z through every table 9-2 transition, posedge, negedge and
  both-edge flops): native equals the interpreter with `CARC_XB_CHECK=1`; the generated source has `let xg` with the rule and none with `CARC_NO_TRIGFAST=1`.
* Builds: 1 carcilator binary (+4 incremental); free generated-crate builds: E902 4, EH1 8, EL2 4.
