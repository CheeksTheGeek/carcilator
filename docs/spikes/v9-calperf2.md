# v9-calperf2: Caliptra 1.76-1.92x -> 1.44-1.60x Verilator's instructions; the libc copies of wide four-state state

Lane `v9-calperf2` (2026-11-15), base `lane/v9-calperf` (35bc9eb1 + v9-calperf), CPUs 8-11,24-27 (measurements on CPU 11, 27 idle). Scratch `/mnt/ssd/carc-lanes/v9-calperf2`.
Workload: RTLMeter `Caliptra:default`, harness `rtlmeter_carc.py` (`NATIVE_ONLY=1`), the five tests the harness lists, LRM-default four-state.
**Builds: 3 harness builds of Caliptra** (of 4): `w1` (rules 1-2), `w2` (+ rules 3-4), `w3` (all six rules, the final code, all measurements below). Plus four free `CARC_GEN_ONLY=1`
generations of Caliptra, and harness builds of Servant serv (twice) and VeeR-EL2 (not Caliptra builds).
The "before" column is the final state of v9-calperf (`fix` build: instructions are deterministic, so its numbers are re-used from `docs/spikes/v9-calperf.md` and its `perf stat` csv files).

## 1. What the copies are (attribution, hello, 34.5 GB copied by 80 M libc calls)

`perf` cannot unwind out of libc here (a leaf `memcpy` has no caller in 80 % of the samples), so the callers were counted exactly with an `LD_PRELOAD` shim
(`/mnt/ssd/carc-lanes/v9-calperf2/shim/shim.c`: calls and bytes of `memcpy`/`memmove`/`memset` by return address, resolved with `nm`). Bytes copied, hello (hmac has the same shares, x14):

| caller | MB | calls | avg B | what is copied, and why |
|---|---:|---:|---:|---|
| `crun<N>` (inline clocked arms) | 7 665 | 3.3 M | 2 299 | the snapshot `let b88714 = s.v88714;` (13 922-bit key-vault bus, 3.5 KB) that **every unit** of an arm takes before its call, to compare after it (change marks); an arm is 4 units storing 4 slices of the same bus |
| `p<N>` (event-kernel processes) | 6 624 | 14.3 M | 462 | testbench loops that write a 2 422-bit struct member by member (`p85586`, `p85603`: 400 stores per cycle). Each store went through the generic store: `bvq_wide(qpack)` (alloc + 2 copies), `set_slice`, `ubq_wide`, `qunpack`, and `np = qpack(..)` = about 6 copies of 608 B |
| `cra<N>_<b>` (outlined arms) | 6 540 | 3.8 M | 1 717 | the same per-unit snapshot of the bus, arms whose units snapshot other small variables too |
| `shs<N>` (shared slow sequences) | 3 681 | 3.7 M | 1 004 | `qsel::<u8,1>(&qpack::<226>(..), 7176, k)`: a copy of a 7 176-bit field to read one bit of it |
| `BitVec::from_planes` | 2 952 | 11.9 M | 247 | `bvq_wide(w, &qpack(..))`: a packed temporary, then the planes copied again into the `BitVec` |
| `spc_0`, `stq_wide`, `SmallVec::insert_from_slice`, `fi`, ... | ~6 000 | | | smaller |
| `ccm<N>` (commits) | in the above | | | 6 166 commit lines (`ne_all(&qpack(v), &n)`, `t = n`, `qunpack(&t)`, `plane_nz`: 3 copies and a compare each, unconditionally), of which **4 504 were repeats** of an earlier line of the same arm (the units that write slices of one register each carried the same commit line) |

So the copies were not a commit of "a whole variable when a slice changed" in one place; they were five shapes, each a whole-field copy where the planes could be read or written in place.

## 2. The rules (all default on, all with a `CARC_NO_*` generation-time switch)

