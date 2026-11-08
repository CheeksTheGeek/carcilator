# v8-vx2: Vortex mini sgemm against Verilator, instructions and cycles

Lane v8-vx2, branch `lane/v8-vx2` from main 52d7951. CPUs 6-11, everything under `/mnt/ssd/carc-lanes/v8-vx2`.
Start (harness, `tools/bench/rtlmeter_carc.py`, stdout identical to Verilator): Vortex mini sgemm 34.5 s CPU against
Verilator's 24.06 s, 1.43x. The docs v8-nvdla5 and v8-memo named in the brief are not in 52d7951 (they live on
`lane/v8-nvdla5` and `lane/v8-memo`); they were read with `git show`.

## 1. Diagnosis against Verilator (before any change)

Reducer: `+iterations=1` (1.4 M simulated cycles). Ours = the 52d7951 default build; Verilator = the RTLMeter `Vsim`
(`compile-0/obj_dir/Vsim`). `perf stat -e ...:u`, ours on CPU 7 and Verilator on CPU 8 at the same time, one run each
(instruction counts are deterministic, cycles move by +-1.5 % between runs). Script `prof.sh`.

| `+iterations=1` | ours | Verilator | ratio |
|---|---:|---:|---:|
| instructions | 105.07 G | 83.44 G | **1.26** |
| cycles | 42.63 G | 29.22 G | **1.46** |
| IPC | 2.46 | 2.86 | 0.86 |
| instructions per simulated cycle | 75 K | 60 K | 1.26 |
| `ex_no_retire.load_not_complete` (cycles nothing retires, a load incomplete) | 13.8 G (32 %) | 6.7 G (23 %) | 2.05 |
| `ex_no_retire.empty` (window empty: front end) | 3.3 G (8 %) | 1.0 G (3 %) | |
| dispatch slots with no op from the front end (share of 6 x cycles) | 40 % | 42 % | **equal** |
| L1i misses (per instruction) | 6.64 G (0.063) | 8.74 G (0.105) | **fewer** |
| L1d misses that hit L2 (`ls_dmnd_fills_from_sys.local_l2`) | **913 M** | 79 M | **11.6** |
| loads / stores dispatched | 20.95 G / 14.77 G | 21.42 G / 15.14 G | equal |
| store-to-load interlock (`ls_bad_status2.stli_other`) | 2.52 G | 0.62 G | 4.0 |
| branch mispredicts (`ex_ret_brn_misp`) | 141 M | 49 M | 2.9 |
| L1 dTLB misses | 7.9 M | 0.4 M | |

Reading:

