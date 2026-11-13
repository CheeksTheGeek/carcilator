# v9-arrwk: two array event-control bugs, then OpenPiton four-state

Base b6b9a63d (= lane/v9-opx tip). `instructions:u` / `branch-misses:u` from `perf stat` on CPU 5 (exact); the dhry slope is `+iterations=60 / 120`.

## 1. Part 1: correctness

### 1.1 `@(mem[k])` woke on every clock (101 wakes where the LRM and the interpreter give 5 to 6)

Root cause: not the array-level report (`arr_sync` / `notify_elem` compare element by element and the kernel's `term_nelem` waiter matches its own index). The `always @(mem[k]) e = e + 1` is a **level-sensitive static unit**: its wrapper `u<d>_<u>` compares the event
terms with the values of the last run (`lp<u>_<k>`, LRM 9.4.2) and then runs the dual body. Two places that build a cluster's guarded fast branch replaced the wrapper call by the inlined / `_f` body (`dual_plan` + the `fb` inlining, and the
`u<d>_<n>(s);` -> `u<d>_<n>_f(s);` rewrite of the eligible-cluster path in `stat.rs`), which dropped the compare: the unit ran on every pass of its cluster. Two-state never did this (`fuse` excludes `UnitClass::Level`). It was independent of arrays: any `always @(x)` unit
in a four-state dual cluster counted every pass.

Fix (`stat.rs`): a Level unit whose body is **not** a function of its event terms alone (`carc_ir::runs_at_time0` false: it reads another variable, stores with `<=`, prints...) stays a call of its guarded wrapper in the fast branch and adds no test;
a combinational one (all it reads is in the list) gives the same result on every pass and keeps the inlined body (E902 and EL2 clusters stay byte-identical to the base). Off switch `CARC_NO_LEVEL_GUARD=1`.
Reducers: `xspec.rs array_reports_compare_eight_elements_at_a_time` (now native == interpreter and `wakes 5 6 3 4 2 2`), `level_events_on_array_elements_run_once_per_change` (red with the switch: `wakes 101 101 101 101 101 101`; also `--two-state`).

### 1.2 `always @(mem[k])` over 32-bit / four-state 64-bit elements failed rustc (E0308)

Present in the base (main 73d30c76 already has `quad_arr` and the level wrapper). A four-state element of a two-plane array is stored packed (value below, unknown above: `qf_phys(qw)` bits), but `Fast::trigger_read` typed the sample with the logical
width (`lp<u>_0: u64`, `c0 = s.v1[1]: u128`; `logic [31:0]` gave `u32`/`u64`). Fix (`fast.rs trigger_read`): the whole element of a two-plane array is sampled as the packed element with its physical width (a change of either plane is a change); a part of an element is refused
(`trigger on a part of a four-state array element`, the array is replanned out of the native fields). Reducer `level_events_on_array_elements_of_every_width` (`tests/sv/xarrlevel.sv`: 8/32/64/100/200-bit two- and four-state unpacked elements, an element of a packed array, constant and run-time
indexes, an event-driven reader; native == interpreter, `CARC_XB_CHECK=1`, both value models).

Found, not fixed (not an `@(mem[k])`): `always @* rt = t[ri]` (a whole-array term, `term_narr`) runs on every element store natively (1002 runs where the interpreter gives 501).

## 2. Part 2: OpenPiton 1x1 at the LRM default

Attribution (dhry 60, 5.84 G sampled instructions; two-state 2.58 G sampled): cluster compute (`dw` + `dc` + `dc_x` + `_s` + `_f`) 2.86 G against 1.18 G, `static_eval` 1.03 G / 0.56 G (another lane), kernel 0.58 G / 0.17 G, `crun` 0.38 G / 0.19 G.
The slow sequences are diffuse (338 `_s` symbols, none above 0.6 %): no static rule found. The kernel side was concrete: 340 K notifications per 60 iterations (57 % of them stores of the value a variable already held: the 256-bit `valid` vector of pc_cmp's FIFO was notified 79 K times for 256
changes), 440 K thread activations (about a quarter from the four cache RAM threads woken on every clock).

