# v9-o0hot: nothing that runs every clock in a low-opt crate; -O3 hot crates and `-x86-cmov-converter=false` by default (EH2 dhry_mt -6.8 %, cmark_mt -6.5 %, EH1 -7.8 %)

Lane v9-o0hot (2026-11-17), branch `lane/v9-o0hot` from ee249645. CPUs 0-3,16-19: builds on 0-2,16-18, every measurement on CPU 3 (19 idle), `perf stat`
`cycles:u` / `instructions:u` / `branch-misses:u`, models interleaved, min of 3-5 rounds, stdout md5 equal in every row (base = o3 = cmov = default). Every model is the
harness build (`tools/bench/rtlmeter_carc.py`, `NATIVE_ONLY=1 RTLMETER_COMPAT=0`, EH1/EH2/Servant testbench substitution as in `tools/bench/v9/sweep.py`), trained on `hello`
by the self-profile (every `native.build.log` has `self-profile: instrumented build ..s, training 0.1-0.4s (3-5 profile file(s)), merge+profile build ..s`). Each model
was built once per variant and kept.

## 0. Result (three commits)

1. `97972794` the model class (`impl VerilatedModel`, the Rust-testbench API) reaches the kernel through out-of-line hot functions; 2. `3a94a579` -O3 hot crates up to 128 MB of
source and `-C llvm-args=-x86-cmov-converter=false` by default. Reducer for 1: a Rust testbench, `CARCILATOR_SPLIT_MIN=1` (the model class lands in a cold crate), 800 k evals:
0.123 s against 0.177 s with `CARC_NO_MODEL_KERNEL_FNS=1` (3 pairs, identical each time), -30 % per `eval()`.

Default build (no env) against the previous default, cycles G, min of 3-5 interleaved runs (`mm.py`), instructions identical to the explicit variants:

| workload | base cycles | new | change | instr base -> new |
|---|---:|---:|---:|---:|
| **EH2 dhry_mt** (1000) | 26.680 | **24.875** | **-6.8 %** (the same models over 5 rounds: base 26.669, o3+cmov 24.997 = -6.3 %) | 67.854 -> 63.525 G |
| **EH2 cmark_mt** (2) | 77.949 | **72.890** | **-6.5 %** | 190.135 -> 180.510 G |
| **EH1 dhry** (1500) | 11.746 | **10.825** | **-7.8 %** | 34.040 -> 32.970 G |
| C906 cmark (1) | 12.925 | 12.299 | -4.8 % | 28.558 -> 28.388 G |
| E203 nodelay dhry (6000) | 30.534 | 29.935 | -2.0 % | 95.565 -> 94.855 G |
| BlackParrot 1x1 cmark (2) | 31.315 | 31.150 | -0.5 % (medians +0.3 %: equal) | 77.676 -> 77.181 G |
| OpenPiton 1x1 dhry (3000) | 50.219 | 50.442 | +0.4 % (medians +0.2 %: equal; o3+cmov build) | 148.894 -> 146.562 G |
| E902 cmark (2) | 7.428 | 7.439 | +0.1 % (o3+cmov build) | 22.683 -> 22.532 G |
| Vortex mini saxpy (1) | 38.848 | 38.852 | 0.0 % (o3+cmov build) | 82.763 -> 81.721 G |
| Servant qerv dhry (8000) | 161.355 | 161.273 | -0.1 % (o3+cmov build) | 608.618 -> 603.320 G |

EH2 against Verilator (21.229 G / 78.675 G cycles, eh2b): dhry_mt 1.26x -> 1.17x, cmark_mt 0.99x -> 0.93x. Build time is unchanged: instrumented + profile build, base -> -O3 + cmov
(s): EH2 107+105 -> 110+110, BlackParrot 166+149 -> 161+146, EH1 69+75 -> 73+76, E902 99+77 -> 107+82, Vortex 114+88 -> 90+91, OpenPiton 1x1 109+107 -> 113+112, C906 (102 MB)
122+210 -> 188+190, Servant 20+20 -> 13+19.

## 1. The audit (item 1): which steady-state code lives in a low-opt crate

Method: `perf record -e cycles:u -F 2999` of the previous default's model on the measured test, `perf report --sort sym`; the v0-mangled symbol ends in the crate that
instantiated (generic) or defined it (`...5n_c16`), mapped to the `opt-level` of that crate in the generated `Cargo.toml` (`CARC_GEN_ONLY=1` rebuilds the manifest without building).
`audit.py` (scratch) prints cycles by crate and level.

