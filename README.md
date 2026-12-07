# Carcilator

A SystemVerilog simulator written in Rust. Like Verilator, it compiles the design ahead of time into a native
program; unlike Verilator, it emits Rust, and its default model is the full **IEEE 1800-2023 four-state** semantics
(X and Z are kept, not turned into 0) with the standard's stratified event scheduler.

```
SystemVerilog ──slang (sv-lang)──► CIR ──optimise / schedule──► generated Rust crates ──rustc──► native model
                                    │
                                    └──► reference interpreter (the oracle the native code is checked against)
```

## Goals

1. **Compliance:** IEEE 1800-2023, with the standard (not another simulator) as the oracle, in the native generated
   code. Per-clause status lives in [`docs/lrm/`](docs/lrm/).
2. **Speed:** the default single build (four-state, LRM-exact, no profile-guided build, no per-design tuning) faster
   than Verilator's two-state model on the [RTLMeter](https://github.com/verilator/rtlmeter) designs.

## Status (2026-11)

**Compliance.** The clause map has about 3 500 rule rows. Native verdicts: about 3 050 pass, 130 partial,
60 fail, 70 untested, 150 not applicable. Chapters 16-21 (assertions, coverage, randomization, system tasks,
I/O), 24, 28, 30-32 (gate level, specify, SDF, timing checks) and the VPI chapters are largely covered.

**Speed** against Verilator's two-state model; ours is the default four-state build, the same binary configuration
for every design:

| design | instructions vs Verilator | time (cycles) vs Verilator |
|---|---|---|
| VeeR EH2 asic | 0.52x | 0.86-0.88x |
| VeeR EL2 | ~0.97x | ~0.96x |
| XuanTie E902 | ~1.0x | ~1.05x |
| XuanTie C906 | ~1.0x | 1.7-2.5x |
| VeeR EH1 asic / hiperf | 1.27x / 1.38x | 1.72x / 1.61x |
| Vortex mini | 1.61-1.70x | |
| OpenPiton 1x1 | 1.29x per dhry iteration | 1.3-2.1x |
| BlackParrot 1x1 | ~2.1x | |

Our `--two-state` build is already below Verilator on most configurations; the remaining gap is the cost of
four-state values (genuine X that the standard requires to persist) and of executed code size. Measurement notes and
the per-change history are in [`docs/spikes/`](docs/spikes/) and [`docs/bench/`](docs/bench/).

## Building

Requires the Rust toolchain pinned in [`rust-toolchain.toml`](rust-toolchain.toml) and the `sv-lang` crate (slang
bindings).

```sh
cargo build --release -p carcilator
```

### Toolchain for generated designs (`--binary`)

The carcilator binary itself builds with the stable toolchain pinned in `rust-toolchain.toml`. The Rust crates it generates for a
design are compiled, by default, with a pinned nightly (`PINNED_NIGHTLY` in `crates/carc-codegen-native/src/lib.rs`, currently
`nightly-2026-11-17`: about -10 % build wall and -4 % build instructions, run speed unchanged). Install it once:

```sh
rustup toolchain install nightly-2026-11-17 --profile minimal
rustup component add llvm-tools --toolchain nightly-2026-11-17   # the self-profile needs this toolchain's own llvm-profdata
```

If it is missing, `--binary` prints one `%Warning` line and builds with stable instead (same output, slower build).
`CARC_RUSTC_TOOLCHAIN=stable` (or empty) forces stable; `CARC_RUSTC_TOOLCHAIN=<other rustup toolchain>` uses that one;
`CARC_NIGHTLY_PIN=<toolchain>` replaces the pin for one run. Designs whose generated source exceeds 128 MB (`NIGHTLY_MAX_BYTES`, `CARC_NIGHTLY_MAX_BYTES`; 0 = no limit) keep stable by default, because the nightly's LLVM was several times slower on NVDLA's instrumented build (see `docs/spikes/v10-nightly2.md`). The choice is made once per process and covers the instrumented
and profile-use builds, the runtime pool (whose key hashes `rustc -vV`) and the design.

**Moving the pin.** Edit `PINNED_NIGHTLY` (one place), install the new toolchain with `llvm-tools`, then gate it on (1) the crate-hash test
`cargo test --release -p carcilator --test selfprofile -- same_hash` (instrumented and profile-use builds must give the generated crate
the same `-C metadata`, i.e. the profile must apply; a new LLVM can also change the raw profile version), and (2) a run-speed spot check
(cycles of one test on two or three designs against the old pin; the stdout must be identical). Update the install line above and
`docs/spikes/v10-nightly2.md`.

## Usage

The command line follows Verilator's:

```sh
carcilator --binary --timing --Mdir obj_dir top.sv   # native model: obj_dir/Vtop
./obj_dir/Vtop

carcilator --interp --binary --Mdir obj_dir top.sv   # reference interpreter instead of native code
carcilator --two-state ...                           # Verilator's two-state value model
```

Models can be driven from Rust (see [`docs/rust-api.md`](docs/rust-api.md) and [`docs/model-api.md`](docs/model-api.md));
DPI-C and VPI are available through C ABIs ([`docs/dpi.md`](docs/dpi.md), [`docs/vpi.md`](docs/vpi.md)).

## Repository layout

| path | contents |
|---|---|
| `crates/carcilator` | the command-line driver |
| `crates/carc-front`, `carc-elab` | slang front end and elaboration to CIR |
| `crates/carc-ir`, `carc-analyze`, `carc-opt`, `carc-schedule` | CIR, analyses, optimiser, static scheduling |
| `crates/carc-codegen-native` | CIR to standalone Rust models |
| `crates/carc-interp` | reference interpreter (four-state values, stratified scheduler) |
| `crates/carcilator-rt`, `carcilator-trace`, `carcilator-dpi`, `carcilator-vpi` | runtime, waveform writers (VCD/FST/SAIF), DPI-C and VPI ABIs |
| `crates/carc-ast`, `carc-passes`, `carc-sched`, `carc-emit`, ... | first-generation port of Verilator's passes, kept as reference |
| `tests/` | LRM probes (`tests/lrm`), interpreter fixtures, Verilator regression data |
| `test_regress_rs/` | Rust harness for Verilator's regression tests |
| `tools/bench/` | RTLMeter harness and profiling scripts |
| `xtask/` | `cargo xtask regress` and other developer commands |
| `docs/` | design, semantics and measurement notes ([index](docs/README.md)) |
| `models/` | **carc-models**: the Rust verification model library (protocols, buses, memories) that runs under Carcilator; its own Cargo workspace. See [`models/README.md`](models/README.md) |

The repository holds two Cargo workspaces: the simulator at the root and the model library in `models/`. Build
them separately (`cargo build` here, `cd models && cargo build` there); the root workspace excludes `models/`,
so neither can change the other's dependency versions or release profile.

## License

Per directory:

- **The simulator** (everything outside `models/`): LGPL-3.0-only OR Artistic-2.0, like Verilator, from which parts
  are ported. See [`LGPL-3.0-only.txt`](LGPL-3.0-only.txt) and [`Artistic-2.0.txt`](Artistic-2.0.txt).
- **The model library** (`models/`): per crate, as listed in [`models/LICENSE.md`](models/LICENSE.md). The
  pcieVhost-derived crates are GPL-3.0-or-later; the others are proprietary (all rights reserved), and publishing
  the source does not grant a licence to use it.
