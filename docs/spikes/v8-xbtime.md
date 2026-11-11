# v8-xbtime: four-state build time

Base: integ/v69 668b605f. Builds on CPUs 16-19 (`taskset`, `CARGO_BUILD_JOBS=4`, rustc `-Zthreads=4`), native-only, LRM default (four-state,
initial X) against `--two-state`. The host was shared (load 25-35); wall seconds repeat to about 15 %, user CPU seconds and IR line counts do
not depend on the load and are the figures to compare. Tools used (scratch, not committed): a `RUSTC_WRAPPER` that logs wall/user/sys per crate and
re-runs each `n_*` crate with `--emit=llvm-ir` (post-optimisation IR) and with `-C no-prepopulate-passes --emit=llvm-ir` (IR as codegen hands it to LLVM).

Verilator's own build (RTLMeter `work/<design>/<cfg>/compile-0/_cppbuild/metrics.json`, `compile` = verilate + C++ build): VeeR-EL2 `default`
12.7 s wall / 38.8 s CPU; XiangShan `mini-chisel6` 429 s wall / 1169 s CPU; BlackParrot 2x2 65 s / 274 s; OpenPiton 2x2 33 s / 155 s.
v67 (integ-v67 `x4/rm.jsonl`, 8 CPUs 24-31): our XiangShan mini default build 2328 s wall / 6427 s user (two-state 181 s wall).

## 1. Accounting (VeeR-EL2 `default`, base 668b605f)

Build (harness, `rtlmeter_carc.py`, 8 CPUs at the time): two-state 21.6 s wall / 78.9 s CPU (user+sys), four-state 158.3 s / 246.4 s.

| crate | content | source bytes two-state / four-state | `fn` items | rustc wall / user s (2-state -> 4-state) | IR lines before LLVM | IR lines after LLVM |
|---|---|---|---|---|---|---|
| `n_top` | hot code: units, `_f` bodies, clusters `dc*`, `ico`/`set` chunks, kernel glue | 12.1 MB / 25.0 MB | 17784 / 17246 | 14.1 / 34.8 -> 127.9 / 153.2 | 1.50 M -> 4.10 M | 0.54 M -> 4.28 M |
| `n_c0` | types and helpers the `_s` bodies name | - / 1.7 MB | 11 | - / 4.4 / 4.1 | - / 0.07 M | - / 0.03 M |
| `n_c1`, `n_c2`, `n_c3` | four-state bodies `_s` (opt-level 1) | - / 6.1, 6.0, 1.4 MB | 8495, 7240, 1163 | - / 19.2, 20.0, 7.6 wall; 25.0, 24.8, 7.1 user | - / 0.79 M, 0.99 M, 0.50 M | - / 0.74 M, 0.66 M, 0.12 M |
| total | | 12.1 MB / 40.2 MB | | 34.8 -> 214 user | 1.5 M -> 6.4 M | 0.54 M -> 5.8 M |

Four-state `n_top` source by function kind (bytes): `_f` fast bodies 9.6 MB (40 %), clusters 8.1 MB (34 %), unit wrappers `u` 3.6 MB (15 %),
`ccm` 1.3 MB, `static_eval` 0.4 MB. Two-state: units 5.8 MB (51 %), clusters 4.3 MB (38 %).

**Where the four-state time goes (critical path).** The build is serial on one crate: `n_c0` 4 s, then `n_c1`/`n_c2` side by side 20 s, then `n_top` 128 s
(wall 128 s ~ user 153 s: one thread). `n_top`'s post-LLVM IR had 97 % of its 4.28 M lines in ONE codegen unit (`cgu.00`: 4.21 M lines; the next one 17 k).
`split_xs` flattens the generator's `mod m<k>` blocks (`flatten_mods`) to cut the `_s` bodies out and never puts the hot crate's functions back into
modules, and rustc makes one codegen unit per module; the two-state `n_top` has 13 modules.

Contribution of each construct (EL2 `n_top` alone, rustc re-run on the generated source, user CPU of one run, base 172 s once module-split, `-Ztime-passes`: LLVM passes 46 s wall, front end ~25 s serial):

