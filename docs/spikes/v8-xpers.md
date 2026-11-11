# v8-xpers: EL2 at the LRM default below Verilator two-state

Base d7db918c (= lane/v8-xfwd). VeeR-EL2 `dhry +iterations=100` (the TRST testbench fix for the LRM default: without it the core prints nothing), native-only,
`instructions:u` (perf stat, one run: deterministic; the harness build and a free rebuild of the generated crate of the same generator output agree to 8 digits).
Cycles are `cycles:u`, minimum of interleaved runs on one CPU of the SMT-shared set (**noisy, labelled so**); Verilator is the reference 5.053 two-state
build of the same test, run in the same session. stdout of every run equals the base's (the `$finish` source-path line excluded; md5 identical for the
base default, the final default, x0 base and x0 final).

## Result

| EL2 dhry +iterations=100 | instr:u base | instr:u now | min cycles:u base -> now (noisy) | cycles / Verilator two-state now |
|---|---:|---:|---:|---:|
| Verilator two-state (same session) | 4.248 G | | 1.576 G | 1.00 |
| ours `--two-state` (generated code byte-identical to the base, EL2 and BlackParrot 1x1) | 3.448 G (harness; 3.560 G free crate with the original testbench) | same | 1.080 G | 0.69 |
| x0 (`--x-initial 0`) | 4.353 G | **4.336 G** (-0.4 %) | 1.482 -> 1.492 G | 0.95 (base 0.94) |
| **LRM default (TRST fix)** | 5.823 G | **4.738 G (-18.6 %)** | 2.160 -> **1.946 G (-9.9 %)** | **1.235** (base 1.371) |
| XuanTie-E902 cmark +iterations=20, LRM default | 4.4463e11 | **3.6017e11 (-19.0 %)** | (+iterations=2) 18.96 -> 14.01 G (-26 %) | |

Cycles are the minimum of 15 interleaved runs of the six binaries on CPU 26, whose SMT sibling and neighbours belong to other lanes (load average 40 during the
run: the maxima are 1.6-2x the minima; two earlier 7-9 run sets gave the same ordering). **Targets: EL2 default below Verilator two-state cycles is not met
(1.235x, from 1.371x); x0 is no worse than the base (4.336 G against 4.353 G).** The default's instructions fell 18.6 % but its cycles 9.9 %: IPC falls from
2.70 to 2.44 because the cheaper code is the dependency-bound slow path and the extra clusters add mispredicted branches (below).

## 1. Why the clusters run (run counts explained)

Instruments (generation-time knobs, measurement only; the generated code without them is unchanged):

* `CARC_PROF_CL=<file>`: runs of every cluster (existing). `CARC_XCL_STATS=1`: fast / slow runs of every cluster and which guard bit fired; now also
  `CARC_XCL bail cluster=N bails=M` (a cluster whose fast branch left for its slow sequence).
* **`CARC_XWAKE=<c1,c2,..|all>` (new)**: the clusters named get a wrapper that compares the value and unknown planes of every input (every variable the
  cluster reads, minus its fused locals and arrays) with their planes at the previous run, and the planes of its outputs before and after the run. Per
  cluster: runs with *no input changed* (a wake-up with nothing to do), runs where an input changed and no output did (logic masking), runs where an
  output changed; per input: runs in which its value plane changed, in which only its unknown plane changed, and in which it was the only change.

Cluster numbers differ between a two-state and a four-state build (a cluster is 32 consecutive steps of the schedule, and the schedules differ by the
copy steps and the units the two-state elaboration folds away), so **comparing clusters one to one measures the packing, not the wake-ups**. The
totals are comparable (EL2 dhry 100, base):

| | two-state | LRM default |
|---|---:|---:|
| clusters | 453 | 459 |
| cluster runs | 8.93 M | 9.69 M (+8.5 %) |
| runs whose output changed (marked) | 5.78 M | 5.83 M (+0.9 %) |
| steps run (runs x steps) | 285.6 M | 310.0 M |