1. **Commit of a wide four-state target** (`CARC_NO_WCOMMIT=1`): the compare is `quad::ne_pl(&qv, &qx, &n)` (planes against the packed shadow, no `qpack` temporary); `qunpack(&n, ..)` takes the shadow where it is (no `let t = n` copy); the store is behind `if ch != 0` (a target equal to its shadow is not copied or scanned); and `is_commit_line` knows the `ne_all(` form, so the second..fourth copy of a commit line in an arm is dropped (`merge_commit_arms`; Caliptra: 6 166 -> 1 662 commit lines, every one in place). `qsplit.rs` + `stat.rs`.
2. **In-place slice store by the generic store** (`CARC_NO_WQPUT=1`): `store_core_in` puts a slice stored into a split wide four-state field into the planes with `qput_wide_pl` (existing, used by the typed stores) instead of `bvq_wide` + `set_slice` + `ubq_wide` + `qunpack`; waiters get a `BitVec` built only when watched; the `np` copy, `dirty_in` and `xbp` follow as before. This is the path of a variable with a told copy `np` (the typed store excludes it). `body.rs`.
3. **One snapshot per arm** (`CARC_NO_WSNAP_HOIST=1`): `hoist_wide_snaps` takes the `let b<N> = s.v<N>;` of a wide variable out of the units of a dispatch arm when two or more units take it (and every snapshot has its compare) and makes it once at the start of the arm. The marks of a variable do not depend on the unit and nothing reads a mark inside an arm, so one snapshot serves all compares (a change by an earlier unit sets the same marks again; a change a later unit reverts sets none that were not set). Caliptra: 774 -> 319 packed snapshots in `crun`/`cra`.
4. **`qpack` without the zero fill** (`MaybeUninit`) and **`qpack_into`** (`CARC_NO_WCOMMIT=1`): `X = R.v<N>;` (the `np` told copy, the shadow copy-in) copies the planes to the place.
5. **`qsel` of a wide split variable** (`CARC_NO_WCOMMIT=1`): `qp::qsel::<U,W>(&R.v<N>, qw, off)` -> `qsel_pl(&qv, &qx, ..)`; the shared slow sequences (`shs`) no longer copy 1.8 KB to read a bit.
6. **`bvq_wide(w, &R.v<N>)`** -> `bvq_wide_pl(w, &qv, &qx)` (`CARC_NO_WCOMMIT=1`): the `BitVec` of a wide variable is built from the planes (8 523 `qpack` sites in the generated code, of which 5 900 fed a `bvq_wide`).

Rules 4-6 are rewrites of the text of the `qsplit` pass (which turns every packed access of a split variable into planes), so they reach every emitter at once.

## 3. Measurements (Caliptra:default, 5 tests)

`perf stat -e instructions:u,cycles:u,task-clock`, one test alone on CPU 11 (27 idle), `w3` three times per test (instructions equal to 6-7 digits across the runs, cycles min of 3). Before = the v9-calperf `fix` build (its csv files), Verilator 5.053 numbers from v9-calperf. stdout of `w3` is byte-identical to the before runs in 15 of 15 runs and every test prints `TESTCASE PASSED`.

| test | ours G insn before -> after | change | ratio vs Verilator before -> after | ours G cycles (min 3) before -> after | change | ratio before -> after | seconds (task-clock) |
|---|---|---:|---|---|---:|---|---|
| hello | 35.37 -> 29.42 | -16.8 % | 1.92x -> **1.60x** | 22.80 -> 18.84 | -17.4 % | 1.89x -> 1.56x | 6.5 -> 5.4 (Verilator 3.3) |
| hmac | 490.87 -> 400.13 | -18.5 % | 1.77x -> **1.44x** | 333.41 -> 271.65 | -18.5 % | 1.81x -> 1.48x | 91 -> 74 (50) |
| sha3 | 621.82 -> 507.01 | -18.5 % | 1.78x -> **1.45x** | 422.86 -> 342.20 | -19.1 % | 1.82x -> 1.47x | 116 -> 94 (63) |
| trng | 794.18 -> 646.71 | -18.6 % | 1.76x -> **1.44x** | 530.81 -> 437.35 | -17.6 % | 1.79x -> 1.48x | 145 -> 120 (81) |
| mlkem | 2107.99 -> 1715.27 | -18.6 % | 1.90x -> **1.54x** | 1494.76 -> 1170.76 | -21.7 % | 1.97x -> 1.54x | 408 -> 319 (209) |

Total since v9-calperf's base (3.2-3.4x): 1.44-1.60x instructions. The 1.0x target is not met.

Where each step went (hello, instructions, one build each): `fix` 35.37 G -> `w1` (rule 1) 31.37 G -> `w2` (+ rules 2, 3) 30.19 G -> `w3` (+ rules 4-6) 29.42 G. Bytes copied by libc (shim): 34.5 GB (80.1 M calls) -> 20.7 GB (64.5 M) -> **12.5 GB (53.4 M)**; libc's share of the instructions 29 % -> 21 % (`w1`) -> 18 % (`w2`).
The copies that are left (hello, `w3`): `BitVec::from_planes` 2.95 GB (11.9 M calls: `Qn::<L<..>>::to_bv`/`from_bv` of 256-512-bit values in the testbench functions and assertion processes), `crun` 1.9 GB and `cra` 1.7 GB (arms whose units snapshot different wide variables: only identical snapshots are shared), `p<N>` 1.3 GB (the `np` copy of each member store), `SmallVec::insert_from_slice` 0.9 GB.

