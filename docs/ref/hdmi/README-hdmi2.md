<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. -->
# HDMI 2.0 TMDS slice: scrambling, TMDS bit clock ratio, SCDC, Read Request, YCbCr 4:2:0, HF-VSDB

Written from the HDMI Specification Version 2.1 (HDMI Forum; the licensed PDF and its text extraction stay outside git in `/mnt/ssd/carc-models-specs/hdmi2/`; the 2.1 text contains the 2.0
text, the 2.0 document is cited as H20 where its text differs). Section numbers are the 2.1 document's. The 1.4 family is [README.md](README.md); this file is what 2.0 adds on top
of it. The rule catalogue is [rules2.md](rules2.md) (generated from the `rule_enum!` enums by `crates/hdmi/tests/catalogue2.rs`, with the revision each rule first appeared in and
its per-revision history); the FRL, extended-metadata / VRR / ALLM and eARC slices have their own READMEs (`README-frl.md`, `README-ext.md`). State and resume notes: `wip/STATE.md`.

## Modules

| Module | What it is | Spec |
|--------|------------|------|
| `rev` | `Rev` (1.4 default, 2.0, 2.1), `since(id)` by id prefix (`HDMI2-*` 2.0, `HDMI21-*` 2.1), `HISTORY` rows for rules whose text or limit differs between revisions | all |
| `scramble`, `descr` | the LFSR (all 32 x 3 values of Table 6-10), scrambled video / guard / island characters, Table 6-17 control codes, IToggle; `ScrTx` (transmit) and `Descr` (streaming receive, SSCP handling, defect reports) | 6.1.2 |
| `hf_vsdb` | HF-VSDB (Table 10-6) builder / parser, E-EDID rules `HDMI2-E1..E5` | 10.3.2 |
| `scdc` | `Scdc` register file (Tables 10-15 .. 10-26, update flags write-one-to-clear, resets by +5 V loss and 100 ms HPD low, CED counters with Valid bits, checksum and clear-on-read, TestReadRequest), `ScdcTarget` (I2C 0x54 as a `periph` target: Update Read, combined read, auto-increment), `ReadRequest` (the sink pulling SDA low) | 10.4 |
| `link20` | `Link20`: the 2.0 link checker (descrambling, the 1.4 `Checker` on the canonical stream, clock ratio monitor, SCDC / Read Request / 4:2:0 rules) | 6.1, 7.1, 10.4 |
| `ycc420` | the 4:2:0 to 4:4:4 mapping (Figure 7-1, Tables 7-2 .. 7-5) and the pixel clock arithmetic | 7.1 |
| `rules20` | the rule enums `ScrRule` (17), `ScdcRule` (16), `RrRule` (8), `YccRule` (6); `hf_vsdb::HfRule` (5) | |

`CheckCfg.rev` (default 1.4) gates the 1.4 `Checker` for 2.x streams: from 2.0 on the AVI VIC may use 8 bits (HDMI-K5). `Checker.last_avi` / `last_cd` expose the last AVI body and
CD for the 2.0 rules. Everything 1.4 is unchanged: the 76 original tests, the 81 rules and the 161 mutants still pass / are still current.

## Scrambling (6.1.2) and the clock ratio (6.1.3)

* The Source scrambles video, guard bands, islands and (except the 8 characters of the SSCP) control periods; `Descr` turns the stream back into the canonical 1.4 stream the 1.4
  `Checker` is built on, so every 1.4 rule is also judged on a scrambled stream. After a defect the stream is unusable until the next SSCP (one defect, one report); the 1.4 checker
  restarts at the first control period after the next period (defined here: it needs a whole control period to judge preambles).
* **Model bug found and fixed by this lane:** the receive side treated the second leading guard band character of a scrambled data island as TERC4 data; it is a TMDS character of 0x55
  (and the nibble of channel 0). The first test with a real island (`link20_neg`, clean scenario) exposed it; `descr.rs` now tracks the position in the island (`isl_n`).
* TMDS_Bit_Clock_Ratio: the character rate follows from the measured TMDS clock period (`clock_edge`) and the ratio bit (clock = character rate / 4 at 1/40). `HDMI2-R1` / `R2`
  compare it with 340 Mcsc in integer arithmetic (a clock period of 2941 ps is above 340 Mcsc at ratio 1/10, 2942 ps is not: 2941.176 ps; at 1/40 the limit is a period of 11764.7
  ps); exactly 340 Mcsc counts as "at or below" (defined here: the text says "below" for ratio 0 and "3.4 to 6.0" for ratio 1). `R12` / `R13`: the clock resumes 1 ms .. 100 ms after the
  write that changes the ratio (6.1.3.2 step 3); ps-exact tests on both limits.