`CARC_XWAKE=all` at the default (`+iterations=20`, 4.56 M cluster runs): **151 647 runs (3.3 %) were woken with no input changed** (spurious, about 127 M
instructions at 100 iterations: 2.2 % of the run), **1.86 M (40.7 %) had an input change and no output change** (logic masking: the same fraction as in
two-state, where 35 % of the cluster runs change no output), 2.56 M (56 %) changed an output. X-to-known and known-to-X changes of an input (`unk_only`) are
a handful per input: the persistent-X clusters run because their *known* inputs (addresses, enables, selects) change at every clock, not because X
arrives or leaves. So the extra runs are not X events. The four clusters of the brief, by their current names:

| brief (xtwin numbering) | now | runs (100 it) | cause | verdict |
|---|---|---:|---|---|
| `dc215` reset/clock tree, 101 364 runs against 6 | c220: `rvtop_wrapper.clk`, `imem.aclk`, `lmem.aclk`, `bridge.clk`, `core_rst_l`, .. | 152 042 (two-state: the steps do not exist) | the copies read the two-state `bit core_clk` (`s.v12`) and write four-state `logic` clocks; copy forwarding (v8-xfwd) forwards four-state sources only, so the copies stay. `core_clk` changes at every edge (101 358 value changes, the only change in 101 343 runs) and the cluster also holds decode logic that changes once per cycle (`mcyclel` 50 676, `decode.i0` 49 948) | genuine events (LRM 4.4: a net change); avoidable work (copy forwarding from a two-state source) left, 0.9 % of the run (`dc220` 49.9 M) |
| `dc225`/`dc228`, ~50 000 against ~none | c207 -> c208 (`fast_int_meicpct`, `valid_csr`) | 50 677 each | c207's fast branch **bails at every run**: `pmp_pmpaddr[{1'b1, x[3:0]}]` indexes a 16-entry array with 16..31, so the read is X (LRM 7.4.6: genuinely X, the slow sequence is right). After the bail the cluster set *every* group's changed flag: c208's inputs changed in 14 of its 50 677 runs (**50 663 spurious**), and every other reader of c207's outputs woke likewise | **spurious: fixed** (commit 1) |
| `dc380`, 94 224 against 60 033 | c388 (`ic_b_sb_wren`, I-cache write enables) | 94 224 | inputs changed in 43 281 of 43 281 runs (20 it) -- `sel_bypass` 22 684, `ic_b_sram_en` 22 372, `ic_rw_addr` 19 313 -- and an output in 27 171: the I-cache read/bypass logic follows the fetch address and enables of every cycle; the two-state counterpart (c380) has 60 000 runs only because it is a different packing | genuine; measured and left (cost sits in the persistent-X bodies, section 2) |
| (new) c378, c379, c451, c68/c85/c86 | 35 076 of 35 079 runs with no input changed (20 it) | | c378/c379 are woken by `dc377`, which writes the PMP arrays `v856[1..2]`: an output *array* marks its readers at every run without a compare (`fixed` marks), as v8-wake found; c68/85/86 by `dc67`'s unconditional marks | spurious, about 3 % of the clusters' cost; left (needs an element compare for small constant-index array outputs) |

## 2. Where the persistent-X cost is, and what was done about it

Class accounting (`perf record -e instructions:u`, 4 periods around 200 000, scaled to the `perf stat` total, symbols by name; G instructions):

| class | two-state | x0 base | default base | default final | x0 final |
|---|---:|---:|---:|---:|---:|
| dc (cluster fns: guard, fast branch, epilogue) | 2.940 | 3.043 | 2.958 | 2.891 | 2.939 |
| dc_x (guarded slow sequences, out of line) | 0 | 0.185 | 0.965 | 0.396 | 0.069 |
| _s four-state bodies | 0 | 0.105 | 0.677 | 0.318 | 0.066 |
| _f fast bodies not inlined | 0 | 0.275 | 0.388 | 0.226 | 0.218 |
| crun/ccm (clocked group runners, copy-in, dyn) | 0.306 | 0.296 | 0.319 | 0.311 | 0.304 |
| static_eval | 0.062 | 0.098 | 0.101 | 0.106 | 0.094 |
| dirty walk | 0.118 | 0.108 | 0.159 | 0.223 | 0.195 |
| xflip (bitmap flips) | 0 | 0.034 | 0.046 | 0.041 | 0.032 |
| BitVec (rt) | 0.044 | 0.048 | 0.034 | 0.038 | 0.034 |
| libc (memmove/memcpy/bcmp) | 0.010 | 0.018 | 0.040 | 0.016 | 0.017 |
| other (kernel, runtime, alloc) | 0.146 | 0.144 | 0.136 | 0.115 | 0.136 |
| **total** | **3.625** | **4.353** | **5.823** | **4.681** | **4.103** |

(two-state: a free rebuild of the generated crate with the TRST-fixed testbench, 3.625 G; the harness two-state build of the same source is 3.448 G. x0 base: v8-xfwd's account. "default final" and "x0 final" are the accounts of the 10-step build of the middle of the lane (4.681 G, 4.103 G); the final rule keeps x0 at 32 steps (4.336 G) and the default at 12 (4.738 G).)

The default's excess over x0 (1.47 G at the base) was **all** slow-path code: `dc_x` +0.78 G, `_s` +0.57 G, `_f` +0.11 G. The 88 clusters that take their slow
sequence in more than half of their runs (the I-cache/ICCM/DCCM read paths: the RAM macros return X for the contents never written, and the
core's selects hide it) cost 1 106 M in `dc`+`dc_x` against 618 M for their two-state counterparts (matched by the variables they write), and
their `_s`/`_f` bodies are 1.06 G on top of that. Top ten (base, `dc`+`dc_x` only, instructions per run, slow runs are all runs):

| cluster | runs | default M (/run) | two-state counterpart M (/run) | writes |
|---|---:|---:|---:|---|
| c388 | 94 224 | 118.6 (1 259) | 79.2 (841) | `ic_b_sb_wren`, `wb_dout` |
| c385 | 100 157 | 83.4 (832) | 41.9 (419) | `ic_rd_en` |
| c387 | 60 132 | 60.3 (1 003) | 36.5 (607) | `ic_rw_addr` |
| c389 | 60 228 | 58.0 (963) | 19.5 (324) | `iccm_rw_addr` |
| c390 | 48 243 | 56.1 (1 162) | 24.3 (503) | `iccm_wren` |
| c353 | 75 424 (41 496 slow) | 55.4 (734) | 34.6 (482) | `dccm_rd_data_lo` |
| c398 | 50 623 | 47.7 (943) | 23.7 (468) | `fghr_ns` |
| c345 | 50 435 | 42.5 (842) | 30.4 (603) | `lsu_nonblock_load_valid_m` |
| c391 | 50 578 | 37.6 (744) | 21.3 (422) | `ic_rd_data` |
| c224 | 36 430 | 37.1 (1 018) | 13.5 (366) | `dbg_bus_clk_en` |

The slow sequence of a cluster runs the entry test and the body of **every** unit it holds: `dc388_x` is 2 443 instructions of which about 1 040
execute per run, 32 unit tests (a masked byte load per tested variable, 17 for the register-file mux) and 32 calls. Of the `_s` bodies, the wide ones
dominate: `u0_18449_s` (the `wb_dout_way_pre` mux: 4 x 71-bit pieces stored into a 284-bit variable) is 94 lines and 730 instructions per run, 8
`qput_pl` + 16 `qsel_pl` + 8 `plane_nz` scans of 5 limbs + 9 bitmap updates.

### Changes

1. **Bail flags** (`stat.rs`, `CARC_NO_BAILFLAGS=1` off). After a bail the groups whose outputs all sit in a region block take their flag from the block
   diff against the entry snapshot (which the fast branch's stores do not disturb) and from the flags the out-of-line slow sequence returns for the
   unknown planes; only the other groups are set conservatively. Reducer `xpers_bail.sv` (a 16-entry array read at `{1'b1, sel}` in a cluster with a
   slowly changing output; `CARC_CLUSTER=2`, the cluster run counts of `CARC_PROF_CL` are the event count of a wake-up): the reader cluster runs 6
   times with the fix and 101 times without (`a_bailing_cluster_wakes_only_the_readers_of_what_changed` asserts both). EL2 default 5.8226 -> 5.8046 G.
