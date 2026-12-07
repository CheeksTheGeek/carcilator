<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. -->
# UCIe round 8: state (RESUME note, lane ucie7d)

Branch `worktree-agent-a1aea8a2db90575f5` (round 7c tip `worktree-agent-a2b573ff8d5a2b24c` merged, then `main`). Scratch: `/mnt/bulk/carc-scratch-models/ucie7d` (`b.sh <script> ...` runs a repo script with the
lane's environment: TMPDIR, CARGO_TARGET_DIR `/mnt/bulk/carc-target/ucie7d`, OUT_ROOT `/mnt/bulk/carc-scratch-models/ucie7d/out`). Earlier rounds' STATE (rounds 7 / 7b / 7c) is in the git history of this file.

## Done and committed in this lane (both items on the Advanced Package x64 path, `adv` config)
* **Item 2, data lane repair in the SV x64 module** (4.3.1 .. 4.3.3, MBINIT.REPAIRMB steps 4 .. 6, MBTRAIN.REPAIR): `ucie_die.sv` decides (`lr_decide`), announces ({Apply repair req} data = TRD_P[3:0]),
  remaps its Transmitter pins (`tx_ui_step`, applied at a UI with a clock edge so UC-MB7 holds), follows the Rust die's {Apply repair} with a Receiver lane map (`rxl[]`, `rxmap_set`), re-tests, and goes to TRAINERROR on a
  failure after the repair / more than two lanes in a group; MBTRAIN.LINKSPEED error -> REPAIR path likewise (repairs add up). New rules UC-LN5 (the announced repair names exactly the failed lanes) and UC-LN6 (the repair is
  checked by a repeated test); faults 222 (LN2), 223 (LN5), 224 (LN6); `UCIE_STUCKSV/_RUST/_LATESV/_LATERUST` take lists; PASS line `dlrep_rust_tx / dlrep_rust_rx / dlrep_sv_tx / dlrep_sv_rx`; config `advr` (reversed board).
  Model bugs fixed: Rust die LINKSPEED-error repair replaced the lane list and ignored reversal; checker did not learn a late repair's lane map (UC-TR4 / AD1 / AD6 false reports).
* **Item 1, sideband repair** (4.5.3.2, 9.5.3.39 bits 23:16): `crates/ucie/src/sbrepair.rs` (decisions), `phy.rs` (four Receiver combinations, Result in {SBINIT Out of Reset} MsgInfo[3:0], functional pair from step 8,
  `SbFlt`), `pindef.rs` (`sbd / sbck / sbdrd / sbckrd` stuck defects), `chk.rs` (UC-SR1 mirror, UC-SR2 Result against the declared defects, UC-SR3 functional pair only, register fields in UC-RG5), `d2d.rs` register,
  SV x64 module (ports `rx_sb_drd / rx_sb_ckrd / tx_sb_drd / tx_sb_ckrd`, four combinations, apply, register read), `gen_shell.py` / `tb_ucie.sv` / `ucie-carc` plumbing; faults 225 .. 227 = SR1 .. SR3, 228 = RG5;
  PASS line `sbres_rust / sbres_sv`. 138 rules now (see rules.md); definitions "defined here" are in spec-review.md (Round 8 section).
* Tests: `tests/lanerep.rs` (6: repairs at the ends / two per group / both groups / late, board straight and reversed, three failures not repairable, LN5 / LN6 at their limits and tick-exact), `tests/sbrepair.rs` (12: priority,
  each pin both levels both directions, one combination left (4 cases), both directions, unrepairable, SR1 / SR2 / SR3 faults of the Rust die, tick-exact SR2 / SR3), `negatives.rs` arms for LN5, LN6, SR1 .. SR3.
* E2E (`tools/ucie/run_all.sh adv advr advrep advrev`): 70 / 70 match (adv: no-defect, STUCKSV / STUCKRUST at lanes 0, 5, 31, 32, 63, pairs 5,20 / 7,40, four lanes, both directions, with clock defect, late failures;
  advr: reversed board; sideband: every pin both directions, two-pin defects, both directions at once, with a data lane and clock defect; faults 222 .. 228 each caught by exactly its own rule).

## Round 9 (lane uciemut2)
Committed: the `UCIE_SB_DEBUG` eprintln removed from `chk.rs` `oor_seen`; the rlt.rs:57 equivalence argument and the nine `lr_decide` hand mutants in `mutation-report.md` (6 killed, H2 / H3 / H8 survive, stimuli planned there). `cargo test --release -p ucie`: 288 passed, 0 failed (40 test binaries); clippy `-D warnings` clean; `tools/ucie/test.sh` rc 0. The seed sweep of adv runs was done in 2537a898.

## Round 11 (lane uciesurvA): m1 survivors of ckchk.rs / ckrepair.rs / mb.rs / phy.rs / sbrepair.rs
DONE: all 174 re-run and triaged (`mutation-r8-repair.md`): 130 killed by `crates/ucie/tests/mut_repair.rs` (47 tests), 44 argued equivalent / unobservable, 0 unexplained. `cargo test --release -p ucie` 335 passed in 41 binaries, clippy `-D warnings` clean, `tools/ucie/test.sh` rc 0.
Still open for the chk.rs lane: the chk.rs survivors of m1 are untouched. Two recorded limits (not equivalence in general, only in the closed model): `phy.rs:798` (a REPAIRVAL {apply repair} with MsgInfo[1:0] != 0 would need a foreign message source) and `phy.rs:1651` (MsgInfo of a standard package's {SBINIT out of Reset} would need a wire decoder).
Scratch: `/mnt/bulk/carc-scratch-models/uciemutA` (`mut2.sh <name> <workers> --only <tsv>`, `r1..r5.tsv`, `final_survivors.txt`); all target dirs deleted.

## Left (exactly)
1. **The mutation run of the previous lane is NOT dead**: `/mnt/bulk/carc-scratch-models/uciemut/mut.sh m1` (pid 2362247, worktree agent-a5d2ece1fe62f7072, targets `/mnt/bulk/carc-target/uciemut-mut-m1-*`, 8 workers) had 512 rows at 03:45 (199 at lane start) and grows about 2.5 rows per minute; 1,623 mutants in all, so about 8 more hours from 03:45. Results `/mnt/bulk/carc-scratch-models/uciemut/m1.tsv` (status is column 8: KILLED / SURVIVED / CFAIL / TIMEOUT; an empty last column is SURVIVED, CFAIL or TIMEOUT, so read column 8). Do not start a second run: wait until `m1.log` ends with `done`, then triage. Its tree still has the 3-line debug block, so its chk.rs ids / regions are 3 lines higher than HEAD after line 1128. My aborted duplicate (killed at 257 rows to stay within 8 workers) is `/mnt/bulk/carc-scratch-models/uciemut2/m2.tsv` (HEAD numbering; scripts `mut.sh` / `regions.txt` there are renumbered for HEAD and point at this worktree). Survivor census so far: 40 of the first 203 m1 rows (ckchk.rs / ckrepair.rs) and 84 of 257 m2 rows. Triage to zero: each survivor killed by a new cited test or argued in `mutation-report.md`; re-run survivors with `--only <tsv>`.
2. DONE in round 10 (lane uciehm): H2 / H3 / H8 killed with `+UCIE_RETESTSV` and `+UCIE_HEALSV` (+ `_RUST` variants, Rust side only unit-untested), all nine hand mutants killed (`mutation-report.md`); `cargo test -p ucie` 288 passed, `tools/ucie/test.sh` 288, `run_all.sh adv advr` 72 / 72 match. Note: `run_all.sh` is re-read by bash while it runs, so never edit it while a mutation or run is in progress.
3. **Final gates on ONE final SHA** (coordinator): the full `tools/ucie/run_all.sh` (RUN_TIMEOUT=3600, ~3 h, all configs incl. `advr`), then `SWEEP=1 SKIP_BUILD=1` with the SAME OUT_ROOT, then `tools/ucie/test.sh`; update README section 5 counts.
4. Known limits (spec-review.md, round 7 and 8): the Receiver side of a data lane repair has no checker rule (an error there ends in TRAINERROR only); a failed redundant lane after the repair is not reported; sideband short
   defects are not accepted; SV mute-responder not E2E-tested; Rust-die `CkFlt` / `SbFlt` faults on the Rust side are unit-tested only, the E2E faults are the module's.