* `R4`: scrambled video within 100 ms of the Scrambling_Enable write (6.1.3.1). `R14` .. `R17`: TMDS_Scrambler_Status is checked on reads (never set before scrambled control
  codes, set after two SSCPs, clear two field periods after the last scrambled codes (limit exclusive: defined here) and always 0 with Scrambling_Enable 0).
* `R7` needs one SSCP per field; more frequent SSCPs are accepted (6.1.2.4.1, test `cts_sscp_on_every_control_period_is_accepted`). A 7 character run is `R5` only (the field
  is not reported again as having none: defined here, one defect one rule).

## SCDC (10.4) and Read Request (10.4.4)

`Scdc` is shared state: the E-DDC target, the SCDC target (0x54), the link receiver and the Read Request driver hold one `Arc<Mutex<Scdc>>` (`scdc::Shared`). Defined here: the counters
are 15 bit and saturate at 0x7FFF; "cleared on read" means the pair of bytes is latched and the counter cleared when the first CED byte of a transaction is read (a STOP ends the
snapshot); the checksum register covers the latched bytes; a test Read Request comes exactly TestReadRequestDelay ms after the write (inside the 10.4.4 window); Source writes outside
the writable bits are ignored. `SinkBug` injects eleven sink defects (wrong version, stuck flag, no clear on read, bad checksum, survives HPD / +5 V, ...); each is caught by exactly
its rule in `tests/scdc_model.rs`, the compliant sink passes the whole script.

`ReadRequest` (sink side): pulls SDA low when RR_Enable is set, a flag made a 0 to 1 transition, +5 V is present and the bus was free for tBUF (4.7 us, Standard-mode); releases SDA when
SCL goes low (tVD;ACK 3.45 us), after 1 ms without SCL, and does not retry the same flag for 10 ms; classifies the answer (STOP with one SCL pulse or a read of the flags: acknowledged,
another transaction: not acknowledged). The limits are the `periph` I2C Standard-mode constants and the 10.4.4 numbers; every one has an at-limit and a ps-exact test
(`tests/link20_limits.rs`).

## YCbCr 4:2:0 (7.1)

`ycc420` maps two successive 4:2:0 pixels onto one 4:4:4 pixel (channel 0 CB on even lines and CR on odd lines, channels 1 / 2 the two Y); the 8 bit and 10 bit streams round-trip
through the existing source / sink (`tests/ycc420.rs`). Rules `Y1` pixel clock at least 590 MHz (the pixel clock is the measured character rate x 2 x 8 / bpc, or `Cfg20.pixel_clock_hz`),
`Y2` PR = 0, `Y3` AVI Y2 Y1 Y0 = 0 1 1 exactly when 4:2:0 is sent, `Y4` DC_xxbit_420 declared for deep colour, `Y5` GCP CD accurate, `Y6` progressive only. Y420VDB / Y420CMDB
(CTA-861-G data blocks) are not in the HDMI text and are not modelled.

## End to end under Carcilator (`crates/hdmi2-carc`, `rtl/hdmi2_ref`, `tools/hdmi2`)

* `hdmi_scr.sv`: an independent SV scrambler (written from Tables 6-10 .. 6-17; it checks its own LFSR against the 32 x 3 printed values at time 0 and prints `HDMI SCR FAIL` if any
  differs); `scdc_master.sv`: the Source side of SCDC (I2C master, Update Read, combined read, write-back of the flags read, Read Request answer, TMDS clock suspension around a ratio
  change); `tb_hdmi20.sv`: hdmi_src (1.4) -> hdmi_scr -> the foreign link receiver, E-EDID reader + master -> the foreign DDC sink. Quick-simulator checks (iverilog): `tb_scdc_unit.sv`
  (master against a behavioural slave) and `tb_scr_dump.sv` + `crates/hdmi/examples/check_scr_dump.rs` (the SV scrambler's output is descrambled by the Rust `Descr` into exactly the
  stream of the unscrambled source: 4000 of 4000 characters, and each of the 7 SV scrambler faults is caught by exactly its rule).