2. **Unit entry tests merged by bitmap word** (`dual_unit`, `CARC_NO_UXWORD=1` off): the tests of the X-present bit of whole variables are one masked `u64`
   load per 8-byte word (`xb_any`) instead of a masked byte per variable. 5.8046 -> 5.7328 G (-1.2 %), x0 -0.4 %. Reducer `xpers_uword.sv`
   (`unit_entry_tests_merge_the_bitmap_bits_by_word`: fewer `s.xb[` accesses, native equals the interpreter with X/Z in single inputs and in parts).
3. **Cluster size 12 for a four-state design with X initial values** (`cluster_steps`, `XCLUSTER_STEPS`; 32 for two-state and for `--x-initial 0`; `CARC_CLUSTER` overrides).
   See the sweep. Reducer `xpers_clusters.sv` (`four_state_designs_with_x_initial_values_are_scheduled_in_small_clusters`: no such cluster holds more than 12 steps,
   `CARC_CLUSTER=32` gives the old size, a two-state design and an x0 design keep 32).
4. Instruments: `CARC_XWAKE`, `CARC_XCL_STATS` bail counter.

### Cluster size sweep (the finding of this lane)

A cluster that takes its slow sequence runs every unit of it. At the LRM default 80 % of the cluster runs in the I-cache cone are slow runs, so the
fewer units a cluster holds, the less the slow sequence repeats for units whose inputs did not change; the cost of small clusters is the per-cluster guard,
epilogue and marks, the dirty walk (159 -> 223 M) and the mispredicted branches they add. Free rebuilds of the generated crate of one generator output,
run from the same directory; instructions:u (G) and cycles:u (G, min of 7 interleaved runs on the shared CPU, **noisy**):

