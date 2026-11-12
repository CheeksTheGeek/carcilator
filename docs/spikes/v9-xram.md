# v9-xram: the RAM read-cone clusters of EL2 at the LRM default

Base d30448dc (= integ/v77, includes v8-xlayout and v8-xlive). VeeR-EL2 `dhry +iterations=100` with the TRST testbench fix (`work2` of v8-xlive, read only), native-only, `--x-initial` unset
(the LRM default). Numbers are free rebuilds of the generated crate of one generator output (`CARC_GEN_ONLY=1`, then `cargo build -p n_top` with the harness flags `-C relro-level=partial
-C llvm-args=-enable-ext-tsp-block-placement=true`). **Every variant below is built with `CARC_NO_HUGE_TEXT=1`** (perf cannot name an anonymous mapping and the comparison needs one layout
for all variants), so the cycle ratios are those of the base without the v8-xlive text remap (1.18-1.20x of Verilator two-state; the default build with the remap was 1.148x at the start of this lane).
Counts are `instructions:u` (one run, deterministic). **Cycles are `cycles:u`, minimum of 9-11 interleaved runs on CPU 25**: the host was loaded by other lanes (medians 1.3-1.5x the minima), a
difference below about 3 % is not a result, and identical code has been seen 8 % apart in cycles after a layout change (v8-wake). stdout of every run equals the base's (md5, finish line excluded).

## Result

**The target is not met and nothing in this lane changes the default**: EL2 at the LRM default stays at 1.148x of Verilator two-state cycles. The writer-set marks of brief item 2 are implemented,
LRM-exact (native equals the interpreter, `CARC_XB_CHECK=1`) and **opt-in** (`CARC_UMARK=1`): with an oracle choice of the 25 clusters (taken from the census of step 1) they remove 81 M instructions
net (-1.8 %) and 4-5 % of the cycles in three of three interleaved sets; with every choice a generator can make without a profile they cost as much as they save or more (section 3). The generated code of
every default configuration (EL2 LRM default, EL2 x0, EL2 `--two-state`, E902 default, BlackParrot 1x1 `--two-state`) is **byte-identical to the base** (`diff -rq` of the generated trees,
`Cargo.toml`, `Cargo.lock`, `Vsim__ver.d` excluded), so x0, `--two-state`, E902 cmark and BlackParrot are not different from d30448dc by construction, build cost included.

| EL2 dhry +iterations=100, `CARC_NO_HUGE_TEXT=1` builds | steps with a mark (clusters) | instr:u | vs base | min cycles:u (set) / Verilator |
|---|---:|---:|---:|---|
| base (= default, also with `CARC_UMARK=1` unset) | 0 | 4.5152 G | | 1.855 / 1.567 (1.184x); 1.879 / 1.567 (1.199x); 1.904 / 1.585 (1.201x) |
| marks on every eligible dual unit | 13 330 (1 114) | 4.9409 G | +9.4 % | not run |
| ... four-state body of 300+ bytes | 12 819 (1 106) | 4.9263 G | +9.1 % | not run |
| ... 1 000+ bytes | 410 (130) | 4.5714 G | +1.2 % | not run |
| ... 3 000+ bytes | 30 (24) | 4.5221 G | +0.15 % | not run |
| clusters within 10 comb steps of an array-reading clocked unit (`CARC_UMARK_DEPTH=10`) | 1 368 (116) | 4.5564 G | +0.9 % | 1.873 (set 2), 1.947 (set 3) against 1.855, 1.904: no gain |
| ... and 300+ / 700+ / 1 500+ bytes | 1 264 / 199 / 53 (115 / 49 / 17) | 4.5385 / 4.5398 / 4.5268 G | +0.5 / +0.5 / +0.3 % | not run |
| clusters that touch a variable wider than 128 bits (`CARC_UMARK_WIDE=1`) | 4 389 (366) | 4.5811 G | +1.5 % | not run |
| ... and within 10 steps (`CARC_UMARK_WIDE=2`) | 238 (20) | 4.5179 G | +0.06 % | 2.031 against 1.904 (set 3): no gain |
| **oracle: the 25 of the 27 census clusters (`CARC_UMARK_ONLY`)** | 300 (25) | **4.4339 G** | **-1.8 %** | **1.785 / 1.879, 1.785 / 1.855, 1.802 / 1.904** (-3.8 %, -3.8 %, -5.4 %): 1.139x, 1.137x |

