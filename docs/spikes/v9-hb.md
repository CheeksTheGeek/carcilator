# v9-hb: HammerBlade 2x1 (stdout differs from Verilator; four-state cost census). No code change landed

Base 5ffebe79 (= integ/v102). CPU 5 (21 idle) for every cycle figure, min / median of interleaved runs with Verilator 5.053 (RTLMeter `Vsim`) in the same set, `instructions:u` exact.
LRM default (four-state) harness builds (`tools/bench/rtlmeter_carc.py`, `RTLMETER_COMPAT=0`, scratch `/mnt/ssd/carc-lanes/v9-hb`, deleted at hand-back), plus one `RTLMETER_COMPAT=two-state` build (`ts`) as a
control. Tool change: `tools/bench/v9hot/gen.py` knows `HB` (HammerBlade/2x1) for free generated-crate rebuilds (a HammerBlade 2x1 rebuild is 110-130 s, the harness build 115 s).

The "test" names of the harness: `hello` = `+iterations=1` (0.07 G cycles), `amoadd` = `+iterations=60000` (about 75 s of ours). The sweep figures in the brief (532.6 G / 409.8 G cycles, 285.7 G / 154.8 G
instructions) are not what the base measures: see section 2.

## 1. stdout: a real difference, LRM-correct, not a bug

The harness compares the stdout lines (timestamps and `- ` lines removed) exactly, without sorting, against the Verilator run's `stdout.log` (`rtlmeter_carc.py`, `check()`), so one line of difference flags the run.
After the same normalisation ours has 182 lines against 187 (hello) and the same difference in amoadd (7 changed lines; the amoadd run ends with the same simulated time, 7 801 051 000 ps, and the same
`BSG_FINISH` lines). The whole difference, in both tests:

```
0a1  > ## bsg_tag_master transitioning to error state; be sure to run gate-level netlist to avoid sim/synth mismatch (spmd_testbench.testbench.mtm.btm)     (ours only, at time 0, before everything)
151,156d151  < ## bsg_tag_master STATE CHANGE  # eStart --> eHeader #
             < ## bsg_tag_master RECEIVING HEADER (...btm) (0) = 0   (and (1) = 0, (2) = 0)
             < ## bsg_tag_master NULL PACKET, len=0 (...btm)
             < ## bsg_tag_master STATE CHANGE  # eHeader --> eStart #                         (Verilator only: the first, all-zero "NULL PACKET" of the tag stream)
```

Cause: `bsg_tag_master` (`designs/HammerBlade/src/basejump/bsg_tag_master.sv`) has no reset. Its `state_r` (an `enum logic [1:0]`) and the reset counter `bccu.count_o` (`bsg_counter_clear_up`, `reset_i(1'b0)`)
have no initialiser, so by LRM 6.8 they start as X; Verilator is two-state and starts them at 0 = `eStart`.
* `always_comb` executes once at time zero (LRM 9.2.2.2) with `state_r` = X: `case (state_r)` matches no item (case equality, LRM 12.5), the `default` arm runs and prints the "transitioning to error state" line. Verilator never sees the X.
* The first all-zero tag header is consumed in state X (the negedge `if (state_n != state_r)` is X, so no STATE CHANGE line, and the header display is not reached); the state is only cleaned later, by the first `1` of the tag stream clearing the counter and the
  following reset. Verilator starts in `eStart` and prints that first NULL packet.
