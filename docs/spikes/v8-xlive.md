# v8-xlive: executing less four-state code where X persists (EL2 at the LRM default)

Base a8de2158 (= lane/v8-xlayout tip). VeeR-EL2 `dhry +iterations=100` with the TRST testbench fix, native-only, `--x-initial` unset (the LRM default: four-state
variables start as X). Numbers are free rebuilds of the generated crate of one generator output (`CARC_GEN_ONLY=1`, then `cargo build -p n_top` with the harness flags
`-C relro-level=partial -C llvm-args=-enable-ext-tsp-block-placement=true`); they equal the harness builds to 6 digits (section 6). Counts are `instructions:u` (one run:
deterministic) unless a column says cycles; **cycles are `cycles:u`, minimum of 15 interleaved runs on CPU 25** (SMT sibling and neighbours belong to other lanes:
noisy, a difference below about 2 % is not a result), Verilator 5.053 two-state re-measured in each set. stdout of every run equals the base's (finish line excluded).

The testbench `work2` of the earlier lanes was deleted; it is recreated as the v8-xchain recipe says: RTLMeter's `compile-0` sources copied with their symlinks
dereferenced (`cp -rL`), `tb_top.sv` line 2580 `assign jtag_trst_n = 1'b0;` replaced by `initial begin jtag_trst_n = 1'b1; #1 jtag_trst_n = 1'b0; end`
(byte-identical to the copy v8-xmeas still holds). The base default reproduces the xlayout figure (4.5138 G against 4.514 G).

## Result

| EL2 dhry +iterations=100 | instr:u | min cycles:u (set 1 / set 2) | cycles / Verilator two-state (set 2) |
|---|---:|---:|---:|
| Verilator two-state (same sets) | 4.248 G | 1.576 / 1.564 G | 1.000 |
| ours `--two-state`, base -> now | 3.5598 -> 3.5601 G | 1.073 -> 1.084 / 1.076 -> 1.079 G | 0.688 -> 0.690 |
| x0 (`--x-initial 0`), base -> now | 4.3293 -> 4.3299 G | 1.470 -> 1.462 / 1.466 -> 1.450 G | 0.938 -> 0.927 |
| **LRM default, base a8de2158** | 4.5138 G | 1.850 / 1.854 G | 1.186 |
| **LRM default, now** | **4.5143 G** | **1.820 / 1.792 G** | **1.146** |
| XuanTie-E902 cmark, LRM default, base -> now | 3.55391e11 -> 3.55392e11 (+iterations=20) | 27.44 -> 27.18 G (+iterations=4, min of 9: -1.0 %, noise) | |
| BlackParrot 1x1 `--two-state` dhry, base -> now | 4.02725e10 -> 4.02726e10 (+iterations=1500) | 10.98 -> 10.55 G (+iterations=800, min of 7: **-4.0 %**) | |

**The target is not met: EL2 at the LRM default is 1.146x of Verilator two-state cycles (from 1.186x), not below 1.0x.** One change landed (the generated binary remaps its
own text onto huge pages, section 4: -3.3 % cycles, no instruction change); the three static rules the brief asked for (backward liveness, once-per-change recompute, the
largest remaining source) were measured and **none pays** (section 3); the X census shows why (section 1): the persistent X is not a layout problem a static rule can see.
x0, `--two-state` and E902 are no worse than the base.

## 1. Step 1: where X is present at run time, and what it costs

Instruments (generation-time knobs, measurement only; the generated code without them is unchanged, `the_x_census_and_unit_instruments_do_not_change_the_result`):

* `CARC_XCENSUS=1`: at the end of every evaluation the X-present bitmap is sampled; per variable the samples in which it was set, the turns on / off between samples, the
  first and last sample it was set (`quad::xc_sample`, dumped at exit as `XCSUM`/`XCVAR`). dhry +iterations=20: 51 659 samples.
* `CARC_XUNIT=1`: per unit, how often it ran with an input changed since its previous run (value or unknown plane) and how often with none (`quad::xu_enter`, `XU`).
* Existing: `CARC_XSPEC_STATS=2` (which variable made a unit take its four-state body), `CARC_XCL_STATS=1` (fast / slow runs of every cluster, which guard test fired).

### 1.1 What holds X after reset, and is it stable

Mean population 4 786 X-present variables per evaluation; **no evaluation has an empty bitmap**. 14 979 variables are X at some sample:

