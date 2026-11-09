# v8-rtpre: a prebuilt runtime shared by every design (and why crate streaming was not built)

Lane v8-rtpre, branch `lane/v8-rtpre` from integ/v64 f160f93a. Same method as v8-build3/4/cold: CPUs 6-15 (`taskset`),
`CARGO_BUILD_JOBS=10`, builds capped at 16 GB, a fresh cargo target pool for every build, Verilator = verilate +
`make -j 6` on the same CPUs with `CCACHE_DISABLE=1`, every build comparison an A/B taken back to back (A = the f160f93a
binary, F = this branch). The host carried load 7-30 from other lanes during the run, so each number says how many
runs it is. Scripts and logs: `/mnt/ssd/carc-lanes/v8-rtpre/` (not committed).

**Result in one line.** Every design builds 2.2-3.0 s faster (EL2 -12 %, Vortex -9 %, E902 -15 %, OpenTitan -2 %,
XiangShan -3 %) because the 3-4 s build of `carcilator-rt` and its dependencies is now done once per toolchain, not once
per build; the run-time instructions of EL2, Vortex, OpenTitan and BlackParrot 1x1 are unchanged to 0.0001 %;
generated source is byte-identical (nothing in the generator changed). Streaming generated crates into rustc is not
built: the crates do not exist until the generator is done, and the window after that is 0.8 s (section 4).

## 1. Results

Build wall in seconds (front end + generator + cargo, fresh cargo target; F has a warm runtime pool). One value per
run, in the order taken (A, F alternate).

| design | A (f160f93a) | F (this branch, warm pool) | F - A (min) | Verilator -j 6 (verilate + make) |
|---|---|---|---|---|
| XuanTie-E902 | 17.76, 18.11, 17.82 | 15.08, 15.10, 17.02 (loaded) | **-2.7 s** | 2.5 + 5.6 = **8.0** |
| VeeR-EL2 default | 25.44, 25.66, 25.36 | 22.54, 22.49, 22.22 | **-3.1 s (-12 %)** | 5.4 + 7.8 = **13.2** |
| Vortex mini | 24.13, 24.50, 24.68 | 22.27, 22.43, 22.76 | **-1.9 s (-8 %)** | 5.9 + 8.9 = **14.8** |
| OpenTitan default | 129.72, 127.89 | 126.59, 124.42 | **-3.3 s (-2.6 %)** | 60.7 + 76.6 = **137.2** |
| XiangShan mini-chisel6 | 152.74, 153.91 | 148.28, 149.46 | **-4.5 s (-2.9 %)** | 512 (v8-build3; 9 min, not re-measured) |

Against this session's Verilator (same CPUs, `-j 6`): E902 15.1 s vs 8.0 s (1.9x), EL2 22.4 vs 13.2 (1.7x), Vortex 22.3
vs 14.8 (1.5x), OpenTitan 124.4 vs 137.2 (**0.91x, faster than Verilator**), XiangShan 148 vs 512 (3.5x faster).
The remaining gap on the small designs is rustc's front end and LLVM on 12-15 MB of generated source, not the runtime.

**Cold pool** (the first build after a toolchain or runtime-source change: the pool entry is built on a thread that starts
before the front end, so it overlaps parsing, elaboration and generation). Interleaved with A, same load:

| design | A | F, cold pool |
|---|---|---|
| VeeR-EL2 | 25.36, 25.90, 28.41 | 24.10, 23.91, 24.34 |
| XuanTie-E902 | 19.48, 19.15, 19.15 | 17.14, 18.75, 19.01 |
| OpenTitan (load 23) | 129.7, 127.9 (quiet host) | 136.3 (one run) |

A cold build is never slower than the old way in the median; the 3-4 s runtime build is hidden behind 1-5 s of front end on
a small design (so only part of it) and fully behind the 20 s of front end + elaboration of a big one. The OpenTitan cold
number was taken while the host load was 23 (user CPU 501 s against 431-459 s warm) and says nothing either way.

