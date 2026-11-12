# v8-xlayout: what rustc PGO changes on EL2 at the LRM default, and how much of it a profile-free generator can reproduce

Base a2468aff (= lane/v8-xbody tip). VeeR-EL2 `dhry +iterations=100` with the TRST testbench fix (RTLMeter source copied, `jtag_trst_n` low for 20 time
units), native-only. Numbers are free rebuilds of the generated crate of one generator output (`CARC_GEN_ONLY=1`, then `cargo build -p n_top` with the
harness flags `-C relro-level=partial -C llvm-args=-enable-ext-tsp-block-placement=true`); they equal the harness builds to 6 digits (checked on the
`xl6` commit, section 5). stdout of every run: md5 f07dfcb0 (EL2, finish line excluded), b0ac9859 (E902 cmark), as in the base.
Counts are `perf stat` on CPU 25 (Zen 4; events named below). **Cycles are noisy**: the SMT siblings of CPUs 24-31 (8-15) ran the integration gates at
40-100 % load most of the lane (the BTB and the L1i are shared with the sibling, so the front-end counts move too), so every cycle number is the
**minimum of >= 15 interleaved runs** of the binaries compared (`cmp.sh`, same session, Verilator re-measured in each set), and a difference below
about 1.5 % is not a result.

The linker is **lld** (rustc 1.97 uses `rust-lld` by default on x86_64 Linux): `--symbol-ordering-file` works. GNU ld 2.44 (system) would need
`--section-ordering-file`.

## 1. Result

The target (EL2 at the LRM default below 1.0x of Verilator two-state with the default single build) is **not met**: 1.241x -> 1.198x. One rule landed
(cluster functions inlined into the dirty walk, section 3); everything else tried statically is neutral or worse (section 2). The attribution (section 4)
shows why: 80 % of what PGO does is the layout of data-dependent branches inside functions, which needs per-branch biases that only a profile has.

| EL2 dhry +iterations=100, min of 15 interleaved runs | instr:u | cycles:u | cycles / Verilator two-state |
|---|---:|---:|---:|
| Verilator two-state (same session) | 4.248 G | 1.564 G | 1.000 |
| ours `--two-state` (generated code **byte-identical** to the base: EL2 and BlackParrot 1x1) | 3.560 G | 1.080 G | 0.691 |
| x0 (`--x-initial 0`; generated code **byte-identical** to the base) | 4.329 G | 1.463 G | 0.935 |
| **LRM default, base a2468aff** | 4.660 G | 1.941 G | 1.241 |
| **LRM default, now** | **4.514 G** (-3.1 %) | **1.874 G** (-3.5 %) | **1.198** |
| LRM default, now + rustc PGO of the same run (opt-in measuring stick) | 4.413 G | 1.588 G | 1.015 (0.998 in another set) |
| LRM default, base + rustc PGO (opt-in, attribution set) | 4.573 G | 1.61 G | 1.02 |
| XuanTie-E902 cmark +iterations=20, LRM default, base -> now (3 interleaved pairs, min) | 3.6702e11 -> 3.5547e11 (-3.1 %) | 148.5 G -> 144.2 G (-2.9 %, noisy) | |
| BlackParrot 1x1 `--two-state` | generated code byte-identical to the base | | |

Front-end counts of the same set (EL2 default, base -> now -> now with PGO): taken branches 202 M -> 176 M -> 82 M, decoder redirects (`bp_de_redirect`)
6.3 M -> 3.5 M -> 0.8 M, mispredicts 5.4 M -> 4.9 M -> 2.8 M, `no_ops_from_frontend`/6 928 M -> 859 M -> 657 M, L2 code misses 31 M -> 22 M -> 11 M.

## 2. What PGO changes (the attribution, written before any change)

Same generated source, four binaries. "PGO, base order" = the same profile but the linker given the base binary's symbol order
(`--symbol-ordering-file` of the base `nm -n`): **in-function layout and code generation only**; "base, PGO order" = the base code with the PGO binary's
function order: **function order only**.