| class (of 51 659 samples) | variables | turn-ons + turn-offs |
|---|---:|---:|
| X in at least 99 % of the samples, at most one flip ("always X": set from the first evaluation to the last) | **4 745** (4 758 with the 13 that flip a few times) | 4 745 |
| X in 90-99 % (stable / flipping) | 13 / 2 | 39 / 200 |
| X in 50-90 % | 5 | 41 489 |
| X in 10-50 % | 142 | 293 801 |
| X in 1-10 % | 58 | 27 389 |
| X in under 1 % (reset-time transients: gone after the first few evaluations) | 10 014 | 20 184 |

So the persistent set is **stable cycle to cycle**: 4 758 variables never leave X, and only about 200 flip (3.8 turn-ons per evaluation in all; the busiest are the I-cache
bypass selects `sel_bypass_data` and the tag-ECC error flags, 3 800-4 900 turns each). Where the 4 758 sit (by the top of their hierarchical names, so the rows overlap where a RAM-macro net is named under `ifu.mem_ctl`; the kind is read from the RTL):

| region | variables | where the X comes from |
|---|---:|---|
| `ifu.bpred` | 1 991 | BTB/BHT/RAS entry registers with no reset, entries this program never trains: a register nothing wrote starts X (LRM 6.8) |
| I-cache / ICCM / DCCM RAM macros, `mem_export*`, and the read cones behind them (`mem.icache.icm`, `mem.iccm`, `ic_*`, `iccm_*`, `wb_*`) | about 1 600 | `ram_*` macros: `Q <= 'x` on a write cycle, `Q` is X until its first read cycle, `ram_core` elements are X until written (the program runs from ICCM and the I-cache is never filled); every net of the read mux / ECC cone is X-derived |
| `ifu.mem_ctl` | 1 211 | the same cones (ICCM / I-cache ECC checks) plus control registers without reset |
| `dec.tlu`, `dec.arf`, `dma_ctrl.GenFifo`, `pic_ctrl` | about 390 | CSR/trigger flops, x1..x31 the program never wrote, FIFO entries: registers without reset |
| `pmp` | 58 + 11 clusters | out-of-range `pmp_pmpaddr[{1'b1, x[3:0]}]` reads (LRM 7.4.6: genuinely X); 11 clusters, 15.8 K of 187.7 K runs slow |
| `lsu`, `exu`, `dbg`, `ifu.aln` | about 270 | X-derived (`exu_mp_pkt` is always X: the 111 845 runs of its 7 clusters are all slow) |
| undriven nets | none found | |

### 1.2 What it costs, by source

Class accounting of the base (`perf record -e instructions:u`, period 200 003, scaled to the `perf stat` total; the cluster functions are inlined into the dirty walk, so `dirty walk`
holds the guard, fast branch and epilogue of every cluster): dirty walk 2 124 M, `dc` not inlined 731 M, **`dc_x` (guarded slow sequences) 447 M, `_s` (four-state bodies)
334 M**, `crun` 323 M, `_f` not inlined 257 M, static_eval 94 M, other 123 M, xflip 33 M, BitVec 37 M. The slow classes are 0.78 G of 4.51 G (17 %); x0 has 0.14 G.

Clusters joined to the census (a cluster is "persistent-X" when its guard holds an always-X variable; `CARC_XCL_STATS` run counts at +iterations=20, instructions from the
+iterations=100 profile; `_f` of the unflagged row is the large fast bodies, not X cost):

| region of the cluster's always-X guard variable | clusters | runs (20 it) | slow runs | dc_x M | `_s` M | sum M |
|---|---:|---:|---:|---:|---:|---:|
| I-cache data/tag RAM + ECC (`icm`) | 14 | 285 733 | 285 731 | 217.9 | 144.3 | 368.6 |
| `mem_export` glue (ICCM/IC) | 1 | 22 528 | 22 528 | 40.7 | 30.5 | 71.2 |
| ICCM RAM read path | 1 | 23 129 | 23 129 | 22.8 | 26.5 | 49.3 |
| `ifu.mem_ctl` (ICC ECC, fetch) | 7 | 105 783 | 105 783 | 12.3 | 23.4 | 35.8 |
| ICCM glue (top) | 4 | 28 515 | 28 515 | 21.0 | 3.7 | 24.7 |
| debug module, `exu`, `lsu`, `dma_ctrl` | 23 | 250 422 | 250 422 | 29.2 | 13.2 | 42.4 (+16.6 `_f`) |
| `pmp_chan_type` (out-of-range index) | 11 | 187 712 | 15 822 | 13.3 | 2.8 | 16.1 |
| no always-X guard variable (reset-time or rare X) | 553 | 4 821 187 | 122 556 | 60.4 | 52.4 | 112.8 (+192.3 `_f`) |
| **all clusters that ever ran slow** | 680 | 6 089 605 | 872 684 | 418.3 | 296.8 | 715.1 (+215.5 `_f`) |

