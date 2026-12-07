# SATA lane state (resume notes)

Lane `sata`, worktree `.claude/worktrees/agent-ae1f3593d0d16ab46`. Spec text: `/mnt/ssd/carc-models-specs/storage/SerialATA_Revision_3_2_Gold(with_Links).txt`.
Build: `CARGO_TARGET_DIR=/mnt/bulk/carc-target/sata TMPDIR=/mnt/bulk/carc-scratch-models/sata/tmp`, scratch `/mnt/bulk/carc-scratch-models/sata/{out,oss,tmp}`.
The Bash sandbox refuses long `cd X && heredoc/git` chains: use Write/Edit for files, python scripts from the scratch dir, plain `git add` / `git commit` commands.

## Done
- crate `sata` (code, oob, phy, link, fis, device, host, rules (75), checker, endpoint, bench, sim, faults) and `sata-carc`; tests: `cargo test --release -p sata` all green
  (rule tests O/E/L/P/T/C/D with negative + at-limit + ps-exact, catalogue gate, fault isolation 64 defects, full-stack session at every speed pair).
- rtl/sata_ref: independent SV device (sata_dev_ref.sv) + generated 8b/10b tables (sata_8b10b.sv) + tb_sata.sv; tools/sata: build.sh, gen_shell.py, gen_tables.py, run_all.sh, test.sh, mutate.sh, versions.py, faults.tsv, ref_faults.txt.
- docs/ref/sata: README, rules (generated), versions (generated), compliance-map. tools/oss/litesata.sh (LiteSATA own tests + CRC/scrambler cross-check).

## Left / check
- tools/sata/run_all.sh: results in /mnt/bulk/carc-scratch-models/sata/out/summary.txt; ThreePmack needs the model rebuilt (PM request in the partner was added after the first build).
- Mutation: `tools/sata/mutate.sh out.tsv "1 2 ..."` (limits + rules off) then `tools/mutate/mutate.py --pkg sata --files crates/sata/src/checker.rs` (549 source mutants); explain survivors in tools/sata/mutation-explained.tsv and docs/ref/sata/mutation-report.md.
- docs/ref/oss-litesata.md and a row in docs/ref/oss-summary.md.
- Not done (stated): SV host reference, SV NCQ/PIO-out/ATAPI/PM, a LiteSATA run at the pins (its PHY is a transceiver), AHCI.