## 1. Step 1: the 27 RAM read-cone clusters on d30448dc

Instruments of v8-xlive on the base generator output (`CARC_XUNIT`, `CARC_XCL_STATS`, `CARC_XSPEC_STATS=2`, `CARC_XCENSUS`, `CARC_XWAKE=<27 clusters>`, `perf record -e instructions:u -c 200003`,
`CARC_XCL_ALL=1`): the census reproduces v8-xlive (1 213 clusters, 872 684 slow runs at +iterations=20, 680 clusters that ever ran slow, 4.515 G instructions); the 27 clusters (14 I-cache `icm`, mem_export,
ICCM read, 7 `ifu.mem_ctl`, 4 ICCM glue) are **562.5 M instructions (12.5 %)**. Columns: cluster runs and slow runs at +iterations=20; instructions of `dcN_x` + the units' `_s`/`_f` functions at
+iterations=100 and per slow run; the unit runs of the cluster whose every input plane (value and unknown) equals the unit's previous run (`CARC_XUNIT`, fast and four-state bodies); the share of cluster runs
in which an output changed (`CARC_XWAKE`); the inputs that change most often (changes in cluster runs; this includes variables the cluster writes itself) and the cluster that writes each.

| cluster | region | runs (20 it) | slow | instr M (100 it) | instr / slow run | unit runs, inputs unchanged | runs with an output changed | main changing inputs (changes in runs) <- writer cluster(s) |
|---|---|---:|---:|---:|---:|---:|---:|---|
| 1035 | I-cache icm | 43194 | 43194 | 169.2 | 784 | 59 % of 345552 | 51 % | sel_bypass (22684)<-1034; ic_b_sram_en (22372)<-1034 |
| 1041 | mem_export | 22528 | 22528 | 59.6 | 530 | 71 % of 202752 | 45 % | iccm_rw_addr (19137)<-1038; addr_bank_inc (19137)<-1039 |
| 1028 | I-cache icm | 32392 | 32392 | 57.2 | 353 | 81 % of 356312 | 94 % | ic_rw_addr_bank_q (11410)<-1036; sel_bypass (10327)<-1028,1037 |
| 1044 | ICCM read | 23129 | 23129 | 43.9 | 380 | 24 % of 254419 | 99 % | ic_rd_data (22926)<-1044; ic_final_data (22926)<-1044 |
| 1034 | I-cache icm | 27064 | 27064 | 26.6 | 197 | 41 % of 54128 | 95 % | ic_b_sram_en (22372)<-1034; ic_b_sb_rden (22108)<-1034 |
| 1063 | I-cache icm | 18716 | 18716 | 26.3 | 281 | 84 % of 149728 | 59 % | ic_hit_f (8487)<-1030; ifc_fetch_req_f (7679)<-531 |
| 1036 | I-cache icm | 24429 | 24429 | 24.8 | 203 | 17 % of 73287 | 100 % | ic_rw_addr (19313)<-1032; ic_rw_addr_ff (19266)<-5 |
| 1038 | I-cache icm | 27163 | 27163 | 23.0 | 169 | 92 % of 54326 | 71 % | ifc_fetch_addr_bf (19138)<-1032; addr (19138)<-1037 |
| 884 | ICCM glue | 22852 | 22852 | 19.4 | 170 | 89 % of 205668 | 0 % | npc_r (22025)<-883; dec_tlu_i0_pc_r (22024)<-263 |
| 1085 | ifu.mem_ctl | 22991 | 22991 | 18.8 | 163 | 91 % of 206919 | 83 % | iccm_ecc_corr_index_in (19133)<-1085; iccm_rw_addr_f (19133)<-319 |
| 4 | I-cache icm | 15767 | 15767 | 15.1 | 192 | 92 % of 31534 | 100 % | dout (5906), clocked flop |
| 3 | I-cache icm | 14230 | 14230 | 13.9 | 196 | 92 % of 28460 | 100 % | dout (5794), clocked flop |
| 1029 | I-cache icm | 23202 | 23202 | 12.7 | 110 | 70 % of 278424 | 34 % | ifu_fetch_addr_int_f (19137)<-325; imb_ff (18745)<-325 |
| 1076 | ifu.mem_ctl | 19138 | 19138 | 11.8 | 123 | 100 % of 172242 | 0 % | iccm_rw_addr (19137)<-1038 |
| 1083 | ifu.mem_ctl | 21394 | 21394 | 8.8 | 82 | 100 % of 149758 | 46 % | ifu_fetch_addr_int_f (19137)<-325; en (12777)<-1061 |
| 1055 | I-cache icm | 20438 | 20438 | 6.1 | 59 | 71 % of 81752 | 81 % | ic_b_rden_ff (19662)<-5; bank_check_en (16358)<-1055 |
| 6 | I-cache icm | 10300 | 10298 | 5.4 | 106 | 100 % of 20596 | 100 % | dout (5078), clocked flop |
| 1084 | ifu.mem_ctl | 22763 | 22763 | 5.1 | 45 | 100 % of 45526 | 87 % | brdata_in (15685)<-1084; en (12777)<-1061 |
| 885 | ICCM glue | 2831 | 2831 | 5.1 | 364 | 50 % of 33972 | 71 % | dccm_bank_fdout (2776)<-585 |
| 585 | ICCM glue | 2831 | 2831 | 4.5 | 321 | 86 % of 22648 | 100 % | Q (930), clocked RAM macro |
| 1053 | I-cache icm | 7743 | 7743 | 3.3 | 86 | 72 % of 85173 | 99 % | en (7687)<-248; ic_tag_data_raw (465)<-1028 |
| 1054 | I-cache icm | 7743 | 7743 | 0.6 | 16 | 79 % of 92916 | 8 % | en (7687)<-248; ic_tag_data_raw (465)<-1028 |
| 1087 | ifu.mem_ctl | 19495 | 19495 | 0.3 | 3 | 2 % of 19495 | 0 % | din (19133)<-1085; ifu_ic_rw_int_addr_ff (2436)<-297 |
| 1052 | I-cache icm | 13352 | 13352 | 0.3 | 5 | 91 % of 40056 | 92 % | sel_bypass (10328)<-1028; write_bypass_en (3237)<-1051 |
| 1043, 1042, 1079 | ifu.mem_ctl, ICCM glue | 1 | 1 | 0.3, 0.0, 0.0 | | | | one run (reset time) |