| design / test | crates at -O0 (share of cycles) | crates at -O1 | rest |
|---|---|---|---|
| EH2 dhry_mt (17 crates, c1 c3 c16 at -O0) | **0.02 %** (c16: `Kernel::new` start-up instantiations) | none | all -O2 |
| OpenPiton 1x1 dhry (19 crates, c1 c3 c5 c18 at -O0) | 0.00 % (a 15 us run shows 0.46 % `pop_actives` closure / `RawVec::drop`: `Kernel::new` start-up, gone in the long run) | none | all -O2 |
| BlackParrot 1x1 cmark | none | **5.0 %** (the four-state unit bodies `u*_s`, `shs*`: crates c1, c2) | -O2 |
| EH1 dhry | none | 1.8 % (c1, c2) | -O2 |
| E902 cmark | none | 2.9 % (c1, c2) | -O2 |
| Vortex mini saxpy | none | **16.4 %** (c1 15.0, c2 1.4) | -O2 |
| Servant qerv dhry | one crate, -O2 | | |

So after v9-eh2b the scheduler is clean on the split designs. What the audit found:

* **The model class had the same bug `real_main` had.** `impl VerilatedModel for V<top>` is start-up code, so a split design (>= 64 MB, a cold crate at -O0) instantiates there
  every generic `Kernel<World>` method its `eval_step` names: `eval_timed`, `run_preponed`, `end_step`, `notify_u`/`watched` (per input change), `run_finals`, `next_time`. Every `eval()` of
  a Rust testbench ran the scheduler unoptimised. Fix: `model.rs` emits `#[inline(never)] fn eval_kernel`, `preponed_kernel`, `notify_input`, `finals_kernel`, `next_time_kernel`
  (both templates, `KERNEL_ENTRIES`), none a start-up name, so the packer puts them in a hot crate. `CARC_NO_MODEL_KERNEL_FNS=1` restores the old shape. The audited designs
  all run the SV testbench through `real_main`, so this class does not show in their profiles; it is the Rust-testbench path.
  Tests: `crates.rs::tests::the_model_class_eval_entries_are_hot_although_the_class_is_cold` (the model class stays cold, the entries land in a hot crate),
  `tests/model_tb.rs::the_model_class_reaches_the_kernel_through_hot_functions` (the generated `impl VerilatedModel` names none of the generic kernel methods and calls `eval_kernel`;
  the testbench still passes), `rust_testbench_drives_static_model`, `shared_tb`, `regions`, `activity`, `driver_main` green.
* **The O1 four-state crates (`XS_CRATE_OPT = 1`) are a real share of the cycles (Vortex 16 %), but -O2 does not buy anything.** Negative experiment (`CARC_XCRATE_OPT=2`, same build time):
  Vortex -1.0 %, BlackParrot 0.0 %, EH1 +0.8 %, E902 +0.3 % (instructions within 0.1 %): the slow-path bodies are straight-line `BitVec` calls, there is nothing for -O2 to remove. Not landed.
