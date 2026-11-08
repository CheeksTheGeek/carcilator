# v8-nvdla2: NVDLA anet 3.0x and gnet 2.4x Verilator

Lane v8-nvdla2, branch `lane/v8-nvdla2` from main d570857. CPUs 22-31, everything under
`/mnt/ssd/carc-lanes/v8-nvdla2`. One profiled NVDLA build at the start (`CARC_PROF_GEN=1`, `CARC_PROF_CL`,
`CARC_PROF_UNITS=1`, `CARC_NATIVE_LOG=1`), reducers in between, one build at the end.

## 0. Result in one paragraph

* The "151 615 of 966 749 units dynamic" in the RTLMeter census is **not the model that runs**. It is the first,
  per-Definition plan, which is thrown away ("a unit of a child instance runs dynamically") for the flattened
  design: **13 of 663 027 units dynamic** (Conflict 3, LatchGlitch 7, SideEffectsInComb 1, Suspends 1, Timed 1),
  0 forced. Dynamic units are not why anet/gnet are slow.
* What anet and gnet do that conv/pool/relu do not: **the two CMAC convolution arrays are busy**. conv runs 4 856
  comb steps per clock period (1 % of the 499 327 steps), gnet 55 206, anet 74 282, and **75-78 % of those are the
  two CMACs** (`u_partition_ma/mb.u_NV_NVDLA_cmac`), whose clusters change an output in 98 % of their runs
  (real work, not wasted wakes). Verilator on conv is not cheaper per cycle than we are (it runs 4.35 M
  instructions per period idle against our 2.85 M); it is flat, and we are not.
* Both simulators are 84 % **front-end bound** on this design (AMD top-down: 84.1 % ours, 83.6 % Verilator on gnet;
  back-end 3.7 % both; L1d misses equal), so time is set by how much code a period fetches, not by data layout
  and not by per-step arithmetic: a 16-instance CMAC `mac` reducer beats Verilator (section 3).
* Measured and **ruled out** (sections 3, 4): dynamic units; data layout; GOT-indirect calls between crates
  (a 20 000-function benchmark runs 1.6-2x slower with them, but the 16-`mac` reducer, which is 83.9 % front-end
  bound like NVDLA, shows no effect: -0.7 %); opt-level s / 1; a 12 000-gated-clock bank (parity with Verilator).
* **No speed-up of NVDLA was found in this lane.** Delivered: a repaired profiling toolchain (three bugs, one
  of which made a profiled NVDLA build impossible), the census and the per-engine tables below, the
  `-C relro-level=partial` build flag (neutral on the reducer, see FINAL for NVDLA), and the next-step analysis
  (section 6: the clocked-scan passes, `evs/evg/evr/evm`, are 41-44 % of the time and walk 5.7 MB of code
  4.9 times per period to find about 7 groups).

## 1. Census (profiled build of main d570857)

Plans (build log): per-Definition `771 228 static units, 151 615 of 966 749 dynamic` (roots: Conflict 3,
LatchGlitch 7, Incomplete 2, SideEffectsInComb 1, Suspends 1, Timed 1; closure: FeedsDynamic 49 793,
ReadsDynamic 101 807), refused; then the flattened plan that runs: `615 193 static units (comb 518 562, clocked
groups 15 698), 13 of 663 027 dynamic, 0 forced dynamic`. Flat design: 15 604 comb clusters of 32 steps, 14 719
clocked groups, 24 100 triggers.

Per simulated clock period (`CARC_RT_STATS`, `CARC_PROF_CL` counts, SIGPROF phases from `CARC_RT_PROF`, profiled
model, one CPU):

| | conv (9 it.) | gnet | anet |
|---|---:|---:|---:|
| clock periods | 68 672 | 48 409 | 157 951 |
| static_eval calls / period | 4.55 | 4.85 | 4.95 |
| comb steps run / period | 4 856 | 55 206 | 74 282 |
| cluster runs / period | 152 | 1 725 | 2 321 |
| cluster runs that changed an output | 54 % | 90 % | 92 % |
| CMAC share of steps run | 15 % | 75 % | 78 % |
| cacc / cbuf / cdma / csc share of steps run | 11 / 35 / 14 / 4 % | 9 / 7 / 3 / 2 % | 8 / 6 / 3 / 2 % |
| clocked units run / period | 3 116 | 8 620 | 10 202 |
| commits examined / period | 1 641 | 3 805 | 4 567 |
| SIGPROF: trigger sample / copy+run / commit / comb (post) | 18 / 29 / 38 / 11 % | 9 / 16 / 16 / 57 % | 10 / 16 / 15 / 56 % |
| us per period in sample+run+commit | 1 005 | 1 613 | 2 525 |
| us per period in comb (post) | 132 | 2 248 | 3 472 |