| # | change | where | off switch | reducer |
|---|---|---|---|---|
| 1 | a store of event-driven code that leaves a four-state variable unchanged does not notify (the old value is read only while something waits) | `body/dynq.rs` | `CARC_NO_NOTIFY_SKIP=1` | `stores_of_the_held_value_do_not_notify` (`xnotify.sv`) |
| 2 | an element store of event-driven code to a waited-on array that no static unit writes reports that element (`arr_sync_e<v>`), not a scan of the array | `fast.rs arr_sync_call`, `stat.rs`, `body.rs`, `body/dynq.rs` | `CARC_NO_ELEM_SYNC=1` | `event_driven_element_stores_report_their_element` (`xarrelem.sv`) |
| 3 | arrays of wide four-state elements that an `initial` loop zeroes stay native fields: OpenPiton's `l15.dtag/dcache`, `l2_tag/l2_data` RAMs become static units | `stat.rs quad_native_set` | `CARC_NO_WIDE_ARR_EVENTS=1` | `wide_four_state_arrays_touched_by_an_initial_loop_stay_native` (`xwidearr.sv`: 5 static / 2 dynamic units with the rule, 2 / 5 without) |

Change 3 exposed two latent defects of wide two-plane array elements that no event-driven code had reached before (found by the full `xspec` run, `psel_unpacked_array_elements` and `level_events_on_array_elements_of_every_width` red): the fast body's store of a part select
partly outside a 200-bit element dropped the whole write instead of the bits outside (`fast.rs store_kw`: the guard now tests for any overlap, `w_ins` clips; LRM 11.5.1), and the waiters' sample / notification of a wide two-plane element cast the limb array to `u128` (`bvq(qw, x as u128)`; now `qf_bv`).

Left dynamic: `l2_state` (two clocked ports write one array: Conflict, as in two-state), the testbench monitors, DPI, clock generators.

## 3. Measurements (OpenPiton 1x1, harness flags, native only)

| step | dhry 60 | dhry 120 | per iteration | hello | branch misses 60 |
|---|---:|---:|---:|---:|---:|
| base (b6b9a63d) | 6.4229 G | 10.833 G | 73.5 M | 1.081 G | 25.6 M |
| + Level guard (no effect here) | 6.4229 G | | | | 23.4 M |
| + 1 notify skip | 6.2833 G | 10.664 G | 73.0 M | | 22.1 M |
| + 2 element report | 6.1538 G | 10.534 G | 73.0 M | | 23.0 M |
| + 3 wide arrays (= final) | **5.9729 G** | **10.243 G** | **71.2 M** | **0.812 G** | 23.2 M |
| `--two-state` | 4.262 G | 7.153 G | 48.2 M | 0.787 G | 3.5 M |
| Verilator 5.053 | 5.260 G | 8.518 G | 54.3 M | 0.991 G | 6.9 M |

Thread activations 440 K -> 341 K, notifications 340 K -> 147 K (dhry 60). stdout identical to the base's in every run.

E902 cmark default (`+iterations=120`): 1.89914 T -> 1.89944 T instructions (+0.016 %), branch misses 1.35 G -> 1.08 G. EL2 dhry default: 500.813 G -> 500.813 G (-2 instructions). The generated crates of E902 and EL2 differ from the base's only in the stores of the notify skip.

Harness runs (`NATIVE_ONLY=1`, full tests, CPU seconds user+sys beside the reference Verilator in the same run; stdout identical to Verilator's, native not hybrid):

| test | base (v9-opx final) native / Verilator | **final** native / Verilator | ratio |
|---|---:|---:|---:|
| hello | 0.14 / 0.10 | 0.11 / 0.09 | 1.4x -> 1.2x |
| dhry (6200 it) | 85.2 / 34.0 | 82.97 / 34.17 | 2.5x -> 2.43x |
| token (1100 it) | 54.1 / 35.2 | 50.57 / 35.40 | 1.54x -> 1.43x |
| fib (900 it) | 53.8 / 35.6 | 51.19 / 35.45 | 1.51x -> 1.44x |

The target (below Verilator two-state) is not met: per iteration 71.2 M against 54.3 M; boot is now below Verilator (0.81 G against 0.99 G). What is left, per the profile: `static_eval` (another lane), the X slow sequences (`dc_x` + `_s`, 15 % of the instructions, 338 symbols, none above 0.6 %), the fast path's own four-state machinery
(entry tests, output compares and snapshots), and IPC.

Gates (after the last edit): `cargo fmt --all --check`, `cargo clippy --workspace --exclude carc-passes --exclude carc-ast --exclude carc-emit --exclude carc-sched --all-targets --release -- -D warnings` clean, `CARC_XB_CHECK=1 cargo test --release --no-fail-fast -p carc-codegen-native`: every test binary ok (xspec 139 passed).
