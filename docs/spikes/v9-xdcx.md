# v9-xdcx: the four-state cluster overhead of EL2 at the LRM default

Base 9f9070f6 (= lane/v9-xram, integ/v77 plus the opt-in unit marks). VeeR-EL2 `dhry +iterations=100`, TRST-fixed testbench `work2` of v8-xlive (read only), native-only, `--x-initial` unset (the LRM
default). Numbers are free rebuilds of the generated crate of one generator output (`CARC_GEN_ONLY=1`, then `cargo build -p n_top` with the harness flags `-C relro-level=partial -C llvm-args=-enable-ext-tsp-block-placement=true`).
Variants measured by perf are built with `CARC_NO_HUGE_TEXT=1` (the remap hides the text from perf); the default-build ratio below is without it. `instructions:u` is one deterministic run; cycles are `cycles:u`,
minimum of 15 interleaved runs on CPU 25, noisy (host load 9-22, SMT siblings of other lanes): single-run cycles in the experiment tables are **not** a result, only instructions are.

## Result

**Nothing lands and the default is unchanged: EL2 at the LRM default is 1.150x of Verilator two-state cycles (1.8029 G against 1.5673 G, min of 15 interleaved; 4.5158 G instructions), the target (< 1.0x) is not
met.** The generated code of every configuration is byte-identical to 9f9070f6 (no generator change is committed), so x0, `--two-state`, E902, BlackParrot and the generated-crate build cost are the base's by construction.
What this lane adds: the whole-design accounting of the four-state overhead (section 1: no single item above 3 % of the run; the `dcN_x` machinery that the brief names is 10 % of the instructions, of which a third is the
units' own fast bodies), a cycle/branch/L1i attribution by class, four more static rules measured and dropped (section 3), and a bound (section 4): **even a zero-cost slow path leaves 1.03x at 12-step clusters
(v8-xlive), and the 32-step clusters that x0 uses to get to 0.93x cost +1.14 G instructions in the default and are not rescued by unit marks (5.79 G with marks on every step).** One tool is added
(`tools/bench/perf_symb.py`, `perf_kinds.py`): attribution of perf samples by inline frame and generated-source column, usable with AMD IBS (no skid).

## 1. Step 1: where the four-state instructions are, whole design

Method. `perf record -a -C 25 -e ibs_op/cnt_ctl=1/ -c 40000` (IBS op sampling: every 40 000th dispatched op, attributed to the exact IP; needs `-a`) of the `CARGO_PROFILE_RELEASE_DEBUG=line-tables-only` build
(same code), +iterations=1000 (97 k samples), symbolized with `llvm-symbolizer --inlines` (`perf_symb.py`); each sample is classified by the symbol of its outermost frame, the inlined functions below it (`ne_all`,
`xne`, `xld`, `u0_N` wrapper, `u0_N_f` fast body) and, for code that is not an inlined callee, the generated source text at the frame's column (`perf_kinds.py`). **`perf record -e instructions:u` is not usable for
the finer split**: its samples skid to the instruction after a stall (it put 56 % of `dcN_x` on the output compares; IBS puts 5 %). Ops are not instructions (`_s` is 502 M ops against 328 M instructions: the plane
arithmetic has multi-op instructions), so the class totals below are given both ways, and only shares are used for splits. Totals scaled to the run: 4.515 G instructions, 1.869 G cycles (this build, one run).

### 1.1 By symbol class

| class | what | instr:u sampling (M) | IBS ops (M) | IBS cycles (M, share) | branch misses (share of 4.5 M) | L1i fills (share of 363 M) |
|---|---|---:|---:|---:|---:|---:|
| `dw<k>` (dirty walk with the cluster functions inlined into it) | fast branch of every cluster, guards, snapshots, epilogue marks, walk | 2 066 | 1 912 | 799 (42.8 %) | 43.1 % | 48.9 % |
| `dc<N>` not inlined | same, large clusters | 717 | 657 | 204 (10.9 %) | 10.4 % | 13.7 % |
| `dc<N>_x` | guarded slow sequences | 427 | 451 | 219 (11.7 %) | 14.4 % | 10.8 % |
| `u0_N_s` | four-state bodies | 328 | 502 | 232 (12.4 %) | 12.2 % | 8.4 % |
| `u0_N_f` not inlined | large fast bodies (also in the two-state build) | 211 | 301 | 92 (4.9 %) | 0.9 % | 3.6 % |
| clocked group runners (`crun`/`ccm`) | | 311 | 300 | 142 (7.6 %) | 10.2 % | 7.9 % |
| `static_eval`, `xflip`, `_x`, libc, other | | 455 | 392 | 181 | 8.8 % | 6.7 % |

Whole-design four-state excess over the two-state build is 0.96 G instructions (4.515 against 3.560 G); `dc_x` + `_s` + `xflip` + the guards of `dw`/`dc` account for about 1.1 G of ops, i.e. the table is consistent.
Branch misses of the slow path (`dc_x`, `_s`, `_x`, `xflip`): 32 % of 4.5 M (about 26 M cycles at 18 cycles each: 1.4 % of the run). L1i fills (`ic_cache_fill_l2:u` 363 M, one line per 12.4 instructions) follow the
instruction mix class by class: no class is cold-miss heavy relative to its instructions.

### 1.2 Inside `dc<N>_x` (all 1 223 slow sequences; 451 M ops / 219 M cycles)

| kind | ops (M) | share | cycles (M) | note |
|---|---:|---:|---:|---|
| units' fast bodies inlined (`u0_N_f`) | 144.5 | 32.0 % | 59.8 | the work itself, not overhead |
| unit entry tests (wrapper `u0_N`: bitmap-bit test, branch to `_s` or `_f`) | 118.6 | 26.3 % | 66.2 | about 6.6 ops per unit entry, 18 M unit entries |
| frame: prologue/epilogue, spills around the `_s` calls, zero-init of the `ox` locals | 73.1 | 16.2 % | 41.2 | no source line |
| unknown-plane compare of the outputs (`xne`) | 32.1 | 7.1 % | 11.3 | |
| output value compare (`ne_all`, 40-byte values: 3 vector compares) | 21.7 | 4.8 % | 9.3 | |
| unknown-plane snapshot (`xld`) | 21.1 | 4.7 % | 13.3 | |
| flags: `f<g> |=` and the packed return | 20.7 | 4.6 % | 6.4 | |
| bitmap tests `xo`/`cx` | 10.9 | 2.4 % | 5.2 | |
| output value snapshot (`let oN = ..`) | 8.5 | 1.9 % | 6.3 | |

So the machinery the brief names is **306 M ops (6.8 % of the run, 160 M cycles = 8.5 %)**, without the units' own fast bodies; the entry tests (2.6 % of the instructions, 3.5 % of the cycles), the frame (2.2 %
of the cycles) and the output compares and snapshots (1.8 % of the instructions) are all below 4 %; the largest of them was already one masked load (`testb $imm, mem; jne`) per unit. Removing the
non-epilogue unknown-plane snapshot and compare of the cluster outputs altogether (`CARC_XFLOOR_PROBE=noxo`, unsound, measurement) saves 14.5 M instructions (4.5154 -> 4.5009 G, 0.32 %).