(profile samples are 1 ms; the profiled model is slower than the plain one). The extra time of gnet and anet over
conv is two thirds comb (the CMAC) and one third the clocked passes, whose work also grows (clocked units run
x2.8-3.3).

Instructions and cycles of whole runs, plain model of main 16453e5 (perf stat; instruction counts are stable,
cycles were measured while the build ran):

| test | ours G instr | Verilator G instr | ours M instr / period | Verilator M instr / period | ratio |
|---|---:|---:|---:|---:|---:|
| conv | 195.6 | 299.0 | 2.85 | 4.35 | 0.65 |
| gnet | 464.8 | 247.5 | 9.60 | 5.11 | 1.88 |
| anet | 1 943 | 843 | 12.30 | 5.34 | 2.30 |

gnet, same run: L1i misses 1.69 G vs 0.81 G, iTLB misses 514 M vs 156 M, L1d misses 3.2 G vs 3.6 G, branch
misses equal. Top-down (`perf stat -M`): front-end bound 84.1 % / 83.6 %, back-end bound 3.7 % / 3.7 %, bad
speculation 1.7 % / 1.4 %, retiring 9.2 % / 9.8 %.

Text size (nm): ours 77 MB (comb clusters 14.3 MB, `crun` 6.3 MB, unit functions 12.3 MB, clocked dispatch
`evm/evr/evs` 5.2 MB, start-up code 35 MB); Verilator 50 MB. Verilator's CMAC code is 15.6 MB in 267 functions,
**per instance** (`..._nba_comb__TOP__tb_top__DOT__nvdla_top__DOT__u_partition_ma__...__u_mac_5__5`): it does
not share code between the 32 `mac` cells either, so code duplication is not what separates us.

perf record of the anet run: ours (old model) clocked dispatch (evm 11.5, evs 9.9, evr 8.9, evg 2.3, evc 0.8 %)
plus clocked unit bodies 16 % ~ 50 %; comb clusters/units ~ 26-45 %. Verilator (first 120 s): CMAC comb 28.6 %
(+ 2.8 % sequent), `eval_body__nba_0..4` 28 %, trigger evaluation 11.5 %.

## 2. Profiling switches repaired (separate commits)
* `CARC_PROF_UNITS` emitted `unsafe unsafe extern`: the generated crate did not compile.
* `CARC_PROF_UNITS` and `CARC_PROF_CL` each declared `atexit`: E0428 together.
* The three dump routines were `extern "C" fn`s, which `crates.rs` pins to the binary crate; the library crates
  that call them could not be split off, so the whole NVDLA became one 480 MB crate and rustc died at 41 GB. They
  now register through `carcilator_rt::native::kernel::at_exit` (a plain `fn()`), so the split is intact.
  (Cost: two profiled builds of NVDLA that failed after 20 minutes each, before the one that ran.)

## 3. Reducers (what does not reproduce the gap)
* One `NV_NVDLA_CMAC_CORE_mac` cell (`red/mac`): identical result, ours 10.56 G instr / 1.23 s vs Verilator 7.20 G /
  1.41 s.
* 16 cells (`red/mac16`, rotating data, 4 253 steps per cell and cycle): quiet, Verilator 13.8 G cycles / 10.16 G
  instr / 2.13 G L1i misses; ours 10.8 G cycles / 14.6 G instr / 0.40 G L1i misses. 83.9 % front-end bound
  (same as NVDLA), instruction-cache miss ratio 18 % of accesses, 8.6 % branch mispredictions. We are 1.27x
  faster. So the CMAC arithmetic as such is not the loss.
* A bank of 12 000 clock-gated flops with 8 active (`red/gclk`), the shape of the per-RAM-bit triggers: 34.37 G
  vs 34.27 G instructions, 6.4 s vs 6.7 s. Parity.
* `opt-level` s / 1 for the 16-cell model: s +7 % cycles and 9 % more instructions; 1: -4 % cycles. Not pursued.
* Calls between crates (`-C relro-level=partial`): 37 757 GOT-indirect calls became 1 886; cycles 10.86 / 10.77 /
  10.77 G (full RELRO) vs 10.70 / 10.79 / 10.71 G (partial), -0.7 %, noise level. The C benchmark behind the idea
  (`red/got`, 20 000 functions of 290 B called once per iteration, `-fno-plt` with a non-relaxable relocation):
  8.3-9.7 G cycles vs 5.2-5.8 G, 50 000 tiny functions 6.7 vs 3.4 G; the real model does not behave like it.