* **We lose on both**: instruction count (1.26x) and IPC (0.86x). Neither is the front end (code fetch is not the
  NVDLA problem here: L1i misses per instruction are lower than Verilator's, the front-end-starved share equals
  Verilator's). The stall is in **loads**: the same number of loads and stores as Verilator, but 11.6x the L1d misses
  and 4x the store-forwarding failures.
* The state is 113.5 KB (`size_of::<D0>()`; wide values 44 KB, `g3`) against a 32 KB L1d: every simulated cycle
  sweeps most of it. IBS memory samples (`perf record -e ibs_op/cnt_ctl=1/ -d`, data addresses mapped to the groups
  of the state struct with `setarch -R`): **group `g3` (the wide values, 50 KB) takes 21 % of all memory ops and 49 %
  of the L1d misses**, the stack 41 % of the ops and 12 % of the misses, `g1`/`g2`/`g0`/`g4` 4-7 % each.
* Hot code (cycles, `perf record -e cycles:u`, ours): 76.5 % in the generated binary, **23.4 % in libc**, and all of
  that libc time is one function, `__memcmp_evex_movbe` (IP 0x17250d and neighbours, the `kmovd` after the
  `vpcmpnequb` of the first 32 bytes). It is called from the comb clusters `dc*` (most), `crun0`/`crun1` and `ccm0`:
  `[u64; N] != [u64; N]` change detection of wide values (`b = s.v; unit(s); s.v != b`) compiles to a `bcmp` call for
  N >= 8. The samples land there because it is the first reader of data that was just written by 8-byte stores
  (store-forward failure of the 32-byte load) or sits in L2 (L1d miss).
* By category (IBS ops, precise): comb clusters `dc*` 67 %, clocked dispatch `crun0/1` 14.3 %, event kernel 4.3 %,
  `static_eval`/`dirty_scan`/`run_dirty`/`dw*`/`ccm*` about 5.5 %. The profile is flat inside each category (the top
  cluster is 1.5 %; the top `crun` instruction 1.5 %), so no function owns the excess.
* Mispredicts by function (samples of `ex_ret_brn_misp`): clusters 44 %, `crun` 29 % (the `match b` jump per arm),
  libc memcmp 21 % (its length branches).
* Stall split of the 13.4 G cycle gap: about 7 G is `load_not_complete` above Verilator's, which the 834 M extra L1d
  fills (at ~8 cycles each, partly overlapped) account for; the rest is the 21.6 G extra instructions at IPC 2.5.


## 2. What each lever is worth (Vortex mini sgemm `+iterations=1`, one generated crate, same source, flags only)

The generated crate of the O2 default build (`exp1/`, 15.9 MB) rebuilt with different `RUSTFLAGS`/profile; 37 s per
build; instructions are exact, cycles move by +-1.5 %; stdout md5 identical in every row. Script `expb.sh` (not kept: a
loop around `cargo build` + `perf stat`).

| build | instructions | cycles | `stli_other` |
|---|---:|---:|---:|
| default (opt-level 2) | 105.06 G | 41.7-42.2 G | 2.53 G |
| `[u64; N] != [u64; N]` rewritten to an inline xor-or (445 of 650 sites) | 104.48 G | 41.5 G | 2.1 G |
| `-C llvm-args=-max-loads-per-memcmp=64` (every `bcmp` of a wide value expanded inline) | 103.63 G | 40.7-41.6 G | 1.9 G |
| `-C target-feature=+slow-unaligned-mem-16` | 107.15 G | 44.0-44.3 G | 2.1 G |
| `-C target-cpu=x86-64-v3` / `znver4` | 96.17 G / 92.79 G | 40.5 G / 41.2 G | 2.4 G |
| group structs `align(64)` | 103.6 G | 41.2 G | 1.95 G (L2 fills unchanged: 929 M) |
| fusion locals up to 4096 bit (`CARC_FUSE_MAX_BITS`, not kept) | 104.63 G | 41.4 G | |
| **opt-level 3** | 87.88 G | 37.2 G | 1.9 G |
| `-C llvm-args=-unroll-threshold=300` | 90.59 G | 37.9-38.4 G | 2.45 G |
| `-unroll-threshold=600` | 75.62 G | 34.6 G | 2.5 G |
| **`-unroll-threshold=1000`** (= 1200) | **74.80 G** | **34.7-35.1 G** | 2.5 G |
| `-unroll-threshold=5000` | 72.11 G | 33.8-34.1 G | 2.4 G |
| `-unroll-threshold=1000` + `-max-loads-per-memcmp=64` | 73.45 G | 34.7 G | 1.9 G |

* The memcmp theory of section 1 (23 % of the cycles) was real as a symptom, not as a cause: replacing 445 of its 650
  call sites or inlining all of them moves cycles by 1.5 %, the stall just lands on the next reader of the same data.
* **Opt-level 3 is the lever, and inside it the loop unroller**: `-unroll-threshold` alone (O2 keeps 150, O3 uses 300)
  reproduces it, and 600-1200 gets far more than O3. The generated wide-value helpers (`w_sel`, `w_ins`, `w_and`,
  `w_xor`, `w_shl`, `w_shr`, ... in the prelude of the generated crate) are `for i in 0..N` loops over `[u64; N]` with
  a constant `N`; at threshold 150 most stay loops over a stack array (every limb through memory, a branch per
  limb, and a wide value written limb by limb then copied as one vector load fails store forwarding); fully
  unrolled, SROA keeps the array in registers. The binary size does not change (5.59 MB -> 5.59 MB).
* **Why not opt-level 3** (tried first, commit e8b0b38, replaced in 921e5e5): XuanTie-E902 cmark loses 0.7 %
  (1287.506 -> 1296.353 G instructions, cycles +1.3 %); EL2 gains 2.7 %. E902 has no wide values: `-unroll-threshold=300`
  on its source gives 1287.506 G, to the instruction.
* The L1d capacity misses (913 M fills, the other half of the cycle gap) are not touched by this: after the change
  the instruction count is below Verilator's but IPC is still 2.2 against 2.9 (section 4).

## 3. Changes

| commit | change | switch | test |
|---|---|---|---|
| cf5326c, fixed in the last commit | the commit dispatch `ccm*` writes the commit line of a register that several units of one arm each write (the slice-writer pipeline stages) once instead of once per unit (v8-vx's lead: `v11346 = n11346` four times in arm 34) | `CARC_NO_ARM_DEDUP=1` | `tests/vx2_wide.rs::an_arm_commits_a_shared_register_once`: red with the switch (the arm repeats `s.v1 = s.n1;` four times), green without; native == interpreter |
| 921e5e5 | a design that stays one crate (< 64 MB of source, `SPLIT_MIN_BYTES`) builds with `-C llvm-args=-unroll-threshold=1000`: the manifest carries a marker line, `carc_codegen_native::rustflags_for(workspace, existing)` adds the flag when it finds it (both cargo call sites: `lib.rs::build`, `carcilator/src/rust_run.rs`) | `CARC_NO_UNROLL=1`, `CARC_UNROLL_THRESHOLD=<n>` (0 = off); a caller's own `unroll-threshold` in `RUSTFLAGS` wins | `lib.rs` unit tests (marker only for a single crate, no marker for a split design or with the switch, the flag follows the marker, the caller's value wins); `tests/vx2_wide.rs::a_wide_slice_pipeline_equals_the_interpreter` (fpnew-shaped wide slice pipeline, native == interpreter under the flag). There is no behavioural red for a compiler flag: the flag is semantics-free (LLVM unrolling) and the whole native test suite now runs under it |

Not kept: the opt-level-3 rule (e8b0b38, above); fusion locals for variables wider than 128 bit (the locals census of
Vortex: 2133 locals of 4656 candidates, 2157 rejected because they leave their cluster; allowing wide ones
changed 105.06 -> 104.63 G).

## 4. Measurements (before = main 52d7951 default build, after = this branch, both rebuilt)

Exact `instructions:u` / `cycles:u`, `perf stat`, pinned, min of 2 (E902 1); the box carried other lanes' XiangShan and
NVDLA builds throughout, so cycles move by +-3 % (instructions do not). Output of every run equal (md5 of the non-`- `
lines) to the O2 build's; the harness also reports "stdout identical from Verilator".

| design / test | instr before | instr after | change | cycles before | cycles after | change | Verilator instr / cycles |
|---|---:|---:|---:|---:|---:|---:|---|
| **Vortex mini sgemm** (`+iterations=3`) | 315.154 G | **223.422 G** | **-29.1 %** | 125.2 G | **103.9 G** | **-17 %** | 250.40 G / 87.5-88.1 G |
| Vortex mini hello | 1.824 G | **1.322 G** | -27.5 % | 0.728 G | 0.626 G | -14 % | 2.412 G / 0.837 G |
| BlackParrot 1x1 dhry | 351.798 G | 330.048 G | -6.2 % | 143.2 G | 140.4 G | -2 % | |
| VeeR-EL2 dhry | 402.378 G | 389.048 G | -3.3 % | 131.6 G | 124.5 G | -5.4 % | |
| VeeR-EH1 hiperf dhry | 415.483 G | 413.503 G | -0.5 % | 135.6 G | 136.0 G | +0.3 % | |
| XuanTie-E902 cmark | 1287.506 G | 1287.506 G | **0 (exact)** | 439.9 G | 437.6 G | -0.5 % | |
| OpenTitan hello (split, flag not applied) | 15.747 G | 15.746 G | 0 | 6.59 G | 6.46 G | noise | |

(BlackParrot, EH1, EL2 and Vortex hello/sgemm "after" columns are the builds with the flag as `RUSTFLAGS` of the
pre-dedup binary for EL2/EH1/BP/hello, and this branch's binary for Vortex sgemm/hello `V2` and OpenTitan; the flag
string is identical, the only difference is the dedup: Vortex sgemm 224.376 G without it, 223.422 G with, -0.4 %.)

Harness (`tools/bench/rtlmeter_carc.py`, CPU seconds, Verilator's `Vsim` run back to back, stdout identical):

| | before | after | Verilator | ratio before -> after |
|---|---:|---:|---:|---|
| Vortex mini sgemm (full, `+iterations=3`) | 34.50 s | **28.27 s** | 23.86 s (24.06 before) | **1.43x -> 1.19x** |
| BlackParrot 1x1 dhry | 40.56 s | 38.97 s | 22.99 s | 1.76x -> 1.70x |
| VeeR-EL2 dhry | 35.88 s | 34.38 s | 49.6 s | |
| VeeR-EH1 hiperf dhry | 36.94 s | 36.72 s | 61.8 s | |
| XuanTie-E902 cmark | 119.77 s | 119.40 s | 168.0 s | |

Build time and memory (harness, single crate): EL2 38.3 s / 2394 MB -> 40.0 s / 2391 MB; EH1 53.3 / 4469 -> 52.0 / 4454;
E902 19.5 / 1426 -> 19.0 / 1441; BlackParrot 104.3 / 7088 -> 107.4 / 7160 (+3 %); Vortex 39.1 / 2491 -> 44.2 / 2483.

After this change Vortex sgemm executes **fewer instructions than Verilator (0.89x)** and loses on IPC alone
(2.15 against 2.86 for Verilator): the remaining cycle gap is the L1d misses (section 1: 913 M fills against 79 M,
the 113 KB state, 50 KB of it the wide values of `g3`).

## 5. Checks

* Scheduling-filter regress (`t_(order|latch|clk|gate|comb|always|delay|event|sched|loop|alw|assign|nba|timing|tri|strength|inout|net|wire)`,
  401 tests, `-j 4`, CPUs 6-11): interpreter 268 pass, **0 pass->fail** against `docs/regress-status-v2.tsv`
  (1 fail->pass); native 284 pass, **0 pass->fail** against `docs/regress-status-native.tsv` (1 fail->pass).
* `cargo test --release -p carc-codegen-native -p carc-analyze --no-fail-fast`: 548 passed, 1 failed:
  `typed::monitor_process_is_typed_and_equals_interpreter` failed once in the full run and passes alone (three runs,
  one with both new switches set); the test reads the process text after a run in a binary whose other tests set
  generation switches, and nothing in this lane touches process functions. Not investigated further.
* `cargo fmt --all --check` and `cargo clippy --workspace --exclude carc-passes --exclude carc-ast --exclude carc-emit
  --exclude carc-sched --all-targets --release -- -D warnings`: clean.

## 6. Not done, leads

* **L1d capacity** is now the whole gap on Vortex: the per-cycle sweep of the 113 KB state (the wide intermediate
  values leave their cluster in 2157 of 4656 fusion candidates and so live in `g3`). Smaller clusters' boundaries
  (more wide wires as locals) or a cheaper change-detect for wide outputs are the next lever; the 134-line-wide
  fuse-local experiment of section 2 did not move it because the candidates leave their cluster, not because of the
  128-bit rule.
* `-C llvm-args=-max-loads-per-memcmp=64` takes another 1.8 % of the instructions at `-unroll-threshold=1000`
  (73.45 G) and no cycles; not applied (other designs not measured).
* The unroll threshold is applied only to single-crate designs; split designs (OpenTitan, NVDLA, XiangShan) keep
  rustc's default. OpenTitan's Keccak wide loops may profit; its build is 4 min and was not tried.
* `target-cpu=x86-64-v3` takes 8.5 % of the instructions on Vortex (3.6 % of the cycles) but makes the binary
  machine-specific; users can already set `RUSTFLAGS`.
* A 16-byte vector load of a wide value just written by two 8-byte stores (store-forward failure, 4x Verilator's
  `stli_other`) remains in the cluster code that was not unrolled away.
