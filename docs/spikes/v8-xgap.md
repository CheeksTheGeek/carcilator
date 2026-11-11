# v8-xgap: where the four-state vs two-state gap on VeeR-EL2 goes

Base integ/v69 668b605f (the v8-xport tip: all four-state work on the two-state emitter). EL2 `dhry +iterations=100`, `instructions:u`
(perf stat, one run, CPU 25; instructions are stable, cycles are not). Three builds from the same binary, native-only:
two-state (`--two-state`), `--x-initial 0` ("x0"), LRM default four-state with the TRST testbench fix ("def"; EL2 never prints without it).
stdout of x0 and def is identical to two-state (def differs only in the `$finish` source path line).

| config | instr:u, 100 it | ratio | 1 it (start-up) | per-iteration (400 it vs 100 it) | L1d misses |
|---|---:|---:|---:|---:|---:|
| two-state | 3.442 G | 1.00 | 1.296 G | 21.6 M | 20.5 M |
| x0 | 7.101 G | 2.06 | 2.627 G | 45.0 M | 48.6 M |
| def | 11.716 G | 3.40 | 4.083 G | 76.8 M | 79.4 M |

**A third of the gap is start-up**, before the first iteration: x0 +1.33 G of the +3.66 G, def +2.79 G of the +8.27 G (reset and
boot, while most state is still X). Steady state is 2.08x (x0) and 3.56x (def) per iteration.

## 1. Accounting

Method. `perf record -e instructions:u` (the host caps samples at 26 kHz, so 8k-39k samples per run; the profile is scaled to the
`perf stat` total, the unscaled sample count is 25-30 % of it on every run) on the three builds at 100 iterations, symbols classed
by name. Clusters are `dc<N>` functions. **Matching clusters across modes by unit labels does not work**: the schedule differs
(`--x-initial 0` has 16945 static units, two-state 16956, def 17164) and the step numbers in `'u<step>:` labels shift, so the same
label is a different unit in the two builds (dc339 of two-state is a different logic cone than dc339 of x0). Clusters are matched
instead through the hierarchical names of the variables each writes alone (`CARC_STATE_CENSUS`, gen-only): 341 of 453 clusters
match one to one (84 % of the dc instructions), the rest are summed as "unmatched". A four-state cluster's total is its `dc` self
time plus the `u0_<n>_s`/`_f` functions of the units it calls (the slow bodies are out-of-line symbols).

### Per class, extra instructions over two-state (M instructions, 100 iterations)

| class | two-state | x0 | def | x0 extra | def extra |
|---|---:|---:|---:|---:|---:|
| dc cluster functions (guards, fast-branch text, epilogues, the slow sequences inlined in them) | 2763 | 5150 | 5637 | 2387 | 2874 |
| slow bodies `_s` (four-state bodies of dual units, out of line) | 0 | 324 | 3630 | 324 | 3630 |
| fast bodies `_f` that are not inlined in a cluster | 0 | 142 | 231 | 142 | 231 |
| libc (`memmove`: wide `[u64; K]` plane copies, `qpack`/`qunpack`) | 33 | 361 | 658 | 328 | 625 |
| static_eval (with the inlined shadow copy-in of every clocked group) | 68 | 459 | 489 | 391 | 421 |
| BitVec (dynamic processes, `from_planes`, `resize`) | 74 | ~80 | 341 | ~6 | 267 |
| run/ccm/copy-in functions of the dynamic part | 141 | 307 | 306 | 166 | 165 |
| dirty-word walk, run_dirty, kernel, other | ~330 | ~380 | ~420 | ~50 | ~90 |
| **total** | 3442 | 7101 | 11716 | 3659 | 8274 |

### Where the `dc` extra sits (matched clusters, M instructions incl. the cluster's own slow bodies)

