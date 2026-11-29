Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.

# Repository index (docs/STATUS.md)

Built only from the repository content (files, READMEs, PLAN.md, PORTING.md, oracle/README.md and script headers). Where the repo states no test command or no verified result, the table says "not stated". Licence column: GPL-3.0-or-later for files of the pcieVhost port (SPDX headers, crate manifests, PORTING.md), Proprietary for new models, tooling and documents. Files with no header take the licence of the crate or directory they belong to; the inferred rows say so.

## 1. Plan status (PLAN.md phases)

PLAN.md states no per-phase status. Status below is derived from the commit history and the results recorded in the repo.

| Phase | Scope (PLAN.md) | Status | Basis in repo |
|---|---|---|---|
| P0 | Lead: workspace, shared harness, porting rules | done | Root `Cargo.toml`, `PORTING.md`, `tools/gen_*.py` present |
| P1 | Leaf C modules ported to Rust (G1 KAT, G2 differential) | done | commits `ea14c6e`, `a58e73b` |
| P2 | Engine (ltssm, pcie, displink, mem, utils) | done | commit `407cfe1`; `crates/pcievhost/src/{pcie,ltssm,displink,mem,utils}.rs` |
| P3 | API and SV shell (Carcilator foreign wrapper) | done | commit `3562d03`; `carc/pcieVHost_foreign.v`, `crates/pcievhost-carc` |
| P4 | 45 scenarios (`verilog/test/usercode*`) | done, with one exception | commits `c6b1254`, `8874954`; oracle: 44 of 45 PASS, `usercodeSiEq` exceeds the 900 s cap |
| P5 | G3 trace comparison, G4 speed, fix loop | in progress | G3 green in `39b6618`, fixes in `3214e90`; G4 measured 2026-11-26 (5.6x to 23.5x faster); 48 of 49 edge-for-edge |
| P6 | Carcilator foreign module | done, one known difference | `carc/build_foreign.sh`; 48 of 49 scenarios pass edge-for-edge; `usercodeGen2` lane trace offset (testbench clock semantics, see `oracle/README.md`) |

Beyond the PLAN.md phases (not phased in PLAN.md):

