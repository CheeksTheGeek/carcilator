# UFS lane state, round 2 (lane `ufs2`)

Worktree branch `worktree-agent-ad5147c5b7f64a3f1`, scratch `/mnt/bulk/carc-scratch-models/ufs2`, targets `/mnt/bulk/carc-target/ufs2*`.

## Done (committed)
* item 2: unhooked literals covered by at-limit tests (`crates/ufs/tests/limits.rs`).
* item 4: Rust model of Secure Write Protect Configuration Block, RPMB Purge, Advanced RPMB (`rpmb.rs`, `rpmb_adv.rs`, `chk_rpmb.rs`, dev / drv / scen),
  UFSHCI auto-hibernate (`hci.rs`, `hchk.rs`) and Multi-Circular Queue mode (`mcq.rs`, `hchk_mcq.rs`), rules R9..R16, H14..H17, X14..X21 with defects.
* tools: `tools/mutate/mutate.py --invert-regions`, `tools/ufs/mutate_src.sh`.

## Running / pending
* item 1 source mutation: results in `/mnt/bulk/carc-scratch-models/ufs2/m1-upiu.tsv` (upiu desc sha mem; scsi again in m2) and `m2.tsv`
  (everything else). Triage: kill by tests (`tests/limits.rs`, `tests/hci2.rs`, new `tests/table.rs`) or explain in
  `docs/ref/ufs/mutation-report.md`; `rev.rs` has no tokens: mutants by `tools/ufs/mutate_rev.py` (to write).
* item 3 SV reference: extend `rtl/ufs_ref/ufs_ref_dev.sv` (resets, TM, power modes, RPMB, batches) and run it with `+UFS_SV`
  (host.rs maps it to `Opts.sv`); `tools/ufs/run_all.sh` must run the applicable defects against `ref` (OUT_ROOT, UFS_TARGET_ROOT, TMPDIR must be the ufs2 ones).
* item 5: final gates (20 seeds, run_all.sh, test.sh, cargo test, clippy), README results, versions.md, mutation report.
