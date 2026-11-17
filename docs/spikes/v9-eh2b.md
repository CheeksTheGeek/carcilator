# v9-eh2b: the EH2 hot set re-measured, and the one lever it found -- the scheduler loop was running at opt-level 0 (EH2 dhry_mt -5 %, cmark_mt -8.5 % cycles)

Lane v9-eh2b (2026-11-17), branch `lane/v9-eh2b` from bca45494. CPUs 8-9,24-25: builds on 8,24 (and all four while nothing was measured), every measurement on CPU 9
(25 idle), `perf stat` `cycles:u` / `instructions:u` / `branch-misses:u` / `l2_cache_req_stat.ic_fill_miss` / `de_no_dispatch_per_slot.no_ops_from_frontend`, interleaved,
min of >= 3. Every build is the harness build (`tools/bench/rtlmeter_carc.py`, `NATIVE_ONLY=1 RTLMETER_COMPAT=0`, EH2/EH1 testbench substitution as in v9-eh2, self-profile
trained on `hello`; every build log says `self-profile: instrumented build ~128s, training 0.2s (4 profile file(s)), merge+profile build ~127s`). The md5 of our stdout equals
the md5 of the Verilator `Vsim` output (same harness-line filter) in every row that has a Verilator column. Scratch `/mnt/ssd/carc-lanes/v9-eh2b` (deleted at hand-back).

## 0. Result

One change, default on (`CARC_NO_RUN_KERNEL=1` at generation time restores the old form), commit ba714562:

| workload | base cycles G (min of 3) | new | change | base instr G | new | Verilator cycles G | ratio base -> new |
|---|---:|---:|---:|---:|---:|---:|---:|
| **EH2 dhry_mt** (1000) | 27.635 | **26.185** | **-5.2 %** (5 more pairs: 28.059 -> 26.762, -4.6 %) | 69.781 | 67.854 (-2.8 %) | 21.229 | 1.30x -> **1.23x** |
| **EH2 cmark_mt** (2) | 83.722 | **76.612** | **-8.5 %** | 197.102 | 190.135 (-3.5 %) | 78.675 | 1.06x -> **0.97x** |
| EH1 dhry (1000) | 8.093 | 7.969 | -1.5 % | 23.102 | 23.102 | 6.248 | 1.30x -> 1.28x |
| E902 cmark (2) | 7.389 | 7.388 | 0 | 22.680 | 22.683 | 10.969 | 0.67x |
| BlackParrot 1x1 cmark (2) | 31.299 | 31.310 | 0 | 77.710 | 77.676 | 23.684 | 1.32x |

Base for EH1/E902/BlackParrot is the same binary with `CARC_NO_RUN_KERNEL=1`; EH2's base is the unmodified bca45494 build. ic_fill_miss on EH2 dhry_mt 1.96 -> 1.66 G,
no-ops-from-frontend slots 79.1 -> 73.2 G. Nothing is slower. EH1, E902 and BlackParrot build `real_main` in the binary crate (`n_top/src/main.rs`, opt-level 2: no `cold` crate at -O0 in these manifests), so the
change only adds one `inline(never)` wrapper there: E902 and BlackParrot are equal, EH1's -1.5 % (instructions identical, branch misses -8 %) is code placement, not a different optimisation level. Exactness: the change moves where a generic function is instantiated; same source, same stdout (md5 cef31930 / 95466345 / c46fe858 / 23c8c812 /
6b2deecd equal base, new and Verilator).

### What it is