### 1.3 Inside `dw`/`dc` (cluster functions, 2 568 M ops)

| construct | ops (M) | share of the run |
|---|---:|---:|
| fused fast-branch steps, locals, glue (the units' two-state work) | 1 619 | 35.9 % |
| epilogue marks (`s.dm[w] \|= f<<b`, the any-changed test, `cm` marks) | 412 | 9.1 % |
| dirty walk's own bit tests and loop | 204 | 4.5 % |
| cluster guard (X-bitmap / counter tests) | 125 | 2.8 % |
| output block snapshot (`track::snap`) + diff + `ne_all` | 153 | 3.4 % |
| unit fast bodies called from the branch, other | 54 | 1.2 % |

The per-cluster machinery (marks, walk, guard, snapshots, diffs: 894 M ops, 20 %) is shared with x0 and the two-state build; it is what a 12-step cluster pays 2.7x as often as a 32-step one (x0: instructions
fall 7 % from 32 to 12 steps, cycles rise 9 %: v8-xpers).

### 1.4 Inside `_s` (456 distinct four-state bodies, 454 M ops)

The top six units are 176 M (39 %): `u0_18449_s` 47.9 (the 4 x 71-bit `wb_dout_way_pre` mux into a 284-bit variable), `u0_18443_s` 45.1, `u0_18419_s` 24.9, `u0_18454_s` 24.4, `u0_18195_s` 17.1,
`u0_18165_s` 16.4; the top 50 are 339 M. Their own prologue/epilogue is 18.6 M (4 %): the time is in the plane arithmetic (`and` 92 M ops inclusive, `from_limbs` 56, `or` 56, `andn` 55, `qsel_pl` 46,
`xbp` 43, `set_slice` 34, `qput_pl` 29, `not` 27, `to_planes` 22; inclusive counts overlap). `and` is 14 bit-operations per limb (`qp.rs`: `one`/`zero` masks of each operand, the value plane of an unknown
bit is not normalised); about 28 ops per 71-bit piece of the way mux.

### 1.5 The 27 RAM read-cone clusters (v9-xram) by cycles

Cycle shares are flat: the 40 most expensive clusters (`dc` + `dc_x` frames) are 285 M of the 1 869 M cycles (15 %), the biggest, 1035, is 18.5 M (1 %); the 27 clusters with their `_s` bodies are about
14 % of the cycles. A removal has to be a property of the machinery of every cluster.

## 2. Step 2: what was tried (all instructions are deterministic, stdout equals the base's in every run)

| experiment (builds with `CARC_NO_HUGE_TEXT=1`, free rebuilds) | instr:u | vs base 4.5154 G | single-run cycles (noisy) | branch misses |
|---|---:|---:|---:|---:|
| base | 4.5154 G | | 1.87 G | 4.53 M |
| `CARC_XFLOOR_PROBE=noxo` (unsound: no unknown-plane compare of non-epilogue outputs) | 4.5009 G | -0.3 % | | |
| `CARC_CLUSTER=32` | 5.6512 G | +25.2 % | 2.25 G | 3.72 M |
| 32 + `CARC_UMARK=1` (marks within 10 steps of the RAM seeds) | 5.6720 G | +25.6 % | 2.15 G | 4.12 M |
| 32 + marks, four-state body 300+ / 1 000+ bytes | 5.6403 / 5.6620 G | +24.9 / +25.4 % | 2.25 / 2.27 G | |
| 32 + marks on every eligible dual step (`CARC_UMARK_DEPTH=1000000`) | 5.7886 G | +28.2 % | 2.36 G | 4.57 M |
| static X-live set = units whose four-state body has a 3+ limb (>128 bit) plane, 70 units (`CARC_XLIVE`, 4 / 16) | 4.6196 G | +2.3 % | 2.26 G | 5.96 M |
| static X-live set = units with a four-state body of 2 500+ bytes, 85 units (4 / 16) | 4.6246 G | +2.4 % | 2.56 G | 6.99 M |
| static cone (10 steps from the outputs of array-reading clocked units, 1 179 of 14 688 steps) in clusters of 12, the rest 32 | 5.2424 G | +16.1 % | 2.50 G | 4.81 M |
| the same cone (4 steps), rest 32 | 5.3802 G | +19.2 % | 2.10 G | 3.46 M |
| the same cone (10 steps), rest 16 | 4.8425 G | +7.2 % | 2.00 G | 5.21 M |

* **Class change at 32-step clusters** (instr:u sampling, base -> `CARC_CLUSTER=32`): `dw`+`dc` +395 M, `dc_x` +412 M, `_s` +143 M, other +149 M, libc +26 M. The slow sequences of the bigger clusters cost
  +0.55 G and the marks do not recover it: the clusters outside the RAM cone are not slow in 97.5 % of their runs, but the 2.5 % cost 2.7x as much per slow run, and the guard still fires on X that never moves in the rest.
* **Static live sets and cones.** The existing profile mechanism (`CARC_XLIVE`) fed with a static selection (wide bodies, big bodies) and a static cone through a prototype of the same split with a size cap of
  12 for the cone and 16 or 32 for the rest (prototype of `fuse::xlive_starts` driven by a BFS from the 40 seed variables; reverted, not committed) are all worse than the uniform 12: the live set is not statically visible
  (v8-xlive recall 0.53, precision 0.04; v9-xram), and every cap above 12 for the rest of the design pays more in the persistent slow runs outside the cone (1.0 M of the 3.6 M slow unit runs) than it saves in cluster overhead.

## 3. Rules considered and not built (with the measured reason)

| candidate | verdict |
|---|---|
| (a) hoist or drop the unit entry tests of `dcN_x` (118.6 M ops, 2.6 %) | a test is already `testb $imm, mem; jne` (2 ops); the 6.6 ops per entry include the call setup and the reloads after the `_s` call. A static single outcome exists only for clusters with one guard bit; the 1035 cluster alone has 13 always-X guard variables. At most 1 % of the run. Not built. |
| (b) drop output snapshots/compares whose consumers do not need "changed" | the unknown-plane part (`xne`, `xld`, bitmap tests) is 64 M ops (1.4 %) in total, 14.5 M of it removable at all (`noxo` ablation); dropping the compare makes every reader run on every cluster run (35 % of the cluster runs of the 27 change no output; the readers are 500-800 instruction clusters of the same kind). Net loss. Not built. |
| (c) fused dual evaluation / resume instead of restart after a bail | the 27 clusters never take the fast branch (fast = 0 in 100 % of runs), so a bail shape changes nothing for them; the 553 clusters without an always-X guard variable spend 113 M ops in `dc_x` + `_s` in all (2.5 %). Not built. |
| (d) precise in-cluster propagation (v9-xram item 1) | bound: 133 M of 252 M `_s` (v9-xram), i.e. at best 2.9 % instructions with a compare per unit run that only 1 000+ byte units can afford; the marks that approximate it measured +0.06 % to +9.4 % without a profile (v9-xram section 3), and at 32 steps they cost +25 % to +28 % (above). Not built. |
| normalising the value plane of unknown bits (v = 0 where u = 1) so that `and`/`or`/`xor` of `qp.rs` shrink from about 14 to about 6 bit-operations per limb | the largest remaining generic item inside `_s` (est. -100 to -150 M instructions, 2-3 %), but every producer of a plane (store from a two-state body, `Q <= 'x'`, `sel`, `set_slice`, the `from_planes` of 284-bit variables, the VPI/dynamic path) has to keep the invariant, and a violation is silent. Not attempted: needs its own lane with a plane-invariant checker (`CARC_XB_CHECK`-style) first. |

## 4. The bound

The default at 12-step clusters against x0 at 12-step clusters (same cluster overhead, no persistent X): 4.515 against 4.03 G instructions, cycles about 1.87 against 1.62 G (v8-xpers/v8-xlive layouts, without the remap). x0 at 12 steps is itself 1.03x of
Verilator two-state, before the -3.3 % of the huge-page text (1.00x). So **the whole persistent-X cost removed (dc_x, `_s`, the guards: 0.48 G instructions) lands on about 1.0x and not below; below 1.0x needs
the 32-step clusters as well** (x0 0.93x), and at 32 steps the default costs +1.14 G instructions (table above) that no static rule found here, in v8-xlive, v8-xbody or v9-xram recovers. The two measured wins
that are profile-free (huge-page text, cluster functions inlined into the dirty walk) are already in the base; the profile-driven ones (rustc PGO 1.0x, `CARC_XLIVE` -5.5 %) are opt-in by the user's decision.

## 5. What is left, ranked

1. **Value-plane normalisation in `qp.rs`** (section 3, last row): 2-3 % of the instructions inside `_s`, the one generic item with a measured target. Needs the invariant checker first.
2. **A cheaper 32-step slow sequence** (sub-guards per group of 8 steps in `dcN_x`: a clean group runs its fast bodies fused, without the per-unit tests): bounded by the entry tests (about +150 M of the +412 M
   `dc_x` at 32 steps), so it cannot reach 12-step cost alone.
3. **Per-cluster machinery** (marks 412 M, walk 204 M, guard 125 M, snapshots/diffs 153 M ops = 20 % of the run): shared with x0 (x0 loses 9 % cycles from 32 to 12 steps); every static variant tried
   (branch-free marks, hints, table dispatch, tail duplication) was neutral; v8-xlayout section 4.
4. **Code bytes executed**: 363 M L1i fills (one line per 12.4 instructions, 5 bytes per instruction); a diet of the epilogue and the guard encodings is the only profile-free route to the front end.
5. `dcN_x` frame (73 M ops, 41 M cycles): the zero-initialised `ox` locals (24 stores in the 1035 cluster) and the spills around the `_s` calls; below 1 % in all.

## 6. Verification

* No generator, runtime or test change is committed (only this document, `docs/fourstate.md` and the two tools under `tools/bench/`): the generated code of EL2 default, EL2 x0, EL2 `--two-state`, E902 and BlackParrot 1x1
  is the base's by construction (the prototype of section 2 was a generation-time switch on a working copy, reverted with `git checkout` before this commit). Hence the reducers of the brief do not apply; the gates below were
  **NOT RUN** because there is no code to gate: `CARC_XB_CHECK=1` xspec, the scheduling-filter regress (native and interpreter, with and without `CARC_REGRESS_LRM=1`), clippy `-D warnings`, cargo tests of touched crates (none touched),
  the E902 / BlackParrot / x0 / two-state re-measurements and the generated-crate build cost (the same source: 968 G compiler instructions for EL2, v8-xlive).
* Builds: 1 carcilator binary build, 0 harness builds; every number is a free rebuild of a generated crate (gen-only: 1 base, 1 default-with-remap, 1 ablation, 4 at 32 steps, 2 static live sets, 3 static cones).
* Cycle ratio: base default (remap on) 1.8029 G, Verilator two-state 1.5673 G, min of 15 interleaved runs on CPU 25 (medians 1.857 / 1.593 G): 1.150x; instructions 4.5158 G / 4.2475 G.
* Tooling kept out of the repository (scratch under /mnt/ssd/carc-lanes/v9-xdcx, trees deleted at hand-back): `genb.sh`/`bgen.sh`/`bgend.sh` (gen + free build, line-tables build), `cycn.sh` (interleaved cycles),
  `cls.py` (class table), `kinds2.py`/`kinds3.py`/`kinds4.py` (variants of the attribution), `chainA..D.sh`.