| experiment | user s | note |
|---|---|---|
| base (module split restored) | 172-179 | |
| wrappers of the slow branch out of line (`#[inline(never)] u_w`) | 172 | no change: the `_f` body then sits in `u_w` instead of in the cluster, two copies either way |
| slow branch of every cluster removed (wrong code, measurement only) | 153 | -15 %: the duplicate `_f` copy in the slow branch is not the problem |
| `opt-level=1` for `n_top` | 158 | -12 %: the cost is in the back end (selection, register allocation) of the emitted code, not in the O2 pipeline |
| `#[optimize(none)]` on the 71 `icochunk_*`/`setchunk_*` functions | 169 | same finding |
| `codegen-units=48` | 180 | none: units are per module |
| `_s` crates at opt-level 0 (n_c1 alone) | 20 vs 33 | -40 % CPU, but see section 2: the `_s` bodies are hot at the default |

Post-LLVM IR by function (EL2 four-state `n_top`, 3.5 M lines in functions): `dc*` clusters 42 %, **`icochunk_*` 22 %, `setchunk_*` 21 %** (36 + 35 functions that run
once, at start-up: `eval_ico` only on the first evaluation, `static_settle` once; two-state: 17 % and 17 %), `ccm*` 4 %. The wrappers `u<d>_<u>` are
`#[inline(always)]`, so each of the 400 calls of a chunk inlined the unit's fast body once more: the chunks were 1.5 M lines of code that executes once.
Instruction mix of the post-LLVM IR (four-state / two-state): getelementptr 464 k / 88 k, load 449 k / 55 k, store 292 k / 41 k, br 306 k / ~15 k, icmp 258 k / 37 k.

**XiangShan mini (split mode, `crates::split`)**, generator output only (gen-only):

| | two-state | four-state |
|---|---|---|
| generated source | 127 MB, 27 crates | 530 MB, 122 crates |
| static units | 128955 | 146730 (+ `_s` 145516 and `_f` 145516 bodies) |
| source by kind | | `_s` 177 MB (34 %), `_f` 122 MB (23 %), `dc` clusters 74 MB (14 %), `u` wrappers 41 MB (8 %), `ccm` 40 MB (8 %), `new` 29 MB (6 %) |
| critical chain of crates (bytes) | 88 MB (65 % of all) | 235 MB (44 %) |
| depth of the crate DAG | 16 | 31 |

The chain is the build: levels 7 to 20 of the four-state XiangShan crate DAG are single 8 MB crates, one per level, each importing the one before. Cause:
the `caller move` of `crates::split` (call-dense functions, `icochunk_<n>`, go into the crate of their latest callee so that the calls are local; added for NVDLA's
rustc memory). The chunks call the units in numbering order, so crate k gets chunk functions that call crate k-1: every unit crate imports the previous one.
v67's 2328 s wall against 6427 s user CPU on 8 CPUs (35 % utilisation) is that chain. Without the move: 47 MB (two-state) and 72 MB (four-state).
The `_s` bodies are packed with the `_f` bodies and wrappers in the same crates (a body is a callee of exactly one wrapper, so the tree packing hangs it under its caller), at the hot opt-level.

Duplicate shapes: after replacing variable paths and literals by placeholders, EL2's 17146 `_s` bodies have 2740 distinct shapes (25 % of the bytes).

## 2. Changes (all generic, no per-design rule; each has an off switch and a unit test that is red with the switch set)