The control: the same design built with `RTLMETER_COMPAT=two-state` has stdout identical to Verilator's (hello checked, diff empty), so the entire difference is the X initial value of those two registers.
Classification: not benign ordering (the elaboration-time `## work... instantiating` lines of the 2x1 design are in the same order as Verilator's), a real value difference by construction (LRM four-state initial value vs a two-state tool), and the
LRM side is ours. No fix; nothing to reduce. The same class as Vortex's reset-time X assertion messages (`v9-bench.md` section 5, item 10). Any harness that wants equality must run the two-state variant.

## 2. Measurement at 5ffebe79 (counter test `amoadd`, `+iterations=6000`, 5-11 interleaved runs; `ts` = two-state control)

| | cycles min / med | instructions | branch misses | IPC |
|---|---|---:|---:|---:|
| Verilator | 15.04 G / 15.12 G | 41.03 G | 8 M | 2.7 |
| ours, LRM default | 27.29 G / 27.8 G | 50.76 G | 171 M | 1.83 |
| ours, two-state | 10.98 G / 11.15 G | 29.83 G | 14 M | 2.7 |

Full amoadd (60 000 iterations): section 6. The ratios are 1.81x cycles and 1.24x instructions against Verilator at the LRM default; the two-state control is 0.73x and 0.73x, so the whole gap is the four-state tax (1.70x instructions,
2.5x cycles over the control). The brief's 1.30x cycles / 1.85x instructions do not reproduce (the columns of the sweep row look exchanged: v9-bench lists HammerBlade 2x1 as 1.82x cycles, 2.18x instructions, tax 2.53).

### Instructions by class (`perf record -e instructions:u`, 6000 iterations)

| class | default | two-state |
|---|---:|---:|
| `dw` dirty walks (fast cluster bodies inlined) | 25.9 % (13.1 G) | 2.1 % |
| `dc` cluster dispatch | 6.6 % | 40.8 % (12.2 G) |
| `dc_x` slow sequences + `_s` four-state units | 11.2 + 7.7 = 18.9 % (9.6 G) | 0 |
| `crun` / `cra` / `ccm` clocked | 9.7 + 3.0 + 1.3 % | 10.7 + 0.5 % |
| kernel (`notify_now`, `run`, `check_waiter`, `push_run`, `settle`) | 12.4 % (6.3 G) | 23.9 % (7.1 G) |
| `static_eval` | 4.5 % (2.3 G) | 1.6 % |
| other | 14.2 % | 17.6 % |

Verilator: `nba_comb` 23.4 + 11.8, `nba_sequent` 14.2 + 10.0 + 7.5 + 3.3 %, nothing else above 2.1 %. Logic at the LRM default is 26 G against 13 G two-state; the kernel (the two clocks and the testbench's waiters) is the same 6-7 G in both.

### Census (`CARC_XCENSUS`, `CARC_XCL_STATS`, `CARC_RT_STATS`; 600 iterations)

* Schedule: 16 518 static units (13 393 comb, 199 clocked groups), 125 of 18 147 dynamic, 0 forced dynamic; 1 052 clusters. Kernel: about 10 activations and 9 notifications per clock cycle (the two clock cells 126 and 65442 each notify twice per cycle).
* X-present population: mean 11 686 variables per evaluation; 11 583 persistent (set in at least 95 % of the evaluations, at most 2 flips): 6 686 of them are the bit-wise `reduce[].gather` wires of the routers'
  `bsg_mux_one_hot` (the select inputs come from the undriven `ruche_link_*` ports and from FIFO state that no reset reaches), the rest memory read data and pipeline registers of the vcores and routers.
* Cluster runs: 8.25 M (5.80 M fast, 2.45 M slow) per 600 iterations; the 40 busiest clusters are 100 % slow and are 1.75 M of the 2.45 M slow runs: the vcore FPU (`fpu_float0.fp_rs2_i`, `fma1.out_imul_r`, `fcsr_fflags_li`,
  `float_rf_rdata`: the float register file is never written by an integer program, its reads are X for ever, and the FPU cones compute on them every time a neighbouring input changes).
  `CARC_PROF_CL`: 9.04 M cluster runs, 6.12 M with a changed output, against 5.69 M and 4.21 M in the two-state build (1.59x / 1.45x).
* The profile is flat: the busiest single `dc_x` is 0.48 % of the instructions, the busiest `_s` 0.38 %; 136 `dc_x` symbols, hundreds of `_s`. No function and no class owns the tax.

## 3. Why no rule was found

The tax is real X computation, not representation: the FPU of each vcore, the router muxes and the memory read data are X for the whole run by LRM 6.8 (no initialiser, no reset reaches them) and every evaluation of their cones
is four-state work. The existing static rules do not reach this design: `carc_opt::seqconst` (constant-X cone folding, v9-xconst) is skipped for a design with a testbench file and needs a single instance; `xfree` (v9-xfree) has nothing to prove (no known initialiser); the field-grain
guards (v9-xfield) already test the planes. Folding the float register file needs "this array is never written with a known value", which depends on the program (a write of a known FP value exists in the RTL behind an
op-valid gate), so it is dynamic.

## 4. Experiments (all LRM default, `amoadd +iterations=6000`, 5 interleaved runs; stdout md5 `1b2fe037` equal in all)

| # | experiment | cycles min | instr | verdict |
|---|---|---:|---:|---|
| 0 | base | 27.29 G | 50.76 G | |
| 1 | the Vortex front-end passes forced on (`CARC_SSHARE_MIN=0`: slow sequences call `_s` (v9-vtx2) plus shared four-state bodies); the design is 44.3 MB of generated source, under the 49 MB window | 30.37 G (+11 %) | 63.83 G (+26 %) | negative |
| 2 | `xslow` alone (slow sequences call `_s`, no sharing; temporary knob, reverted) | 28.52 G (+4.5 %) | 52.73 G (+3.9 %) | negative: the code footprint is not what HammerBlade pays |
| 3 | existing switches off, to see whether a default hurts here: `CARC_NO_XFIELD=1` / `CARC_NO_DC_INLINE=1` / `CARC_NO_XINLINE=1` | 27.56 / 27.60 / 27.70 G (+1.0 / +1.1 / +1.5 %) | 51.17 / 50.43 / 50.87 G | negative: the defaults are right for this design |

Three negative experiments: handed back without a code change (lane rules). The brief's step 3 (a general exact static rule, default on) has no candidate that the measurements support.

## 5. Not done, and the one lever left

* The only structural cost the census singles out is the vcore FPU being evaluated on X inputs (1.75 M of 2.45 M slow runs in 40 clusters, about 9.6 G of 50.8 G instructions in `dc_x` + `_s`). A rule would have to know that an operation
  output is unobservable while its valid input is known 0 (the downstream mux ignores it: LRM 11.4 makes `x & 0 = 0` and `0 ? x : y = y`), i.e. dead-cone proof under a *dynamic* gate: skip the cone while the gate is a known 0 and
  recompute when it rises (the cone's stored outputs would stay stale, which is observable by hierarchical read or waveform, so it needs a no-dump/no-hierarchical-read condition). Not started: it is a scheduler change with a run-time
  gate per cone, and the saving is bounded by 9.6 G of 50.8 G instructions (the design would still be 1.1x Verilator in cycles at best, from the IPC difference).
* IPC (1.83 against 2.7) is the other half of the cycle gap (171 M branch misses against 8 M, the data-dependent `dw` walk): the do-not-repeat list of v9-trig applies.

## 6. Final numbers against Verilator (CPU 5, min / median cycles of 11 interleaved runs (3 for full amoadd), instructions exact; no code of the compiler changed, so "base" is also "new")

| test | Verilator cycles / instr | ours LRM default cycles / instr | ratio cycles, instr | ours two-state cycles / instr | ratio | stdout |
|---|---|---|---|---|---|---|
| hello (`+iterations=1`) | 0.0469 (0.0471) G / 0.0694 G | 0.2362 (0.2375) G / 0.2232 G | 5.04x, 3.22x | 0.0533 (0.0540) G / 0.1151 G | 1.14x, 1.66x | differs (section 1); two-state identical |
| amoadd `+iterations=6000` | 15.005 (15.163) G / 41.035 G | 27.160 (27.482) G / 50.757 G | 1.81x, 1.24x | 10.948 (11.079) G / 29.827 G | 0.73x, 0.73x | differs; two-state identical |
| amoadd full (`+iterations=60000`) | 150.62 (151.02) G / 409.78 G | 272.27 (272.96) G / 505.68 G | 1.81x, 1.23x | 108.95 (110.23) G / 297.32 G | 0.72x, 0.73x | differs; two-state identical |

The sweep row of the brief (532.6 G vs 409.8 G "cycles", 285.7 G vs 154.8 G "instructions") has the Verilator figures of this table with the columns exchanged (409.8 G is Verilator's instruction count, 154.8 G its cycles); ours measures 505.7 G instructions and
272.3 G cycles. hello is a start-up test (0.07 s): its 5x is the X-initial elaboration plus the first reset cycles, 0.22 G instructions against 0.07 G, 0.115 G two-state (the two-state build is also 1.66x Verilator's instructions there).
EL2 dhry 300 was not re-run: no generator or runtime source changed in this lane (the only source diff is the `HB` entry of `tools/bench/v9hot/gen.py`), so its numbers are those of `v9-vtx2.md` section 1 (0.957x cycles, 0.905x instructions).
