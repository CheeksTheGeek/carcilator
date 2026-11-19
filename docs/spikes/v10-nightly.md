# v10-nightly: the new parallel rustc front end for generated designs (-10 to -12 % build wall, -4 to -5 % instructions, run speed unchanged)

Lane v10-nightly, base 4e86f88b. Verdict: **worth proposing as the default for generated designs**, with one hard prerequisite (section 2: the profile tool must be the
nightly's own). Not flipped here: the switch is opt-in.

## 1. The switch

`CARC_RUSTC_TOOLCHAIN=<rustup toolchain>` (for example `nightly-2026-11-17`; installed here with `rustup toolchain install nightly-2026-11-17 --profile minimal`
plus `rustup component add llvm-tools`; rustc 1.102.0-nightly 5df8c02af, LLVM 23.1.5). The workspace's `rust-toolchain.toml` (1.97.1) is untouched and still builds
carcilator itself. With the variable set:

- every `cargo` the generator starts (`rust_run::cargo_build_pgo`, `carc_codegen_native::build`, the runtime pool build) gets `RUSTUP_TOOLCHAIN=<name>`
  (`carc_codegen_native::apply_toolchain`);
- the runtime pool key hashes `rustc -vV` of that toolchain (also run with the variable), so the nightly has its own pool entries and never shares one with the stable build;
- the front-end threads are `-Zunstable-options --jobs-frontend=<n>` instead of `-Zthreads=<n>` (`-Zthreads` is deprecated on that nightly); the thread-count choice
  (`CARC_RUSTC_THREADS`, `CARC_RUSTC_THREADS_MIN_MB`, the many-crates cap) is the same. "No threads" is emitted as `--jobs-frontend=1`, because the nightly's own default is 2;
- `llvm-profdata` is found in the sysroot of that toolchain (`llvm-tools`); the `PATH` fallback is skipped, because a tool of another LLVM cannot be trusted with its raw profile.

Tests: `carc-codegen-native` `toolchain_flag_tests` (two: stable gets `-Zthreads`, a selected toolchain gets `--jobs-frontend` and never the default), and
`selfprofile.rs::the_instrumented_and_the_profile_build_give_the_generated_crate_the_same_hash_on_a_nightly` (the crate-hash test run under the nightly, skipped when it is
not installed). Both green; the stable crate-hash test is still green.

## 2. Profile format compatibility (hard requirement): llvm-22 does NOT work

The nightly's LLVM 23.1.5 writes raw profile **version 11**; `/mnt/bulk/toolchains/llvm-22/bin/llvm-profdata` (22.1.8) reads 10:
`raw profile version mismatch: Profile uses raw profile format version = 11; expected version = 10 ... error: no profile can be merged` (checked on a 10-line program). So the
self-profile of a nightly build must be merged with the nightly's own `llvm-profdata` (component `llvm-tools`, 23.1.5), which `find_profdata` now does when the switch is set and
`CARC_LLVM_PROFDATA` is unset or empty. The profile-use build then accepts the merged profile (the hash test passes: same `-C metadata` in both builds, profile applied).
Any harness or test that pins `CARC_LLVM_PROFDATA` to llvm-22 must not do that together with the switch. Without the nightly's llvm-tools the self-profile is skipped with the
existing "no llvm-profdata" warning (normal build).

## 3. Build cost (harness flow: `rtlmeter_carc.py`, `NATIVE_ONLY=1 ONLY_BUILD=1`, LRM default `--binary`, trained on `hello`; CPUs 6,7,22,23 = 4 CPUs, `CARGO_BUILD_JOBS=3`; cold runtime pool per build; host load low, 4-12)

wall s / CPU s (user+sys of the harness build step) / peak RSS of the largest process MB / **user instructions of the whole tree, G (`perf stat -e instructions:u`)**.
`stable` = 1.97.1 with today's default `-Zthreads` (4 here; 3 for BlackParrot's many crates). `nj<N>` = nightly-2026-11-17, `CARC_RUSTC_THREADS=N`.

| design | stable | nj2 | nj4 | nj8 |
|---|---|---|---|---|
| Vortex mini | 176.9 / 429 / 3259 / 2146 | 159.9 / 370 / 3222 / 2044 | 155.5 / 383 / 3279 / 2044 | 156.5 / 383 / 3366 / 2044 |
| BlackParrot 1x1 | 301.0 / 598 / 5297 / 3351 | 273.5 / 577 / 5305 / 3198 | 266.2 / 605 / 5370 / 3199 | 266.4 / 604 / 5544 / 3199 |
| VeeR-EH1 | 148.8 / 333 / 3033 / 1742 (2 more: 145.6 / 347, 152.2 / 322) | 134.5 / 308 / 3012 / 1670 | 130.6 / 320 / 3089 / 1670 | 130.6 / 317 / 3186 / 1671 |
| VeeR-EL2 | 189.7 / 396 / 3482 / 2172 | 170.7 / 380 / 3476 / 2091 | 168.3 / 397 / 3577 / 2092 | 171.2 / 403 / 3683 / 2092 |
| Servant qerv | 25.4 / 56.3 / 498 / 255 | 23.3 / 55.4 / 608 / 243 | 23.4 / 55.4 / 606 / 243 | 23.4 / 55.3 / 606 / 243 |