| Track | Status | Basis |
|---|---|---|
| DDR4 device model (JESD79-4C) | in progress | `crates/ddr4`; clippy clean per its README; no test count stated |
| DDR4 DFI layer + MIG-shaped shell (PG150) | in progress | `docs/design/ddr4-mig.md`; `crates/ddr4-dfi` (33 DFI rules; multi-rank DFI; the PHY's calibration engine `train.rs`), `crates/ddr4-mig` (1 / 2 / 4 ranks, pipelined ECC read-modify-write), `crates/ddr4-mig-carc`, `rtl/ddr4_mig` (nine shells: x8, x16, single-ended clock, three DIMM rank options; independent SV DFI master), `tools/mig/run_all.sh` |
| pcie4_uscale_plus TL shell (PG213) | in progress | `crates/pcie4-axis` KNOWN_GAPS 1-14 open; `crates/pcie4-carc` fast-path ratio 0.946 to 1.039 |
| vfio-user server and QEMU guest (D8) | done for the MSI/MSI-X/INTx/FLR/ext matrix | `GUEST: PASS (carc_ref_drv: 49 checks, 16 MSIs)` |
| PCIe Gen7 scenarios (extra, 4) | done | `oracle/README.md`: all four SCOREBOARD PASS, G3 2279/2279 edges |
| PCIe Gen8 | design only, not verified | `docs/design/pcie-gen8.md`; `oracle/gen8.sh` has no recorded run |
| PCIe downshift and width negotiation | design only, default OFF | `docs/design/pcie-downshift.md`; no test result stated |

## 2. Index of files

Counts: 359 tracked files at HEAD `3366363`. The rows below cover every tracked directory; long lists of one-per-file modules are grouped (the group row names the files).

### 2.1 Root

| Path | Purpose | Licence | Test command | Last verified state |
|---|---|---|---|---|
| `Cargo.toml` | Workspace manifest (members: ddr4, pcievhost, pcievhost-cref, pcievhost-scenarios, pcie4-axis, vfio-user) | Proprietary | not stated | not stated |
| `Cargo.lock` | Workspace lockfile | Proprietary | not stated | not stated |
| `PLAN.md` | Phased plan P0-P6, gates G1-G4, section 7 decisions (D1-D9) | Proprietary | not stated | not stated |
| `PORTING.md` | Porting rules for pcieVhost to Rust (done criteria, behaviour, shape) | GPL-3.0-or-later | not stated | not stated |
| `.gitignore` | Ignores `target/`, oracle trace output, generated Carcilator `Cargo.toml` files | Proprietary | n/a | n/a |

### 2.2 carc/ (Carcilator integration, DPI and foreign forms)

| Path | Purpose | Licence | Test command | Last verified state |
|---|---|---|---|---|
| `carc/build.sh` | Builds the testbench with the Rust pcieVhost via DPI (`--rust-dep pcievhost`) | GPL-3.0-or-later (inferred: builds the GPL port) | `carc/build.sh <out dir>` | not stated |
| `carc/build_foreign.sh` | Builds the testbench with the Rust pcieVhost as a Carcilator foreign module | GPL-3.0-or-later (inferred) | `carc/build_foreign.sh <out dir>` | 48 of 49 scenarios edge-for-edge (`oracle/README.md`) |
| `carc/dpi.rs` | DPI glue: node registry, `pvh_init`, `pvh_clock` | GPL-3.0-or-later (SPDX header) | via `carc/build.sh` | not stated |
| `carc/pcieVHost.v` | DPI-form wrapper of the fork's `pcieVHost` module | GPL-3.0-or-later (fork copyright header) | via `carc/build.sh` | not stated |
| `carc/pcieVHost_foreign.v` | Foreign-module wrapper (`carc_foreign = pcievhost_carc::PcieVhostCore`) | GPL-3.0-or-later (fork copyright header) | via `carc/build_foreign.sh` | not stated |

### 2.3 crates/ddr4 (JESD79-4C device model)

| Path | Purpose | Licence | Test command | Last verified state |
|---|---|---|---|---|
| `crates/ddr4/Cargo.toml` | Crate manifest (no dependencies) | Proprietary | `cargo test -p ddr4` | not stated |
| `crates/ddr4/README.md` | Public API, eval contract, rule registry, extension points; 85 core and 43 feature rules | Proprietary | `cargo clippy -p ddr4 --all-targets -- -D warnings` | clippy clean (README states; no PASS line) |
| `crates/ddr4/src/` (lib, burst, command, config, datapath, device, feature, mr, memory, pins, rules, spec, speedbin, timing) | Device model: pins, command decode, bank state, mode registers, data path, timing checker | Proprietary | `cargo test -p ddr4` | not stated |
| `crates/ddr4/src/generated.rs` | Generated tables from `docs/ref/ddr4/*.toml` | Proprietary | `python3 tools/ddr4/gen_tables.py --check` | not stated |
| `crates/ddr4/tests/api.rs` | Public API tests | Proprietary | `cargo test -p ddr4` | not stated |
| `crates/ddr4/tests/chk.rs` | Timing checker tests | Proprietary | `cargo test -p ddr4` | not stated |
| `crates/ddr4/tests/kat_decode.rs` | Known-answer tests: command decode | Proprietary | `cargo test -p ddr4` | not stated |
| `crates/ddr4/tests/kat_tables.rs` | Known-answer tests: generated tables | Proprietary | `cargo test -p ddr4` | not stated |
| `crates/ddr4/tests/scenario.rs` | Scenario tests (command sequences) | Proprietary | `cargo test -p ddr4` | not stated |
| `crates/ddr4/tests/common/mod.rs` | Shared test helpers | Proprietary | `cargo test -p ddr4` | n/a |

### 2.4 crates/pcie4-axis (PG213 AXI4-Stream codecs and CHK-TL checker)

| Path | Purpose | Licence | Test command | Last verified state |
|---|---|---|---|---|
| `crates/pcie4-axis/Cargo.toml` | Crate manifest | Proprietary | `cargo test -p pcie4-axis` | not stated |
| `crates/pcie4-axis/README.md` | Codec and checker description; KNOWN_GAPS 1-14 | Proprietary | `cargo test -p pcie4-axis` | not stated (KNOWN_GAPS 1-14 open; one test `#[ignore]`d) |
| `crates/pcie4-axis/STRADDLE.md` | Straddle rules S1-S15 with sources | Proprietary | n/a | n/a |
| `crates/pcie4-axis/src/` (lib, bits, beats, check, desc, reqtype, straddle, tlp, tuser) | Descriptor, beat, tuser codecs; straddle engine; CHK-TL checker | Proprietary | `cargo test -p pcie4-axis` | not stated |
| `crates/pcie4-axis/tests/kat_desc.rs` | Descriptor known-answer tests | Proprietary | `cargo test -p pcie4-axis` | not stated |
| `crates/pcie4-axis/tests/kat_beats.rs` | Beat packer/unpacker known-answer tests | Proprietary | `cargo test -p pcie4-axis` | not stated |
| `crates/pcie4-axis/tests/kat_tuser.rs` | tuser map tests (one `#[ignore]`d: KNOWN_GAPS 1) | Proprietary | `cargo test -p pcie4-axis` | not stated |
| `crates/pcie4-axis/tests/straddle.rs` | Straddle packing and exhaustive minimum-beat check | Proprietary | `cargo test -p pcie4-axis` | not stated |
| `crates/pcie4-axis/tests/chk_tl.rs` | CHK-TL checker rule tests | Proprietary | `cargo test -p pcie4-axis` | not stated |

### 2.5 crates/pcie4-carc (shell as Carcilator foreign module)

| Path | Purpose | Licence | Test command | Last verified state |
|---|---|---|---|---|
| `crates/pcie4-carc/Cargo.toml.in` | Template for the generated Cargo.toml (`@CARC_RT@`) | Proprietary | via `tools/pcie4/test.sh` | n/a |
| `crates/pcie4-carc/README.md` | `Pcie4Core` foreign module: run scripts and fast-path ratio | Proprietary | `tools/pcie4/test.sh` | fast-path cycle ratio 0.946 to 1.039 (asserted in [0.9, 1.1]) |
| `crates/pcie4-carc/src/` (lib, cfg, cfgspace, core, ep, fast, host, programs, vfio) | Two pcieVhost engines behind PG213 ports; host program; vfio bridge | Proprietary | `tools/pcie4/test.sh` | not stated |
| `crates/pcie4-carc/tests/pio_rust.rs` | Rust-level PIO test (both paths) | Proprietary | `tools/pcie4/test.sh` | not stated |
| `crates/pcie4-carc/tests/dma_rust.rs` | Rust-level DMA test (both paths) | Proprietary | `tools/pcie4/test.sh` | not stated |
| `crates/pcie4-carc/tests/irq_rust.rs` | Rust-level interrupt test (both paths) | Proprietary | `tools/pcie4/test.sh` | not stated |
| `crates/pcie4-carc/tests/diff_paths.rs` | Composed vs fast path differential | Proprietary | `tools/pcie4/test.sh` | not stated |

### 2.6 crates/pcievhost (GPL port: Rust pcieVhost engine and leaf modules)

| Path | Purpose | Licence | Test command | Last verified state |
|---|---|---|---|---|
| `crates/pcievhost/Cargo.toml` | Crate manifest; dev-dependency on pcievhost-cref | GPL-3.0-or-later | `cargo test -p pcievhost` | not stated |
| `crates/pcievhost/src/lib.rs`, `types.rs`, `consts.rs`, `libm.rs`, `exec.rs`, `node.rs`, `bus.rs`, `tl.rs`, `tl_passthrough` (tests) | Crate root, shared types and constants, libm bindings, executor, node state, bus registers, transaction layer | GPL-3.0-or-later | `cargo test -p pcievhost` | not stated |
| `crates/pcievhost/src/{pcie,ltssm,displink,mem,utils}.rs` | Engine (P2): PCIe, LTSSM, display link, memory, utilities | GPL-3.0-or-later | `cargo test -p pcievhost` | not stated |
| `crates/pcievhost/src/{codec,codec_gen3,framing_gen3,pcicrc32,tlp_prefix,ts_retimer,mod_ts,skp_sched,ltssm_rate,link_opts}.rs` | Leaf modules: codecs, framing, CRC, TLP prefix, retimer, TS modifier, SKP schedule, rate logic, link options | GPL-3.0-or-later | `cargo test -p pcievhost` | not stated |
| `crates/pcievhost/src/{fec,flit,flit6_codec,flit_dlp,flit_stream,gen6_flit,gen6_nego}.rs` | Flit mode, FEC, Gen6 negotiation | GPL-3.0-or-later | `cargo test -p pcievhost` | not stated |
| `crates/pcievhost/src/gen8.rs`, `crates/pcievhost/src/si/gen8.rs` | Gen8 (256 GT/s) rate and SI support | GPL-3.0-or-later | `cargo test -p pcievhost` | not stated |
| `crates/pcievhost/src/si/` (mod, channel, codec_si, com, compliance, eq, gen7, margin, noise, pam4, ssc, stateye) | Signal-integrity models | GPL-3.0-or-later | `cargo test -p pcievhost` | not stated |
| `crates/pcievhost/tests/kat_*.rs` (about 40 files: codec_gen3, flit6_codec, flit_dlp, flit_stream, flitfec, framing_gen3, gen6_flit, tlp_prefix, and kat_test_* for altproto, fec_pam4, gen6_nego, gen8, ltssm_logic, mod_ts, si_*, skp_sched, ts_retimer) | G1 known-answer tests ported from the C `test/kat/*.c` | GPL-3.0-or-later | `cargo test -p pcievhost` | not stated |
| `crates/pcievhost/tests/diff_*.rs` (about 20 files: codec, codec_gen3, fec, flit, flit6_codec, flit_dlp, flit_stream, framing_gen3, gen6_flit, gen6_nego, ltssm_rate, mod_ts, pcicrc32, si_*, skp_sched, tlp_prefix, ts_retimer) | G2 differential tests against the C through pcievhost-cref | GPL-3.0-or-later | `cargo test -p pcievhost` | not stated |
| `crates/pcievhost/tests/tl_passthrough.rs`, `common/`, `common_si/`, `common_si5/`, `a2_common/` | Test helpers and transaction-layer passthrough test | GPL-3.0-or-later | `cargo test -p pcievhost` | not stated |
| Clippy gate (crate) | PORTING.md section 1 gate | GPL-3.0-or-later | `cargo clippy -p pcievhost --all-targets -- -D warnings` | not stated |

### 2.7 crates/pcievhost-cref (C leaf modules for differential tests, dev-only)

| Path | Purpose | Licence | Test command | Last verified state |
|---|---|---|---|---|
| `crates/pcievhost-cref/Cargo.toml` | Crate manifest (`links = "pcievhost_cref"`) | GPL-3.0-or-later | via `cargo test -p pcievhost` | not stated |
| `crates/pcievhost-cref/build.rs` | Compiles the oracle's leaf C files into one static library (`PCIEVHOST_C_SRC`) | GPL-3.0-or-later | via `cargo test -p pcievhost` | not stated |
| `crates/pcievhost-cref/src/lib.rs` and `src/*.rs` (about 27 modules: codec, fec, flit, si_*, ltssm_rate, mod_ts, ts_retimer, skp_sched, tlp_prefix, ...) | `extern "C"` declarations, one file per ported module | GPL-3.0-or-later | via `cargo test -p pcievhost` | not stated |
| `crates/pcievhost-cref/c/shims.c` | Exported wrappers for header-only C functions | GPL-3.0-or-later | via `cargo test -p pcievhost` | not stated |

### 2.8 crates/pcievhost-scenarios (usercode scenarios as Rust programs)

| Path | Purpose | Licence | Test command | Last verified state |
|---|---|---|---|---|
| `crates/pcievhost-scenarios/Cargo.toml` | Crate manifest | GPL-3.0-or-later | `cargo test -p pcievhost-scenarios` | not stated |
| `crates/pcievhost-scenarios/src/lib.rs`, `common.rs`, `model.rs`, `model_si.rs`, `smoke.rs`, `usercode.rs` | Scenario dispatch (`program(name, node)`), shared helpers, generated model class, SI model, smoke test | GPL-3.0-or-later | `cargo test -p pcievhost-scenarios` | not stated |
| `crates/pcievhost-scenarios/src/uc_*.rs` (49 files: 45 fork scenarios plus 4 Gen7 extras `uc_gen7*.rs`) | One Rust program per `verilog/test/usercode*` scenario | GPL-3.0-or-later | `oracle/g3.sh <name>` | 44 of 45 fork scenarios PASS under the C oracle; 48 of 49 edge-for-edge under Carcilator |
| `crates/pcievhost-scenarios/src/bin/b2b.rs` | Back-to-back harness, two nodes without a simulator | GPL-3.0-or-later | `oracle/g3.sh <name>` | not stated |
| `crates/pcievhost-scenarios/tests/gen8.rs` | Gen8 scenario test | GPL-3.0-or-later | `cargo test -p pcievhost-scenarios` | not stated |
| `crates/pcievhost-scenarios/tests/link_opts.rs` | Link option test | GPL-3.0-or-later | `cargo test -p pcievhost-scenarios` | not stated |

### 2.9 crates/pcievhost-carc (Rust pcieVhost as Carcilator foreign module)

| Path | Purpose | Licence | Test command | Last verified state |
|---|---|---|---|---|
| `crates/pcievhost-carc/Cargo.toml.in` | Template; `@CARC_RT@` filled by `carc/build_foreign.sh` | GPL-3.0-or-later | via `carc/build_foreign.sh` | n/a |
| `crates/pcievhost-carc/src/lib.rs` | `PcieVhostCore` foreign-module body, one `Runner::clock` per edge | GPL-3.0-or-later | `carc/build_foreign.sh <out dir>` | 48 of 49 scenarios edge-for-edge (`oracle/README.md`) |

### 2.10 crates/vfio-user (vfio-user server library)

| Path | Purpose | Licence | Test command | Last verified state |
|---|---|---|---|---|
| `crates/vfio-user/Cargo.toml` | Crate manifest (no dependencies) | Proprietary | `cargo test -p vfio-user` | not stated |
| `crates/vfio-user/README.md` | API, implemented commands, QEMU 11 observations, gaps | Proprietary | `cargo test -p vfio-user` | not stated |
| `crates/vfio-user/src/` (lib, msg, server, sys) | Protocol codecs, server, minimal libc bindings | Proprietary | `cargo test -p vfio-user` | not stated |
| `crates/vfio-user/examples/ref_endpoint.rs` | Reference endpoint served by the example server | Proprietary | `CARC_TEST=drv tools/guest/run_bar_test.sh` | n/a |
| `crates/vfio-user/tests/protocol.rs` | Protocol tests against a hand-written client | Proprietary | `cargo test -p vfio-user` | not stated |
| `crates/vfio-user/tests/qemu.rs` | QEMU 11 integration (skips if qemu absent) | Proprietary | `cargo test -p vfio-user` | not stated |
| `crates/vfio-user/tests/common/mod.rs` | Reference endpoint shared by the tests | Proprietary | `cargo test -p vfio-user` | n/a |

### 2.11 docs/design (design decisions)

| Path | Purpose | Licence | Test command | Last verified state |
|---|---|---|---|---|
| `docs/design/ddr4.md` | DDR4 device model design, decisions DD1-DD8 | Proprietary | n/a | n/a |
| `docs/design/pcie-tl-shell.md` | pcie4_uscale_plus TL shell design, decisions TL1-TL7 | Proprietary | n/a | n/a |
| `docs/design/pcie-downshift.md` | Opt-in downshift and width negotiation (default OFF) | Proprietary | n/a | n/a |
| `docs/design/pcie-gen8.md` | Gen8 (256 GT/s) design; TS identifier 0x37; CONFIG_DATA_RATE_GEN8 = 202 | Proprietary | `oracle/gen8.sh` | not stated |

### 2.12 docs/ref (extracted specifications)

| Path | Purpose | Licence | Test command | Last verified state |
|---|---|---|---|---|
| `docs/ref/ddr4/README.md` | Index and citation convention for the JESD79-4C extraction; UNRESOLVED list | Proprietary | n/a | n/a |
| `docs/ref/ddr4/timing.toml` | JESD79-4C Tables 169/170 timing parameters | Proprietary | `python3 tools/ddr4/gen_tables.py --check` | not stated |
| `docs/ref/ddr4/speed_bins.toml` | Speed bins and CAS/CWL tables (section 10) | Proprietary | `python3 tools/ddr4/gen_tables.py --check` | not stated |
| `docs/ref/ddr4/commands.toml`, `commands.md` | Command table and CKE truth table (section 4) | Proprietary | `python3 tools/ddr4/gen_tables.py --check` | not stated |
| `docs/ref/ddr4/mode_registers.toml`, `mode_registers.md` | MR0-MR6 fields, MPR pages | Proprietary | `python3 tools/ddr4/gen_tables.py --check` | not stated |
| `docs/ref/ddr4/state_diagram.md`, `burst.md`, `features.md`, `odt.md`, `pinout.md`, `function_matrix.md` | State diagram, burst, feature rules, ODT, pinout, function matrix | Proprietary | n/a | n/a |
| `docs/ref/pg213-axis.md` | PG213 user-side interface reference (CQ/CC/RQ/RC, tuser maps) | Proprietary | n/a | n/a |
| `docs/ref/pcie4_uscale_plus_ports.md` | Port table of the Vivado 2025.2 generated IP (137 ports) | Proprietary | `python3 tools/pcie4/check_ports.py <shell.sv> <axi w> <link w>` | not stated |

### 2.13 oracle (C pcieVhost under Verilator, and the G3/G4 gates)

| Path | Purpose | Licence | Test command | Last verified state |
|---|---|---|---|---|
| `oracle/README.md` | Oracle results, timing contract, Gen7 extras, G4 method | GPL-3.0-or-later (inferred: documents the port) | n/a | 44 of 45 PASS; 48 of 49 edge-for-edge under Carcilator |
| `oracle/run_oracle.sh` | Builds and runs each `usercode*` scenario of the C fork under Verilator 5.032 | GPL-3.0-or-later (inferred) | `oracle/run_oracle.sh [scenario ...]` | 44 of 45 end with `$finish`; `usercodeSiEq` exceeds 900 s |
| `oracle/run_extra.sh` | Runs the 4 Gen7 extra scenarios on a private oracle copy | GPL-3.0-or-later (inferred) | `oracle/run_extra.sh [scenario ...]` | all four train to L0 at 0x3F, `SCOREBOARD: PASS` |
| `oracle/compare.py` | G3 comparison of lane traces (offset alignment, first divergence) | GPL-3.0-or-later (inferred) | `python3 oracle/compare.py <oracle run dir> <rust trace dir>` | 2279/2279 edges equal on Gen7 extras (`oracle/README.md`) |
| `oracle/g3.sh` | G3 for one scenario without a simulator (b2b harness vs golden) | GPL-3.0-or-later (inferred) | `oracle/g3.sh <scenario> [scratch dir]` | all four Gen7 extras PASS |
| `oracle/g4.sh` | G4 speed: C at -O0 and -O2 vs Rust under Carcilator | GPL-3.0-or-later (inferred) | `oracle/g4.sh <out dir> [scenario ...]` | 5.6x to 23.5x faster (`oracle/g4-results.txt`) |
| `oracle/g4-results.txt` | Recorded G4 timings | GPL-3.0-or-later (inferred) | n/a | recorded 2026-11-26 |
| `oracle/gen8.sh` | Gen8 verdict check (LTSSM rate prints), with `--self-test` | GPL-3.0-or-later (inferred) | `oracle/gen8.sh [scratch dir]`; `oracle/gen8.sh --self-test` | not stated |
| `oracle/extra-scenarios/usercodeGen7*/` (4 dirs: Gen7, Gen7Pam4, Gen7Degrade, Gen7Flit; `VUserMain0.cpp`, `VUserMain1.c`) | Sources of the four Gen7 extra scenarios | GPL-3.0-or-later (inferred) | `oracle/run_extra.sh` | all four `SCOREBOARD: PASS` |
| `oracle/extra-scenarios/patches/.gitkeep` | Empty: the Gen7 scenarios need no C patch | GPL-3.0-or-later (inferred) | n/a | n/a |

### 2.14 rtl (SystemVerilog applications)

| Path | Purpose | Licence | Test command | Last verified state |
|---|---|---|---|---|
| `rtl/pcie4_pio/pcie4_pio.sv` | PIO smoke application (4 KB BAR0 RAM, CplD on reads) | Proprietary | `tools/pcie4/run_all.sh <scratch dir> 64 128 256 512` | not stated |
| `rtl/pcie4_ref_ep/pcie4_ref_ep.sv` | Reference endpoint: PIO target and DMA engine | Proprietary | `rtl/pcie4_ref_ep/run_tb.sh [config ...]` | not stated |
| `rtl/pcie4_ref_ep/README.md` | Register map, supported widths, GAP list | Proprietary | n/a | n/a |
| `rtl/pcie4_ref_ep/run_tb.sh` | Builds and runs the testbench under Verilator 5 and iverilog | Proprietary | `rtl/pcie4_ref_ep/run_tb.sh` | last line `TB RESULT: PASS (...)` (per its README) |
| `rtl/pcie4_ref_ep/tb/tb_pcie4_ref_ep.sv` | Self-checking testbench (watchdog included) | Proprietary | `rtl/pcie4_ref_ep/run_tb.sh` | see run_tb.sh |

### 2.15 spikes (toy Carcilator DPI link)

| Path | Purpose | Licence | Test command | Last verified state |
|---|---|---|---|---|
| `spikes/toy/top.sv` | Toy top: a shell calling the DPI `toy_clock` | Proprietary (inferred: no header; spike) | not stated | not stated |
| `spikes/toy/dpi.rs` | Toy DPI glue | Proprietary (inferred) | not stated | not stated |
| `spikes/toy/toylink/` (Cargo.toml, src/lib.rs) | Toy link partner: each lane outputs input + 1 per node | Proprietary (inferred) | not stated | not stated |
| `spikes/toy/build.log` | Build log, empty | Proprietary (inferred) | n/a | empty file |
| `spikes/toy/obj/` (Vtop, Vtop__ver.d, .Vtop_rsn/) | Generated build output, tracked in git | Proprietary (inferred) | n/a | n/a |

### 2.16 tools (generators, flows and guest tests)

| Path | Purpose | Licence | Test command | Last verified state |
|---|---|---|---|---|
| `tools/async_set.py` | Lists the C functions that must be `async` in Rust | GPL-3.0-or-later (inferred: port tooling) | `python3 tools/async_set.py [C src dir]` | not stated |
| `tools/gen_consts.py` | Generates `crates/pcievhost/src/consts.rs` from C headers | GPL-3.0-or-later (inferred) | `python3 tools/gen_consts.py` | not stated |
| `tools/gen_engine_stubs.py` | Generates engine stubs `crates/pcievhost/src/{utils,pcie,ltssm,displink,mem}.rs` | GPL-3.0-or-later (inferred) | `python3 tools/gen_engine_stubs.py [--check]` | not stated |
| `tools/gen_model_class.py` | Generates `crates/pcievhost-scenarios/src/model.rs` from the C++ model class | GPL-3.0-or-later (inferred) | `python3 tools/gen_model_class.py` | not stated |
| `tools/ddr4/gen_tables.py` | Generates `crates/ddr4/src/generated.rs` from `docs/ref/ddr4/*.toml` | Proprietary (SPDX-style header) | `python3 tools/ddr4/gen_tables.py [--check]` | not stated |
| `tools/ddr4/gen_timing.py` | Generates `docs/ref/ddr4/timing.toml` | Proprietary (header) | `python3 tools/ddr4/gen_timing.py docs/ref/ddr4/timing.toml` | not stated |
| `tools/pcie4/build.sh` | Builds a shell testbench with Carcilator (`<config> <pio|ref_ep> <out dir>`) | Proprietary | `tools/pcie4/build.sh <config> <app> <out dir>` | not stated |
| `tools/pcie4/test.sh` | Unit and Rust-level tests of crates/pcie4-carc | Proprietary | `tools/pcie4/test.sh [cargo test args]` | not stated |
| `tools/pcie4/run_all.sh` | G-TL run of pio_smoke and dma_e2e at given widths with CHK-TL | Proprietary | `tools/pcie4/run_all.sh <scratch dir> [widths]` | not stated |
| `tools/pcie4/gen_shell.py` | Generates the pcie4_uscale_plus-shaped shell from an IP config | Proprietary | `python3 tools/pcie4/gen_shell.py <ip.xci|config.json> <out.sv>` | not stated |
| `tools/pcie4/gen_tb.py` | Generates the top-level testbench (shell + app) | Proprietary | `python3 tools/pcie4/gen_tb.py <config> <app> <out.sv>` | not stated |
| `tools/pcie4/check_ports.py` | Checks a generated shell's port list against `docs/ref/pcie4_uscale_plus_ports.md` | Proprietary | `python3 tools/pcie4/check_ports.py <shell.sv> <axi w> <link w> [--msix]` | not stated |
| `tools/pcie4/ports_table.py` | Builds the port table from the instantiation templates | Proprietary | `python3 tools/pcie4/ports_table.py <base dir> <out>` | not stated |
| `tools/pcie4/widths.tcl` | Vivado Tcl that generates the four IP templates (X1/X4/X8/X16) | Proprietary | Vivado batch (not stated) | not stated |
| `tools/pcie4/samples/*.json` (12 configs: w64, w128, w256, w512, straddle and `_refep` variants) | IP and application configurations for the flows | Proprietary | `tools/pcie4/run_all.sh` | not stated |
| `tools/pcie4_ports.sh` | Regenerates the port table with Vivado 2025.2 | Proprietary | not stated | not stated |
| `tools/guest/run_bar_test.sh` | D8 guest BAR test over vfio-user (`CARC_TEST` selects the test) | Proprietary | `CARC_TEST=drv tools/guest/run_bar_test.sh` | `GUEST: PASS (carc_ref_drv: 49 checks, 16 MSIs)` |
| `tools/guest/run_rtl_drv_test.sh` | D8 full system: guest under QEMU drives the RTL endpoint in the shell | Proprietary | `tools/guest/run_rtl_drv_test.sh [widths]` | not stated |
| `tools/guest/run_rtl_drv_matrix.sh` | D8 gap modes (hold-link, qemu-late, msix, intx, flr, ext, big, combined) | Proprietary | `tools/guest/run_rtl_drv_matrix.sh [-w <width>] [modes]` | not stated |
| `tools/guest/mkinitrd.sh` | Builds the minimal guest initramfs | Proprietary | `tools/guest/mkinitrd.sh <dir>` | n/a |
| `tools/guest/bar_test.c` | Guest-side BAR access test (prints one GUEST line) | Proprietary | via `run_bar_test.sh` | n/a |
| `tools/guest/carc_ref_drv.c` | Guest driver for the pcie4_ref_ep register map (MSI, MSI-X, INTx, FLR, DMA) | Proprietary | via `run_rtl_drv_test.sh` | n/a |
| `tools/guest/Kbuild`, `tools/guest/Makefile` | Kernel module build for the guest driver | Proprietary | `make -C tools/guest` (inferred) | not stated |

## 3. Spec sources

| Source | Used for | Where | In git? |
|---|---|---|---|
| JEDEC JESD79-4C (DDR4) | DDR4 device model and tables | Owner-supplied at `/mnt/ssd/carc-models-specs/`; extraction in `docs/ref/ddr4/` (citation `JESD79-4C §x.y Table n (p.N)`) | Extraction only; the PDF and full text are not in the repo |
| AMD PG213 (pcie4_uscale_plus) v1.3 HTML and v1.1 PDF | AXI4-Stream CQ/CC/RQ/RC rules, tuser maps | `docs/ref/pg213-axis.md` (tags [A] v1.3, [B] v1.1, [C] PG156); 64/128/256-bit tables from v1.1 only | Extraction only |
| Vivado 2025.2 generated IP (xcu250-figd2104-2L-e) | Port-exact shell ground truth | `docs/ref/pcie4_uscale_plus_ports.md` (137 ports) | Yes |
| PCIe Base Specification | Downshift and width rules, message codes, LTR and OBFF | Not on the machine; rules tagged [recall] or [defined here] in `docs/design/pcie-downshift.md` and `crates/pcie4-axis/README.md` item 6 | No |
| PCIe Gen8 (256 GT/s) | Gen8 rate, TS identifier 0x37, CONFIG_DATA_RATE_GEN8 = 202 | Public secondary sources only: The Register (2025-08-08), Granite River Labs (2025-08-18), Tom's Hardware, cited in `docs/design/pcie-gen8.md` | Citations only |
| pcieVhost C fork (Simon Southwell, GPL-3.0-or-later) | Reference for the port and the oracle | `/root/lab/pcievhost-oracle` (detached at `da59299`, outside this repo); env `PCIEVHOST_C_SRC`, `PVH_V` | Not in this repo |
| QEMU vfio-user protocol | vfio-user server | `docs/interop/vfio-user.rst` in the QEMU tree (cited by `crates/vfio-user/src/lib.rs`) | Not in this repo |
| Carcilator (carcilator-rt) | Simulator runtime for generated models | Source tree at `CARC_SRC` (default `/mnt/bulk/carc-scratch-models/carc-e97c`) | Not in this repo |

## 4. Notes

* Generated Cargo manifests (`crates/pcievhost-carc/Cargo.toml`, `crates/pcie4-carc/Cargo.toml`) are gitignored; their `.in` templates are tracked.
* `tools/pcie4_ports.sh` and `spikes/toy/obj/` are listed here but their status is not stated in the repo; `spikes/toy/build.log` is empty.

## 4. Results verified by the lead (re-run in the integration worktree, 2026-11-27)

| What | Command | Result |
|---|---|---|
| pcieVhost engine + scenarios | `cargo test --release -p pcievhost -p pcievhost-scenarios` | 286 passed, 0 failed (after the Gen8 and shell-speed merges) |
| G3 vs C oracle | `oracle/g3.sh <name>` | PASS: usercode, usercodeGen3, usercodeGen6, usercodeGen6Degrade, usercodeGen7, usercodeGen7Pam4, usercodeDynRate, usercodeRetrain (b2b); 44/45 original scenarios under Carcilator earlier (Gen2 = LRM time-0 edge) |
| Gen8 | `bash oracle/gen8.sh` | GEN8 VERDICT: PASS |
| pcie4-axis | `cargo test -p pcie4-axis` | 132 passed, 0 failed |
| vfio-user | `cargo test -p vfio-user` | 13 passed incl. the QEMU 11 integration test |
| pcie4 shell | `tools/pcie4/test.sh`; `tools/pcie4/run_all.sh <dir> 64 512` (+ PCIE4_PATH=fast, STRADDLE=only) | test.sh rc 0; pio_smoke + dma_e2e PASS at 64/512 on both paths, straddled runs PASS, CHK-TL 0 violations |
| Full system (D8) | `tools/guest/run_rtl_drv_test.sh 64`; `DRV_ARGS=flr=1 SIM_ARGS=+PCIE4_PATH=fast ...` | GUEST: PASS (carc_ref_drv: 49 checks, 16 MSIs); FLR on fast path: 99 checks, 32 MSIs, CHK-TL 0 violations |
| DDR4 core | `cargo test --release -p ddr4`; clippy -D warnings | 41 passed, 0 failed; clippy clean |
| DDR4 references | `python3 tools/ddr4/gen_timing.py <out>` vs docs/ref/ddr4/timing.toml | regenerates identically; tRRD_L/tFAW/tWR_MPR/tDAL/tPDA_S/tCAL/tWR_CRC_DM/tDLLK spot-checked against Table 170 |