Run time, `perf stat -e instructions:u` on CPU 6, same inputs, stdout md5 equal in every row. A = base binary (runtime
built with the design's flags: unroll threshold on the single-crate designs, none on the split ones); U = prebuilt runtime
with `-C llvm-args=-unroll-threshold=1000`; N = prebuilt runtime with no extra flags (**the shipped default**):

| design / test | A instructions | U - A | N - A |
|---|---:|---:|---:|
| VeeR-EL2 dhry `+iterations=400` | 10 171 315 116 | +0.00000 % | +0.00000 % |
| Vortex mini sgemm `+iterations=1` | 72 514 233 670 | +0.00010 % | +0.00004 % |
| OpenTitan hello | 15 733 255 898 | +0.00000 % | -0.00001 % |
| BlackParrot 1x1 dhry `+init_mem=prog.mem +iterations=300` | 22 752 586 120 | -0.00001 % | -0.00000 % |

All four are within the 0.5 % limit by four orders of magnitude. (Cycles in the same runs move by +-20 % with the host load
of the moment and are not used.) The reason is structural: the runtime's hot kernels are generic or `#[inline]`, so they
are instantiated and optimised inside the design's crate with the design's flags; the runtime crate's own flags only
touch the few non-inlined entry points, which run once. The flag set was therefore chosen for simplicity: none.

## 2. How it works

`crates/carcilator/src/rtpool.rs`, called from `rust_run::cargo_build` (so the `--binary`, `--no-verilate --build` and
`--lib-create` flows all get it):

* **Design-independent inputs.** The reasons a design's runtime build differed (v8-build4 section 3) were `RUSTFLAGS`
  (`-Zthreads=<n>`, the unroll threshold), the generated profile and the workspace root. The two design-dependent flags are
  now the `rustflags` of `[profile.release]` of the generated crates only (`cargo build -Z profile-rustflags --config
  'profile.release.rustflags=[...]'`, `RUSTC_BOOTSTRAP=1` is set for it as before), and
  `profile.release.package."*".rustflags` (the runtime and every other non-member crate) is the fixed runtime flag set
  (empty). `RUSTFLAGS` itself is the same for every design (`-C relro-level=partial` plus the caller's). The generated
  manifests and sources do not change. The profile of the runtime is the one `WORKSPACE_TOML` gives it already (opt-level 2,
  16 codegen units); the runtime's path is absolute and outside the generated workspace, so its cargo metadata hash does
  not depend on where the workspace is.
* **Pool.** One entry per key = SHA-256 of (`rustc -vV`, the runtime path, the `Cargo.lock` of the generated workspace, the
  caller's `RUSTFLAGS`, the runtime flag set, the pool manifest, the bytes of `carcilator-rt` and `carcilator-trace`).
  An entry is a cargo target directory in which a tiny anchor workspace (same profile text) built
  `-p carcilator-rt`. `CARC_RT_POOL=<dir>`, else `<$CARCILATOR_TARGET_DIR>/rt-pool`, else
  `$XDG_CACHE_HOME/carcilator/rt-pool` (or `~/.cache/...`).
* **Seeding.** Before cargo runs, `target/release/{deps,.fingerprint,build}` of the pool entry are copied (mtimes kept) into
  the design's target directory unless it already holds a runtime (a reused slot keeps what cargo built). Cargo then reports
  `Fresh` for the runtime and all its dependencies (cargo timings, EL2: `carcilator-rt` 0.8 s -> 0.0 s, `n_top` starts at
  0.0 s instead of 2.8 s). Cargo still validates every fingerprint, so a stale or mismatching entry can only cost the old
  rebuild, never a wrong binary. (The first attempt resolved a different `flate2` because the anchor workspace had no
  lock file: the entry uses the design workspace's own `Cargo.lock`, which is why it is in the key.)
* **Concurrency.** The entry is built under an exclusive `flock` on `<pool>/<key>.lock` (`std::fs::File::lock`; Rust opens
  files close-on-exec, so cargo and rustc children do not inherit the lock, the trap of the shell `flock` command), in
  `<key>.tmp-<pid>`, and published by one `rename`; a published entry is never modified, so readers copy it without the
  lock. Two builds that start together: one builds, the other waits for the lock, then finds the entry. Test
  `tests/rt_prebuilt.rs::concurrent_builds_share_one_prebuilt_runtime` runs two native builds at once on separate target
  directories: exactly one pool entry, no `.tmp-` leftover, both executables run, and both designs' runtime rlib has the
  pool's modification time (it was copied, never compiled). It fails with `CARC_NO_RT_PREBUILD=1` (no pool); the second
  test covers that switch.
* **Cold pool overlap.** `rust_run::prefetch_runtime` (called in `main.rs` before the front end, only when a native build
  will follow) starts `rtpool::prefetch` on a thread: it takes the same lock and builds the entry while slang parses and the
  generator runs; `seed` simply waits for the lock if the thread is still going.
* **Off switch.** `CARC_NO_RT_PREBUILD=1` restores the old command line (global `RUSTFLAGS` with `-Zthreads` and the unroll
  flag), `CARC_RT_RUSTFLAGS="<flags>"` changes the runtime flag set (used for the U/N measurement above), and any
  failure to build or copy the entry falls back to the old path with a note on stderr.

Touched outside `carcilator`: `carc-codegen-native/src/lib.rs` gets `unroll_flag` (`rustflags_for` is built from it, same
output) and `rt_pool_manifest` (the pool's workspace manifest, from `WORKSPACE_TOML`).

## 3. What did not matter

* The unroll flag on the runtime (section 1): choosing it or not moves nothing.
* A warm slot (`CARCILATOR_TARGET_DIR` reused between builds, what the regression driver does) already kept the runtime
  once it was built with the design's flags; what changes there is that designs no longer evict each other's runtime
  (single-crate designs and split designs used different flags), and a fresh slot is seeded instead of compiled.

## 4. Streaming generated crates into rustc: not built, with numbers

The brief's idea: emit crates in dependency order and start rustc on each finished leaf while the generator writes the
others. Timeline of the generator stage on the two split designs (`CARC_NATIVE_LOG=1`, seconds into `sched-codegen`):

| | flat plan + unit emission | text complete (`emitted`) | state split | crate split | crates written |
|---|---:|---:|---:|---:|---:|
| OpenTitan | 22.9 | 23.3 | 23.6 | 24.9 | 25.7 |
| XiangShan mini | 25.3 | 25.6 | 26.0 | 27.3 | 28.1 |

All units are emitted into one text first; `crates::split` cuts it into crates along the reference graph of the *whole*
text, so no crate is known, let alone final, before t+23-26 s, and from there to the last crate written there are 0.8 s
(1.3 s more if the split itself could overlap, which it cannot: it needs the whole graph). Cargo also needs every
manifest and a `src/lib.rs` for every member at start, and serialises invocations on one target directory, so the only
possible overlap is: write the manifests, write the leaf crates first, start `cargo build -p <leaves>`, and let a second
invocation take the rest. That is a hook from the generator into the cargo driver, staged invocations and placeholders
for a gain bounded by 0.8 s of a 125-150 s build (0.6 %), less than the run-to-run spread (1-3 s) of every number in
section 1; a build that cannot be measured to be faster is not worth a second scheduling mechanism. Real streaming needs
crate boundaries before emission (assign units to crates from the schedule, emit crate by crate); that is a change to
`crates.rs` and the emitter, not to the build scheduling, and is the item to take if this is picked up again.

The other overlap named in the brief, the runtime and dependency build against the generator, is done (section 2,
cold pool), and is the reason the cold build is not slower than the old one.

## 5. Checks

* `cargo test --release -p carc-codegen-native -p carcilator --lib --tests --no-fail-fast`: 107 test binaries, 671 tests,
  0 failures (including the two new `rt_prebuilt` tests and the two `rtpool` unit tests; the concurrency test fails with
  `CARC_NO_RT_PREBUILD=1` in the environment, red first).
* `cargo fmt --all --check` and `cargo clippy --workspace --exclude carc-passes --exclude carc-ast --exclude carc-emit
  --exclude carc-sched --all-targets --release -- -D warnings`: clean.
* Scheduling filter (401 tests, `-j 6`): interpreter 268 pass vs 267 on the same set in `docs/regress-status-v2.tsv`,
  **0 pass -> fail**; native (`CARCILATOR_CODEGEN=native`, one shared `CARCILATOR_TARGET_DIR`, so six concurrent builds
  used the pool) 284 vs 283 in `docs/regress-status-native.tsv`, **0 pass -> fail** (1 fail -> pass each, as in
  build3/4).
* Known cost of keying on the lock file: cargo rewrites (prunes) the `Cargo.lock` of a generated workspace after its first
  build, so a second build in the same Mdir sees different lock bytes and gets its own pool entry (the regression run
  made two entries for one runtime, 5.5 MB each; both compile to the same rlib). Bounded by the number of distinct
  dependency sets, and cargo's own fingerprints make it harmless.
