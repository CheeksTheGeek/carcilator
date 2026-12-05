<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. -->
# HDMI 2.0 / 2.1 lane (hdmi3): state and resume notes (paused for budget pacing)

Branch worktree-agent-a067c0b2dea2d72bf, HEAD bf21a182 (merge of the hdmi2 branch 22f844fa + main at 6c7473c1, then d4def3e2, 526446a0, bf21a182).
Environment: CARGO_TARGET_DIR=/mnt/bulk/carc-target/hdmi3, TMPDIR=/mnt/bulk/carc-scratch-models/hdmi3/tmp (env file /mnt/bulk/carc-scratch-models/hdmi3/env.sh), `taskset -c 1-15,17-31`,
HDMI_TARGET_PREFIX=hdmi3f for the final build. Rule prefixes HDMI2-* / HDMI21-*; catalogue docs/ref/hdmi/rules2.md (generated: HDMI_WRITE_CATALOGUE=1 cargo test -p hdmi --test catalogue2).

## Done
* Merge done. `cargo test --release -p hdmi`: all green after bf21a182 (88 unit + all integration binaries; new tests/link20_mut.rs 12 tests). clippy -D warnings on hdmi clean (before bf21a182; rerun).
* **FAULT=15 now fires exactly ONE rule (HDMI2-R13). Decision: the checker double-reported ONE defect** (a clock outage overrunning 6.1.3.2 step 3 also made the scrambled video later than 100 ms after the same
  CONFIG write, 6.1.3.1). `Link20::ratio_resume_late` attributes it to R13 only (R4 is not reported for a write that also enabled scrambling and whose clock overran); a genuine R4 defect with the clock back in time
  is still R4 alone. Tests: link20_limits.rs `r13_and_r4_one_clock_outage_is_one_defect`; configs.d/tmds20.sh expects `FAIL:HDMI2-R13`.
* E2E harness findings (merged tree): fault 6, SINK_BUG=1, FAULT=17, FAULT=3 all match. scr_rr hung because the sink raises one flag transition so there is one Read Request: config now NPOLL=1 and
  PASS counters scdc_reads>=3 (was >=8). Not a model bug.
* Item 4: 4:2:0 E2E added: hdmi_src CSP=3 (+ faults 40 AVI Y, 41 CD), tb_hdmi20 params CSP/DEPTH/PR/Y420/DC420 and +SRC_FAULT/+INTERLACED, tmds20.rs pixel compare with ycc420::mapped_pixel; configs y420_8, y420_pr (Y2 via real
  repetition), y420_10 (Y5), y420_10nd (Y4), y420_lo (Y1), Y3 = +SRC_FAULT=40. Y6 is a PLUMBING run only (+INTERLACED=1 tells the checker; the SV source has no interlaced raster) - stated in README-hdmi2.md.
  Earlier provisional run: y420_8 PASS, Y3, y420_10 PASS matched; Y2 (old SRC_FAULT=15) and Y5 (old fault 23) mismatched and were replaced by y420_pr and fault 41 - NOT yet run end to end.
* Item 5 (FRL UNVERIFIED): searched /root/hw-specs (vesa-displayport-hdmi, paid-specs-to-get.md, spec-hunt-list.md), /mnt/ssd/carc-models-specs/hdmi2, the PDF (pdfdetach: 0 attachments). The 16b18b 9b10b/7b8b tables and RS test
  vectors exist only in companion spreadsheets HDMI_16b18b_Coding_v1.xlsx and HDMI_ReedSolomon_TestVectors_v1.xlsx (spec section 4.4, Table 4-1; used by 6.5.8 and 6.5.4.4): NOT AVAILABLE. Nothing invented. Kept UNVERIFIED in
  c16b18b.rs, rs.rs, README-frl.md section 3. New `frl/unverified.rs` (Rule::unverified_input) and a last section of rules2.md list the rules excluded from any compliance claim: F4..F12, R1, R2, T12.
  Tables needed: 16b18b 9b10b + 7b8b sheets (6.5.8 / Table 4-1) and RS vectors (6.5.4.4 / Table 4-1; feed order, parity order).
