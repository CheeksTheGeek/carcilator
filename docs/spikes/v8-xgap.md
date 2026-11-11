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