## 4. Reducers and gates

* `tests/sv/xspec_wcommit.sv` + `xspec.rs::the_commit_of_a_wide_four_state_target_runs_in_place`: a 2 000-bit register written through four slices by four `always_ff` of one clock, X and Z through the slices, native == interpreter with `CARC_XB_CHECK=1`; the source holds `quad::ne_pl(` and `quad::qpack_into(&mut s.n` with the rule and neither with `CARC_NO_WCOMMIT=1`.
* `tests/sv/xspec_wqput.sv` + `a_slice_stored_into_a_wide_four_state_register_by_a_process_is_put_in_place` (+ child test): slices (constant offset, variable offset, past the end, X, Z) stored into a 3 000-bit register by an event-kernel process, an `always @(wb)` waiter; the typed store still puts in place; with `CARC_NO_DYNQ=1` (read once per process, so the check runs in a child process) the generic store holds `qput_wide_pl`, and not with `CARC_NO_WQPUT=1`; native == interpreter in every run.
* `stat.rs` `hoist_tests` (unit test of the snapshot hoist on text: shared snapshot made once, compares kept, narrow/single/unmatched untouched) + `tests/sv/xspec_wsnap.sv` / `the_units_of_an_arm_that_store_a_wide_variable_equal_the_interpreter` (equivalence only: this small design's units take no snapshot, because its clusters do their own change detection; the rule has no small reproducer, it needs the wrapper form of a design with dirty readers).
* `qsplit.rs` test `wide_selects_compares_and_copies_read_the_planes_in_place` (qsel, ne_pl, qunpack, qpack_into, bvq_wide_pl rewrites, and a `let` binding keeps the packed value).
* `CARC_XB_CHECK=1 cargo test --release -p carc-codegen-native --test xspec`: 217 passed, 0 failed, 2 ignored. `cargo fmt --all` clean; `cargo clippy -p carc-codegen-native -p carcilator-rt --all-targets --release -- -D warnings` clean; `cargo test --release -p carcilator-rt` (80 + integration) and every non-xspec test binary of `carc-codegen-native` (58 test-binary results, 0 failed) pass. No regression suites run (SPEED OVERRIDE).

## 5. Identity on other designs (`CARC_GEN_ONLY=1`, rules on vs the three switches off, `diff -r` of the generated workspaces)

Not identical: both designs have wide split variables. VeeR-EL2: one crate differs (`n_top/src/main.rs`, 46 changed lines: commit lines and shadow copies in the `ne_pl`/`qpack_into` form); Servant serv: 2 changed lines (one `bvq_wide_pl`). Hence builds and tests:
* Servant serv (harness, Verilator reference): `hello` and `dhry` pass, stdout identical from Verilator. `phil` times out (479 s; Verilator 48 s) **with every rule of this lane off as well** (`CARC_NO_WCOMMIT=1 CARC_NO_WQPUT=1 CARC_NO_WSNAP_HOIST=1`): not this lane's, left open.
* VeeR-EL2 (harness, `default`): `hello` (Verilator 2 229 cycles) and `cmark` time out, spinning in `static_eval`/`run_dirty` (a combinational settle that does not converge). **The same with all three switches off, and with the unmodified v9-calperf code** (`git archive 4e047210` built in the scratch dir, `hello` times out at 120 s): pre-existing, not this lane's, so EL2 has no run-time check of the changed lines (46 lines of commit/shadow-copy text, covered by the xspec reducers); left open.

## 6. Left open

1. The per-unit **compare** of a wide variable remains per unit (only the snapshot is shared): a write-site change flag (the units write the bus through a slice store that knows old and new bits) would remove the snapshot and the 3.5 KB compare altogether (`xchg` does this for the slow sequences of clusters; the clocked-unit wrapper has no counterpart). The arms whose units snapshot different wide variables keep one copy per unit.
2. `from_planes` 2.95 GB / 11.9 M calls and the 1 054 `Qn::from_bv(&ops::extract(..))` constant selects: `Qn<L<N>,W>::to_bv()` builds a heap-free `BitVec` only up to 320 bits.
3. The `np` told copy still copies the whole field per member store (608 B x 400 per cycle in two testbench processes): updating it by the same slice is not equivalent while a static change since the last settle is not yet told to the waiters.
4. Concurrent-assertion consequents behind the antecedent (brief item 3): not looked at; the profile of `w1` had `run_thread` at 17 % of hmac, but its largest members are the testbench loops above, not assertion threads.
5. Servant `phil` and VeeR-EL2 `hello`/`cmark` time out in the harness at the LRM default, also on the code this lane started from (section 5).
