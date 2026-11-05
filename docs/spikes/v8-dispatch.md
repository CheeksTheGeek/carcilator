# v8-dispatch: static evaluation dispatch and change-tracking cost

Branch `lane/v8-dispatch` from integ/v37. Machine load average was 12-27 the whole time (other lanes), so cycles are
the **minimum over interleaved rounds** (rounds of one binary vary by up to 2x) and instructions / L1i misses (stable)
are the reliable columns. All outputs identical (md5 of stdout; OpenTitan stdout equals Verilator's `vl.out`).

## 1. Where the dispatch cost really is (perf, user)

* EL2 dhry (IPC 3.0, 0.7 % branch misses): `dc*` 73 %, `dw*` (dirty-word dispatch) 4.2 %, `crun*` 4.7 % (the clocked
  unit bodies are inlined in it, not dispatch), `dirty_scan` + `run_dirty` + `static_eval` 1.3 %. The `dw` loop already
  compiled to about 15 instructions per dispatched cluster (`tzcnt`, `btr`, store, jump table, call, jump back).
  A smarter dirty scan (summary word, bit tricks) has nothing to win: `run_dirty` rescans 77 words (OpenTitan) twice
  per eval = 0.3 % of the instructions.
* OpenTitan hello: `dc*` 46 %, `static_eval` 9.5 % (not a dirty scan: the straight-line sampling of 348 trigger
  sources and 402 clocked groups of each round, 59 KB of code, samples spread evenly; `CARC_TG=1` already tried to skip
  it and lost, perf-dynamic.md 52.3), `crun` 9 %, **libc 7.1 %** (memcmp / memcpy), `dw` 5.7 %, `ccm` 4.6 %.
* The libc share is the change tracking of **loop arrays**: 421 clusters start with
  `s.snN.copy_from_slice(&s.vN)` (a call of `memcpy` into a heap `Vec`, 32..512 bytes) and compare the array element by
  element after their steps. 213 distinct snapshot arrays, none above 512 bytes.
* `CARC_DOMAIN=4` (v8-cluster) loses cycles because of **branch mispredicts, not instructions or dispatch code**:
  C906 memcpy 9.9 M -> 25 M misses (`crun` 5.2 -> 11.2 M, `dc` 2.9 -> 9.5 M, `dw` 0.05 -> 1.5 M), cycles +15..20 %
  at -10 % instructions; EL2 2.2 -> 5.0 M misses. With a dispatch history that long the indirect branches of `crun`
  (the clocked side, untouched by the cluster size) mispredict twice as often.

## 2. Changes

1. **`dw` through a function-pointer table** (`stat.rs`, default; `CARC_DW_MATCH=1` keeps the `match`, `CARC_OLD_DW=1`
   the old scan). A dirty word dispatches with one indirect call (`DT<w>[b](s, k)`), the pass loop keeps a mask of the
   bits above the last one (`!1 << b`, no `pos`, no bit-63 special case). The `match` was an indirect jump, a direct
   call and a jump back plus 64 arms of code per word. Same dispatch order (ascending bit, a higher bit set during the
   pass runs in it, a lower one in the next).
2. **Inline loop-array snapshot** (`stat.rs`, default; `CARC_SN_VEC=1` keeps the `Vec`): `snN` is `[T; N]` when the
   array is an inline array (at most 4 KiB), the entry copy is `s.snN = s.vN` (no pointer load, constant bound).

## 3. Measurements (default = both changes; base = integ/v37 generator)

| design | instr G base -> new | min cycles G base -> new | L1i misses M base -> new | branch miss M base -> new |
|---|---|---|---|---|
| EL2 dhry x100 | 4.163 -> 4.111 (-1.3 %) | 1.362 -> 1.344 (-1.3 %) | 6.3 -> 4.6 | 1.79 -> 2.46 |
| E902 cmark | 12.520 -> 12.367 (-1.2 %) | 6.176 -> 6.058 (-1.9 %) | 31.0 -> 14.8 | 9.98 -> 9.80 |
| C906 memcpy x140 | 5.556 -> 5.491 (-1.2 %) | 2.580 -> 2.427 (-5.9 %) | 16.1 -> 9.7 | 8.41 -> 6.59 |
| E906 cmark x2 | 35.898 -> 35.450 (-1.2 %) | 18.96 -> 18.87 (-0.5 %) | 160 -> 72 | 34.5 -> 36.3 |
| **OpenTitan hello** | 24.73 -> 24.38 (-1.4 %) | **11.63 -> 10.33 (-11 %)** (3 rounds each: 11.63-11.80 vs 10.33-10.43) | | |

The small designs gain 0.5-6 % (inside the noise of this machine for EL2/E906; the L1i halving is stable), OpenTitan
gains 11 % cycles for 1.4 % fewer instructions: its hot clusters are the ones that copy the loop arrays. libc stays
7.8 % of the OpenTitan profile (the copies of the 300-500 byte arrays are still `memcpy` calls); the remaining fix is
tracking the written elements instead of a whole-array snapshot.

## 4. `CARC_DOMAIN=4` retried on top (EL2 dhry, max 16)

| | instr G | min cycles G | L1i M | branch miss M |
|---|---|---|---|---|
| default (new) | 4.111 | 1.344 | 4.6 | 2.46 |
| `CARC_DOMAIN=4 CARC_DOM_MAX=16`, match dispatch | 3.544 | 1.93-2.02 (loaded) | 10.2 | 5.0 |
| same, table dispatch | 3.431 | 1.96-2.05 (loaded) | 5.9 | 6.6 |

The table halves the L1i misses of mode 4 (10.2 -> 5.9 M) but its branch misses stay 2.7x those of the default, and
cycles stay above the default: **mode 4 still loses cycles, stays opt-in.** The instruction win (-17 %) is real; the
mispredicts of the longer dispatch history eat it (section 1).

## 5. Not done
* Skipping snapshot/diff for clusters whose readers are all later in the same pass: the diff is what decides whether
  those readers run (37-40 % of the runs change nothing), so there is nothing to skip statically; with an unconditional
  mark the readers run on every pass.
* Tracking written elements of loop arrays instead of whole-array snapshots (remaining 7.8 % libc on OpenTitan).
* Trigger sampling of the 348 sources per round (9.5 % of OpenTitan): the prior marks-based attempt lost; no new idea
  that is cheap enough.
* EL2: `dc196`/`dc2593` spend their time in a 256-iteration loop with a per-index compare (a register-file read
  emitted as a loop, not an indexed load): body code, not dispatch; reported for the expression owners.

## 6. Tests and regress
* New: `static_path::dirty_word_table_dispatch_keeps_the_result` (table vs `CARC_DW_MATCH=1`, with and without
  `CARC_DOMAIN=4` 1..2-step clusters, native == interpreter, the table present only without the switch) and
  `static_path::loop_array_snapshot_is_an_inline_array` (`array_dyn_loop.sv`: no `copy_from_slice(&s.v` snapshot by
  default, present with `CARC_SN_VEC=1`, both equal the interpreter). **Not red first**: both were written after the
  implementation (the first run of the second one failed only because `array_loop_shapes.sv` has no loop-array snapshot,
  fixed by using `array_dyn_loop.sv`).
* `cargo test --release -p carc-codegen-native -p carcilator-rt -- --test-threads 1`: 460 passed, 0 failed (before the
  default flip of the dispatch table); `static_path` rerun on the final source: 89 passed.
* Scheduling filter, `-j 2`: interpreter 401 rows, 268 pass (baseline 267), 0 pass->fail; native-only 401 rows, 284
  pass (baseline 283), 0 pass->fail (`t_fork_finish` excluded as in earlier lanes; no hybrid run, the harness cannot).
