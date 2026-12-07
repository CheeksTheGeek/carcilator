# UFS lane state, round 3 (lane `ufs3`)

Worktree branch `worktree-agent-aa95f14a9d7b5e657` (merged `worktree-agent-ad5147c5b7f64a3f1` and `main`). Scratch `/mnt/bulk/carc-scratch-models/ufs3`, targets `/mnt/bulk/carc-target/ufs3*`.
Env: `OUT_ROOT=/mnt/bulk/carc-scratch-models/ufs3/out UFS_TARGET_ROOT=/mnt/bulk/carc-target/ufs3-carc TMPDIR=/mnt/bulk/carc-scratch-models/ufs3/tmp`.

## Done (commits on this branch, see `git log`)
* item 2 (goldens against the tables, `docs/ref/ufs/golden-verification.md`): found and fixed a layout defect (Query Function / Task Management Function in byte 5 and the Query Response in byte 6, JESD220 Tables 10.3, 10.27, 10.33, 10.46; the model had 6 / 7), six reserved-field gaps (NOP LUN / bytes, DATA IN / RTT / TM RESPONSE Device Information, HintControl bits), the TM service response 04h (Table 10.32); `tests/layout.rs` pins them with literals; the SV reference follows.
* more model bugs found by the new spec-oracle tests (`tests/concurrent.rs`, `tests/sweep.rs`, `tests/mcq_regs.rs`): the device never sent a READY TO TRANSFER to a write that waited for a free slot (`dev.rs issue_waiting_rtts`); checker gaps: a NOP IN that never comes (UFS-T9, now reported at the deadline), the Initiator ID of DATA OUT and TM RESPONSE.
* host memory structures moved above 4 GiB (`drv.rs HI`) so that the upper address registers are exercised; driver counters pinned (`tests/golden/stats-session.txt`).

## Mutation (item 1)
Source of truth: `tools/ufs/mutate_src.sh`, `tools/ufs/mutation_triage.py`, `tools/ufs/mutation_check.py`, classes in `tools/ufs/mutation-classes.tsv`.
Rerun in flight: `/mnt/bulk/carc-scratch-models/ufs3/r4.tsv` (log r4.log, list r4-redo.tsv, reused rows r4-keep.tsv, built by `mk3.py`: `bash mk3.sh r4 keep2.tsv r2.tsv r3.tsv`).
Resume: when r4 ends, `python3 tools/ufs/mutation_triage.py r4-keep.tsv r4.tsv` (later files override), look at the unexplained groups, kill them with tests (cite JESD220 / JESD223) or add a class with a real argument, rerun the survivors that tests were added for with `MUT_ONLY`, until `python3 tools/ufs/mutation_check.py` prints `unexplained: 0`. Then write `docs/ref/ufs/mutation-report.md` from `.head`, counts and classes.

## Gates still to run on the final SHA
`cargo test --release -p ufs`, clippy ufs and ufs-carc (`tools/ufs/test.sh`), `tools/ufs/run_all.sh` with SKIP_BUILD unset (the last full run 263/263 was before the layout fix: rerun), the 20 seeds (`rules` 20 seed tests inside cargo test and 20 seeds per config in run_all).

## Update at the end of the lane
r4 was stopped at 283 / 1549 (coordinator cap: 8 workers, delete target dirs). Rows: r4-keep.tsv + r4.tsv in scratch; triage output `docs/ref/ufs/mutation/unexplained.txt` (1145 unexplained, mostly rows not rerun with the new tests). Resume with `bash mk3.sh r5 keep2.tsv r2.tsv r3.tsv r4.tsv` (scratch `/mnt/bulk/carc-scratch-models/ufs3`), WORKERS=8, then triage; delete `/mnt/bulk/carc-target/ufs3-mut*` after each round.
