<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. -->
# HDMI 2.1 FRL lane (item d): state and resume notes

Env for every command: CARGO_TARGET_DIR=/mnt/bulk/carc-target/hdmi2f TMPDIR=/mnt/bulk/carc-scratch-models/hdmi2f/tmp PATH=/root/.cargo/bin:$PATH, `taskset -c 1-15,17-31`, OUT_ROOT=/mnt/bulk/carc-scratch-models/hdmi2f/out, HDMI_TARGET_PREFIX=hdmi2f.
Spec: /mnt/bulk/carc-scratch-models/hdmi2/spec/h21.txt (PDF copy for figures: /mnt/bulk/carc-scratch-models/hdmi2/pdf/h21.pdf, pages: 6.5.8 = PDF pages 174-175).

Facts found (also for the lead):
* The 16b18b 9b10b / 7b8b tables and the RS test vectors live in companion .xlsx files that are NOT in the text, the PDF (no attachments) or /root/hw-specs: the data code map is a documented construction (UNVERIFIED), RS parity order / feed order UNVERIFIED (printed g(x), p(x), the 16 "byte i -> RSx" lines, the parity cells of Figures 6-42..6-46, Table 6-59 and 6-33 ARE anchors).
* RS(255,251) detects only ~51 % of random uncorrectable patterns: the other half is miscorrected. E2E uncorrectable injection uses the fixed pattern proved in crates/hdmi/tests/frl_e2e_pattern.rs.

| step | status |
|------|--------|
| 1 coding layer | DONE |
| 2 packetisation + FrlSource / FrlSink | DONE |
| 3 link training (incl. retraining test) | DONE |
| 4 rules (32) + checker + frl_neg | DONE |
| 5 SV reference + Carcilator E2E | DONE: 5 configs, 29 FAIL runs + clean / error runs; see the final report for the run counts |
| 6 mutation | DONE: 62 targets, 61 killed, 1 equivalent (V21.max_len +1), docs/ref/hdmi/mutation2-frl.md |
| 7 README-frl.md | DONE |

Resume (if the E2E has to be rerun): build each config once (`tools/hdmi2/build.sh frl <name> $OUT_ROOT/<name> -G ...`, parameters in tools/hdmi2/configs.d/frl.sh, ~5 min each, they can run in parallel), then
`SKIP_BUILD=1 OUT_ROOT=... tools/hdmi2/run_all.sh frl4 frl4fb frl4ffe frl4end frl3`; SKIP_BUILD reruns need the SAME OUT_ROOT. A fault run that never ends is bounded by RUN_CYC (tb_frl.sv, 130000 cycles).
Not covered by a test: L1 / L3 / T10 have no end-to-end fault run (Rust negatives only); retraining from LTS:P has no end-to-end run (Rust Bench test only).
