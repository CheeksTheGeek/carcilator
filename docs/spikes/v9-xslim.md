# v9-xslim: shrinking the executed four-state footprint of EL2 (LRM default)

Base c264652e (= lane/v9-xfoot). VeeR-EL2 `dhry +iterations=100`, TRST-fixed testbench `work2`, native-only, `--x-initial` unset. Free rebuilds of one generator output each (`CARC_GEN_ONLY=1`, `cargo build -p n_top`, harness flags).
Cycles `cycles:u`, **minimum of 15 interleaved runs on CPU 27** (host load 20-30, SMT siblings shared: +-1 % is noise), Verilator 5.053 two-state re-measured in each set. stdout md5 f07dfcb0 in every run.

## Result

**Target not met; nothing lands, the default is unchanged (1.146x-1.151x of Verilator, 1.8004-1.8064 G against 1.5694-1.5709 G).** No generator change is committed (the experiment switches were reverted), so every configuration's generated code is the base's;
EL2 default and BlackParrot two-state were regenerated with a binary carrying the switches (unset) and are identical to the base (`diff -rq`, only `Cargo.toml` paths differ). Findings that change the picture:

1. **The cycle gap is mostly instructions, not fills.** Default vs Verilator: instructions x1.063 (4.516 G / 4.248 G), IPC x1.078 (2.50 / 2.70). Both are front-end bound to the same degree (no-op-from-frontend slots 44 % of 6 x cycles in both) and both miss the op cache. Taken branches: ours 178 M, Verilator 337 M.
   So the cost of the four-state path is its instruction count (0.96 G over our two-state build), and v9-xfoot's fill-count regression (23 cycles per beyond-L2 fill) overstates the fills: its cold-section rule removed 8 M fills for 1-2 % cycles.
2. **Rarity is real but not statically visible** (`tools/bench/slim_cluster_rates.py`, `CARC_PROF_CL` + `CARC_HOT_LOG` over the 1 224 clusters): 706 clusters (58 %) run under 0.1 times per evaluation and hold 53 % of the cluster source bytes but 7.6 % of the cluster runs (578 clusters under 0.05: 43 % of bytes, 2.2 % of runs).
   The static activity estimate of `hot.rs` separates them badly (est < 0.72: precision 0.77 for rate < 0.05 but covers 17 % of the rare bytes; est < 0.70 picks 11 % of all cluster runs).

## Item 1: compact slow path for rarely-slow clusters (oracle, not a rule)

A compact slow form needs the set of rarely-slow clusters; with the profile as oracle (an upper bound for any static rule) the closest realisable form was measured: **slow-only** (the cluster runs its `dc<N>_x` sequence in every run, the fast branch and its unit-logic copy are deleted; `CARC_SLOWONLY=<cluster file>`, reverted):

| variant (min of 15, set `ab_so`; ver 1.5660) | min cycles | median | instr | `ic_cache_fill_sys` min |
|---|---:|---:|---:|---:|
| base | 1.7966 G | 1.8284 | 4.5158 G | 17.3 M |
| slow-only, 578 clusters (rate < 0.05) | 1.8014 | 1.8165 | 4.5396 | 18.5 M |
| slow-only, 706 clusters (rate < 0.1) | 1.8509 | 1.8775 | 4.6429 | 27.9 M |

Removing the fast copy does not shrink the L2 footprint (the slow sequence holds the unit logic a second time plus the entry tests, and `_s`/`_f` are bigger than the fused fast code); instructions and fills rise. `_s` bodies at `opt-level` 2 / 3 (`CARC_XCRATE_OPT`, existing switch): instructions 4.5129 / 4.5046 G (-0.1 % / -0.25 %), min cycles 1.8056 / 1.7914 G against 1.8064 (noise). A compact `_s` by shared helpers is bounded by what executes:
LBR (`lbr_granules.py`) of the default: `dc_x` 178 KB and `_s` 128 KB of 64-byte lines executed of 950 KB; `_s` bodies of the same type-and-width shape (identifier numbers and literals as parameters) are 36 % of the executed `_s` bytes (32 KB, 3.4 % of the footprint); `dc_x` 10 %.

## Item 2: inline budget of `dw`

| variant (set `ab_n`; ver 1.5694) | min cycles | median | instr | sys min |
|---|---:|---:|---:|---:|
| base | 1.8064 | 1.8289 | 4.5158 | 20.2 M |
| oracle: not inlining the 706 rare clusters | 1.7930 (-0.7 %) | 1.8406 | 4.4921 (-0.5 %) | 16.3 |
| oracle: not inlining the 971 clusters under 0.3 | 1.8298 | 1.8619 | 4.5409 | 20.9 |
| static: not inlining the 174 clusters with `hot::estimate` < 0.72 | 1.8039 | 1.8256 | 4.5379 | 17.9 |
| static: `CARC_DC_INLINE_MAX=12000` (existing) | 1.7980 | 1.8216 | 4.5094 | 18.8 |
| static: `CARC_DC_INLINE_MAX=6000` | 1.8067 | 1.8391 | 4.5248 | 20.9 |

Even the oracle is -0.7 % at the minimum and +0.7 % at the median: not a result. No static proxy does better.

## Item 3: shared code across identical instances: not prototyped, bounded

Shapes of the generated functions (digits normalised; `tools` kept in scratch): `_f` 17 148 functions in 1 931 shapes, `_s` in 1 607, `dc` 685 of 1 224, but with widths and types kept the executed `_s` saves 36 % (above) and v9-xfoot's labelled blocks 56 of 163 KB. Sharing makes every
literal and field a runtime parameter (no constant folding, an address per access). At the measured sensitivity of cycles to footprint (finding 1) a 5-9 % footprint cut is worth well under 1 % before its own overhead. No prototype was built.

## BlackParrot 1x1 two-state (recipe `+init_mem=prog.mem`, from v9-bphang), 800 iterations, min of 9, CPU 27

ours 10.69 G cycles / 28.43 G instr, Verilator 9.12 G / 26.55 G: 1.172x (base; generated code identical).

## What would be needed

The instructions are the lever (0.96 G over two-state): value-plane normalisation in `qp.rs` (v9-xdcx: 2-3 %, needs a plane-invariant checker first) and fewer unit entries in the always-slow RAM cones; neither is a footprint item.

## Verification

* Code: none committed. NOT RUN: `tests/xspec.rs` (CARC_XB_CHECK=1), the scheduling-filter regress (native/interp, with/without CARC_REGRESS_LRM=1), clippy, fmt, cargo tests (no code to gate); E902 cmark, x0 and `--two-state` EL2 measurements (generated code identical by construction); generated-crate compiler-instruction cost (unchanged source).
* Builds: 1 carcilator build, 0 harness builds; free crate builds: base, xcl (profile), nhd (line tables), so05, so10, ni10, ni30, ne72, im12, im6, xo2, xo3, BlackParrot base.
