# v8-huge: run-time scaling on the giant configs

Base integ/v47, CPUs 12-21 (runs pinned to one CPU), builds under `carc-lanes.slice` (40 GB cap), harness
`tools/bench/rtlmeter_carc.py` with `NATIVE_ONLY=1` (script `/mnt/ssd/carc-lanes/v8-huge/rm.sh`).
`perf` was run with `--call-graph dwarf` on the running Vsim; `CARC_RT_STATS=cells`, `CARC_RT_PROF=1`
give the kernel counters.

## 1. Measurement: HammerBlade 16x8 `hello` (276 s, Verilator 25 s)

The brief's candidates (`dirty_scan`, `sync_out`, trigger sampling, snapshot tables) are not where the
time went on HammerBlade. `CARC_RT_STATS` on the baseline binary:

| counter | 16x8 hello |
|---|---|
| static evaluations | 109 296 (3 per cycle; 0.4-0.5 ms each, on par with Verilator's 0.7 ms per cycle) |
| thread activations | 43 404 430 (20 874 threads) |
| kernel notifications | 8 993 738, 142 371 962 waiter checks |
| samples by phase | notify 52 %, thread body 27 %, static eval 20 % |

`perf`: 46 % of the cycles in one libc routine (`memmove`, the 256-byte zmm loop) called from
`Kernel::check_waiter`, and `BitVec::sel_eq`, `SmallVec::index`. Per cell (`CARC_RT_STATS=cells`) five cells carry
the waiters: cell 133937 has 560 waiters and 142 251 notifications = 79.7 M checks, every check a wake.
The cells are 107 520-bit buses (`ruche_link_in` of a 16x8 pod, `bsg_manycore_tile_compute_array_ruche.sv`:
`[Y][X][ruche_factor][E:W] bsg_manycore_ruche_x_link_sif_s`), wider than the 16 384-bit limit of a native
field, so their 2 560 per-lane `assign`s (and the net itself) run in the event kernel
(`Incomplete`, "value of width 107520 in the static path"). Two defects multiply:

1. **Every lane's assign watches the whole bus.** The IR of `assign bus[i*W +: W] = other[..]` is `Read(var)` then
   `Extract` at a constant offset, and the subscription was `term_cell(whole var)` (`hier.rs`, `design.rs`).
   A store to any lane woke every lane's thread (560 on cell 133937), and each waiter kept and compared a
   13 KB copy of the bus (`check_waiter`'s `whole` path: `t.last == *now`, `t.last.clone_from(now)`).
2. **A store to one lane re-resolved the whole net.** The bus is a multi-driver net (one driver per lane):
   `net::drive` re-ran `resolve_net` over all drivers x all limbs (O(drivers x width)) for every store.
   perf on the synthetic reproducer: 80 % in `net::resolve_net`.

## 2. Fixes (each with an A/B switch)

| commit | change | switch |
|---|---|---|
| 75318d2 | `net::drive`: a slice store to a net that already has drivers re-resolves only the limbs the slice covers (`resolve_limb`, bits are independent in every resolution kind); first store, strengths, narrow drivers keep the full path | `CARC_NET_FULL=1` |
| 54e17cf | `Body::const_extract_reads`: variables read only through constant-offset `Extract`s; a continuous assign (`ProcKind::ContAssign`, no calls) subscribes with `term_bits` for those parts instead of `term_cell` of the whole bus (`hier.rs` `Rw::sels`); `BitVec::sel_eq`/`sel_into` limb-wise for unaligned offsets | `CARC_NO_SELTERMS=1` |

Tests: `net::tests::slice_drive_resolves_only_its_limbs` (incremental == full after random drive sequences for
WIRE/WAND/WOR/TRI0/TRIREG, 2- and 4-state; a limb outside the slice is left alone, the full path rewrites it),
`tests/selterms.rs` (native == interpreter on a 48-lane wide bus; the source contains `term_bits`; red with
`CARC_NO_SELTERMS=1`).

## 3. XiangShan: one `match` of 15 000 arms at opt-level 0

XiangShan default-chisel3 `hello` (> 1500 s, gdb: `static_eval -> dirty_scan`). The mini config
(`XiangShan:mini-chisel3`, 560 550 static units, 4 804 cycles, Verilator 1.5 s) reproduces it in a 17-minute build:
`hello` > 120 s, and `perf` has 92.7 % in `dirty_scan` alone. gdb samples of the running binary land at
offsets all over the function (`sub $0x4ac1f,%rax; je`), i.e. a **linear chain of compares**: `dirty_scan`
is one `match v { 0 => .., 1 => .., 6525 => .. }` of 15 125 arms (one per static input that event-driven code stores
to), and the crate that holds it (`n_c37`, a split-design crate with a function over 1 MB) is compiled at
`opt-level = 0` (`HUGE_FN_OPT_LEVEL`), where LLVM lowers a switch of sparse integers to a compare chain.
Cost per dirty variable = O(arms) = O(units), exactly the scaling term the brief looked for, only in the
dispatch, not in the scan. The same shape is `sync_out` (`match i` over chunks of 2 048 arms).

| commit | change | switch |
|---|---|---|
| 5c05dd8 | `dirty_scan`, `static_comb`, the array entry and `sync_out` dispatch through `dispatch_tree`: a balanced tree of `if v < mid` with `match` leaves of at most 6 arms (O(log arms) at any opt-level) | `CARC_LINEAR_MATCH=1` |

Test: `static_path::dirty_scan_dispatch_is_a_decision_tree` (20 inputs stored by event-driven code, native ==
interpreter, `if vs <` in `dirty_scan`; red with `CARC_LINEAR_MATCH=1`).

## 4. Results (stdout equal to Verilator's or to the earlier run; CPU seconds, one run each, CPUs 12-21)

| config / test | before (ours) | after (ours) | Verilator | ratio after |
|---|---|---|---|---|
| HammerBlade 16x8 hello | 276 s (11.4x) | 46.7 s | 24.7 s | 1.9x |
| HammerBlade 16x8 amoadd | > 1882 s (did not finish) | 374 s | 199.5 s | 1.9x |
| XiangShan mini-chisel3 hello | > 120 s (92.7 % in `dirty_scan`) | 15.6 s | 1.5 s | 10.5x |
| XiangShan default-chisel3 hello | > 1500 s (killed) | 99.1 s | 17.0 s | 5.8x |
| OpenPiton 8x8 hello | 79.3 s (1.25x) | 77.4 s | 63.0 s | 1.23x |
| OpenPiton 8x8 dhry | 221.8 s (1.18x) | 221.1 s | 184.3 s | 1.20x |
| OpenTitan hello | about 2.1 s | 2.15 s | 11.4 s | 0.19x |
| VeeR-EL2 default dhry | 35.71 s (base binary, same run) | 35.80 s | 49.0 s | 0.73x |
| synthetic wide bus (64 lanes x 420 bit, 2 000 cycles) | 17.0 s | 1.27 s | | |

HammerBlade 16x8 after the two fixes: 109 297 static evaluations (unchanged; 0.4 ms each, level with
Verilator's 0.7 ms per cycle), thread activations 43.4 M -> 10.4 M. The harness prints "stdout differs from
Verilator" for 16x8: the same two time-0 `instantiating` lines come in another order (the stdout is equal to the
pre-change run's apart from the wall-time line); v8-split recorded it.

Scheduling-filter regress (401 tests), binary built from a565102: native 283 -> 284 baseline passes, interpreter
267 -> 268, 0 pass->fail in both (`t_timing_class` is fail->pass against the integ/v12 TSVs, as in v8-split).
`cargo test --release` for carc-codegen-native, carcilator-rt, carc-ir: 0 failed (`--test-threads 1`).

## 5. Not done / next terms

* XiangShan is still 5.8x (default) / 10.5x (mini). The profile is flat: `dirty_scan` 10-11 % (its arms are
  opt-level-0 code, one compare and a few mask ORs per dirty input; the list holds the inputs ~320 event-driven
  threads store per cycle), the rest is the event-kernel side. The 326 forced-dynamic units
  (`Incomplete`: a string or a function returning a non-bit value in the static path) run once per cycle, about 320
  thread activations per cycle at ~3 us each in opt-level-0 crates: 38 % thread bodies, 21 % NBA writes, 30 %
  static evaluation. The next term is making those units static (generator work) or compiling the thread crates
  above opt-level 0.
* HammerBlade 16x8 is 1.9x: ~25 % of the cycles is event-kernel overhead of the 10 M lane activations
  (`sel_eq`, `check_waiter`, `BitVec::from_planes`, a 13 KB `clone` per activation of `Read(var); Extract`), plus 2.4
  static evaluations per cycle. A native field for buses over 16 384 bits would remove both.
* `Pending::Big(b.clone())` in `notify_now` and `store_net_f` notify without a change test were left alone.
* Edits outside the lane's own files are bundled in the fix commits (listed in the hand-back).

# Round 2 (XiangShan forced-dynamic units, opt-level of the generated crates)

Base main 5c9191f. Runs pinned to CPUs 12-21, one run each.

## 6. The 326 forced-dynamic units are one shape: a void DPI call
`CARC_NATIVE_LOG=1` on mini-chisel3 (generator only, `CARC_GEN_ONLY=1`): 326 times
`static unit uN (Some(Always), class Clocked, writes []) cannot be emitted: ... non-bit value in the static path
(other)`. The census now names the type (`other: Void`). The units are Chisel's assertions,
`always @(posedge clock) if (~cond) xs_assert(`__LINE__, $time);` (a `void` DPI import, `SimTop1.v`).
Reducer (`crates/carcilator/tests/dpi_void_static.rs`): one clocked block calling a `void` import.
Cause: `function_io` declares a local for every value of a unit, and a `DpiCall` whose result type is `void`
had no local to be declared in (`SysCall` and `Call` were already skipped). 326 per-cycle thread
activations (about 1 ms of the 3 ms per cycle) were these.

| commit | change | switch |
|---|---|---|
| 2d2ab3a | no local for a void `DpiCall` result; the unit stays static | `CARC_NO_VOID_DPI=1` |

XiangShan mini-chisel3 `hello` (native, same binary otherwise): 15.6 s -> **1.59 s** (Verilator 1.49 s), stdout
identical. Red-first: the reducer's census reports a forced dynamic unit with the switch.

## 7. Opt-level of the generated crates
The rule (`crates.rs` `huge`, `lib.rs` `HUGE_FN_OPT_LEVEL`): a crate that holds a function of 1 MB or more is
compiled at opt-level 0 (LLVM time and memory grow faster than the function), every other crate of a split design
at opt-level 1 (`SPLIT_OPT_LEVEL`), the runtime at 2. On mini-chisel3 4 of 41 crates were at 0, but they were the
hot ones: `n_c14` (27 000 unit functions + `crun5`, 1 MB), `n_c21` (30 000 + `crun6`, 2 MB), `n_c19` (9 000 + one
3.5 MB unit): the packing put the huge function beside everything else of its crate.

| commit | change | switch |
|---|---|---|
| 75d4c1a | a component with a huge function gets a crate of its own (and so does what follows it), so the neighbours keep opt-level 1 | `CARC_NO_ISOLATE_HUGE=1` |

Measured on mini-chisel3 (build = whole `carcilator --binary`, 8 jobs; hello = CPU s):

| variant | build | hello |
|---|---|---|
| huge crates mixed (before) | 1097 s | 1.59 s |
| huge function isolated, its crate at -O0 (the rule picked) | **744 s** | **1.39 s** |
| isolated and the huge crates at -O1 (`CARCILATOR_HUGE_OPT=1`) | 1179 s | 1.22 s |

Isolation is faster to build (the O0 crates are small and run beside the others instead of on the critical path)
and faster to run. Raising the huge crates to -O1 costs +58 % build for -12 % run time on a 1.4 s run, so the rule
stays: opt-level 0 for the isolated huge-function crate only. HammerBlade 16x8 builds 2176 s (was 2262), same
22.9 GB peak.

## 8. HammerBlade lane reads without the bus copy
| commit | change | switch |
|---|---|---|
| 1f2dd01 | a whole-variable read whose only uses are `Extract`s is not cloned: the extract reads the field in place (body that does not suspend, calls nothing, writes none of the variables it reads) | `CARC_NO_LAZY_READ=1` |

Test: `tests/selterms.rs` (source has `ops::extract(&w.`; red with the switch).
Not done: buses over 16 384 bits as a native field. A static `Extract`/slice store on a 107 520-bit value needs
the bus as a `[u64; K]` field *and* in-place slice reads and writes in the static emitter (today every static
value is at most `MAX_WIDE`, and each op materialises its operands); that is a generator rewrite, not an
increment, and the measured event-kernel share left on 16x8 is 25 %.

## 9. Results
| config / test | before this round | after | Verilator |
|---|---|---|---|
| XiangShan default-chisel3 hello | 99.1 s | 20.55 s (build 2400 s, was 2783) | 16.3 s (1.26x) |
| XiangShan mini-chisel3 hello | 15.6 s | 1.39 s | 1.49 s (0.93x) |
| HammerBlade 16x8 hello | 46.7 s | 42.97 s | 24.5 s (1.75x) |
| HammerBlade 16x8 amoadd | 374 s | 370.6 s | 199.8 s (1.85x) |
| OpenTitan hello | 2.15 s | 2.14 s | 11.5 s |
| VeeR-EL2 default dhry | 35.80 s | 35.68 s | 49.6 s (0.72x) |