| steps per cluster | EL2 default instr / cycles | EL2 x0 instr / cycles | E902 cmark `+iterations=2` default instr (e10) / cycles (G) |
|---:|---:|---:|---:|
| 2 | 5.698 | | |
| 4 | 5.018 | | |
| 5 | 4.775 | | |
| 6 | 4.709 | 4.278 | 3.882 |
| 7 | 4.691 | 4.202 | 3.826 |
| 8 | 4.834 / 2.325 | 4.153 / 1.901 | 3.787 |
| 10 | 4.681 / 2.117 | 4.103 / 1.748 | 3.859 / 14.76 |
| **12** | **4.738 / 2.021** | 4.031 / 1.615 | 3.843 / **14.01** |
| 16 | 5.170 / 2.092 | 4.156 / 1.557 | 4.101 / 15.19 |
| 24 | 5.350 / 2.065 | 4.355 / 1.521 | |
| **32 (base)** | 5.733 (5.823 base) / 2.181 | 4.336 (4.352 base) / **1.484** | 4.667 / 17.34 (base 4.735, 18.96) |

Instructions favour 6-12 steps everywhere; **cycles do not**: x0 (and a two-state design) is fastest at 32 steps and loses 9 % at 12 and 18 % at 10
(branch misses 2.0 M -> 4.7 M, L1d misses +25 % at 10 steps), while the LRM default (EL2 and E902) is fastest at 12. So the rule is: **12 steps for a four-state
design that starts with X (the LRM default), 32 otherwise** (`cluster_steps`: two-plane variables and `ty::x_init()`). The curve is not smooth (the
boundaries fall differently on the module structure); 10 had the fewest EL2 default instructions (4.681 G) and 12 the fewest cycles.

### Tried and dropped

* Counters of set bits for the per-unit entry tests (one `s.cx[k]` load per unit, like the cluster guards): EL2 default 5.80 -> 7.11 G. A bit that flips
  updates every counter of every unit set that holds it (`xflip` fan-out), and the X bits of the data paths flip often.
* `CARC_DOMAIN=1` (clusters by wake domain) at the old size: 6.27 G against 5.73 G.
* Dirty-walk dispatch variants at 8 steps (`CARC_DW_GROUP=16`: 4.840 G, `CARC_DISPATCH_TABLE=dw`: 4.852 G, against 4.834 G): no gain.

## 3. What is left, ranked

