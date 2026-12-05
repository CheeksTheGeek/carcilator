# UFS lane state, round 2 (lane `ufs2`) - PAUSED by the coordinator

Worktree branch `worktree-agent-ad5147c5b7f64a3f1` (HEAD 3ee9e066 before this file). Scratch `/mnt/bulk/carc-scratch-models/ufs2`, targets `/mnt/bulk/carc-target/ufs2*`.
Env for every script: `OUT_ROOT=/mnt/bulk/carc-scratch-models/ufs2/out2 UFS_TARGET_ROOT=/mnt/bulk/carc-target/ufs2-carc TMPDIR=/mnt/bulk/carc-scratch-models/ufs2/tmp CPUS=19-31`.

## Done (commits)
* item 2 unhooked literals: `tests/limits.rs` (42746898).
* item 4 Rust model: Secure Write Protect, RPMB Purge, Advanced RPMB, rules UFS-R9..R16 (9ed8d03b); UFSHCI auto-hibernate, HCI-H14/X14-X16 (efcb6fd3); MCQ mode, HCI-H15..H17/X17..X21 (cec55aea). Bugs fixed: stale aborted-tag set in LinkChk, CAP.LSDBS bit. 130 rules, 138 defects (+1 derailing `McqCqNoWrap`).
* item 3 SV reference: `rtl/ufs_ref/ufs_ref_dev.sv` runs the whole session (`+UFS_SV`: resets, TM, power modes, RPMB + HMAC, batches) with 0 violations (a39add0f, f68c00aa, 00955960); `tools/ufs/run_all.sh` runs all host defects against it. First full run 257/263 matched; the 6 mismatches were fixed and rechecked by hand.
* item 1 tooling and kill tests: `tools/mutate/mutate.py --invert-regions`, `tools/ufs/{mutate_src.sh,mutate_rev.py,mutation_check.py,mutation_triage.py,mutation-classes.tsv}`; tests `tests/{table,fields,reserved,device,reset,stats,hci_fuzz,hci2}.rs` and `tests/golden/*`.
* rev.rs mutation: 60 mutants, 51 killed, 9 not compiled, 0 survived (`/mnt/bulk/carc-scratch-models/ufs2/mrev.tsv`).
* README and versions.md updated; `docs/ref/ufs/mutation-report.md.head` is the static part of the report.

## In flight (left running)
* run_all: `/mnt/bulk/carc-scratch-models/ufs2/out2/run_all.log` (final line "runs matching their expectation").
* mutation m6 (hci mcq drv rpmb rpmb_adv scsi sys; test subset, timeout 100): `/mnt/bulk/carc-scratch-models/ufs2/m6.tsv` (1054 rows, log m6.log); m3c (reruns of dev/chk/chk_rpmb/hchk/hchk_mcq/hci survivors): `m3c.tsv` (453 rows; with `m3b.tsv` / `m3ba.tsv` about 760 of the 1298 ids of `m2-surv-b.tsv`).

## Remaining steps
1. When m6 and m3c end: rerun the rest of `m2-surv-b.tsv` (`MUT_ONLY=m2-surv-b.tsv MUT_NEWONLY=<m3ba+m3c>`), merge all TSVs oldest first (m1-noscsi, m1b, m1c, m2-final, m3b, m3c, m4, m5a, m6; drop the old scsi.rs rows), rerun every SURVIVED id with the FULL test set (`tools/ufs/mutate_src.sh out.tsv <files>` with MUT_ONLY, MUT_TIMEOUT=100).
2. `python3 tools/ufs/mutation_triage.py <tsvs in order>`; add classes to `tools/ufs/mutation-classes.tsv` (expected: driver poll limits on failure paths, zero upper-address writes, PRNG constants, statistics counters, defect-injection lines, array initial values, checker reserved-field gaps) or write tests for the rest until `python3 tools/ufs/mutation_check.py` prints `unexplained: 0`; commit `docs/ref/ufs/mutation/final.tsv` and `tools/ufs/mutation-explained-src.tsv`; build `docs/ref/ufs/mutation-report.md` from `.head` + counts + classes. scen.rs is deliberately not mutated (stimulus).
3. Final gates on the final tree, quote counts: `cargo test --release -p ufs`, `cargo clippy --release -p ufs --all-targets -- -D warnings`, `tools/ufs/test.sh`, `tools/ufs/run_all.sh` (the out2 run used the final SV and host code; rerun only if its log shows mismatches), the 20-seed sweep (the `rules` 20-seed tests plus 20 seeds per config in run_all).
4. Update the README "Results" section with the final numbers; commit; report (SHAs, rule / test / E2E / mutation counts, bugs found).