**The cost is concentrated: 27 clusters of the RAM read cones (I-cache, ICCM) are 0.55 G instructions (12 % of the run); the 1 991 X variables of the branch predictor cost
nothing** (their readers never take a slow sequence). The top cluster, `dc1035` (the I-cache data mux: 4 x 71-bit AND-OR muxes into 284-bit variables, 13 always-X guard
variables), runs slow in 43 194 of 43 194 runs at +iterations=20, 308 instructions per run in `dc_x` and 470 in its `_s` bodies. Their inputs are the fetch address and
the enables (known, changing every cycle) and the RAM outputs (X for the whole run), so the cluster must run; its X outputs are masked further down by known selects.

The per-unit view (`CARC_XUNIT`): of 3 612 389 four-state unit runs (20 it), **2 590 719 (72 %) had every input plane equal to that of the unit's previous run**: the cluster
ran because another unit of it had a new input. `u0_18398` (a 284-bit copy): 38 543 of 43 194 runs unchanged.

## 2. The extra cycles are not the extra instructions

x0 at 12-step clusters: 4.031 G instructions, 1.615 G cycles (v8-xpers); the default at 12: 4.514 G, 1.85 G; x0 at 32-step clusters: 4.329 G, 1.466 G. So removing **all**
persistent-X work from the default would bring it to the x0-at-12 line, **1.03x**, and the other 0.15 G (x0 loses 9 % at 12 steps against 32) needs larger clusters,
which the slow sequence forbids (a slow cluster runs every unit of it). The brief's target needs both, with no profile.

## 3. The static rules, measured

| # | rule | result |
|---|---|---|
| (a) | backward liveness of unknown planes | not built: the four-state bodies are `Qn` plane arithmetic that LLVM already prunes where a plane is unused inside a body (`AND` with a constant 0, a select of a constant). What is left in the 334 M of `_s` is plane copies and AND-OR muxes of 284-bit values whose select is known only at run time (`rep(sel == k, 71) & data`): a run-time fact, not a static one. A dynamic "select known" variant would cut a fraction of `_s` (7.4 % of the run in all; an upper bound for any rule on them). |
| (b) | once-per-change recompute | **per-unit input memo of the four-state body** (the static form of the brief: a unit whose every input plane equals that of its last four-state run, and which did no fast run since, stores what is already stored): implemented (`s.xmv[k]` valid flags cleared by every fast body of the unit, a static tuple of the input planes, units of the top definition that are combinational, effect-free and read only split two-plane scalars) and **measured, no gain**: all 13 385 units with a body of 300+ bytes 4.741 G (+5.0 %); 600+ bytes 4.618 G; 1 200+ 4.545 G; 2 500+ (80 units) 4.546 G, against 4.514 G; cycles 1.848 G (2 500+) / 1.892 G (1 200+) against 1.854 G. At 24-step clusters (where per-unit skipping should matter most) 5.273 G without, 5.456 G (300+) and 5.301 G (1 200+) with. The memo saves 84 M in `_s`/`_f` and pays 99 M: the tuple compare of a 284-bit variable is `bcmp` + `memcpy` (libc +44 M) and the wrapper adds to `dc_x` (+55 M). Removed from the tree (commit b82a81cb has it). |
| (c1) | static X-live cone: the combinational fan-out of the variables that are X by construction (X literals, array-element reads: the RAM macros) isolated in clusters of 4 as `CARC_XLIVE` does from a profile | **the cone is the wrong set**: 47 seed variables give 8 193 of 14 688 steps (56 %) live; of the 649 units with 200+ four-state runs the cone holds 346 (recall 0.53, precision 0.04), **1.0 M of the 3.6 M slow unit runs are outside it** (X born by never-reset registers and X-derived nets that no literal seeds), the ones inside sit 10-20 combinational steps from a seed (a depth cut keeps 0.07 of the slow runs at depth 6, 0.35 at 12). The profile finds 605 units; no static closure does. Removed (commit b82a81cb). |
| (c2) | cluster size at the default with the new text mapping (12 steps was chosen by v8-xpers) | 8: 2.050 G, 10: 1.843 G, **12: 1.785 G**, 14: 1.852 G, 16: 1.934 G (instr 4.512 / 4.429 / 4.514 / 4.768 / 4.994 G). 12 stays. |

