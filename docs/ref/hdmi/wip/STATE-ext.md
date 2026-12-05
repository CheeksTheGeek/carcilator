<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. -->
# hdmi2 slice e (VRR / ALLM / EMP / eARC): state and resume notes

Env: CARGO_TARGET_DIR=/mnt/bulk/carc-target/hdmi2x TMPDIR=/mnt/bulk/carc-scratch-models/hdmi2x/tmp, `taskset -c 1-15,17-31`, OUT_ROOT=/mnt/bulk/carc-scratch-models/hdmi2x/out HDMI_TARGET_PREFIX=hdmi2x.
Spec: /mnt/bulk/carc-scratch-models/hdmi2/spec/h21.txt (sections in the rule cites; EMP 8.8 line 9618, 10.10 13806, ALLM 14077, HF-VSIF 12032, HF-VSDB 12216, VRR 6900-7500, eARC 10507-11946).
Rule catalogue = the enums (`crates/hdmi/src/ext/rules.rs`, later `earc_rules.rs`); `docs/ref/hdmi/rules2.md` is generated.

| step | status |
|------|--------|
| 1-3 ALLM / EMP / VRR models, rules (HDMI21-L1..4, M1..15, V1..19), tests (tests/ext_neg.rs) | DONE (commit "ext: ...") |
| 1-3 eARC common-mode (CMDC): earc.rs, earc/nodes.rs, earc/cds.rs, HDMI21-A1..A37 (A6 unused: the RX timeout is not observable, see README-ext), tests/earc_neg.rs | DONE |
| 1-3 eARC differential (DMAC), channel status, ECC, U-bits: earc/dmac.rs, HDMI21-A38..A50, tests/dmac_neg.rs | DONE |
| 4 SV + Carcilator E2E (ext) | TODO |
| 4 SV + Carcilator E2E (earc) | TODO |
| 5 mutation (tools/hdmi2/mutate.sh) | TODO |
| 6 README-ext.md | TODO |

Interpretations made so far ("defined here"): MTW = the interval from the end of active video to the start of the next active region (CTA-861-G 6.10.1 is not in the text); packets are judged at the packet level (position = in_active / lines_to_next_active), the TMDS/FRL carrier is the link slices'; New flag identical-payload rule applied to DS_Type 0 for both Sync values; zero-length non-MLDS sets need End=1; M_CONST error = accumulated period error vs target (10.10.2.4 0.1 %), "no more than one frame in a row"; the informative 0.5 % / 24.976 of 7.6.4.2 treated as typos.
Lead notes: clippy errors exist in lead files hf_vsdb.rs:103, scdc.rs:221/308/314/378 (not mine).
