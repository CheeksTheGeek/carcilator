# v9-xt: XuanTie C906 / E906 slower than Verilator at the LRM default: two static experiments negative, the profile oracle is -43 % / -25 %

Base 98d9d96e. XuanTie-C906:default and XuanTie-E906:default, LRM default (four-state), the harness build command (`tools/bench/v9hot/gen.py C906|E906`), Verilator 5.053 two-state = the RTLMeter `Vsim`.
`memcpy +iterations=300`, `perf stat` `cycles:u` / `instructions:u` on CPU 11 (27 idle), min of 5-9 interleaved runs (the host carried load 12-15 from other lanes: medians are noisy, the mins are quoted).
stdout (without the `$finish` line) is identical to Verilator's in every row that was compared (C906 md5 cfb65d28, E906 1f420083). Scratch `/mnt/ssd/carc-lanes/v9-xt` (deleted at hand-back).
Three experiments, two negative, one oracle. Nothing is landed in the generator: **no static change helped both designs**, so no code is committed (the experiment switches were reverted).

## 1. Where the cycles are (steady state, memcpy N=300)

| | instr G | cycles G (min) | cycles / Verilator | IPC |
|---|---:|---:|---:|---:|
| C906 base | 15.92 | 10.90-11.0 | 1.67-1.69x | 1.45 |
| C906 Verilator | 14.12 | 6.51-6.65 | 1 | 2.15 |
| E906 base | 20.70 | 9.16-9.34 | 1.49-1.52x | 2.2 |
| E906 Verilator | 16.00 | 6.14-6.19 | 1 | 2.6 |

Slope between N=300 and N=1000 (C906): 33.8 M cycles per iteration against Verilator's 19.1 M (1.77x), 47.9 M instructions against 39.9 M (1.20x): the gap is IPC, not instructions. (At N=100 the boot dilutes it
to 1.4x; the 7000-iteration harness run is 2.0x.)

Per 1000 instructions, C906 memcpy N=300, ours / Verilator: cycles 692 / 486; instruction-cache fills from beyond L2 (`ic_cache_fill_sys`) **41-44 / 7.2**; fills from L2 51 / 75 (so the L1i miss counts are equal,
112 / 113: ours misses the L2, Verilator's code does not); decoder redirects 4.5 / 1.6; branch mispredicts 5.6 / 1.9; taken branches 70 / 77. By symbol class (sampled `ic_cache_fill_sys`): `dw` 44 %, `cra` 11 %, `u` 8 %,
`u_s` 6 %, `dc_x` 5 %, `shs`/`shc` 4.6/4.5 %, `crun` 4 %. Samples of cycles: `dw` 30 %, `cra` 12 %, `shc` 9 %, `shs` 7.5 %, `u_s` 8 %, `u` 6 %, `crun` 5 %. Nothing is above a third: the whole sweep is slow, which is the
v9-c906hot / v9-c906c finding (a cyclic sweep over more code than the 1 MB L2 holds next to the data). The `spec_fill` that shows in perf at small N (3.8 % at N=60) is `D0::new` (boot), not steady state.

## 2. Experiment 1 (negative): software code prefetch of the next group of clusters

The dirty walk's groups of 8 clusters (`dw_group`) are bracketed by two asm labels; a dirty group issues `prefetcht1` for every line of the next group (between its labels), when the next group is dirty too (variant
`CARC_CPF_ALWAYS`: unconditionally). Both asm labels need `.ifndef` (LLVM duplicates the end label's block). Instructions +7.4 % (+11 % always), C906 cycles **+3.0 %** (+5.7 % always); `ic_cache_fill_sys` 41.1 ->
37.6 (37.7 always) per 1000 instructions, i.e. in absolute terms **unchanged** (654 M -> 643 / 668 M), and `ic_cache_fill_l2` unchanged: the prefetches do not turn beyond-L2 fills into L2 fills. Dead end.

## 3. Experiment 2 (negative): the dirty-bit tests of the dirty walk hinted as the rare outcome

`if xl(s.dm[w] & bit != 0)` on every group and cluster test (the bodies of the clusters move out of the chain of tests; `cold_path`). Generated code verified (`test; jne <body out of line>`).

| min cycles G, interleaved | base | hinted | instr |
|---|---:|---:|---:|
| C906 memcpy 300 | 10.87 / 11.53 | 10.42 / 10.56 (-4 % / -8 %) | +3.8 % |
| **E906 memcpy 300** | 9.338 | 10.085 (**+8 %**) | +4.0 % |
| **E902 cmark 2** | 9.921 | 10.420 (**+5 %**) | +4.6 % |

Dirty rates are design dependent (E906 and E902 run dense words); a static "dirty is rare" hint costs where the dirty rate is high and gains only where it is low. Not landable as a default; a per-cluster hint needs the
rates, which is the profile.

## 3b. The oracle: rustc profile-guided optimisation of the same generated source (opt-in, already in the tree)

`CARC_RUSTC_PGO_GEN=<dir>` build, one short training run (`+iterations=60`, 1 s), `llvm-profdata merge`, `CARC_RUSTC_PGO_USE=<file>` build of the same source (`tools/bench/pgo_rustc.sh`; 2.2 min per build):

| memcpy N=300, min of 5 interleaved | instr G | cycles G | cycles / Verilator |
|---|---:|---:|---:|
| C906 base | 15.92 | 10.90 | 1.67x |
| **C906 PGO** | 15.60 | **6.24 (-43 %)** | **0.96x** (Verilator 6.51) |
| E906 base | 20.70 | 9.16 | 1.49x |
| **E906 PGO** | 20.14 | **6.85 (-25 %)** | **1.11x** (Verilator 6.14) |

stdout equal to Verilator's. C906 per 1000 instructions, base -> PGO: cycles 692 -> 408, `ic_cache_fill_sys` 41 -> 8.0, L1i misses 112 -> 66, taken branches 70 -> 33, decoder redirects 4.5 -> 0.38, mispredicts 5.6 -> 1.0.
The function sizes are the same (16.6 MB -> 15.8 MB of text, `dw` 1.87 -> 1.82 MB): the gain is block layout (hot clusters inline, cold clusters out of line, taken branches halved, the executed lines contiguous), and it
is uniform over the classes (cycle samples of one interleaved pair of runs: `dw` 2.0x, `cra` 2.4x, `shs` 1.7x, `u_s` 2.6x fewer). This is the largest lever left on both designs and it is the one that needs a profile (training run with representative
plusargs). A fully static form would have to know which clusters are dirty in the steady state, which section 3 shows differs per design.

## 4. What is left

* The brief's target (C906/E906 below 1.0x at the four-state default) is met only with the profile (C906 0.96x, E906 1.11x). Without it both stay front-end bound by layout: 1.67x / 1.49x steady state.
* If a profile is allowed for the benchmark harness (not for the default `--binary` flow), `rtlmeter_carc.py` could run the 3-step build for the designs that are over the code-size rule (C906, E906, BlackParrot, EH2); the
  existing switches are all that is needed (no generator change), and the profile is deterministic (same profile + same source = same binary).
* Static candidates not tried: restructure the marks so that no conditional is in the common path (v9-xsplit); a find-first-set dirty walk (v8-xlayout measured the table form neutral).

## 5. Verification

No generator, runtime or test change is committed (experiment switches reverted), so fmt/clippy/xspec/`CARC_XB_CHECK` were not run (nothing to gate). Builds: 2 carcilator binaries, 15 harness builds of C906 / E906 /
E902 / EL2 (1-2.3 min each), 0 regressions run.
