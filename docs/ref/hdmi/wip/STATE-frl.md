<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. -->
# HDMI 2.1 FRL lane (item d): state and resume notes

Env for every command: CARGO_TARGET_DIR=/mnt/bulk/carc-target/hdmi2f TMPDIR=/mnt/bulk/carc-scratch-models/hdmi2f/tmp PATH=/root/.cargo/bin:$PATH, `taskset -c 1-15,17-31`, OUT_ROOT=/mnt/bulk/carc-scratch-models/hdmi2f/out, HDMI_TARGET_PREFIX=hdmi2f.
Spec: /mnt/bulk/carc-scratch-models/hdmi2/spec/h21.txt (PDF copy for figures: /mnt/bulk/carc-scratch-models/hdmi2/pdf/h21.pdf, pages: 6.5.8 = PDF pages 174-175).

Facts found (also for the lead):
* The 16b18b 9b10b / 7b8b tables and the RS test vectors live in companion .xlsx files that are NOT in the text, the PDF (no attachments) or /root/hw-specs: the data code map is a documented construction (UNVERIFIED), RS parity order / feed order UNVERIFIED (printed g(x), p(x), the 16 "byte i -> RSx" lines, the parity cells of Figures 6-42..6-46, Table 6-59 and 6-33 ARE anchors).
* RS(255,251) detects only ~51 % of random uncorrectable patterns: the other half is miscorrected. E2E uncorrectable injection uses the fixed pattern proved in crates/hdmi/tests/frl_e2e_pattern.rs.

| step | status |
|------|--------|
| 1 coding layer | DONE (commit 01284b29) |
| 2 packetisation + FrlSource / FrlSink | DONE (07e74bd2) |
| 3 link training | DONE (b21ec7d7) |
| 4 rules + checker + frl_neg | DONE (9f9c0c91), 32 rules |
| 5 SV reference + Carcilator E2E | SV, TB, foreign module, configs written; run `tools/hdmi2/run_all.sh frl4 frl4fb frl4ffe frl4end frl3`, fix mismatches |
| 6 mutation | first run: all V21 limits and all 32 rules killed except V21.max_len +1 (equivalent: the Map Length field is 10 bits); rerun at the end |
| 7 README-frl.md | written; fill the final counts, write mutation2-frl.md |

Resume: build each config once (5 min each), SKIP_BUILD=1 reruns need the same OUT_ROOT; a fault run that never ends is bounded by RUN_CYC (tb_frl.sv, 130000 cycles).