A split design (EH2 is 89 MB of generated source, 15 library crates) builds the crate that holds `real_main`, `make`, `start*` and the model class at opt-level 0 (`cold`
crates, `crates.rs`: they instantiate the drop glue of the whole `World`). `real_main` called `k.run(&mut w)`, and `Kernel<World>::run`, `run_inner`, `run_thread`, `settle`,
`pop_actives`, `tick_min`, `peek_time`, `exec_item`, `BinaryHeap<Timed>::pop`, `slice::Iter::next`, `atomic_store`... are generic over `World`: rustc instantiates them in the
crate that names them, so **the whole per-time-step scheduler of every split design was compiled at -O0** (`n_c16` in the EH2 build; 48 functions, 7 KB executed, 1.86 % of
the instructions of dhry_mt -- every one of them an O0 function call with stack traffic -- but -5 % of the cycles, because they run between every pair of cluster walks).
`design.rs` / `hier.rs` now emit `#[inline(never)] fn run_kernel(k: &mut Kernel<World>, w: &mut World) -> Exit { k.run(w) }`, and `real_main` calls it. `run_kernel` is not a
start-up name, so the packer (`crates.rs`) puts it in a hot crate after `World`, and the generic kernel functions are instantiated there at the design's opt-level (the
`--vpi` rewrite in `vpi.rs` patches the new call). After the change the instructions outside the cluster functions are 3 % (`binary_heap` 0.8 %, `run_dirty_go` 0.4 %,
`static_eval` (still in an O0 crate, runs every clock) 0.2 %, `xflip` 0.2 %).

Tests: `crates.rs::tests::the_scheduler_entry_is_hot_although_real_main_is_cold` (a split of a real_main + run_kernel fixture puts `run_kernel` in a non-cold crate and `real_main`
in a cold one), `tests/codesz.rs::the_scheduler_loop_is_named_by_one_hot_function` (generated source has the `#[inline(never)]` `run_kernel`, `real_main` calls it and no longer names
`Kernel::run`; native equals the interpreter), `rust_vpi_ports` (VPI path) still green, `driver_main` green. Gates: see section 4.

## 1. The hot set on bca45494 (item 1)

EH2 dhry_mt, LBR (`perf record -j any,u -e ex_ret_brn_tkn:u -c 10007`, `CARC_NO_HUGE_TEXT=1`, `setarch -R`, `+iterations=300`; the v9-eh2 method, `lbr_bytes.py`):

| | executed bytes | 64 B lines | 50 % of visits | 90 % | 99 % (bytes used in those lines) |
|---|---:|---:|---:|---:|---:|
| v9-eh2 (df97fb9e) | 1326 KB | 1448 KB | 272 KB | 795 KB | 1087 KB |
| bca45494 (with v9-cmp, v9-vx3) | **1295 KB** | 1420 KB | 274 KB | 796 KB | 1103 KB (1050 KB) |

v9-cmp did **not** grow EH2's hot set: executed bytes -2.3 % (the repeated compare tails sit behind the cold `xl` branch), instructions 72.09 -> 69.78 G (-3.2 %), cycles ~-2 %.
Line utilisation is 91.2 % (95-98 % in the hot lines): the layout is packed; the set is instruction bytes.

By function kind (executed KB / share of instructions, `perf record -e instructions:u`): `dw` (dirty walks with clusters inlined) 535 / 37.2 %, `dc` 314 / 27.3 %, `u_f` 98 / 11.3 %,
`cra` 155 / 5.5 %, `crun` 36 / 4.3 %; four-state slow path `dc_x` 55 / 2.3 %, `u_s` 53 / 4.2 %, `shs` 14 / 1.4 %, `fi` 8 / 0.3 %; everything outside the cluster functions 5.9 % (1.86 % of it was the
O0 scheduler, section 0). So 76 % of the instructions are the comb fast path, and the slow path is 8 %: it runs 63 distinct `dc_x` functions (51 of them visibly hot), 8 % of the
cluster runs.

By instruction kind (executed bytes, 311 k executed instructions in 1310 KB, 4.2 B per instruction): `mov` 370 KB, `and` 123, `movzx` 116, `or` 114, `cmp` 97, `jne` 61, `movabs` 50,
`test` 48. Stack traffic (spills of the huge `dw` functions) 121 KB (9 %), the X-presence guard of every cluster (`cmp byte [cx],0; jne`) 43 KB (6.1 k sites), the change marks
(`or qword [dm], r`) 15 KB, every access of the dirty bitmaps (`dm`) 62 KB, the dirty-walk tests 15 KB. **What runs every clock only because of four-state bookkeeping in the fast
path is about 100 KB (guard 43, flags and marks, the compare tail); the slow path is 130 KB.** The rest of the +320 KB over two-state's 974 KB executed is spread over the unit
logic itself (the cluster count doubles with the guard form, v9-fastfoot), which is why every static lever of v9-dwshape / v9-bpfoot / v9-xcompact measured null.

Bounds measured for the levers named in the brief (nothing built):