* Foreign modules (`tmds20.rs`): `hdmi2_ddc_sink` and `hdmi2_link_sink` share one `Hub` (SCDC + `Link20`) through a process wide handle. Configs: `scr_lo` (200 Mcsc, scrambled,
  ratio 1/10, polling), `scr_hi` (344.8 Mcsc, scrambled, ratio 1/40, the clock pin at a quarter of the character rate and stopped around the ratio write), `scr_rr` (Read Request),
  `plain20` (unscrambled, SCDC polling), `nosc` (a sink without SCDC). `tools/hdmi2/run_all.sh` has the contract of `tools/hdmi/run_all.sh` (PASS needs an empty rule list and
  positive counters; a FAIL run needs the `HDMI RULES` line to be EXACTLY the injected defect's rule), plus `prlimit --as` and `+SEED`.
* YCbCr 4:2:0 end to end (`y420_8`, `y420_pr`, `y420_10`, `y420_10nd`, `y420_lo`): `hdmi_src` has a 4:2:0 mode (`CSP=3`: the mapped 4:4:4 raster of 7.1, AVI Y1 Y0 = 11, channel 0 = CB on even / CR on odd
  lines, channels 1 / 2 = the two luma samples; the picture is written out in SV from the formulas of `ycc420::luma / chroma`), the foreign link receiver compares every mapped pixel with `ycc420::mapped_pixel` (also
  at 10 bit with the GCP CD = 5 packing) and `Link20` judges the stream: clean 8 bit (625 MHz pixel clock, ratio 1/10) and 10 bit (ratio 1/40) runs pass; **Y1** (200 Mcsc = 400 MHz pixel clock, `y420_lo`), **Y2**
  (pixel repetition 1: really repeated, AVI PR = 1, `y420_pr`), **Y3** (`+SRC_FAULT=40`: 4:2:0 data, AVI says 4:4:4), **Y4** (the sink's HF-VSDB without DC_30bit_420, `y420_10nd`), **Y5** (`+SRC_FAULT=41`: GCP CD = 4
  for 30 bit data) fire exactly their own rule. **Y6 is a plumbing run only**: the SV source has no interlaced raster, so `+INTERLACED=1` tells the checker what the testbench configured (`Cfg20.interlaced`, "what the
  source was configured to send"); it shows that the rule is wired end to end, not that an interlaced stream is detected (nothing in an HDMI 2.x stream says "interlaced" except the video format, which the checker is told).
* Not injectable end to end (covered by the unit negatives): `S2 S4 S5 S9 S10 S11 S12 S13` (they need register reads the source RTL
  does not make or HPD / +5 V events), `Q1 Q2 Q5 Q6 Q7 Q8`, `R14 .. R17` (status reads), `S7` (needs 250 ms of silence), `E1..E5`, `S15`.

**Result of the final lane (all 19 configurations, `tools/hdmi2/run_all.sh`, seed 0): 147 runs on one fresh `OUT_ROOT` (scr_lo scr_slow scr_hi 19, scr_rr plain20 nosc y420_8 y420_pr 11, frl* 36, ext 37, dmac + earc_cm 40, y420_10 y420_10nd y420_lo 4), every run matches its expectation;
`FAULT=15` fires exactly `HDMI2-R13`. After the last model change (`dmac.rs` `block_done`, and a clippy-only edit of `ext.rs`) `dmac` (17), `earc_cm` (23) and `ext` (37) were rebuilt and rerun: all match.
`tools/hdmi2/seedcheck.sh scr_hi`: seed 1 and seed 2 differ (1163 / 1205 frames). Seed sweeps, 20 seeds each, 0 mismatches: the 11 TMDS configurations 680 runs, `frl*` 720, `ext` 740, `dmac` 340, `earc_cm` 460 (the `frl*` and `ext` sweeps ran on the builds made before the
`dmac.rs` change, which those configurations do not execute). One sweep run (`scr_rr +FAULT=19 +RR_FAULT=2`, seed 2) hit the 900 s per-run timeout on the loaded machine and reproduced with `RUN_TIMEOUT=3000` (4 of 4 match); two `earc_cm` seeds were rerun for the same reason.
Testbench defects found by these runs and fixed: the `nosc` sink EDID declared LTE_340Mcsc_scramble without SCDC_Present (rule E3 was right), and the SCDC master clocked on after a not-acknowledged address (I2C-P7 on the S1 fault run).**

## Version history and the compliance map

`rules2.md` has, for every rule, the revision it first appears in (`Since`) and, where the 2.0 and 2.1 texts differ, the difference (`History`: S4 S6 S7 S11 S13 E4 differ; the
scrambling, ratio and 4:2:0 rules are word for word the same in both). The HDMI Compliance Test Specification is NOT in the three extracts (the 2.0 and 2.1 specifications and the
HDCP mapping document): the only compliance text in them is 6.1.2.4.1 "TMDS CTS Testing Considerations" (a Sink must accept SSCPs more often than once per field; modelled and
tested), so there is no CTS test-ID map; none is written from memory.

## Gaps (not modelled, listed so they are not mistaken for coverage)

HDCP (the third extract; this family has no cipher stage), TMDS electrical (6.1.1), TMDS Character Error Detection decoding (6.2.3: the counters and registers exist and are driven by
`Scdc::ced_error`, the character-level state machine of the receiver is not), the Y420VDB / Y420CMDB data blocks, 3D / HF-VSIF / dual-view signalling, audio extensions (3D, multi-stream),
CEC 2.0 messages, the repeater clauses. The FRL, EMP / VRR / ALLM and eARC clauses are in the other READMEs.