| # | change | where | switch | what it fixes |
|---|---|---|---|---|
| 1 | `split_xs` runs `modsplit::split_modules` on the hot binary crate again | `crates.rs` (end of `split_xs`) | `CARC_NO_XMODSPLIT=1` | one codegen unit per crate (97 % of EL2's IR in `cgu.00`); EL2 four-state `n_top` 143 s -> 62 s wall, same user CPU |
| 2 | start-up chunks (`eval_ico`, `static_settle`: the `ico*`/`set*`/`setc*` steps) call `u<d>_<u>_s` of a dual unit instead of the inlining wrapper | `stat.rs` (`steps`, new closure `cold_s`) | `CARC_XCOLD_WRAP=1` | 43 % of the hot crate's post-LLVM IR was code that runs once (EL2 `n_top` user CPU 172 s -> 122 s, IR after LLVM 4.39 M -> 2.52 M lines) |
| 3 | `caller move` only while the critical chain of crates (bytes) does not grow | `crates.rs` (`split`) | `CARC_CALLER_MOVE_ALL=1` | XiangShan crate chain 88 -> 47 MB two-state, 235 -> 72 MB four-state (log line `caller move: N chunks stay {icochunk: N}`) |
| 4 | a split crate holding a function of 384 KB or more (or a `mid` one: 1-6 MB) is built at opt-level 1 when the design's default is 2 | `crates.rs` (`Lib::big`), `lib.rs` (profile) | `CARC_NO_BIG_OPT=1`, `CARC_BIG_FN_BYTES` | XiangShan four-state `n_c88` (544 KB event process): 840 s wall / 1187 s CPU at -O2, 49 s / 64 s at -O1 (rustc re-run of the one crate); `n_c87` > 2000 s at -O2 (killed), 175 s at -O1 |
| 5 | an `impl` of 1 MB or more (the state struct's constructor `D0::new`: a 17 MB struct literal in four-state XiangShan) is built at opt-level 0 and in a crate of its own | `crates.rs` (`is_huge_item`) | `CARC_NO_HUGE_IMPL=1` | `n_c3` 354 s at -O1, 5 s at -O0 |

Lines touched in the files other lanes edit: `stat.rs` only in `steps` (new closure `cold_s`, 3 lines in `steps`); nothing in `fast*`, `qsplit.rs` or `body.rs`.
`tools/bench/rtlmeter_carc.py`: `CARGO_BUILD_JOBS` is taken from the environment (it was forced to 4).

Tried and rejected (measured): wrappers of the slow branch out of line (no change), `#[optimize(none)]` on the start-up chunks (-6 % only; change 2 removes the code instead),
`opt-level` 1 for `n_top` (-12 % CPU, costs run time), `codegen-units` 48 (none), `_s` crates at opt-level 0 (EL2 default `dhry`: 11.7e9 -> 56.1e9 instructions, 4.8x: the four-state
bodies are hot at the default), `-Zmir-opt-level=1` and `opt-level=s` for the `_s` crates (none). Not done: sharing `_s` bodies of one shape through a parameterised
function (2740 distinct shapes of 17146 on EL2, 25 % of the bytes) because the `_s` bodies are hot at the default (above) and each call would pay for the parameter passing;
a run-time-neutral version needs the emitter (`fast*`, `quad.rs`) to emit the shared body, which is another lane's file.

## 3. Results

Wall seconds are on a host at load 10-35 (other lanes); CPU = user + sys of the whole `cargo build` of the generated crates (harness `rtlmeter_carc.py`, GNU time),
which repeats far better. 4 CPUs (16-19) unless noted.

**VeeR-EL2 `default`**

| | two-state (base = new, generated code byte-identical) | four-state base 668b605f | four-state new | Verilator |
|---|---|---|---|---|
| build, harness, 8 CPUs (unfixed testbench, first run) | 21.6 s wall / 78.9 s CPU | 158.3 s / 246.4 s | | 12.7 s / 38.8 s |
| build, harness, 4 CPUs, TRST-fixed testbench (`work2`), same flow | | 234.5 s wall (host contended) / 288.1 s CPU | **95.7 s / 230.0 s** | |
| `n_top` alone (rustc), user CPU / wall | 34.8 s / 14.1 s | 153.2 s / 127.9 s | **121.6 s / 54.7 s** (module split alone: 172 s / 62 s: more CGUs, same work) | |
| sum of the five crates, user CPU | | 214 s | 193 s | |
| serial chain `n_c0 -> n_c1/2 -> n_top`, wall | | 152 s | 92 s (88 s with only the module split) | |
| post-LLVM IR lines, `n_top` | 0.54 M | 4.28 M | 2.52 M | |
| `dhry` +iterations=100, LRM default with the TRST fix, `instructions:u` | | 11 715 796 518 | 11 712 311 671 (-0.03 %) | |

`dhry` stdout is byte-identical between base and new (md5). Four-state EL2 now builds in 7.5x Verilator's wall (was 12.4x with these runs' numbers; 18x in the 8-CPU harness run: 158 s against 12.7 s)
and 5.9x its CPU (230 / 38.8); two-state EL2 is 1.7x / 2.0x of Verilator's (21.6 / 78.9 against 12.7 / 38.8; on 8 CPUs).

**XiangShan `mini-chisel6`** (one build per row; the base four-state row is v67's, on 8 CPUs, which is why its wall is not comparable with mine)

| | two-state base | two-state new | four-state v67 base (8 CPUs) | four-state new | Verilator |
|---|---|---|---|---|---|
| build wall | 190 s | 164 s | 2328 s | **1524 s** (4 CPUs) | 429 s |
| build CPU (user+sys) | 544 s | 488 s | 6632 s | **4810 s** | 1169 s |
| generator (single thread, before cargo) | ~32 s | | | 381 s | |
| crates / generated source | 27 / 127 MB | 27 / 127 MB | 122 / 530 MB | 120 / 539 MB | |
| critical chain of crates | 88 MB | 47 MB | 235 MB | 68 MB | |
| peak RSS of the build | 4.4 GB | 4.4 GB | 9.1 GB | 9.4 GB | |
| `dhry` `instructions:u` | 2.04946e11 | 2.05427e11 (+0.23 %) | | not finished | |

Two-state XiangShan stdout (excluding the simulator's own `- ` lines) is identical to the base's and to Verilator's (md5 909c0c82). The four-state model prints the same three
lines as the base build (`Using simulated ...`, `Iterations: 975`) and neither finishes `dhry` in 400 s (the run-time of the four-state XiangShan is another lane's problem, v8-xgap).

The target (four-state build <= Verilator's two-state build: 429 s) is **not met**: 1524 s wall / 4810 s CPU is 3.6x / 4.1x of Verilator's, against 5.4x / 5.7x for v67 (and 12.9x of our own two-state in v67, 9.3x now).
What is left, from the final build's per-crate log: the generator (381 s on one thread, 25 % of the wall), crates with a 400-700 KB function (`n_c82`: one 697 KB unit, 430 s at -O1, 16 s at -O0;
`n_c54`: the 4.8 MB `ccm14`, 221 s at -O1, 98 s at -O0), and the bulk: 4088 s of user CPU over 121 crates for 539 MB of source, of which the four-state bodies are 34 % of the
bytes and the fast bodies 23 %. The remaining levers, in the order of their size: (1) fewer bytes per unit in four-state (`_s` bodies of equal shape: 25 % of the bytes; fast bodies
of the fused clusters), which has to come from the emitter and needs a measured answer on the run-time of the shared body (section 2); (2) the generator's 381 s; (3) `opt-level` 0
for the 400 KB to 1 MB functions that are not hot (`u0_141720`-class units; each needs a run-time check on the design).

**Verification**

* Generated code of `--two-state` EL2 byte-identical to the base (gen-only, `Cargo.toml` excluded). BlackParrot 2x2 (a split design) differs in two crates: only the placement of `icochunk_*`
  (functions that run once) changed (critical chain 65 -> 63 MB); XiangShan two-state likewise (213 chunks stay, chain 88 -> 47 MB), run time +0.23 % instructions (the big-function crates built at -O1).
* `tests/xspec.rs` (sets `CARC_XB_CHECK=1`): 51 pass, 1 fail: `unique_report_flushed_by_the_fast_body`, which fails identically at 668b605f (also with every switch of this lane set to the old behaviour).
  `cargo test --release -p carc-codegen-native`: every other binary passes (lib 90 tests, incl. four new ones: `xs_split_gives_the_hot_crate_its_modules_back`,
  `caller_move_does_not_chain_the_unit_crates`, `a_crate_with_a_big_function_is_flagged`, `a_huge_constructor_impl_is_built_at_opt_level_zero`; xspec `start_up_passes_call_the_four_state_bodies_of_dual_units`).
* Scheduling-filter regress (401 tests), base 668b605f against this branch (built at the commit before changes 4 and 5, which only touch the `Cargo.toml` opt-levels of split designs of at least
  4 MB, none of the 401 tests): native LRM (`CARC_REGRESS_LRM=1`) 256 / 256 pass, native compat 288 / 288, interpreter LRM 246 / 246, interpreter compat 272 / 272; no pass -> non-pass in any of the four.