* `static_eval` and `BinaryHeap<Timed>` (v9-eh2b's two leftovers) are not in an -O0 crate any more in any audited design (EH2: the -O0 crate c16 is 0.02 %).
* `carcilator_rt` (prebuilt, -O2, no profile) holds 0.3-1.4 % of the cycles of these designs; not a low-opt crate.

## 2. The codegen flags across designs (item 2), all models trained on `hello`

Cycles G (min of 3-5 interleaved rounds) and the change against the base (the previous default); `o3` = `CARCILATOR_SPLIT_OPT=3`, `cmov` = `RUSTFLAGS=-C llvm-args=-x86-cmov-converter=false`.

| design, test | base | cmov | o3 | o3 + cmov |
|---|---:|---:|---:|---:|
| EH2 dhry_mt 1000 (5 rounds) | 26.669 | 25.664 (-3.8 %) | 25.178 (-5.6 %) | 24.997 (-6.3 %) |
| EH1 dhry 1500 | 11.747 | 11.491 (-2.2 %) | 11.311 (-3.7 %) | 10.943 (-6.8 %) |
| BlackParrot 1x1 cmark 2 | 31.276 | 31.025 (-0.8 %) | 31.362 (+0.3 %) | 31.301 (+0.1 %) |
| E902 cmark 2 | 7.428 | 7.507 (+1.1 % min, medians +0.1 %) | 7.406 (-0.3 %) | 7.439 (+0.1 %) |
| Vortex mini saxpy 1 | 38.848 | 38.764 (-0.2 %) | 38.812 (-0.1 %) | 38.852 (0.0 %) |
| Servant qerv dhry 8000 | 161.355 | 160.585 (-0.5 %) | 160.944 (-0.3 %) | 161.273 (-0.1 %) |
| OpenPiton 1x1 dhry 3000 (7 rounds) | 50.219 | | | 50.442 (+0.4 %, medians +0.2 %) |
| C906 cmark 1 (not in the brief) | 12.925 | | | 12.299 (-4.8 %) |
| E203 dhry 6000 (not in the brief) | 30.534 | | | 29.935 (-2.0 %) |

Instructions (G): EH2 67.854 -> 63.525 (-6.4 %, o3), cmov alone +0.06 %; EH1 34.040 -> 32.970 (-3.1 %); BlackParrot 77.676 -> 77.181 (-0.6 %); Vortex -1.3 %; Servant -0.8 %; OpenPiton -1.6 %.
Branch misses: EH2 0.069 -> 0.050 G (-28 %) with both, EH1 0.039 -> 0.019 G, the others 0 to -7 %.

* **`-x86-cmov-converter=false` is never slower beyond noise** (E902's +1.1 % is the min of four; its four runs overlap the base's: medians 7.544 vs 7.534) and wins on EH2, EH1, BlackParrot, Servant. Default on
  (`CARC_CMOV_CONVERTER=1` keeps LLVM's pass; a caller's own `x86-cmov-converter` flag wins).
* **-O3 wins where the instruction count falls (EH2 -6.4 %, EH1 -3.1 %: the SLP-vectorised lane compares of the VeeR clusters) and costs BlackParrot 0.3 % (+1.3 % at the median, v9-eh2 had +1.2..2.3 %)**; together with
  cmov BlackParrot is equal to the old default (31.301 vs 31.276 min, equal medians), so the pair is "not slower anywhere beyond noise" against the **old default**, which is the brief's rule. Against cmov alone BlackParrot loses
  ~0.8 % and EH1 / EH2 gain 4.8 % / 2.6 %. No static property that separates them was needed; the one that would is the instruction reduction itself (BlackParrot -0.6 %: no vectorisable lane logic).
* **The default is both, for designs up to 128 MB of generated source** (`HOT_O3_MAX_BYTES`; EH2 at 89 MB and C906 at 102 MB are the biggest measured; build time is unchanged at every size). A bigger split design (OpenPiton 4x4 at 322 MB, ...) keeps -O2: -O3 was
  not built or measured there. The one-crate manifest takes the same level (`CARCILATOR_SPLIT_OPT` now also overrides it, `CARC_NO_O3=1` returns to -O2). The crates that hold a function of >= 384 KB stay at -O1 and the
  huge ones at -O0 as before.
* The default builds (no env; `eh2_def`, `eh1_def`, `bp_def`) reproduce the explicit o3+cmov models: same instruction counts to the digit, EH2 24.875 vs 24.705 G, EH1 10.825 vs 10.819 G.

Tests: `lib.rs::unroll_tests::the_cmov_converter_is_off_unless_the_caller_names_it`, `hot_crates_are_o3_up_to_the_measured_size`. Gates: `cargo fmt --all --check`, `cargo clippy --release -p carc-codegen-native --all-targets -- -D warnings`
clean; `cargo test --release -p carc-codegen-native --lib --test codesz --test driver_main --test model_tb --test split --test static_path` (132 + 2 + 5 + 2 + 2 + 127 passed);
`CARC_XB_CHECK=1 cargo test --release -p carc-codegen-native --test xspec`: 249 passed, 0 failed, 2 ignored (2319 s).

## 3. What is left

* The O1 four-state crates are 5-16 % of the cycles of the designs that run the slow path; at -O2 they are no faster, so the lever there is fewer slow runs (v9-xfield, v9-xfgate), not the opt-level.
* The -O3 / cmov data for split designs above 128 MB is missing; extend `HOT_O3_MAX_BYTES` after one OpenPiton 4x4 / NVDLA build comparison.
* EH2 is at 1.17x (dhry_mt) of Verilator; the ~1.1 MB 99 % hot set (v9-eh2b section 1) is untouched.