* Item 2 (limits/rule-off mutation, `tools/hdmi2/mutate.sh`, 261 targets after fixing gen_mutation_targets.py duplicate ids): result /mnt/bulk/carc-scratch-models/hdmi3/mut_limits.tsv: 351 mutants, 348 killed, 3 survived, 0 na
  (V20.ced_*, hpd_reset, rr_holdoff, rr_tbuf, rr_timeout all killed/reached now). Survivors = equivalents to write up: `V21.max_len +1` (10 bit field, see mutation2-frl.md), `V20.char_rate_limit_hz +-1`
  (above = k*1e12 > limit*period over integer ps periods: the nearest integer period is >= 6e7 away from the limit for k=1 and >= 1e8 for k=4, so +-1 Hz (+-period) never flips it; for period >= 2942 / 11765 the product exceeds the limit by >=2.8e8 / 1e8 x ... always).
* Source mutation (`tools/hdmi2/mutate_src.sh`, mutate.py regex fixed for ids with numerals): group `lead` was RUNNING (log /mnt/bulk/carc-scratch-models/hdmi3/msrc_lead.log, rows in /mnt/bulk/carc-scratch-models/hdmi3/msrc/lead.tsv,
  CARGO_TARGET_DIR hdmi3s, ~1000 mutants; 381 done at pause: 268 killed, 96 survived, 17 cfail). Survivors so far in link20.rs were addressed by bf21a182 (not yet re-verified with `MUT_ONLY=msrc/lead.tsv`).

## Remaining (exact)
1. Let the lead mutation run finish (or rerun: `env CARGO_TARGET_DIR=/mnt/bulk/carc-target/hdmi3s tools/hdmi2/mutate_src.sh /mnt/bulk/carc-scratch-models/hdmi3/msrc lead`), then triage survivors in scdc.rs, descr.rs, scramble.rs, ycc420.rs, hf_vsdb.rs
   (hf: add tests for `(7..=31)` bound (5 bit length: 32 unreachable = equivalent) and `ScdcDependent` with rr_capable only / lte only, in tests/link20_limits.rs e1_e4). Rerun survivors with `MUT_ONLY=<lead.tsv>`.
   Known equivalents to document: link20.rs `depth_bits > 24` vs `> 25` (depths are 24/30/36/48); `sscp_seen > 0` -> `>= 0` (scrambled implies an SSCP seen).
2. Groups `frl`, `ext`, `earc` of mutate_src.sh (166 / 251 / 228 mutants) never run; triage the same way.
3. Write docs/ref/hdmi/mutation2.md merging mutation2-frl.md, mutation2-ext.md and the lead slice (numbers above + survivors/equivalence notes); delete the two slice files or leave them pointing at it.
4. Final E2E in a FRESH OUT_ROOT on the FINAL tree (model changed after the provisional run: the provisional run in /mnt/bulk/carc-scratch-models/hdmi3/final, logs summary_f1..f6.txt, may still be running/finished -
   it is stale w.r.t. bf21a182). Build + run all configs (6 groups, see below), CPUS=2-char ranges, `OUT_ROOT=... HDMI_TARGET_PREFIX=hdmi3f SUMMARY=$OUT_ROOT/summary_fN.txt tools/hdmi2/run_all.sh <configs>`:
   {scr_lo scr_slow scr_hi} {scr_rr plain20 nosc y420_8 y420_pr} {frl4 frl4fb frl4ffe frl4end frl3} {ext} {dmac earc_cm} {y420_10 y420_10nd y420_lo}. Every run must match. Provisional: frl 36/36 and ext+dmac+earc 77/77 matched on the merged tree.
5. Seeds: `OUT_ROOT=<same> tools/hdmi2/seedcheck.sh scr_hi`, then `tools/hdmi2/sweep.sh 20 <config>` per config (parallel instances, distinct SUMMARY and CPUS). Heavy (~190 runs x 20 seeds).
6. Docs: README.md of docs/ref/hdmi (add pointers to README-hdmi2.md, README-frl.md, README-ext.md), version history + compliance map section (rules2.md Since/History columns exist; no CTS list in the extracts; state FRL exclusions),
   rerun `HDMI_WRITE_CATALOGUE=1` if rule text changes. Final gate numbers: cargo test, clippy (-p hdmi, and hdmi2-carc via build.sh-generated Cargo.toml), tools/hdmi2/run_all.sh counts.
7. The old pre-merge run_all instances of the previous lane (outm) were still running when this lane started; they are not mine and were not touched.