| cluster kind | n | two-state | x0 | def |  x0 extra | def extra |
|---|---:|---:|---:|---:|---:|---:|
| **no guarded fast branch** (every unit runs through its dual entry, or a four-state-only unit) | 8 | 230 | 1002 | 2949 | 772 | 2719 |
| guarded, slow branch ran (def: `CARC_XCL_STATS`, 31 clusters) | 31 | 428 | - | 2536 | - | 2108 |
| guarded, fast branch only (def: 302 clusters) | 302 | 1732 | - | 2713 | - | 981 |
| guarded (x0, 341 clusters, slow runs not counted in this build) | 341 | 2104 | 3664 | - | 1560 | - |
| unmatched (A 112 / B 124 clusters) | | 372 | 861 | 978 | 489 | 606 |

**1. Clusters with no fast branch are 8 clusters but 21 % (x0) / 33 % (def) of the extra.** CARC_NATIVE_LOG gives the reason for each:
* 3 (x0) / 4 (def) clusters hold a unit that "has only a four-state body: part select of a four-state value that may lie outside
  it". The units are `always_comb` loops over constant ranges (`for (int i = 0; i < 4; i++) ... buf[i]` in the LSU bus buffer
  `u0_12490`, the I-cache debug selects `u0_17382`, a function call in `u0_17093`): the select index is the loop counter, a local, and
  `fast.rs::irange` knows nothing about locals, so it cannot prove the index inside the array; and the unit cannot leave for its
  four-state body at run time (`unit_redo_why`: "may read `...stbuf_match_hi` before it stores it", "op Call"), so the select is
  not guarded either and the unit has no fast body at all. One such unit disables the fast branch of the whole cluster (dc57:
  943 M of 20.6 G in the 400-iteration profile, 13 % of x0 start to end by itself).
* 5 (x0) / 6 (def) clusters have a unit whose fast body *can* leave (a run-time guard on a select or a divisor) and whose cluster
  cannot be re-run from its start ("a unit may leave its fast body and the steps cannot run again from their start").
  The same loop-counter selects are the guards there.

**2. Slow bodies are 3.6 G of the def gap (44 %).** The two largest single symbols of the whole def run are loops:
`u0_18449_s` 5.24 G and `u0_18454_s` 2.54 G in the 400-iteration profile (about 22 % of that run): the I-cache data array
(`ic_data_inst.wb_dout_way_pre`, 640 bits, assembled from 71-bit slices of `wb_dout` in a 2x2 loop). They run the four-state body
because their inputs are X (below) and the four-state body of a wide variable does, per inner iteration and per statement,
`qpack::<10>(&qv, &qx)` (10-limb copies of both planes), a `qsel`/`qput` on the packed value, `qunpack` (two more copies) and
`plane_nz` + `xb_put` (a scan of 10 limbs): that is where the libc `memmove` (0.63 G) and the BitVec-free `Qn<L<5>,284>` work sit.

**3. Slow runs and the X that causes them** (`CARC_XCL_STATS`, def, 100 it): 8.97 M cluster runs, 7.52 M on the fast branch, 1.45 M
(16 %) slow, spread over about 45 clusters of ~50 k runs each. Variables whose bitmap bit sent the most runs to the slow branch:

| variable | width | slow runs fired | what it is |
|---|---:|---:|---|
| `veer.exu_mp_pkt` | 112 | 179 519 | branch-mispredict packet: flops without reset, X until the first branch passes |
| `veer.dma_axi_arid_ahb`, `dma_axi_awid_ahb` | 2 | 151 765 each | nets with no driver (a Z/X constant for the whole run) |
| `ic_data_inst.wb_dout_way_pre` (+ `wb_dout_way`, `ic_data_inst...rd_data_hold_ff.dout` x4) | 640 / 256 / 384 | 113 166 / 52 899 / ~99 000 | I-cache data RAM read data: EL2_RAM macros write `'x` to the output on every write and unwritten words are X |
| `iccm_bank_fdout`, `iccm_bank_dout`, `iccm_bank_ecc`, `iccm_rd_data*`, `ecc_decode.*` (about 20 variables) | 384 / 256 / 128 / 14 | 50 000-111 000 | ICCM bank read data (same macros) and the ECC decode cone behind them |
| `ic_tag_inst.*.rd_data_hold_ff.dout`, `ic_tag_data_raw` | 104 | ~90 000 | I-cache tag RAM read data |
| `mem_export_local.dccm_bank_dout/ecc` | 256 / 56 | 69 235 | DCCM read data |

