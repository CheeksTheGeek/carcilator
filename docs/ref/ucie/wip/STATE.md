<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. -->
# UCIe round 5: state (RESUME note, paused for budget)

## Done (commits on branch worktree-agent-a113fa139e922acf2)
* 97d24370 item 1: UC-LN3 judged in every LFSR test and in ACTIVE (late-fault path), fault 140 drives LFSR, `+UCIE_LATESV/LATERUST +FAULT=140` runs back (6 runs match under Carcilator). `tests/lane_map.rs`.
* 95a13b9f, 127d65bc item 2: Force Link Reset in `ucie_die.sv` (`flr_reinit`), keyed on the Compliance Mode field; UC-CP6; comp scripts `+UCIE_COMP=5/6/7`; faults 180..183 (21 COMP runs matched). `tests/flr.rs`. Model bug fixed: RDI/FDI Active -> Reset on TRAINERROR now goes through LinkError.
* 0adde9a1, a8072d59 item 5 (partial): Adapter LSM LinkReset/Disabled (Rust Adapter, PHY, SV, UC-LD1/LD2), `+UCIE_LD=1..4`, faults 190..192, `tests/linkdown.rs`; spec-review.md, README 7c. LD runs 198..206 matched; faults 190 and 192 were reworked afterwards and are only re-verified by the final matrix.
* 620aaad9 survivor tests `tests/mut5a..d.rs` (146+ unit tests pass, clippy clean on ucie and ucie-carc at a8072d59).

## In flight (left running, do not wait)
* Final matrix, fresh OUT_ROOT `/mnt/bulk/carc-scratch-models/ucie5/final`, SWEEP=1, log `/mnt/bulk/carc-scratch-models/ucie5/final.log`, per-run `final/summary.txt`: 172 of about 417 runs done, 0 MISMATCH at the pause. It builds from the tree: do not edit crates/ucie/src, crates/ucie-carc or rtl/ucie_ref until it ends. Final line `ucie runs: N, match: M, mismatch: K`.
* Source mutation `m3` (mut3.sh, 14 workers): `/mnt/bulk/carc-scratch-models/ucie5/m3.tsv` / `m3.log`, earlier pass `m1.done.tsv` (140 rows, 130 killed, 10 survived). About 109 m3 rows at the pause. Scope of m3: chk, ifc emission mutants and token mutants of sb, lane, mb, msg, regs, link, fmt2, phy. d2d.rs (about 2750 token mutants), mpg, flit256, mgchk, pins, chk.rs token mutants (mut2.sh) were NOT started.

## Remaining steps
1. Wait for `final.log` to print `ucie runs`; any MISMATCH (rc=124 = machine contention) means rerun in a new OUT_ROOT. Quote the counts.
2. Let m3 finish (or stop it at a chosen time and record counts); then rerun survivors against the current tests: `tools/mutate/mutate.py ... --only m3.tsv` (same args as `/mnt/bulk/carc-scratch-models/ucie5/mut3.sh`). Rerun every `cap-timeout` kill and every kill without a test name on a quiet machine before counting it.
3. Triage the survivors: killed by tests/mut5a..d.rs so far: LtResetDwell, LtExit, SbTimeout (both sites), PnX, PmEntry, PmRequest, SbCpl, SbCpl form, RgRead data default, SBFE/SFES, unmapped-address compare, Test Status volatile. Still open at the pause: mailbox `volatile` conditions at chk.rs:1082 (needs a mailbox timing test, `tests/mbx.rs` style) and everything in m3 after row 70. Each survivor needs a cited test or a written equivalence argument in `mutation-report.md`; unexplained ones must be listed, not hidden.
4. Run `mut2.sh` (chk.rs token mutants, mpg, flit256, mgchk, pins) and a d2d.rs region pass; or state the exclusion in the report.
5. Rerun `tools/ucie/mutate.sh` (limits and rules switched off: now 27 limits incl. flr_ms, ld_ms, and 106 rules) with the ucie5 CARGO_TARGET_DIR; update `mutation-report.md`.
6. Run `tools/ucie/test.sh` with `CARGO_TARGET_DIR=/mnt/bulk/carc-target/ucie5 TMPDIR=/mnt/bulk/carc-scratch-models/ucie5/tmp` (rewrites crates/ucie-carc/Cargo.toml: after the matrix builds are done) and `cargo clippy` on ucie and ucie-carc.
7. Update README section 5 (run counts), section 7 (mutation), then commit. Delete `/mnt/bulk/carc-target/ucie5*` and `/mnt/bulk/carc-scratch-models/ucie5/mtmp` at the end (`/mnt/bulk` inodes were at 93%).

## Specification review (item 5): still OPEN
Mandatory behaviour not implemented, each with the clause and quote in `spec-review.md`: Adapter LSM PM negotiation (3.5, 3.6), Runtime Link Testing parity (3.9), sideband receiver parity check to LinkError (7.1.3.1/2), hardware-driven register bits and Link Control enables (9.5.1.5/6, 9.5.3.x), Management Transport Heartbeat / Init Done flows (8.2.5.1.3, 8.2.4.4), Runtime Recalibration responder (4.6), RDI/FDI stall handshake (10.3.2), Advanced Package clock/track/Valid and sideband repair (4.3.4..6; mandatory status not established), Format 2 without Retry (not established). Order of value: see the list order above; each needs the full bar (model, SV, rule, tests, run, fault run, mutation).
