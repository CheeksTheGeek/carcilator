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
