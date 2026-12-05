# UFS lane state (lane `ufs`)

Done (committed): crate `ufs` (UPIU codec, SCSI subset, flags / attributes / descriptors, device, UFSHCI controller (legacy mode), driver,
link monitor, HCI checker, in-process system, session), 102 rules, 138 defects (36 driver, 60 device, 15 controller faults + more), `tests/rules.rs`
(every defect raises exactly its rule for 20 seeds, every rule has a defect), `tests/catalogue.rs`.

RESUME (in this order):
1. `crates/ufs/tests/boundaries.rs`: at-limit and ps-exact tests of every numeric limit (rst_h_min, rst_f_max, rst_w_min, vcc/vccq/vccq2 ramps,
   nop_max, init_max, hce_max, ia_unit, answer_max, max_rtt) + revision tests (3.1 vs 4.0).
2. `crates/ufs-carc` (foreign modules host / device / monitor), `rtl/ufs_ref` (SV device + tb), `tools/ufs/{gen_shell.py,build.sh,run_all.sh,test.sh,mutate.sh}`.
3. Mutation (`tools/ufs/mutate.sh`, `mutation-explained.tsv`), 20-seed E2E sweep, version history (`docs/ref/ufs/versions.md`, `rev.rs`), README.
4. RPMB (clause 12), MCQ (not modelled, say so), final gates (cargo test, clippy -D warnings, test.sh, run_all.sh).