Why the 16-cell reducer is not the gap: its data rotates every cycle through every cell, so it measures a
fully-active CMAC; in anet Verilator's whole period costs 5.3 M instructions (the 16-cell reducer alone costs it
5.1 M), so Verilator's CMAC is not doing full arithmetic per period in the real run (clock-gated domains run
only when their gated clock fires). What differs between the two simulators in the real run is how often the
CMAC logic is re-run and what is re-run around it (section 6).

## 4. Build flag: direct calls between generated crates
rustc's full RELRO turns the PLT off, so each call from one generated crate to another is
`call *foo@GOTPCREL(%rip)` (66 000 relocations in NVDLA). `carc_codegen_native::rustflags` now adds
`-C relro-level=partial` for both cargo invocations (`CARC_FULL_RELRO=1` restores rustc's default). Test
`crates/carcilator/tests/direct_calls.rs` (forced crate split; red with `CARC_FULL_RELRO=1`: 8 224 GOT-indirect
calls and BIND_NOW; green: 1 886, no BIND_NOW; output identical).

## 5. Final measurement (one build at the end; main d570857 + the commits of this lane)

NVDLA end build 1 044 s wall, 10.9 GB peak (start build with the profile switches: 1 028 s, 10.8 GB; bench of
main 16453e5: 855 s). CPU seconds of the model and of the reference Verilator run back to back on the same CPU.
Stdout identical to Verilator in all four. The host was loaded by other lanes during the end runs (Verilator itself
took 301 s on anet against 224 s in the 2026-11-07 bench), so absolute times are not comparable with the bench;
the ratios are the comparable part.

| test | bench main 16453e5: ours / Verilator s (ratio) | end build: ours / Verilator s (ratio) |
|---|---|---|
| hello | 2.60 / 3.09 (0.84) | 2.56 / 3.19 (0.80) |
| conv | 67.15 / 72.06 (0.93) | 64.29 / 95.26 (0.67) |
| gnet | 152.58 / 63.80 (2.39) | 181.65 / 75.18 (2.42) |
| anet | 676.41 / 224.14 (3.02) | 732.57 / 300.92 (2.43) |

The only code change that reaches the model is `-C relro-level=partial`. Same-load A/B of gnet, old model (bench
16453e5, full RELRO) and new model started together on separate CPUs next to the Verilator run: 234.4 s vs 232.3 s
and 215.2 s vs 203.3 s (Verilator 122.7 s and 99.0 s in the same windows): **-1 % and -6 %**, within the noise of a
shared host. Small designs, the same binary with and without `CARC_FULL_RELRO=1` (stdout identical to Verilator
in all): OpenTitan hello 2.11 s vs 2.17 s, VeeR-EL2 default dhry 34.86 s vs 35.15 s, Vortex mini hello 0.30 s vs
0.29 s.

Scheduling-filter regress (401 tests, `t_(order|latch|clk|gate|comb|always|delay|event|sched|loop|alw|assign|nba|timing|tri|strength|inout|net|wire)`):
interpreter 268 pass, 0 pass->fail against `docs/regress-status-v2.tsv`; native 284 pass, 0 pass->fail against `docs/regress-status-native.tsv` (baseline 283 of these, one fail->pass).


## 6. What the data says to do next
1. **Sparse clocked passes.** `static_eval` is entered 4.95 times per period (conv, `CARC_RT_WHY`: 2.0 from the
   clock input, 2.4 `again` re-entries after a round that moved a derived clock, 0.17 other) and 99.6 % of the
   entries fire at least one group, but only about 7 groups of 14 719 and 24 100 triggers. Every entry runs
   `evs_*` (24 100 trigger compares, 1.1 MB of code), `evg_*` (14 719 ORs), `evr_*` / `evm_*` (59 + 78
   functions, 4 MB, a `gv[N]` test per group). 41 % (gnet) to 44 % (anet) of the time is these passes. Making
   the trigger sample sparse (a changed-bit per trigger source, set by the writer; sample only flagged ones)
   and the commit a bit-scan over fired groups would cut the code walked per entry from about 6 MB to the fired
   groups' own code. `evm_47` also emits the identical `q233871.drain` under five adjacent flags.
2. **Why Verilator's CMAC is cheap in the real run.** Verilator's anet profile spends 31 % in CMAC comb, we spend
   about 43 % x 676 s; per-step cost is the same in the reducer. Count how many of the 32 steps of a CMAC cluster
   change their own output on the real model (`CARC_PROF_WAKE` plus the `.steps` map; it needs a build that
   survives the extra code, which a profiled NVDLA with only `CARC_PROF_CL` already does) before building
   anything.
3. A per-Definition schedule for NVDLA is still not reachable (13 roots); it is the prerequisite for sharing
   code between identical instances, which Verilator does not do either.
