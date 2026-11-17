# v9-fastfoot: the executed footprint of the four-state FAST path (BlackParrot 1x1) -- negative, nothing lands

Base 71abf020 (= main with v9-xfgate2). BlackParrot 1x1 `cmark +init_mem=prog.mem +iterations=1` (LRM default, harness flags, `--comb-nba-blocking`), measured
on CPU 11 (27 idle), `perf stat` instructions:u / cycles:u / branch-misses:u, **interleaved, 5 runs, min and median**. Footprint = `perf record -j any,u -e ex_ret_brn_tkn:u
-c 10007` under `setarch -R` and `CARC_NO_HUGE_TEXT=1`, `tools/bench/lbr_lines.py --kinds` / `lbr_granules.py` + `lbr_classes.py` on a `CARGO_PROFILE_RELEASE_DEBUG=line-tables-only` build
(the `main.rs` for the line numbers is the harness's own `nat/.Vsim_rsn/c/n_top/src/main.rs`, **not** a separate gen-only output: the two differ by a line and every attribution
is then off by one).

## 1. Fast path vs the two-state text, executed bytes (16-byte granules, BP 1x1, 1 iteration)

| class | LRM exec KB | `--two-state` exec KB | of which unit logic, LRM / two-state |
|---|---:|---:|---|
| comb fast: `dw` (clusters inlined) + `dc` + `u0_f` | 601 + 129 + 48 = **778** | `dc` 508 + `dw` 35 + `u` wrap 45 = **588** | 493 / 509 |
| clocked: `crun` (+ `cra`) | **204** | **142** | 122 / 123 |
| commits `ccm` | 31 | 26 | 24 / 16 |
| fast path total | **1 013** | **756** | 639 / 648 |
| slow path (`dc_x` 315, `u_s` 116, `_x`/`_s`/`shs`/`xflip` ~45) | ~480 | 0 | (v9-bpfoot) |
| everything | 1 606 (LBR lines: 1 898 KB) | 795 (LBR lines: 882 KB) | |

* **The unit logic of the fast path is the two-state logic** (639 vs 648 KB): fast bodies carry no four-state work. The fast excess is +257 KB over two-state (comb +190, crun +62, ccm +5),
  of which in `dw`: change marks (`s.dm[..] |= ch & mask`) 70 KB, X-present guards (`quad::xl` = `cmp [cx],0; jne`) 22.5 KB + 7.5 KB of guard headers, `track` snapshot/compare 33 KB (two-state
  41 KB: equal), flag accumulation 28.5 KB, unattributed 22 KB. Two-state has the marks and flags too (they are inside its "unit logic" there, the lines are short), so the real delta is
  **cluster granularity** (`XCLUSTER_STEPS=12` doubles the number of clusters, each with its own dirty test, snapshot, compare, marks: v9-xpart2 measured 32-step clusters at +39 % cycles on BP) and the
  guards (~30 KB). Neither is a static cut.
* No single construct is above 70 KB, and none is removable by a static rule without losing something the slow path needs (the guard) or the locality of X (cluster size).
* Instruction share (BP, `perf record -e instructions:u`): `dw` 43.8 %, `crun` 9.6 %, `dc_x` 9.0 %, `dc` 7.5 %, `u_s` 5.1 %, `shs` 3.8 %, `u_f` 3.5 %, `cra` 1.6 %, `ccm` 1.1 %,
  `xflip` 1.6 %: the fast path alone is about 67 % = 56 G of the 84 G, i.e. about the whole two-state run (60 G): four-state fast is already at two-state cost, the gap is the slow path and
  the front end (fast path 1 013 KB executed against a 1 MB L2).

## 2. Experiments (all negative, nothing committed)

Base = `b/bpbase`, BP cmark 2 iterations: **84.122 G instructions, 41.99 G cycles (min of 5; median 42.03), 0.201 G branch misses**.

| # | change | instr G | cycles min / median | verdict |
|---|---|---:|---|---|
| 1 | `crun` prologue: the 2-field-addresses-per-queue hoisting (LICM puts ~90 `lea` + `mov [rsp+..]` pairs in the prologue of each `crun` call: 20 % of the samples of a small `crun`, ~1.8 % of all instructions) removed by an iteration-dependent state pointer (`carcilator_rt::native::quad::fresh(&mut *s)` at the top of the `crun` loop: an empty `asm!` without `pure`, zero instructions). Prologue leas 55-70 -> 6 in `crun0/1/2/10/11` | 83.834 (-0.34 %) | 42.48 / 42.70 (**+1.2 % / +1.6 %**) | not landed: fewer instructions, more cycles |
| 2 | pending-write queues pushed through `pq_at(s, \|s\| &mut s.qN).push(x)` (cold grow path takes `(state, const offset)`, nothing for LICM to hoist) | 84.082 (-0.05 %) | 42.19 / 42.36 (+1.2 % / +1.4 %) | not landed (it only removes the queue part of the prologue: `crun0` 67 -> 3 leas, `crun8/9` unchanged) |
| 3 | `CARC_CRUN_OUTLINE_BYTES=0` (every clocked arm its own function: contiguous hot arms) | 84.406 (+0.3 %) | 43.31 / 43.78 (**+3.4 %**) | worse |
| 4 | `CARC_DC_INLINE_MAX=12000` (fewer inlined clusters in `dw`) | 83.739 (-0.5 %) | 42.35 / 42.58 (+1.0 %) | worse (xslim saw the same on EL2) |

Experiments 1 and 2 shift the text by a few hundred bytes of `crun` and move the front end by 1 %: with 1.9 MB executed against a 1 MB L2 the cycles follow the layout, not the instruction count (the lottery that v9-e902
and v9-dlayout reported). A rule that cuts fast-path *instructions* by under 1 % cannot be seen at this footprint.

## 3. What would change the picture (not done here)

* The 480 KB slow path is more than the 257 KB fast excess; v9-bpfoot owns it. Both are needed: the fast path alone is 1 013 KB, level with the L2, so a slow path of zero would still leave the front end at
  the edge. The fast excess is cluster count (12-step clusters) + guards; a profile-free rule that makes clusters bigger only where X never reaches them is v9-xpart's/v9-xclus's, and was negative on BP so far.
* Tools kept in scratch (`/mnt/ssd/carc-lanes/v9-fastfoot`, deleted at hand-back): `fnbytes.py` (source bytes per generated function class), `tokcls.py` (token counts per class), `dwfr.py`/`hdrox.py`/`rtq.py`
  (attribution of the LBR pickle by inline frame), `ilg.sh` + `agg.py` (interleaved min/median).

## 4. Verification

No code is committed (the four experiments were reverted), so there is nothing to gate: no clippy/fmt/test run was needed. Builds: 1 carcilator build + 2 incremental, 8 BP harness builds
(base, line-tables, two-state line-tables, pq, fresh, outline, inline-max, plus one Servant). Servant qerv dhry 1500 at this base: 139.041 G instructions / 42.33 G cycles / 0.055 G misses; its `crun0` is 14.7 %,
`cra*` 6 %, `dw0` 30 %, `static_eval` 5.6 % of the instructions (perf, 300 iterations).
