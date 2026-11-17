# v9-xcompact: a smaller code shape for the four-state slow path -- shared op kernels are strongly negative; a table evaluator is bounded out (nothing lands)

Base 2d628711, LRM default. Fixtures from `tools/bench/v9hot/gen.py` (BP1x1 cmark `+init_mem=prog.mem +iterations=2`, Vortex mini saxpy `+iterations=1`),
`perf stat -e cycles:u,instructions:u,branch-misses:u,l2_cache_req_stat.ic_fill_miss:u` on CPU 7 (23 idle), interleaved base/variant, min over 3 runs
(BP 2 runs; the spread of min vs median is < 1 %, the effects below are 55-100 %). Stdout md5 equals base for every variant.

## Where the slow-path bytes are (what a compact form has to replace)

In the generated source of Vortex mini, 10 277 `u*_s` bodies (4.4 MB of text) are straight lines of `Qn` ops (`sel` 3094, `set_slice` 1754, `put` 1544, `ext` 933,
`and` 801, `not` 775, `is_one` 586, `eq` 223 ...) with stores of both planes and an `xbp` bookkeeping call; the repeated shapes are already one shared function with
offset/constant/callee tables (`shs`, `T`/`K`/`C` statics). `dc<N>_x` (1194 of them, 1.57 MB) is guards (`xb` / `cx` ORs of masked plane loads), plane snapshots and
compares around a list of `u_*_{f,qn,qx,qc}` calls. So the existing code is already partly table-parametrised (the shared bodies) and the unshared rest is
per-op inline plane arithmetic plus cluster-level guard/snapshot code that no per-op kernel touches.

## Experiment 1: every non-trivial `Qn` op an out-of-line kernel (option (a))

`#[inline(never)]` on 42 `Qn` methods in `carcilator-rt/src/native/qp.rs` (eq ne case_* wild_* lt..ge(_s) mux add sub mul neg sel extract set_slice put rep shl shr
shrs sext red_* log_* index case_match ones div rem; `raw/new/known/ext/and/or/xor/not/is_one` stay inline), so a unit's slow body is a list of calls to
kernels shared by the monomorphisation (type, width). Base binaries built from a second checkout of 2d628711 (`CARCILATOR_ROOT`), variant from the edited runtime.

| design | variant | cycles G | instr G | branch misses G | ic_fill_miss G |
|---|---|---:|---:|---:|---:|
| Vortex saxpy 1 it | base | 57.66 | 104.93 | 0.426 | 2.17 |
| | all 42 ops out of line | **118.2 (+105 %)** | 203.5 (+94 %) | 0.749 | **5.63 (2.6x)** |
| BP1x1 cmark 2 it | base | 42.82 | 84.12 | 0.214 | 1.02 |
| | all 42 ops out of line | **66.4 (+55 %)** | 118.2 (+41 %) | 0.390 | **2.31 (2.3x)** |

Executed bytes did not fall, they rose: a kernel is a monomorphisation per (op, plane type, width) and per crate, so the "shared" kernels are as numerous as the
inline copies were, each with its own prologue and 16-byte alignment, and every call loses the constant propagation of the (constant) bit offsets and widths
(`sel::<u8,6>(0)` becomes a call with a run-time `lsb`). Instructions +40-95 % and the fills go up, not down.

## Experiment 2: only the six heaviest ops (mux, sel, set_slice, put, eq, ne)

Vortex saxpy: cycles 58.08 -> **101.9 G (+75 %)**, instructions 104.9 -> 168.9 G (+61 %), ic_fill_miss 2.17 -> 4.92 G. Six op names alone cost +60 % instructions: even the
partial form has no positive region. A type-erased kernel (`u64` planes, run-time width) would share across widths but pays ~10 instructions of argument
marshalling per op (5 plane/width arguments in, a plane pair out) against 5-35 instructions inline: the bytes per op fall at most ~1.5-2x, the instructions rise.

## Why option (b) (one shared evaluator over per-unit op tables) was not built: the bound is below its cost

* **Ceiling of any slow-path compaction, BP**: slow path executed bytes ~480 KB (`dc_x` 315, `u_s` 116) of ~1.9 MB per iteration (v9-fastfoot); the **fast path alone is 1013 KB
  against a 1 MB L2 shared with data (two-state: 756 KB)**. Taking every slow byte to zero leaves BP at or above the L2, so slow-path compaction alone cannot cross the cliff,
  whatever the encoding. Slow-path share of BP's beyond-L2 fills is 30 % (Vortex 51 %, v9-bpfoot): even removing the fills of the slow path entirely is at most ~6 G of BP's 20 G
  cycle gap (-13 %) and ~19 G of Vortex's 36 G (-30 %) -- at zero extra instructions.
* **Cost of the evaluator**: the slow path is 28 G of BP's 84 G instructions and 50.7 G of Vortex's 105 G (v9-fourstate-gap sections 8-9). An interpretive form at +50 % on those
  instructions is +14 G / +25 G instructions, i.e. ~+5-6 G / ~+10 G cycles at the measured IPC, which eats the BP ceiling completely and Vortex's half; the evaluator's dispatch is an
  indirect branch per op on designs whose losing counter is already the branch miss (BP 0.21 G vs 0.01 G for Verilator-like designs), and the op tables are data in the same unified L2.
  Experiment 1's +94 % instructions for a mere *call* per op is the measured lower bound of what per-op indirection costs here.
* The cluster-level code (guards, snapshots, compares in `dc<N>_x`: 315 KB of the BP slow path) is not op code at all; a table form would have to cover it too, i.e. reimplement the
  cluster slow sequence generator as an interpreter -- that is a new engine, not a spike.

## Verdict

Nothing lands, no code merged (the `qp.rs` edits were reverted; the knob would be a runtime feature that changes the pre-built runtime pool key). Remaining lever is the
fast path's 1 MB (v9-fastfoot: change marks 70 KB, `xl` guards 30 KB, flags 28 KB, doubled cluster count), not the encoding of the slow path.
Scratch `/mnt/ssd/carc-lanes/v9-xcompact` (deleted).