## 4. The experiment that pays: the text on huge pages

The executed footprint of the default is 1 MB of hot code over about 500 4 KB pages (v8-xlayout): 4.8 M second-level iTLB misses (`bp_l1_tlb_miss_l2_tlb_miss.all`,
`iTLB-load-misses` 4.83 M). `/sys/kernel/mm/transparent_hugepage/enabled` is `madvise` and the kernel has no `CONFIG_READ_ONLY_THP_FOR_FS`, so file text is not
backed by huge pages and a `MADV_HUGEPAGE` on it does nothing. **`carcilator_rt::hugetext::remap()`** (`crates/carcilator-rt/src/hugetext.rs`, called first by the
generated `main`, before the simulation thread exists): finds the `r-x` mapping that holds the function itself in `/proc/self/maps`, takes its 2 MB-aligned part (8 MB of the
9.7 MB of text), copies it into an anonymous mapping that asked for huge pages (`MADV_HUGEPAGE`), `mprotect`s that `R|X` (never writable and executable at once) and moves
it over the original with `mremap(MREMAP_MAYMOVE | MREMAP_FIXED)`, which replaces the old pages at the same address in one step: the code does not move (no fix-up), and the
function running the replacement keeps running through it. No privilege, no system setting, no root: any failure (no `/proc`, no THP, no free 2 MB page, text under 2 MB)
leaves the text as it was; Linux x86-64 only. `CARC_NO_HUGE_TEXT=1` at generation time leaves the call out, at run time makes it return at once (use it for `perf record`, which cannot
name an anonymous mapping).

| EL2 dhry +iterations=100 | instr:u | iTLB L2 misses | cycles:u (min of 11, one set) |
|---|---:|---:|---:|
| default, base | 4.5138 G | 4.81 M | 1.854 G |
| default, text remapped | 4.5143 G | 0.56 M | 1.785 G (-3.7 %); final sets 1.820 / 1.792 (-1.6 % / -3.3 %) |
| x0 | 4.3293 -> 4.3299 G | | 1.472 -> 1.478 G (set 1); 1.470 -> 1.462 / 1.466 -> 1.450 G (final sets) |
| `--two-state` | 3.5598 -> 3.5601 G | | 1.077 -> 1.080 G (set 1); 1.073 -> 1.084 / 1.076 -> 1.079 (final sets): equal |
| E902 cmark | 3.55391e11 -> 3.55392e11 | | 27.44 -> 27.18 G (+iterations=4, min of 9) |
| BlackParrot 1x1 `--two-state` | 4.02725e10 -> 4.02726e10 | | 10.98 -> 10.55 G (-4.0 %) |

Robustness: a test of the replacement of a range that code runs from (`a_range_is_replaced_by_a_copy_at_the_same_address`: a function in the range is called before and after,
the bytes survive, the protection is `r-x`), one that remaps the test process and keeps threads, allocation and unwinding going, one for the run-time switch
(`crates/carcilator-rt/tests/hugetext.rs`), and `the_generated_main_remaps_its_text_onto_huge_pages` (`tests/xspec.rs`: the call is the first statement of `main`, native equals the
interpreter, red with `CARC_NO_HUGE_TEXT=1`). The generated code of every design changes by that one line (two-state and x0 included: equal cycles within the noise, above).
What is left of the iTLB misses (0.56 M, about 0.8 % of the cycles) is the 1.7 MB of text outside the aligned part; aligning the segments at 2 MB would take it (not done:
it needs link arguments the harness does not pass).

## 5. What is left, ranked

1. **The 27 RAM read-cone clusters** (0.55 G instructions, 12 % of the run, perhaps 15 % of the cycles): X for the whole run, masked by known selects further down. The cost is
   the cluster running because a *known* input (the fetch address, the enables) changes every cycle, while 72 % of its unit runs recompute the same planes. Nothing static found;
   the only thing that isolates them is a profile (v8-xbody: -5.5 % cycles, E902 does not benefit). The memo of section 3 shows that skipping at unit level cannot be paid for
   with compare-and-store; a per-unit dirty bit set by the writers (the marks) is the form that would not copy planes, and its cost is a second set of marks (one OR per
   reader step instead of per reader cluster; not tried).