Totals: 3 005 675 unit runs, **2 182 317 (72.6 %) with every input plane equal to the unit's previous run**.

What the table says (the answers to the brief's questions):

* **Slow only because of X that never moves.** Every one of the 27 is slow in 100 % of its runs (`fast=0`; cluster 6: 2 of 10 300 fast): the guard fires on a variable whose X-present bit is set for the whole
  run (the RAM macro outputs `Q <= 'x` / never-written `ram_core` words, and the nets derived from them). Those X inputs never appear among the changing inputs: **0 of the X sources change**. Of 1 663 820 input
  change events in these clusters, **29 521 (1.8 %) change only an unknown plane** and 1 634 299 change a value plane: a write that stores an equal value and a different plane is not the case that matters.
* **What makes the cluster run is a known input that really changes**: the fetch address and enable pipeline (`ifc_fetch_addr_bf`, `ic_rw_addr`, `iccm_rw_addr`, `sel_bypass`, `ic_b_sram_en`, ...), written by
  comb clusters of the fetch path (1032, 1034, 1037, 1038, 325, 319, 5, 248), not by the RAM. A cluster never ran without a changed input (`noin = 0` in all 27): the cluster-level marks are exact.
* **The outputs mostly change too**: in 65.6 % of the cluster runs an output changed; 20 of the 27 clusters (449 M of the 562 M instructions) change an output in at least half of their runs. What the writers'
  marks cannot see is the part of the cluster that does not depend on the changed input: 72.6 % of the unit runs recompute the same planes.
* **How the cost is spread**: `dcN_x` 305 M (the entry tests, the compares of the outputs, the fast bodies inlined into it), `_s` 252 M, `_f` 5 M. Exact skipping of unchanged units (a bound no mark can beat)
  would remove 133 M of the 252 M of `_s` (the share of each unit's runs with unchanged inputs times its instructions) and part of the `dcN_x`.

Raw files (scratch, deleted at hand-back): `xtab2.txt`, `cl27.json`, `tab27.py` (this table), `xu.err`, `xw.err`, `writers.txt`.

## 2. Step 2: writer-set unit marks

Rule (generic, static; `stat.rs` `UmPlan`, `um_guard`, plan after `fast_plans`; `CARC_UMARK=1` turns it on, `CARC_NO_UMARK=1` wins over it):

* **Which steps.** A step of a cluster that has a guarded slow sequence gets a bit of `s.um` when it is a dual unit that is a plain combinational unit (`UnitClass::Comb`, none of
  suspends/side effects/opaque calls/DPI/forces/forks/finishes, no NBA writes), reads no array and no lazy variable, writes only variables that no event-driven code writes and whose bits no other static
  unit may write (analysis intervals, exclusive), and reads nothing that an earlier step of the cluster writes unless that step has a bit too. Not in a cluster that has an array output, a loop array or a
  backward edge (`self_remark`). `CARC_UMARK_LOG=1` prints the verdict per step.
* **Writers.** `marks_parts` has a new kind `"um"`: the readers of a variable that have a bit get it set with the same flag, the same OR and the same group as the reader cluster's `dm` bit (cluster
  epilogues, clocked units, NBA commits and the kernel-side input marks all go through `marks_parts`/`marks_for`/`bf_marks`: the lists of kinds are the only edits). The writer's own cluster does not set the bits
  of its own steps.
* **Readers.** The slow sequence (`dcN_x`, or inline) loads its word of `s.um` once, runs a marked step only when its bit is up, clears it and raises the bits of the later steps of the cluster that read what
  this one writes (`UmPlan::cons`, static), and stores the word back. The fast branch does not touch the bits (a stale bit costs one rerun later, never a wrong value). `um` starts all ones (the first evaluation
  runs everything).
* **Why it is exact.** A clear bit means that no writer flagged a change (value plane or unknown plane: the flags are the existing ones) of an input since the unit last ran, and no earlier step of the cluster ran;
  the unit is a function of its inputs (a combinational unit, exclusive output bits), so its stored outputs are what it would store. The unit-level entry tests, the late snapshots and compares of the cluster outputs
  stay outside the guard and see no change from a skipped step. After a bail of the fast branch the slow sequence runs from its start with the same marks.
* **Reducer** `tests/sv/umark_cone.sv` (a RAM model whose `Q <= 'x` on write cycles and unwritten words give a persistent-X cone, a 9-step chain with inputs that move while `q` stays, X and Z walks, equal writes,
  unknown-plane-only changes): `unit_marks_skip_the_steps_of_a_ram_read_cone_whose_inputs_did_not_change` (native equals the interpreter default / `CARC_UMARK=1` / no depth limit / 32-step clusters;
  red with `CARC_NO_UMARK=1`: "the cone's slow sequence has no unit marks") and `without_the_writers_or_consumers_the_unit_mark_reducer_fails` (`CARC_UMARK_UNSAFE=nowriter` and `nocons` generate unsound
  code and the run differs from the interpreter: the reducer sees both defects).
* Instruments (generation time, measurement only): `CARC_UMARK_STATS=1` (steps run / skipped, `quad::um_count`), `CARC_UMARK_LOG=1`, `CARC_UMARK_ONLY=<clusters>`, `CARC_UMARK_MIN=<bytes>`,
  `CARC_UMARK_DEPTH=<n>`, `CARC_UMARK_WIDE=<0|1|2>`.

## 3. Why it does not pay by default

Oracle run (marks only in the census clusters): 53 % of the 4.68 M marked step runs of the slow sequences are skipped (`CARC_UMARK_STATS`). Symbols of the 27 clusters (`dcN_x`, their `_s`/`_f`) go from
562.5 M to 452.7 M instructions (-110 M), the cluster epilogues and writers add 44 M (`dwN`), net **-81 M (-1.8 %)**; the biggest savers are cluster 1035 (-22 M), 884 (-18 M), 1085 (-17.5 M), 1063 (-16.7 M),
1076 (-10.6 M), 3 (-9.6 M), 1083 (-8.2 M), 4 (-7.3 M). The saving is 24-33 instructions per skipped step: the skipped steps are the small ones; by the size of the four-state body (all 13 330 marked steps) the skip rates are 69 %
(under 300 bytes), 53 % (300-1 000), **14 % (1 000-3 000)**, 36 % (3 000-10 000), 43 % (10 000+): the big muxes read the address and the selects and really recompute. The clusters whose steps dominate the
cost (1028, 1041, 1034, 1036, 1044) save almost nothing (1.3 M or less of 57-26 M each): their outputs change in 94-100 % of the runs.

The price is the writers: every marked reader adds a bit to the `um` OR of the writer groups that fire on every fetch cycle. The same instrument with every eligible step marked (13 330 steps) costs +425 M
instructions (writers +225 M in the cluster epilogues, +300 M in clocked groups and others, -100 M in the slow sequences). The oracle set has 300 steps and 5 words; any larger set the generator can build from
static facts pays more than it saves:

| rule (no profile) | what it selects | instr vs base |
|---|---|---:|
| size of the four-state body (`CARC_UMARK_MIN`) | 13 330 / 12 819 / 410 / 30 steps | +9.4 / +9.1 / +1.2 / +0.15 % |
| cone from the 40 variables that array-reading clocked units write, within 10 comb steps | 131 clusters reached, 24 of the 27 inside; 116 get marks, 22 of the 27 among them, with 83 M of the 127 M gross saving the oracle measured (precision 0.19; the three outside are 3, 4, 6 whose X comes from reset-less flops) | +0.9 % |
| ... and a four-state body of 300 / 700 / 1 500+ bytes | | +0.5 / +0.5 / +0.3 % |
| cluster reads or writes a variable wider than 128 bits | 366 clusters, 11 of the 27 (57 M of the gross saving) | +1.5 % |
| ... and within 10 comb steps | 20 clusters, 9 of the 27 (40 M of the gross saving) | +0.06 % |

Features of the clusters that could separate the 27 from the rest (`UMFEAT`, 1 223 clusters with a guarded branch): sum and maximum of four-state body bytes, widest input, number of wide (128+) inputs, number
of guard tests and the cone depth do not: the 27 rank 15-1166, 13-796, 36-435, 0-1089 (8 of them in the first 14) and 8-949 by these (a wide input finds 9 of the 27 among 20 clusters: the last row above). What separates them is a run-time fact (slow in every run), the same finding as v8-xlive's static cone (recall 0.53, precision 0.04) and v8-xbody's profile split.

Cycles: the oracle set is -3.8 %, -3.8 % and -5.4 % in three interleaved sets against the instruction saving of -1.8 % (the slow sequences are poorly predicted code: the saved steps are mostly branches that were taken one way or the other); the depth and wide
selections are +1 % and +6.7 % in the sets measured, with the instruction counts above: inside the layout noise, no gain.

## 4. Alternatives (brief item 3)

* **(a) Split the RAM read cone.** Not built. The set that has to be separated is the same one the marks cannot choose (previous section); a static cone loses on precision (0.18 at depth 10, 0.04 for the whole
  cone), and v8-wake2 measured static clustering by read set (`CARC_RDSEP`) as a loss on seven of eight designs (EL2 +5.3 %, E902 +15 %). With a profile the split is v8-xbody's `CARC_XLIVE` (-5.5 % cycles, opt-in).
  The new fact of this lane is that the X is not what the clusters wait on: 20 of the 27 change an output in half their runs because the fetch address moves, so the part that would become a "small cluster
  that runs only on a change" is the minority of the work.
* **(b) An all-X tag for never-written words.** Not built. The X inputs of the 27 clusters never change (their planes are constant for the whole run), so a tag would save the plane arithmetic on constant
  operands only: `_s` is 252 M of the 562 M, and exact skipping of unchanged units is bounded at 133 M of it; the rest of the cost (`dcN_x`, 305 M) is entry tests, snapshots and compares of cluster outputs,
  which a tag does not remove. A static all-X shape would also need to know the word is never written, which is a run-time fact for the ICCM/I-cache program.

## 5. What is left, ranked

1. **Precise propagation inside a cluster.** The conservative rule (an earlier step that ran marks its readers) skips 53 % of the steps; the exact bound is 72.6 % of the unit runs. Comparing the outputs of a unit
   that ran (planes before and after) would stop the propagation where a mux of X data changes its select and nothing else; it costs a compare per unit run, which only the wide units (1 000+ bytes) can afford.
2. **A run-time mode instead of a static choice.** The marks pay only where a cluster is slow in every run, and cost the same in the rest. A per-cluster counter of slow runs that switches a cluster to a
   marked form would need the writers to set the bits only for switched clusters: a test per group costs as much as the OR it saves. A table of the writer groups that a switched cluster registers with would
   do it at the price of an indirect call per flagged group. Not tried.
3. **The `dcN_x` overhead itself** (305 M, 540 instructions per slow run of the five biggest clusters): per-unit entry tests of units that always take the same branch (v8-xpers item), the plane snapshots and
   compares of outputs that are X in every run. Separate from the marks.
4. **x0 at 32-step clusters** (v8-xlive section 2, 0.15 G cycles): needs the slow cluster run to cost what it does at 12 steps; the marks do that only when they are on for every cluster, which costs +9 % instructions.

## 6. Verification

Final tree: see `git log lane/v9-xram` (code commits acb9d3ff, c32bcd9c, 8f31e4c1).

* `tests/xspec.rs` with `CARC_XB_CHECK=1` (inside `cargo test --release --no-fail-fast -p carc-codegen-native`): xspec **124 passed, 0 failed, 2 ignored** (the two new reducers included); the whole crate 694 passed,
  0 failed, 4 ignored. Red with the rule's switch: `unit_marks_skip_the_steps_of_a_ram_read_cone_whose_inputs_did_not_change` with `CARC_NO_UMARK=1` ("the cone's slow sequence has no unit marks");
  `without_the_writers_or_consumers_the_unit_mark_reducer_fails` shows the reducer sees both unsound variants. `carcilator-rt` tests (the instrument counter of `quad.rs`): 122 passed, 0 failed, 1 ignored.
  Not run: `carc-schedule` tests (the crate is untouched).
* Scheduling-filter regress (401 tests), native and interpreter, with and without `CARC_REGRESS_LRM=1`, base d30448dc run once (`xtask regress`, `-j 4`): pass counts 258 / 290 (native LRM / compat)
  and 248 / 274 (interpreter LRM / compat) in both, **0 pass->fail, 0 fail->pass** in all four configs.
* Generated code against the base (gen-only, `Cargo.toml`/`Cargo.lock`/`Vsim__ver.d` excluded): EL2 LRM default, EL2 x0, EL2 `--two-state`, E902 default and BlackParrot 1x1 `--two-state` are **byte-identical**
  (marks are opt-in). So x0, `--two-state`, E902 cmark and BlackParrot 1x1 are unchanged by construction, and so is the generated-crate build cost (compiler instructions: same source); no separate cycle
  measurement was taken for them. With `CARC_UMARK=1` the other designs were not run (**NOT RUN**: E902 and BlackParrot with marks, the build cost of a marked crate).
* stdout: every EL2 run above (base, the eight marked variants, the instrumented builds at +iterations=20 and 100) has the base's md5 (finish line excluded).
* `cargo fmt --all --check` and clippy `-D warnings` (workspace excluding carc-passes carc-ast carc-emit carc-sched, all targets, release): clean.
* Builds: no harness build was run (EL2 4, E902 1, BlackParrot 1 were allowed); every number is a free rebuild of a generated crate of one generator output (gen-only: 24 EL2 outputs, 10 for the identity checks, 2 identity E902/BlackParrot
  pairs). No harness build was run: the default generated code is the base's, so the harness figures of v8-xlive (EL2 default 4.51443 G, x0 4.32995 G, E902 3.55392e11) stand.
* Tooling kept out of the repository (scratch under /mnt/ssd/carc-lanes/v9-xram, deleted at hand-back): `genb.sh`, `bgen.sh`, `runb.sh`, `cycn.sh` (interleaved cycles), `acct.py` / `xtab2.py` / `tab27.py` /
  `writers.py` (census join and the cluster table), `ident.sh`, `regress.sh` / `regchain.sh` / `regcmp.sh`, `fin.sh`, `gates.sh`.