All of these are X by LRM 6.8 (a four-state variable without initialiser starts at X) or 6.6/6.5 (an undriven net is Z), or by the
RAM macro's own `'x` assignment; none looks like a variable that should have been cleared. (I did not trace each of the 45 to its
birth site; the top ones were read from the census and the RTL names only.) The X is **read** by the units that consume it (data
paths of the cache and the ECC decode), so a guard on "the bits actually read" does not remove those runs; it would help `exu_mp_pkt`
(112 bits, readers take single fields) and the 2-bit ids only where the reader's fields are known.

**4. The no-X floor.** x0 has almost no live X after reset, yet it costs 3.66 G: the 302-341 guarded clusters that never run slow
cost +0.98 G (def) / +1.56 G (x0, includes the few slow runs) over two-state, plus `static_eval` +0.39 G (the per-clock-group
copy-in `nv<n> = qv<n>` of 2284 NBA shadow variables, 311 KB of text, where the two-state build has 8 shadow fields and no copy-in),
libc +0.33 G (wide plane copies, mostly in that same copy-in and the cluster epilogues), and the fast bodies that stay out of line.

### Ranking (extra instructions each class owns, def / x0)
1. Slow bodies of wide-variable loops (`Qn<L<K>>` with whole-variable `qpack`/`qunpack` per statement): 2.0 G / small.
2. Clusters without a fast branch because a loop-counter select cannot be proved in range: 2.7 G / 0.77 G (the slow-body part of it
   overlaps with 1: the same cluster dc392 holds `u0_18449_s`).
3. Shadow copy-in in `static_eval` + the libc copies: 1.0 G / 0.7 G.
4. Guards, epilogues and slow-branch dispatch of guarded clusters: 1.0-2.1 G / 1.6 G.
5. Live-X guards on bits nobody reads (`exu_mp_pkt`): at most 12 % of the slow runs.

## 2. Fixes

Two generic rules, both confined to the four-state emitter (`--two-state` generated code of EL2 and BlackParrot is byte-identical to the
base, gen-only, Cargo.toml excluded). Per-fix EL2 measurement was replaced by gen-only evidence plus the final x0 and def builds: the
brief caps EL2 at six builds and the accounting used four (two-state, x0, def, def with `CARC_XCL_STATS`; the stats build is the
fourth), leaving the final x0 and def.

### 2.1 Loop counters have ranges (`loopr.rs`; fixes the "no guarded fast branch" clusters)
`fast::irange` bounded constants, sums, products and masks but not a read of a body local, so every `for (int i = 0; i < N; i++)`
whose counter selects bits or an element (`a[i]`, `v[i*W +: W]`) left the unit without a fast body (or with a run-time bail that its
cluster could not redo from its start), and one such unit disables the guarded fast branch of its whole cluster. A body local (not a
parameter, two-state, written only as a whole by blocking writes, never passed by reference) holds its initial 0, a constant, or
`l = r + d` for a read `r` of `l` and a constant step `d` (`i++`, `i += 2`, `i--`). When every step up sits in a block entered only by
the true edge of `r < N` / `r <= N` on that read (every step down: `r >= N` / `r > N`) the local's values lie in a computable
interval whatever the trip count, and a read value used where the then-edge dominates is inside the bound (an SSA value is immutable,
so the bound holds at every use below the test). A later read of the counter (the body of a nested loop, the latch) borrows the guard
of the header test when no write to the counter can run between them (a write block that reaches the read without passing through the
header again voids it). The test may compare the counter cast to unsigned (`i < NU` with `NU` an unsigned parameter, which is what
EL2's `pt.*` constants are). `place_idx_safe` now also proves four-state array indexes (it covered bit and part selects only).
Nothing about the loop is assumed beyond that: a read after the loop (`i == N`), `a[i+1]`, `i <= N`, a second write in the body,
or a select at `i*4 + 4` all stay guarded and read X where the LRM says so (7.4.6 for an unpacked element, 11.5.1 for a select).
`CARC_NO_LOOPRANGE=1` (generation time) turns it off.

Reducers (`tests/sv/xgap_loop_ok.sv`, `xgap_loop_oob.sv`, tests `loop_counters_in_range` / `loop_counters_out_of_range`, native equals
the interpreter with `CARC_XB_CHECK=1`; each prints X where the data is X): the in-range file holds the shapes (counter indexing an
array, `j*4 +: 4`, `<=`, nested loops, a downward loop, an unsigned bound, and the EL2 shape: a unit that stores `selb[i]` and reads it
in the same iteration, which cannot be redone from its start so it needs the proof); the out-of-range file holds the cases above.
Proved load-bearing: dropping the "no write between" check of the borrowed guard, and taking `<= N` as `< N`, each make
`loop_counters_out_of_range` fail (native differs from the interpreter); without `loopr.rs` the in-range file's unit has no fast body
(`CARC_NATIVE_LOG`) and its cluster has no guarded fast branch.

EL2, gen-only (`CARC_NATIVE_LOG`): clusters without a guarded fast branch x0 9 -> 0, def 10 -> 1 (the remaining one is `u0_122`, an
X-constant, not a select); units without a fast body other than constant-X ones x0 8 -> 3, def 8 -> 3.

### 2.2 `Qn::rep` by binary doubling
`{71{b}}` was 71 shifts and ORs of both planes at run time. It is `ceil(log2 n)` doublings now. Unit test `replication_by_doubling`
(`tests/qp_diff.rs`, blocks of 1..65 bits x 1..200 copies in every storage type against `ops::replicate`; an off-by-one in the
placement offset fails it) and the reducer `xgap_icloop.sv` (the I-cache read-data assembly shape, X in the data, a store at a limb
boundary). On a 200 000-cycle microbench of that loop (`u0_1_s` is the unit): 2.539 G -> 1.851 G instructions (-27 %).
What is left in that slow body is by-value copying of `Qn<L<K>>` values (43 % of its samples are `movaps`): it needs the nested
`extract`s composed and `from_field(qpack(..))` made one read, not done.

## 3. Result (EL2 `dhry +iterations=100`; builds of the base 668b605f and of this lane's 3fdda3f8 source, same host, CPU 25)

`instructions:u` is the stable count; cycles are the minimum of 6 interleaved runs (the host is shared, the individual runs vary by up
to 2x, so the cycle ratios below carry that uncertainty). Verilator = reference 5.053 two-state build of the same test.

| | instr:u | min cycles:u | cycles / Verilator two-state | instr / our two-state |
|---|---:|---:|---:|---:|
| Verilator two-state | 4.248 G | 1.811 G | 1.00 | - |
| ours two-state (`--two-state`) | 3.442 G | 1.057 G | 0.58 | 1.00 |
| x0, base | 7.101 G | 2.732 G | 1.51 | 2.06 |
| **x0, this lane** | **6.563 G** (-7.6 %) | **2.507 G** (-8.2 %) | **1.38** | **1.91** |
| LRM default (TRST fix), base | 11.716 G | 4.705 G | 2.60 | 3.40 |
| **LRM default, this lane** | **9.088 G** (-22.4 %) | **4.424 G** (-6.0 %) | **2.44** | **2.64** |

stdout of both new builds equals the two-state one (and the base's). **The target (four-state <= Verilator two-state) is not met**: x0 is
1.38x and the default 2.44x of Verilator's cycles. The instruction cut at the default (-2.6 G) is far larger than the cycle cut
(-0.28 G): the removed work was high-IPC straight-line code in the slow bodies of the clusters that now take their fast branch;
what remains is the L1d-heavy state (def 79 M L1d misses at the base) and the branchy cluster code.

Where the default's gap sits now (class profile of the new build at 100 it, M instructions over two-state): dc +2645 (was +2874),
slow bodies `_s` +1175 (was +3630), libc +648, static_eval +422, BitVec +290, `_f` +217, dynamic-part functions +173. x0: dc +1978
(was +2387), static_eval +398, libc +315, dynamic +165, `_s` +147, `_f` +150.

| design / config | base | this lane | stdout |
|---|---:|---:|---|
| E902 cmark `+iterations=20`, LRM default, instr:u | 7.018e11 (v8-xport's measurement at its tip) | **6.779e11** (-3.4 %) | identical to the xport run |
| Vortex mini sgemm `+iterations=1`, LRM default, instr:u | 2.785e11 (cycles 2.288e11; own base build) | 2.810e11 (+0.9 %; cycles 2.336e11, +2 %, noisy) | identical to the base (both print the same 633 `%Error` assertion lines on X that the two-state Verilator run does not: LRM-conformant checks; the rest equals Verilator's) |

### Not done, in order of what the profile says is left
1. Shadow copy-in in `static_eval` (+0.4 G in both modes): 2277 of the 2293 group-level copy-ins of the default build have
   `nwriters == 2` for a variable that has one writer, so they take the group-level path instead of the unit-level `ucopy`
   (`stat.rs` near "The only static writer of the variable copies it just before it runs"); two-state has 8 such copy-ins. I did not
   change it: both paths copy the same variables whenever the group fires, so I have no evidence it saves instructions, and a
   proof needs an EL2 build.
2. The by-value `Qn<L<K>>` copies of wide slow bodies (2.2) and `qpack`/`qunpack` per statement (libc +0.65 G).
3. A guard on the bits actually read for variables of at most 128 bits (stage D): the I-cache/ICCM data and ECC cones read all
   their bits, so it does not help them; `exu_mp_pkt` and the two AHB ids (about 30 % of the slow runs at the default) are the
   candidates. Not measured.
4. Start-up (1 iteration: 2.388 G x0, 3.211 G default, two-state 1.296 G; was 2.627 and 4.083) is 1.09 G of x0's remaining 3.12 G gap
   and 1.92 G of the default's 5.65 G (reset and boot with most state X); not attacked separately.

Vortex does not gain: its hot units are data paths that never see a select with a loop counter, and its X is genuine (v8-xmeas), so
the rule changes nothing there; the +0.9 % is the larger guard text of the few clusters that now have a fast branch. (This base
build is one more than the brief's list: the stdout comparison with the base needs it.)

## 4. Verification (lane v8-xgap)
* `tests/xspec.rs` with `CARC_XB_CHECK=1`: 53 pass, 1 fail, 2 ignored. The failure, `unique_report_flushed_by_the_fast_body`
  (`xspec_unique_flush.sv`: native prints the `unique case` warning, the interpreter does not), **fails identically with the base's
  `src/` of 668b605f** (checked by checking out the base sources into this worktree and running that test), so it is not from this
  lane. The new reducers `partial_ors_into_a_wide_variable_with_replication`, `loop_counters_in_range`, `loop_counters_out_of_range` pass;
  the two loop reducers fail with the rule weakened (see 2.1).
* Scheduling-filter regress (base 668b605f vs this lane, `--simulator carcilator` native and `carcilator-interp`, with and without
  `CARC_REGRESS_LRM=1`, 401 tests): pass counts 256/288 (native LRM/compat) and 246/272 (interp LRM/compat) in both, no test changes status.
* Two-state generated code of EL2 and BlackParrot 1x1 (`--two-state`, gen-only, Cargo.toml excluded): byte-identical to the base.
* EL2 dhry x0 and default: stdout identical to the base's and to two-state's (default differs only in the `$finish` path line).
* `cargo fmt --all` clean, `cargo clippy --workspace --exclude carc-passes --exclude carc-ast --exclude carc-emit --exclude carc-sched
  --all-targets --release -- -D warnings` clean, `cargo test --release -p carcilator-rt` ok, `-p carc-codegen-native` ok except the base failure above.