| build | cycles:u | instr | branch misses | `bp_de_redirect` | iTLB L2 misses | `no_ops_from_frontend` / 6 | taken branches | L2 code misses |
|---|---:|---:|---:|---:|---:|---:|---:|---:|
| base (default single build) | 1.98 G | 4.660 G | 5.4 M | 5.6 M | 3.4 M | 942 M | 202 M | 38.7 M |
| base, PGO function order only | 1.90 G | 4.660 G | 5.2 M | 5.3 M | 1.6 M | 806 M | 202 M | 26.6 M |
| PGO, base order (in-function only) | 1.68 G | 4.573 G | 3.1 M | 1.8 M | 1.4 M | 660 M | 110 M | 13.2 M |
| PGO (full) | 1.61 G | 4.573 G | 2.8 M | 1.5 M | 1.4 M | 579 M | 110 M | 7.5 M |
| Verilator two-state | 1.57-1.64 G | 4.25 G | 2.0 M | 1.3 M | 0.0 M | 536 M | 337 M | |

* **About 20 % of the PGO gain is function order, about 80 % is inside functions.** The order alone (an oracle: the PGO binary's order) buys 4.5 % and
  halves the iTLB misses; it does nothing for mispredicts or decoder redirects.
* The instructions per class do not change (`perf record -e instructions:u`: dc 60.6 -> 61.8 %, dc_x 9.4 -> 8.6 %, `_s` 7.5 -> 7.1 %): the gain is **cycles
  per instruction** (dc 1 101 -> 1 025 -> 997 M cycles base -> PGO base order -> PGO, dc_x 202 -> 144 -> 136, `_s` 199 -> 120 -> 105, `crun` 154 -> 123
  -> 116), spread over hundreds of functions (the largest single function moves 13 M of 305 M cycles). A straight-line `_s` body with the same
  instructions takes 13.8 M cycles in the base and 9.6 M under PGO: the code did not change, the front-end state it runs in did.
* **Why the front end costs so much here**: the executed footprint is 1.08 MB of 64-byte lines (LBR-reconstructed; 0.97 MB under PGO), 30 times the L1i, so
  the model streams its code from the L2 (372 M L1i fills for 4.66 G instructions: one line per 12.5 instructions) and every branch-prediction event
  (5.4 M mispredicts + 5.6 M decoder redirects) restarts the fetch at a line the L1i does not hold. 27 M cluster runs of about 100 instructions each, 7.5
  taken branches per run (202 M in all).
* **Where the taken branches are** (LBR stacks, `llvm-symbolizer` line:column of a line-tables build; intra-function ones unless noted): the dirty-walk call
  and return of every cluster run 54 M; the cluster epilogue guard `if rm != 0 || xf { marks }` 17 M; the walk's own `if s.dm[w] & bit != 0` tests 21 M;
  `let v = if c {a} else {b}` 4.2 M; labelled-block `if c { break 'a } else { break 'b }` 4.1 M; the dc_x unit entry tests (`if xl(test) { u_s(s) } else { u_f(s) }`) 4.3 M
  and the other X-present tests of the slow sequences 8 M. PGO removes 85 M of the 92 M intra-function ones (fall-through for the likely side; cmov
  16 917 -> 10 562, conditional jumps 228 K -> 241 K, retired branches 412 M -> 523 M).
* **Profile ablation** (profile-use with the profile of one class of functions only, base order): dc only 2.07 G (**worse** than the base), dc_x only 1.85 G
  (taken 180 M, redirects 3.5 M), `_s`+`_f`+unit entries only 2.04 G, dirty walk, `crun`, `static_eval`, runtime 1.85 G (iTLB 1.5 M), `crun` only 1.94 G,
  dirty walk only 1.96 G. The gain is not additive and no single class carries it.

## 3. The rule that landed

| # | change (switch) | what | EL2 default | other designs | reducer |
|---|---|---|---|---|---|
| 1 | cluster functions inlined into their dirty-walk word (`CARC_NO_DC_INLINE=1` off; `CARC_DC_INLINE_MAX=<bytes>` cap, default 24 000; `CARC_DW_INLINE_BUDGET=<bytes>` per word, default 256 000; only when `cluster_steps() <= 16`, i.e. the LRM default's 12-step clusters) | `dc<N>(s, k)` has one call site, `if s.dm[w] & bit != 0 { s.dm[w] &= !bit; dc<N>(s, k); }` in `dw<w>`; `#[inline(always)]` removes the `call`, the `ret`, the callee-saved pushes and pops and a fetch restart per cluster run | instr -3.1 %, taken branches 202 M -> 176 M, redirects 6.3 M -> 3.5 M, cycles -3.5 % (-5.0 % in the best of three sets) | E902 default: instr -3.1 %, cycles -2.9 % (noisy); two-state, x0, BlackParrot 1x1 two-state: **generated code byte-identical** (32-step clusters, 7 KB median: inlined, the two-state EL2 ran 1-5 % slower, because the walk's bit tests are spread over the bodies) | `cluster_functions_are_inlined_into_the_dirty_walk_when_small` (`tests/xspec.rs`): native equals the interpreter with the rule on, off, capped and with 32-step clusters, and only the first has `#[inline(always)]` before a `fn dc<N>(`; red with `CARC_NO_DC_INLINE=1` ("no cluster function is inlined: [(on, 0), ..]") |

Build cost (clean rebuild of the generated crate; compiler instructions of the whole `cargo build` are robust against the shared load, wall is not): final
rule, EL2 default 902 G -> 964 G (+6.8 %), E902 732 G -> 843 G (+15 %). Wall, measured at the same budget under load: E902 57 s -> 95 s, EL2 89 s -> 95 s;
E902 at 600 000 bytes per word: +21 % instructions, 112 s; at 128 000: +5 %, 79 s, but only -1.6 % run instructions. One walk function is one unit of LLVM
work, which is why the word budget exists.

## 4. What was tried statically and did not pay (EL2 default generator output, counts as above; "no gain" = within the noise)

| change | cycles / counts | verdict |
|---|---|---|
| `-C llvm-args=-x86-cmov-converter=false` | 1.985 G, taken 192 M | no gain |
| ext-tsp block placement off (`CARC_NO_EXT_TSP`) | 2.035 G, brmis 5.7 M | the generator's default (on) is right |
| `CARC_DISPATCH_TABLE=dw` (tzcnt + table for the walk) | 2.30 G, brmis 7.1 M | much worse (indirect mispredicts) |
| `CARC_DW_GROUP=16` | 2.01 G | no gain |
| `CARC_NO_ANY_SKIP=1` (branch-free epilogue marks, the 17 M taken branches), before and after the inlining | 1.982 G / 1.885 G (same as inlined), instr +3.5 %, brmis 5.4 -> 3.6 M | neutral: the mispredicts saved cost the instructions |
| epilogue guard hinted likely / unlikely (`xh`/`xl`) | 2.17 G / 2.17 G under load, instr +1 %, brmis 6.8 / 7.5 M | worse, dropped |
| walk's dirty arm hinted cold (`cold_path`) | 1.963 G vs 1.892 G inlined | worse on EL2, dropped |
| xl hint removed from the dual-unit wrappers (dc_x entry tests plain) | 2.15 G, brmis 8.0 M | much worse |
| xl hint reversed (`_s` call likely) | 2.30 G, brmis 11.2 M | much worse: the cold-`_s` layout is right on average |
| profile-use + `-disable-select-optimize` | same as PGO | the select-to-branch pass is not the mechanism |
| `-phi-node-folding-threshold=0` / `-two-entry-...=0` | 2.6 G / 2.07 G, brmis 7.7 / 5.8 M | worse |
| `-tail-dup-placement-threshold=6/12/24/48` (+ aggressive) | taken 198-190 M, cycles within 1.5 % | no gain |
| `-C target-cpu=native` | instr -2 %, cycles equal | no gain |
| `-align-all-functions=6`, `-align-all-nofallthru-blocks=4/5` | 2.09 G, 2.01 G, 2.00 G | no gain |
| dc_x in their own section (`#[unsafe(link_section = ".carc_cold")]`, 1 223 functions) | cycles flat; L2 code misses 35 -> 29 M, iTLB 3.2 -> 2.8 M, but 4.0 M in another set | no gain |
| static function order (walk, `crun`, dc in cluster order, `_f`, dc_x in cluster order, `_s`) by `--symbol-ordering-file` | iTLB 6.1 M (**worse**; base 3.4 M), 2.07 G | no gain: a dc_x belongs next to its dc (page locality); only the hot-aware order (oracle) wins |
| xs (four-state body) crates at opt-level 2 instead of 1 | same instructions | no gain |
| cluster size 8 / 16 with the inlining (12 is the default) | 2.02 G / 1.97 G vs 1.91 G | 12 stays |

## 5. What is left, ranked

1. **In-function layout of data-dependent branches** (the whole remaining PGO gap on the new default: 1.874 G -> 1.588 G, taken branches 176 M -> 82 M, redirects
   3.5 M -> 0.8 M, mispredicts 4.9 M -> 2.8 M). The sites are known (section 2): the dirty walk's bit tests (26 M taken), the cluster epilogue guard (27 M), the
   unit-level labelled-block ifs and selects (9.6 M), the dc_x unit entry tests (8 M). Every static variant tried (hints either way, branch-free, tail
   duplication, cmov control) is neutral or worse: the bias of each branch is a property of the workload. Only a profile has it: the opt-in two-pass build
   (`CARC_RUSTC_PGO_GEN/_USE`) reaches 1.015x (0.998x in one set) on the new default.
2. **Function order with hotness** (oracle -4.5 %, iTLB 3.4 M -> 1.6 M): needs the same profile; static orders by schedule position lose to the base because a
   cluster's slow sequence must stay near the cluster.
3. **iTLB** (2.2 M L2 iTLB misses now, 0.4 M with PGO, about 2-4 % of the cycles): the hot code is 500 4 KB pages; a start-up remap of `.text` onto
   transparent huge pages would remove them without a profile. Not tried (Linux-only, runs code from a moved text segment).
4. The persistent-X bodies (v8-xbody section 4, item 2: `dc_x` + `_s` + `_f` is 0.5 G of the 1.9 G cycles).

## 6. Verification

Final commit bb4526bf.

* `tests/xspec.rs` with `CARC_XB_CHECK=1` (inside `cargo test --release --no-fail-fast -p carc-codegen-native`: 690 passed, 0 failed, 4 ignored; xspec itself 120 passed,
  0 failed, 2 ignored); the new reducer is green, and red with `CARC_NO_DC_INLINE=1` ("no cluster function is inlined").
* Scheduling-filter regress (401 tests), native and interpreter, with and without `CARC_REGRESS_LRM=1`, base a2468aff run once: pass counts 256 / 288 (native
  LRM / compat) and 246 / 272 (interpreter LRM / compat); the final tree (bb4526bf): the same, **0 pass->fail, 0 fail->pass** in all four configs (also
  checked on the two intermediate commits).
* Two-state generated code of EL2 and BlackParrot 1x1, and x0 of EL2 (gen-only, `Cargo.toml`/`Cargo.lock`/`Vsim__ver.d` excluded): byte-identical to the base.
* `cargo fmt --all --check` and clippy `-D warnings` (workspace excluding carc-passes carc-ast carc-emit carc-sched, all targets, release): clean. Not run: carcilator-rt
  and carc-schedule tests (those crates are untouched).
* Builds: EL2 harness builds 2 (default, x0) + E902 1 + BlackParrot 1x1 two-state 1 of the 6 000-byte / 600 000-byte commit (instr 4.52381 G for the default = the
  free crate of the same generator output to 6 digits; x0 4.32963 G; E902 3.56986e11 = free crate; stdout md5 equal); every other number is a free rebuild
  of a generated crate (gen-only: 8 EL2 default outputs, 4 E902, 2 BlackParrot, 6 two-state / x0).
* Tooling kept out of the repository (scratch under /mnt/ssd/carc-lanes/v8-xlayout): `cnt.sh` (three perf-stat groups, no multiplexing), `cmp.sh` (interleaved
  rounds), LBR attribution (`lbr.sh`, `lbrs.py`, `lbrsrc.py`: `perf record -b` with `setarch -R`, `llvm-symbolizer` for line:column), profile ablation
  (`pgofilt.py`: `llvm-profdata merge --text`, keep the functions of one class, merge back).
