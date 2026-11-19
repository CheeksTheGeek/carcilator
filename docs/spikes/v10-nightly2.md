# v10-nightly2: the pinned nightly is the default toolchain for generated designs (with fallbacks)

Lane v10-nightly2, base 53d53dc0 (follows v10-nightly). Machine: CPUs 6,7,22,23, `CARGO_BUILD_JOBS=3`, harness flow of v10-nightly (`rtlmeter_carc.py`, `NATIVE_ONLY=1 ONLY_BUILD=1`, LRM default, trained on `hello`).

## 1. What changed

- `carc_codegen_native::PINNED_NIGHTLY = "nightly-2026-11-17"`: the pin, in ONE place.
- `rustc_toolchain()` (decided once per process, so instrumented build, profile build, runtime pool and design always agree):
  - `CARC_RUSTC_TOOLCHAIN=stable` or empty: stable, no warning. Any other value: that rustup toolchain, as before.
  - unset: the pin (`CARC_NIGHTLY_PIN` overrides it for one run) when `rustc -vV` under it runs, is a nightly, and ships `llvm-profdata` in its sysroot
    (`llvm-tools`); otherwise stable with ONE `%Warning` line that says how to install it.
  - unset and the generated source is larger than `NIGHTLY_MAX_BYTES` (128 MB, `CARC_NIGHTLY_MAX_BYTES`, 0 = no limit): stable, one notice (section 4).
- `find_profdata` already used the toolchain's own `llvm-profdata` when a toolchain is selected, so the profile always matches the compiler.
- `note_design_bytes` (called in `rust_run.rs` right after generation, before the plan and the first build) feeds the size rule.
- Tests: `selfprofile.rs` pins to LLVM 22's `llvm-profdata` in most tests, which reads stable's raw profile version only: `build_and_run_with` (and the sandbox test) now add `CARC_RUSTC_TOOLCHAIN=stable` when a profdata is pinned.
  New test `..._same_hash_by_default` (no env at all: nightly + its own tool). Result: selfprofile 16/16 (both crate-hash tests, the no-pool one, the nightly one and the default one), toolchain flag tests green.

## 2. Same design, nightly installed or not (default mode)

`def` = default (nightly picked), `stable` = `CARC_RUSTC_TOOLCHAIN=stable`, `bogus` = `CARC_NIGHTLY_PIN=nightly-1999-01-01` (not installed), `cap` = `CARC_NIGHTLY_MAX_BYTES=1`.
Wall s / CPU s / largest-process RSS MB / user instructions of the whole tree, G. Each variant built twice (stable, def, stable, def; pool warm for both).

| design | stable | def | difference |
|---|---|---|---|
| Servant qerv | 24.9, 25.4 / 55.8 / 499 / 254.7 | 23.2, 23.5 / 55.5 / 604 / 243.4 | wall -8 %, instructions -4.4 % |
| VeeR-EH1 | 144.7, 148.8 / 349, 319 / 3032 / 1742.7 | 129.8, 130.3 / 316 / 3066 / 1670.6 | wall -10.6 %, instructions -4.1 % |
| Vortex mini | 173.5, 172.0 / 417 / 3269 / 2147.5 | 155.4, 154.4 / 384 / 3286 / 2044.3 | wall -10.9 %, instructions -4.8 % |

- The two builds of each variant give a byte-identical `Vsim` (reproducible); `bogus` and `cap` give the SAME binary as `stable` (sha256 prefix 36da3c8911 on Servant) and print exactly one `%Warning` (bogus) / one notice (cap); `def` prints nothing.
- Run speed (`perf stat cycles:u`, CPU 7, min of 3 rounds, Servant dhry 1000, EH1 dhry 4000, Vortex saxpy 1): Servant 23.79 vs 23.74 (stable) G, EH1 28.84 / 28.96 vs 29.19 / 29.24 G (-1.2 %), Vortex 37.14 / 37.21 vs 37.93 / 38.01 G (-2.0 %). stdout (without `- ` statistics lines) is identical across all variants of a design (one md5 each).

## 3. A big design: NVDLA (two-state, `RTLMETER_COMPAT=two-state`, 462 MB of generated source in 76 crates; the four-state build is larger and took 2.35 h in v9)

| | stable (1.97.1) | nightly-2026-11-17 |
|---|---|---|
| result | pass, wall 3719 s (62 min), peak RSS 15.2 GB (the generator), 6.88 T instructions | **harness timeout at 9000 s (150 min)** |
| instrumented step, crate `n_c71` (5.3 MB, opt-level 1, `-C profile-generate`) | about 25 min | **more than 114 min** (one thread busy the whole time, 0.9 GB RSS: no memory problem, no ICE; a code-generation time blow-up) |

So the nightly does not OOM or ICE here, but it is at least 2.4x slower in total and several times slower on the pathological crate. Measured source sizes of the designs that gain 4-11 %: Vortex mini 31 MB, VeeR-EL2 37 MB, BlackParrot 1x1 50 MB (EH1 and Servant are smaller). Hence the size rule (section 1): above 128 MB of generated source the default stays stable. The cut is a guess between 50 MB (tested fine) and 462 MB (bad); C910, XiangShan, OpenTitan and Caliptra are untested on the nightly. Next step: find what in `n_c71` blows up (one function? the instrumentation?) and either report it upstream or change the pin; the size rule can then go.

## 4. Moving the pin (also in README.md, "Toolchain for generated designs")

Edit `PINNED_NIGHTLY`; install the toolchain with `llvm-tools`; gates: `cargo test --release -p carcilator --test selfprofile -- same_hash` (the profile must apply: same `-C metadata`; a new LLVM may change the raw profile version) and a run-speed spot check (cycles of one test on two designs against the old pin, identical stdout); and re-time the NVDLA instrumented step (`n_c71`) before raising `NIGHTLY_MAX_BYTES`.