- Wall: nightly is **-8 % (Servant) to -12 % (Vortex, BlackParrot)** against today's stable at the same 4 CPUs.
- Instructions (load independent): **-3.7 % (EL2) to -4.8 % (Vortex), -4.4 % on Servant**. Servant's crates are under the 2 MB threshold, so there the nightly runs with ONE front-end thread
  (`--jobs-frontend=1`) and still saves 4.4 %: most of the gain is the newer rustc/LLVM itself, not the parallel front end.
- CPU seconds: -11 % Vortex, about equal elsewhere (the CPU-seconds of a run move +-5 % with SMT sharing; the instructions are the reliable number).
- Threads 2 / 4 / 8 on a 4-CPU box: **no difference** in wall or instructions (nj2 is within 1-3 % of nj4 and sometimes the fastest). The back end (LLVM) dominates and the machine has 4
  CPUs, so this experiment cannot show scaling beyond 4; the blog says scaling falls off above about 8. 2 threads (the nightly's own default) is enough here.
- Memory (largest process RSS): +1 % per doubling on average, nj2 -> nj8: Vortex 3222 -> 3366, BlackParrot 5305 -> 5544, EH1 3012 -> 3186, EL2 3476 -> 3683 MB (about +4-6 %);
  nightly nj2 vs stable: within +-1 % on the big designs, +22 % on Servant (498 -> 608 MB, irrelevant in size). Nothing near the 40 GB slice.

## 4. Run speed and output

Same test per design on CPU 7 (23 idle), `perf stat cycles:u`, min of 3 rounds interleaved across variants, scaled tests (Servant dhry 1000, EH1 dhry 4000, EL2 dhry 2500, Vortex saxpy 1,
BlackParrot dhry 2000): cycles G, difference to stable.

| design | stable | nj2 | nj4 | nj8 |
|---|---|---|---|---|
| Servant | 23.80 | 23.68 (-0.5 %) | 23.75 (-0.2 %) | 23.68 (-0.5 %) |
| VeeR-EH1 | 29.19 (second stable build 28.42) | 29.08 (-0.4 %) | 29.18 (0 %) | 29.12 (-0.2 %) |
| VeeR-EL2 | 18.16 | 18.14 (-0.1 %) | 18.07 (-0.5 %) | 18.07 (-0.5 %) |
| Vortex mini | 37.63 | 37.15 (-1.3 %) | 37.22 (-1.1 %) | 37.24 (-1.0 %) |
| BlackParrot 1x1 | 22.86 | 22.35 (-2.2 %) | 22.66 (-0.9 %) | 22.71 (-0.7 %) |

No design is slower (the spread of two stable builds of EH1 is 2.6 %, so everything here is noise-level or better). Run instructions are equal or 0.7-1.5 % lower. stdout (without the `- ` statistics lines) is
identical to the stable build's for every design and variant (one md5 per design).

## 5. Reproducibility (the blog's caveat)

Same toolchain, same flags, same build path, built twice: **byte-identical `Vsim`** for every design: Servant nj4 x2 and stable x2, EH1 nj4 x2 / nj8 x2 / stable x2, EL2 nj4 x2, Vortex nj4 x2,
BlackParrot nj4 x2 (sha256 equal). Different thread counts give different binaries with the same instruction counts: `-C metadata` hashes the rustflags (`--jobs-frontend=N`), which changes symbol
names; not a front-end non-determinism. (Binaries built under different build directories differ, as for stable: the first Servant series was built in per-tag directories; the compared pairs share a directory.)

## 6. Proposal

Make the nightly the default toolchain for GENERATED designs once (1) the pinned nightly and its `llvm-tools` are installed by the build setup (a missing toolchain must fall back to the stable
path with a warning, not fail), and (2) the self-profile always uses the matching `llvm-profdata` (done here). Expected effect: -10 % build wall, -4 % build instructions, run speed unchanged,
byte-reproducible. Risks: the pin must move deliberately (a nightly can change generated-code speed or the profile format; the crate-hash test and a run-speed spot check are the gates), and
nightly rustc ICEs on 100 MB crates have not been exercised beyond the four big designs and Servant here (XiangShan, C910 and NVDLA untested).