* **Per-hart sharing** (digit-stripped source of the 2357 `dc` functions, the upper bound of "same code modulo instance"): 33 % of the `dc` source is in a group of >= 2 equal bodies,
  only 7 % in groups of exactly two (what two harts could share); one copy per group leaves 74 %. v9-perdef measured that per-instance layouts make only 4 % of the executed blocks
  equal (strides differ), so the realistic bound is ~5 % of the comb bytes at a cost of one base register and an indirection: not tried.
* **Shorter state addressing** (the state is addressed `[rXX + disp32]`, 58 406 of 60 056 executed state references): a base pointer biased by 128 gives disp8 to a 256-byte window;
  the best window holds 6 076 references, 3 bytes each = **18 KB (1.4 %)**: not worth the layout contract.
* **Dirty-walk encoding** (`test imm; jcc` per cluster, `and`/`mov` clear, `movabs` for bits above 31): 62 + 15 KB, shared with two-state; a `tzcnt` loop would change the evaluation order. Not tried.

## 2. Experiments on the way (all on EH2 dhry_mt 1000, min of 3 interleaved unless noted, stdout md5 equal)

| variant | cycles G | instr G | branch miss G | ic_fill G | verdict |
|---|---:|---:|---:|---:|---|
| base | 27.635 | 69.781 | 0.071 | 1.956 | |
| **scheduler instantiated in a hot crate** (this lane's change) | **26.185** | 67.854 | 0.068 | 1.662 | **-5.2 %, landed** |
| `-C llvm-args=-x86-cmov-converter=false` (all crates) | 27.248 (5 pairs: 27.756 vs 28.059) | 69.818 | 0.060 | 1.73 | -1.1 .. -1.4 %, branch misses -15 %; **not adopted**: one design only, near the noise (28.45 in one draw); the select -> branch shape stays |
| `CARCILATOR_SPLIT_OPT=3` (hot crates at -O3) | 26.597 | 65.431 | 0.069 | 1.73 | -3.8 .. -4.3 % (min of 3 in two sets); instructions -6.2 % (`dc` -3.0 G, `u_f` -0.8 G, `u_s` -0.6 G: SLP-vectorised lane compares, e.g. `dc1611` 641 -> 225 instructions); text `dc` +14 %, `dw` +19 %. Still loses on BlackParrot (v9-eh2), so not default |
| -O3 + `cmov-converter=false` | 25.568 | 65.442 | 0.051 | 1.56 | -7.5 % (draws 25.57 / 26.02 / 26.07), branch misses -28 %; not adopted for the same reason as -O3 (BlackParrot) |

Two of my own measurement slips are worth keeping: a run started while a build held CPU 9 gave 31-50 G cycles (discarded, rerun), and the `nc` / first kernel builds used the
generator binary of the moment (the `hier.rs` template is the one EH2 uses; `design.rs` is the single-state one -- the first build only changed `design.rs` and showed no
change, which is how the second template was found).

## 3. What is left

* **-O3 and cmov-converter=false are additive with this change on EH2** (-O3 -4 %, +cmov -3 % on top, branch misses -28 %); both lose or are unproven somewhere else (BlackParrot at -O3,
  nothing measured for cmov-converter on the other designs). A per-design switch exists (`CARCILATOR_SPLIT_OPT=3`, `RUSTFLAGS`).
* Remaining non-cluster cost: `static_eval` (in an O0 "huge function" crate, 0.2 %, every clock), `BinaryHeap<Timed>` pop/push 0.8 %.
* The ~1.1 MB 99 % set is untouched: 1295 KB executed, comb fast path 947 KB against two-state's 850. The cliff (two-state's 741 KB fits, ours does not) needs ~300 KB out of
  the unit logic itself; bounds in section 1.

## 4. Gates

`cargo fmt --all --check` clean; `cargo clippy --release -p carc-codegen-native --all-targets -- -D warnings` clean; `cargo test --release -p carc-codegen-native --lib crates::tests`,
`--test codesz`, `--test driver_main`, `cargo test --release -p carcilator --test rust_vpi_ports` green; `CARC_XB_CHECK=1 cargo test --release -p carc-codegen-native --test xspec`: 249 passed, 0 failed, 2 ignored (2067 s).
