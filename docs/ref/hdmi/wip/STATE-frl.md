<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. -->
# HDMI 2.1 FRL lane (item d): state and resume notes

Env for every command: CARGO_TARGET_DIR=/mnt/bulk/carc-target/hdmi2f TMPDIR=/mnt/bulk/carc-scratch-models/hdmi2f/tmp PATH=/root/.cargo/bin:$PATH, `taskset -c 1-15,17-31`, OUT_ROOT=/mnt/bulk/carc-scratch-models/hdmi2f/out, HDMI_TARGET_PREFIX=hdmi2f.
Spec: /mnt/bulk/carc-scratch-models/hdmi2/spec/h21.txt (PDF copy for figures: /mnt/bulk/carc-scratch-models/hdmi2/pdf/h21.pdf, pages: 6.5.8 = PDF pages 174-175).

Facts found (also for the lead):
* The 16b18b 9b10b / 7b8b tables and the RS test vectors live in companion .xlsx files that are NOT in the text, the PDF (no attachments) or /root/hw-specs: the data code map is a documented construction (UNVERIFIED), RS parity order / feed order UNVERIFIED (printed g(x), p(x), the 16 "byte i -> RSx" lines, the parity cells of Figures 6-42..6-46, Table 6-59 and 6-33 ARE anchors).
* RS(255,251) detects only ~51 % of random uncorrectable patterns: the other half is miscorrected. E2E uncorrectable injection must use a verified pattern (a cyclic shift of one verified 3-error pattern is uncorrectable at every position).

| step | status |
|------|--------|
| 1 coding layer (scr, c16b18b, rs, superblock, lanes+lock, ced) | DONE, 27 unit tests |
| 2 packetisation + FrlSource / FrlSink | TODO |
| 3 link training (train.rs, ScdcPort) | TODO |
| 4 rules + checker + frl_neg tests | TODO |
| 5 SV reference + E2E | TODO |
| 6 mutation | TODO |
| 7 README-frl.md | TODO |
