# PIPE 7.1 lane (pipe71): state, matrix, resume note

Spec: Intel PIPE Rev 7.1 (Sept 2025, ref 643108), `/root/hw-specs/phy-interfaces/Intel-PIPE-Spec-Rev7.1.pdf`, text at `/mnt/ssd/carc-models-specs/pipe/pipe71.txt`
(byte-identical to a fresh `pdftotext -layout`). **Only Rev 7.1 is on disk**: there is no 5.x / 6.x file, so the version history is the revision table inside 7.1
(`docs/ref/pipe/versions.md`). The word "flit" occurs 0 times in 7.1: there are no Flit-mode PIPE pins; PCIe 64 / 128 GT/s are SerDes-architecture rows only.

## Starting point (af201683)

`crates/pcie-pipe` (GPL) and `crates/usb3-pipe` already cited Rev 7.1 for PCIe and USB, original architecture, 8-bit (and 16 / 32 for PCIe). Nothing modelled the SerDes
architecture, USB4, SATA, DisplayPort, PCIe at 64 / 128 GT/s, MacCLK, deep power management, near-end loopback, pair switching or the per-mode power tables.

## Matrix: scope topic x mode, after this lane

Cell = what exists. `R` rules + checker with negative / at-limit / exact tests (crate `pipe71`, `P71-*`), `M` PHY + MAC model (`pipe71::phy` / `mac`, 20 seeds), `S` SystemVerilog
reference, `E` Carcilator end to end against an existing link model over the PIPE pins, `x` the earlier crates' own coverage (`PIPE-*` / `U3-PIPE-*`, unchanged unless noted),
`-` not applicable to that mode, `0` nothing.

| topic | PCIe original | PCIe SerDes (incl. 64 / 128 GT/s) | USB3 original | USB3 SerDes | USB4 | SATA | DisplayPort |
|---|---|---|---|---|---|---|---|
| architecture, widths, Tables 3-1..3-7 | RME x | RM | RME x | RMSE (Gen 1, 10-bit) | RM | RM | RM |
| message bus | RME x | RM | R (framing, NELB / pair / LFPS registers) | R | RM | RM | RM |
| PCLK, Max PCLK, synchronous timing | RME | RM | RME | RME | RM | RM | RM |
| rate / width / PCLK change | RME x | RM | RME x (8.4.2 fix) | R (Gen 1 only) | RM | RM | RM |
| power states, deep power management, Restore# | RME x | RM | RME x | RME | RM | RM | RM |
| receiver detect, LFPS, OOB | RME x | RM | RME x | RME | RM | RM | RM |
| equalization, margining | x (earlier crate only) | 0 | 0 | 0 | 0 | - | 0 |
| elastic buffer | x | - | x | - | - | 0 | - |
| block alignment, 128b/130b, 128b/132b | x | 0 | R (cadence rule, known model gap) | 0 | 0 | - | 0 |
| low pin count / SerDes variants | 0 | RM | 0 | RMSE | RM | RM | RM |
| MacCLK lane, NELB, pair switching | 0 | RM | 0 | 0 | RM | RM | RM |