1. **The persistent-X bodies are still 1.5-3x of their two-state counterparts per run** (`dc_x` + `_s` + `_f` is 0.9 G of the default's 4.7 G after the cluster change,
   was 2.0 G): the I-cache cone alone (`dc1553_x` 60 M, `u0_18449_s` 67 M, `u0_18443_s` 38 M ...) is about 7 %. The wide partial stores of the `wb_dout`
   muxes (`qput_pl` + `plane_nz` scan + bitmap update per 71-bit piece, 94 lines and 730 instructions per run) want a local `Qn<L<5>, 284>` accumulated in
   registers and one store and one bitmap update at the end of the body (about 0.7 % of the run); a profile-guided split of the clusters that take their
   slow sequence in most runs into one-unit clusters (the two-state run needs no profile; the X-live set is not statically visible: the core's selects
   mask the cache's X, a taint closure covers everything) would remove most of the rest.
2. **Cycles per instruction fall with the number of clusters.** EL2 x0 (the best size by cycles is the old 32): branch misses 2.0 M (32 steps) -> 4.7 M (10 steps), L1d
   misses 19.3 M -> 24.5 M, cycles +17 % for 6 % fewer instructions. The mispredicted branches are diffuse (no symbol above 4 %): one data-dependent
   any-changed test per cluster run and one dirty-bit test per cluster per walk. `CARC_NO_ANY_SKIP=1` (branch-free marks) and the table dispatch of the
   dirty walk do not change it (x0 at 10 steps: 1.774 G and 1.855 G against 1.748 G).
3. Copy forwarding from a two-state source into four-state variables (c220: 0.9 % of the run); small constant-index array outputs marking their readers at
   every run (c377 -> c378/c379: about 3 % of the clusters' cost); the clock tree copies mixed with decode logic.
4. `dirty walk` 159 -> 223 M and `static_eval` 101 -> 106 M carry the cost of 3x the clusters.

## 4. Verification

Final tree (see `git log lane/v8-xpers`):

* Reducers added, each red with its rule broken: `xpers_bail.sv` / `a_bailing_cluster_wakes_only_the_readers_of_what_changed` (reader cluster 6 runs, 101 with
  `CARC_NO_BAILFLAGS=1`), `xpers_uword.sv` / `unit_entry_tests_merge_the_bitmap_bits_by_word` (`CARC_NO_UXWORD=1`: more bitmap accesses),
  `xpers_clusters.sv` / `four_state_designs_with_x_initial_values_are_scheduled_in_small_clusters` (`CARC_CLUSTER=32` fails the size check; two-state and
  x0 keep 32). `many_changed_flags_come_back_from_the_out_of_line_slow_sequence` now runs at `CARC_CLUSTER=32` (the 41-flag cluster needs the big size).
* `tests/xspec.rs` with `CARC_XB_CHECK=1`: 85 passed, 0 failed, 2 ignored on the final tree.
* Scheduling-filter regress (401 tests), native and interpreter, with and without `CARC_REGRESS_LRM=1`, base d7db918c run once: pass counts 256 / 288 (native
  LRM / compat) and 246 / 272 (interpreter LRM / compat) in both, **0 pass->fail, 0 fail->pass**.
* Two-state generated code of EL2 and BlackParrot 1x1 (gen-only, `--two-state`, `Cargo.toml`/`Cargo.lock`/`Vsim__ver.d` excluded): byte-identical to the base.
* stdout of every EL2 run (base default, final default, x0 base, x0 final) is identical, the `$finish` path line excluded (md5 f07dfcb0..); E902 cmark identical.
* `cargo fmt --all --check`, clippy `-D warnings` (workspace excluding carc-passes carc-ast carc-emit carc-sched, all targets): clean; `cargo test --release --no-fail-fast` of carc-codegen-native (651 passed, 0 failed, this includes `tests/xspec.rs` without the bitmap check), carcilator-rt (119) and carc-schedule (70): all green.
* Builds: EL2 harness builds 4 of 6 (default and x0, at 10 steps and at the final 12; every other number is a free rebuild of the generated crate of
  one generator output, which equals the harness build to 8 digits), E902 harness 1 (the final E902 numbers are the free crate of the same generator output).