2. **12-step clusters** (x0 loses 9 % cycles at 12 against 32): the default needs them because a slow cluster runs all its units; the two items above are one problem.
3. The front end: taken branches, decoder redirects (v8-xlayout section 5, item 1: only a profile has the biases).
4. Copy forwarding from a two-state source into four-state variables (c220, 0.9 % of the instructions) and small constant-index array outputs that mark their readers at every
   run (c377 -> c378/c379, about 3 % of those clusters' cost): not started, each below the noise of a cycle measurement.

## 6. Verification

Final tree: see `git log lane/v8-xlive` (code commits b82a81cb, 349e00c9, ab2b89ed; the numbers are of the generator binary built from 349e00c9 plus rustfmt).

* `tests/xspec.rs` with `CARC_XB_CHECK=1`: **122 passed, 0 failed, 2 ignored** (the two new reducers included). Red with the rule's switch: `the_generated_main_remaps_its_text_onto_huge_pages`
  with `CARC_NO_HUGE_TEXT=1` ("the generated main does not remap its text"). `the_x_census_and_unit_instruments_do_not_change_the_result` guards the instruments (native equals the
  interpreter with them on; they appear in the source only when asked for). `crates/carcilator-rt/tests/hugetext.rs`: 3 tests (replacement of a range code runs from, the process
  after remapping its own text, the run-time switch).
* Scheduling-filter regress (401 tests), native and interpreter, with and without `CARC_REGRESS_LRM=1`, base a8de2158 run once: pass counts 256 / 288 (native LRM / compat) and 246 / 272
  (interpreter LRM / compat) in both, **0 pass->fail, 0 fail->pass** in all four configs.
* Generated code against the base (gen-only, `Cargo.toml`/`Cargo.lock`/`Vsim__ver.d` excluded): EL2 default, EL2 x0, EL2 `--two-state`, E902 default and BlackParrot 1x1 `--two-state` differ by
  exactly one line, `carcilator_rt::hugetext::remap();` as the first statement of `main` (`diff`), nothing else.
* stdout: every EL2 run (base, final, harness, x0) has md5 f07dfcb0 (finish line excluded); E902 cmark +iterations=20: b0ac9859 in both; BlackParrot dhry: equal.
* `cargo fmt --all --check` and clippy `-D warnings` (workspace excluding carc-passes carc-ast carc-emit carc-sched, all targets, release): clean. `cargo test --release --no-fail-fast`: carc-codegen-native
  692 passed, 0 failed, 4 ignored; carcilator-rt 122 passed, 0 failed, 1 ignored; carc-schedule 70 passed, 0 failed, 2 ignored.
* Builds: EL2 harness builds 2 (default 4.51443 G, x0 4.32995 G; the free crates of the same generator output give 4.51433 G and 4.32985 G), E902 harness 1 (3.55392e11; free crate 3.55392e11);
  BlackParrot 1x1 two-state: free crates only (base and final; the harness build was not run: the generated code differs from the base by the one line above and the free-crate run of both is in section
  "Result"). Every other number is a free rebuild of a generated crate (gen-only: about 25 EL2 default outputs, 6 x0/two-state, 3 E902, 2 BlackParrot).
* **Generated-crate build cost** (clean build of the crate with the harness flags, `perf stat -e instructions:u` over the whole `cargo build`: robust against the shared load; wall is not,
  host load 17-22 during these): EL2 default 968.12 G -> 968.50 G compiler instructions (+0.04 %), wall 110.7 -> 97.6 s; E902 default 844.08 G -> 844.63 G (+0.07 %), wall 111.2 -> 105.3 s. The
  rule changes the generated source by one line, so the build cost is the base's (v8-xlayout raised E902's by 15 %; nothing here moves it). Harness builds (4 CPUs, load 25): EL2 default 95.5 s,
  EL2 x0 75.1 s.
* Tooling kept out of the repository (scratch under /mnt/ssd/carc-lanes/v8-xlive, deleted at hand-back): `xcen.py`, `xcen2.py`, `xtab.py` (census and cluster join), `genb.sh`, `cycn.sh`/`cycg.sh`/`mc.py`
  (interleaved cycles), `btime.sh`, `regcmp.sh`. The regress labels `base_icompat` and `fin_icompat` hit a Python `AF_UNIX path too long` in the driver (0 passes: not a result); the runs
  quoted are the same configs under the shorter labels `b_icompat` and `f_icompat`.