What has **no work** in this lane (and none before): equalization and Rx margining outside PCIe original (registers exist in `pcie-pipe`), the SATA elastic buffer
(ALIGN add / remove, AlignDetect), block alignment and the Gen 3+ blocks on the SerDes architecture, the L1-substate sideband (RxEIDetectDisable / TxCommonModeDisable as a PHY
function), SV or Carcilator coverage for USB4, SATA and DisplayPort (there is no link model for them in this repository), a PCIe SerDes lane against the pcieVhost (the
pcieVhost speaks 8b/10b code groups to `pcie-pipe`'s PHY; a SerDes PHY and an SV 8b/10b MAC for PCIe were not written), the USB 10 GT/s PCLK / `TxDataValid` cadence of
section 8.28 in the model (finding 2).

## Findings against the existing code and the specification

1. FIXED. `U3-PIPE-10` (usb3-pipe) allowed Rate changes in P0 or P1 citing section 8.4.1 (PCIe mode, "defined here"); 7.1 section 8.4.2 (USB mode) says P0 or P2 with
   TxElecIdle and RxStandby asserted. Checker, tests, catalogue and the cite are corrected (the SV MAC and the model never changed rate in P1: both USB E2E builds pass).
2. OPEN (model gap, the checker is right). USB 10 GT/s original PIPE: section 8.28 and Table 3-3 give 8-bit at 1250 MHz with `TxDataValid` / `RxDataValid` low for one clock every
   N = 2 blocks; `usb3-pipe`, `usb3-pipe-carc` and `tb_usb3.sv` run PCLK = byte time (825 ps) with every byte valid, and `U3-PIPE-11` demands `RxDataValid` on every byte. The
   Gen 2 E2E builds show `P71-DV-01` / `P71-DV-02` on every run (counted apart as KNOWN-GAP by `tools/pipe/run_p71.sh`, never as a pass).
3. `tools/pipe/run_faults.sh` accepts a fault when the wanted rule is among those reported (`grep -Eqw`; one row accepts two rules). Run without the early stop, the existing
   PCIe matrix reports several rules for one MAC fault (for example `+PIPE_MAC_FAULT=2`: PIPE-RATE-01 and PIPE-RATE-03; `=4`: PIPE-DV-01, PIPE-DV-02, PIPE-PWR-02, PIPE-STA-02).
   The `P71-*` runs of `run_p71.sh` compare exact sets; faults that cascade in the MAC itself list the cascade (`=14`: P71-PWR-03 and P71-PWR-04).
4. Table 2-1: PCLK as PHY output and the legacy pin interface are not allowed for PCIe 5.0+ (and USB4 / DP); `P71-CFG-07` checks it. The existing Gen 5 builds of `pcie-pipe` run
   `PCLK as input` (checked: the PCIe E2E runs with `pcie_gen` 2).
5. Specification inconsistencies found (`docs/design/pipe71.md`): PclkChangeOk release timing (Table 6-7 vs 8.4.1), `TxDetectRx` in SATA mode (Table 6-5 vs Table 8-7),
   cross-references to Table 8-1 / Section 8.3.4.
6. Limits of the E2E mapping: the usb3 model has no Width, PCLK Rate or RxStandby pin, so `RATE-02` and the RxStandby half of `RATE-01` cannot fail on USB 3 (the mapping
   synthesises those pins); there is no RxCLK pin, so `P71-SDS-03` cannot fire end to end; the PCIe testbench has no seed knob (deterministic), the 20-seed sweeps are the Rust
   bench and the USB 3 `+USB3_SEED` runs.
7. Licence: `crates/pcie-pipe-carc` is GPL-3.0-or-later and now links the proprietary `pipe71`: a combined work for internal use only until the owner decides (PLAN.md section 7).

## Where things are

* `crates/pipe71`, `tools/pipe/gen_tables.py`, `tools/pipe/run_p71.sh`, `docs/ref/pipe/{versions,rules-modes,mutation-report71}.md`, `docs/design/pipe71.md`.
* usb3: `crates/usb3-pipe` (SerDes arm, `U3-PIPE-10`), `crates/usb3-pipe-carc`, `rtl/usb3_ref/pipe_serdes_codec.sv`, `rtl/usb3_ref/pipe_8b10b_tab.svh` (generated by
  `crates/usb3-pipe/tests/gen_8b10b.rs`), `rtl/usb3_ref/tb_usb3.sv` (`+SERDES`), `tools/usb3/{build.sh,gen_shell.py}`.
* pcie: `crates/pcie-pipe-carc` (the `P71 RULES` line).

## Resume (what is left, in order)

1. The Gen 2 `TxDataValid` / `RxDataValid` cadence (finding 2): PCLK 800 ps, a gap cycle every 33 PCLK in `usb3-pipe/src/phy.rs` (`rate == 1`), `usb3-pipe-carc`
   (`G2_TICK_PS` vs the 800 ps PCLK), `tb_usb3.sv` (400 / 400 ps), `usb3_dev_pipe.sv` (TxStartBlock / TxDataValid generation and the receive side); then the `g2` run of
   `run_p71.sh` moves from KNOWN-GAP to pass.
2. PCIe SerDes lane against the pcieVhost: `SerdesPhy` in `pcie-pipe` (10 / 20 / 40-bit groups to the partner), an SV 8b/10b MAC adapter (the usb3 codec module is the template),
   gen_shell ports, an E2E build.
3. USB 3 SerDes at 10 GT/s (10-bit slices carrying 128b/132b), PCIe SerDes 64 / 128 GT/s data path.

## Gates on the final tree (commit d75c3d9e; sources of the tests identical to b9de0380)

* `cargo test --release -p pipe71 -p usb3-pipe`: 301 passed (pipe71 263, usb3-pipe 38), 0 failed; `cargo clippy --release -p pipe71 -p usb3-pipe --all-targets -- -D warnings` clean;
  `crates/usb3-pipe-carc` and `crates/pcie-pipe-carc` (out of workspace) clippy `-D warnings` clean (two pre-existing lint errors in pcie-pipe-carc fixed).
* `tools/usb3/test.sh`: 439 passed (usb3 + usb3-pipe), 0 failed, clippy clean. `tools/usb3/run_all.sh hub`: 3 of 3 match.
* `tools/pipe/run_p71.sh`: PCIe 23 of 23 exact sets (1 clean + 14 MAC + 8 PHY fault runs); USB 3 41 pass runs (20 seeds original, 20 seeds SerDes, 1 SerDes PHY fault) + 2 known-gap runs, 0 mismatch.
* Mutation: `docs/ref/pipe/mutation-report71.md` (849 mutants, 842 killed, 7 equivalent, 0 unexplained).
* The PCIe binary was built at b9de0380; the usb3 binaries at a3576f6f (the later commit changes only the timeout of a detect started with TxElecIdle deasserted, which no usb3 run exercises);
  d75c3d9e changes the pcie-pipe-carc source only by two clippy fixes (one logging statement).


## Round 2 (pipe2 lane): state at hand-back

DONE (committed): item 1 partly. The P71 checker no longer lives in the GPL `pcie-pipe-carc`: new proprietary `crates/pipe71-carc` (foreign module `Pipe71Mon`, pin observer,
`Cargo.toml.in`), `rtl/pipe_ref/pipe71_mon.sv` (`pipe71_mon_bus`, instantiated in `rtl/pipe_ref/tb.sv`), `tools/pipe/build.sh` builds both crates. `pipe71` dependency removed from
`pcie-pipe-carc`. `tools/pipe/run_p71.sh pcie`: 23 of 23 exact (rebuilt, OUT_ROOT=/mnt/bulk/carc-scratch-models/pipe2/out). `tools/pipe/license_gate.py [--selftest]` added
(selftest proves a deliberate GPL->proprietary edge is caught). LICENSE.md list corrected to the manifests (pcie-pipe-carc and pcievhost-carc are GPL and were missing; the removal of usb3-pipe from the list is REVERTED in
round 3: the owner decides on that crate). usb3-pipe(-carc) are proprietary in their manifests: no violation there.

STILL FAILING the gate (pre-existing, not from round 1; each needs an owner decision or a split):
* `pcie-pipe-carc` -> `pcie-rev` (normal dep, `pcie_rev::applies_index` for +PIPE_SPEC_REV): move the revision filter to a proprietary observer or inject it via a generic closure/plusarg.
* `pcie-flit-phy` -> `pcie-flit` (proprietary, normal dep).
* `pcievhost` dev-dep -> `pcie-rev` (tests only): move those tests to a proprietary test crate.
Then: add `python3 -I tools/pipe/license_gate.py` to tools/usb3/test.sh or a pipe test script, and also make tools/pipe/build_blk.sh / test_shells.sh generate pipe71-carc/Cargo.toml if they need the monitor (they do not use it now).

NOT STARTED: items 2 (Gen 2 cadence), 3 (exact fault sets), 4-9. See the Resume list above (still valid) and the task list: exact-set run_faults.sh, PCIe SerDes E2E, USB4/SATA/DP (no link models in crates: usb4*, dp exist; no sata*),
PHY behaviours, PCIe seed knob, audit of the nine `extracted` rows, gates (mutation <= 8 workers, run_p71.sh, run_faults.sh, usb3 test.sh/run_all, cargo test, clippy).
Note: finding 7 above (GPL links proprietary pipe71) is now resolved for pipe71.


## Round 3 (licgate lane): the licence boundary is clean

`python3 -I tools/pipe/license_gate.py` reports 0 violations; `tools/license/test.sh` runs it and `--selftest`. The three violations were removed by moving the proprietary-using part into a
proprietary crate that depends on the GPL crate (no licence field edited):
1. `pcie-pipe-carc` -> `pcie-rev`: `PipePhyCore::with_applies(init, applies)` (generic `pcievhost::specrev::Applies`; the `Foreign::new` of the GPL crate applies every rule) + new proprietary
   `crates/pcie-pipe-rev-carc` (`PipePhyRev`, `Cargo.toml.in`) = `PipePhyCore` built with `pcie_rev::applies_index`. `gen_shell.py` now declares `pcie_pipe_rev_carc::PipePhyRev`;
   `build.sh`, `build_blk.sh`, `test_shells.sh` generate its Cargo.toml and pass `--rust-dep pcie-pipe-rev-carc` (it pulls `pcie-pipe-carc` in by path). Behaviour with `+PIPE_SPEC_REV` unchanged.
2. `pcie-flit-phy` -> `pcie-flit`: the GPL `pcie-flit-phy` keeps the pcievhost-only half (`SpecPhyEnd`: `send_body` / `recv_body`, `spec_pair`, fault hook, counters); new proprietary
   `crates/pcie-flit-bind` holds `SpecPhy` (newtype, `FlitPhy` impl, `Deref` to `SpecPhyEnd`), `port.rs` (NodePort), `retimer.rs` and all six integration tests (moved, `git mv`).
   NOTE for the owner: the moved `port.rs` / `retimer.rs` / tests still carry `SPDX-License-Identifier: GPL-3.0-or-later` headers (not edited: no relicensing); they now live in a proprietary crate.
3. `pcievhost` dev-dependency on `pcie-rev`: the unit-test helpers `only` / `only64` no longer consult `pcie_rev`; they check the exact rule set and the `RevFilter` plumbing with a stand-in table
   (`specrev::test_applies`, cfg(test)). The real table against its oracle is judged for every rule ID of `checker::RULES`, `retfwd::RULES`, `retltssm::RULES`, `l0plink::RULES` (127 IDs, 6 revisions)
   by the new proprietary test `crates/pcie-rev/tests/rule_tables_pcievhost.rs`. All 92 IDs the `only()` calls use are in those tables. `neg_phy_wid_01_x12_and_x32_by_spec_rev` uses an apply-all filter
   (it tests the rebuilt checker, not the table).
The gate: `usb3-pipe` listed in LICENSE.md but proprietary in its manifest is a NOTE, not a failure (`OWNER_PENDING`); any other mismatch fails. LICENSE.md: usb3-pipe restored, pcie-pipe-carc and pcievhost-carc kept.
Gates (licgate lane): `tools/license/test.sh` PASS (126 crates, 7 GPL, 0 violations; selftest: injected edge caught, LICENSE.md missing-GPL and extra-proprietary variants reported, usb3-pipe tolerated);
`cargo test --release -p pcie-flit-phy -p pcie-flit-bind -p pcievhost -p pcie-rev`: 555 passed, 0 failed (pcievhost lib 320, pcie-flit-bind 6 test binaries, rule_tables_pcievhost 1);
clippy `-D warnings --all-targets` clean on those four and on `pcie-pipe-carc`, `pcie-pipe-rev-carc`; `tools/pipe/run_p71.sh pcie`: 23 of 23 exact; `tools/pipe/run_spec_rev.sh`: ALL PASS (17 runs, through PipePhyRev);
`tools/pipe/check_ports.py` ok; oracle/g3.sh over the 45 fork scenarios: 44 PASS, `usercodeSiEq` equal for 778,553 of 778,554 compared edges, the single divergence is the oracle golden's own truncated last record
(the golden was killed at the 900 s cap; no pcievhost non-test code changed). Not run: `tools/pipe/test_shells.sh` (only its Cargo / --rust-dep lines changed, same as build.sh).
No `tools/pcie-flit` / flit-phy `test.sh` or `run_all.sh` exists: the crates' verification is the cargo tests above.

Remaining (not this lane): items 2-9 of Round 2 as listed above. (The README.md / usb3-pipe owner decision is closed by Round 4 below.)

## Round 4 (licgate2 lane): usb3-pipe and the pcie-flit GPL files are GPL, with no proprietary dependency

Gate: `tools/license/test.sh` PASS (126 crates, 8 GPL: pcie-flit-phy, pcie-pipe, pcie-pipe-carc, pcievhost, pcievhost-carc, pcievhost-cref, pcievhost-scenarios, usb3-pipe; 0 violations). The usb3-pipe tolerance
(`OWNER_PENDING`, the NOTE) is gone: any LICENSE.md / manifest mismatch fails; the gate also checks the README.md licence section against the manifests. The selftest proves that an injected
GPL -> proprietary edge, a missing or an extra LICENSE.md entry, a listed-but-proprietary crate and a README.md omission are each reported.

**Item 1 (commit 48117c56): `usb3-pipe` is GPL-3.0-or-later** (manifest and SPDX headers on every file), depends on nothing proprietary.
- New in `crates/usb3-pipe/src`: `code.rs` (8b/10b encode / decode / running disparity, written from USB 3.2 6.3.1 and Appendix A) over `code_tab.rs` (GENERATED by `tools/usb3/gen_8b10b_tab.py` from the
  spec's Tables A-1 / A-2 text, not from model code), `comp.rs` (ONES_RUN / GROUP_ONES / GROUP_ZEROS, `cp_bit`, `PatGen`: 6.4.4, Table 6-14, "defined here" choices marked), `line.rs` (its own `LineItem`
  and `Sym`), `rules.rs` (own `rule_enum!` and `Violation<PipeRule>`; rule IDs, text and output format unchanged).
- Bridge: `crates/usb3-pipe-carc/src/bridge.rs` (proprietary) converts `usb3::checker::LineItem` <-> `usb3_pipe::line::LineItem` and wraps `Phy`, `Phy2`, `PipeChecker` (Deref to the GPL type; only
  `tick` / `cycle` / `split_lanes` shadowed). `usb3-pipe-carc` / `usbhc-carc` are otherwise unchanged.
- Proof: proprietary `crates/usb3/tests/gpl_pipe_equals.rs` (usb3 dev-depends on usb3-pipe): `usb3_pipe::code` equals `usb3::code` for every (d, k, rd) encode (1024 combinations, 536 defined), every
  (group, rd) decode incl. high bits set (4096), all special-symbol constants, `cp_bit` for CP0..20 over 70,000 bits, `PatGen` for CP10..16 over 63,000 symbol times plus pattern switching and stop.
  `rtl/usb3_ref/pipe_8b10b_tab.svh` regenerated from the GPL codec: only the comment line differs (the whole table is identical).
- usb3-pipe tests: 38 pass. The one test that used `usb3::sym2::SymTx2` as its Gen 2 stream source (`block_mode_round_trip_at_10gt`) now builds its 128b/132b stream by hand (SYNC block, control
  blocks, data blocks, a SKP ordered set), same assertions.

**Item 2 (commit ab1dbaca): the pcie-flit-bind GPL files are back in a GPL crate** (`pcie-flit-phy`, which depends on pcievhost only).
- `pcie-flit-phy/src/node.rs`: the generic interface: `PortNode` (what the flit port needs), `TestNode` (traffic, L0p and event counters the scenarios use), `FlitCheck`, `DlpCodec` / `DlpInfo` / `L0pDllp`
  (what the Retimer reads of a flit's DLP; the encoding is the node's). `port.rs` (`NodePort<N: PortNode>`) and `retimer.rs` (`retimer(codec)`; NOP DLPs built with `pcievhost::specphy::flitio::Dlp`)
  moved back (git mv) and made generic. The six former tests are generic scenario functions in `pcie-flit-phy/src/suite/*.rs` (11 scenarios).
- GPL test double `pcie-flit-phy/src/toy.rs` (`ToyNode`, `ToyCheck`, `toy_codec`): IDLE -> NOP -> payload handshake, sequence numbers, Ack / Nak / replay, an L0p Request / Ack / Nak engine with
  arbitration; one TLP per flit, no flow control (not a model of pcie-flit). `pcie-flit-phy/tests/toy_suite.rs` runs the 11 scenarios with it: 11 pass.
- Proprietary `pcie-flit-bind`: `node.rs` (`Node` = `PortNode` + `TestNode` for `FlitNode`, `Check`, `codec()`), a `NodePort` alias, `SpecPhy` unchanged; `tests/suite_with_pcie_flit.rs` runs the same
  11 scenarios with pcie-flit: 11 pass.

Verification (licgate2): `cargo test --release -p usb3 --test gpl_pipe_equals`: 5 pass; `-p usb3-pipe`: 38 pass; `tools/usb3/test.sh`: 444 pass, clippy -D warnings clean (usb3, usb3-pipe, usb3-pipe-carc);
`-p pcie-flit-phy -p pcie-flit-bind`: 11 + 11 pass, clippy -D warnings --all-targets clean; `tools/usb3/run_all.sh hub` (fresh OUT_ROOT): 3 of 3 runs match; `tools/pipe/run_p71.sh pcie`: 23 pass,
0 mismatch; `tools/pipe/run_p71.sh usb3`: 41 pass, 2 known-gap runs (the documented usb3-g2 PIPE 8.28 gap, unchanged), 0 mismatch. oracle/g3.sh not run: no pcievhost source changed.
