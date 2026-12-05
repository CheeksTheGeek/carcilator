<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. -->
# hdmi2 slice e (VRR / ALLM / EMP / eARC): state

All six steps are done; see `docs/ref/hdmi/README-ext.md` (what is modelled, every "defined here", gaps, E2E coverage) and `docs/ref/hdmi/mutation2-ext.md`.

Env: CARGO_TARGET_DIR=/mnt/bulk/carc-target/hdmi2x TMPDIR=/mnt/bulk/carc-scratch-models/hdmi2x/tmp, `taskset -c 1-15,17-31`, OUT_ROOT=/mnt/bulk/carc-scratch-models/hdmi2x/out HDMI_TARGET_PREFIX=hdmi2x.
Run: `tools/hdmi2/run_all.sh ext earc_cm dmac` (`EARC_SHARD=i/n` shards the eARC runs); mutation: `tools/hdmi2/mutate.sh out.tsv "cores"`.

| step | status |
|------|--------|
| 1-3 ALLM / EMP / VRR (HDMI21-L1..4, M1..15, V1..19), eARC CMDC (A1..A37, A6 unused), eARC DMAC (A38..A50); tests/ext_neg.rs, earc_neg.rs, dmac_neg.rs | DONE |
| 4 SV + Carcilator E2E: ext 37/37, dmac 17/17, earc_cm 23/23 | DONE |
| 5 mutation: 207 of 207 mutants of this slice killed | DONE |
| 6 README-ext.md | DONE |

Open for the lead: rev.rs HISTORY rows (none added: every rule is 2.1-new, the `Since` column says so); merge of `crates/hdmi2-carc/src/lib.rs` (`pub mod earc; pub mod ext;`) and the three `catalogue2.rs` lines; the lead's clippy findings in hf_vsdb.rs / scdc.rs.
