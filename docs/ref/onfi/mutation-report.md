<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. -->
# ONFI checker mutation report (SDR, NV-DDR2/3, NV-DDR)

`tools/onfi/mutate.sh` (feature `mutation`, env `ONFI_MUTATE`): for every table limit the checker applies (SDR, NV-DDR2/3 and NV-DDR checker sources
plus the spec.rs helper names), +1 ps and -1 ps on the minimum and on the maximum; the vendor tCCS and the tRST deadline; and every rule switched
off. The test binaries `sdr_rules sdr_extra sdr_func ddr2_rules ddr2_func nvddr_rules nvddr_func` run unmutated first (baseline must pass), then once
per mutant (rule binaries first) under `prlimit --as=8 GiB` and a 300 s timeout. Results: `tools/onfi/mutation-results.tsv`.

| Status | Count | Meaning |
|---|---|---|
| KILLED | 242 | a test binary fails |
| NA | 62 | the tables give the limit no minimum (or no maximum): the mutant would change nothing (`tests/limit_probe.rs`) |
| SURVIVED | 8 | all equivalent, explained below |

Survivors and why each is not a missing test of a checked behaviour:

* `tAR:min:+1` (SDR): ALE falls tALH after the last address cycle and RE_n may fall only tWHR (80 .. 120 ns) after it, so the gap ALE-fall to RE-fall
  is at least tWHR - tALH (>= 55 ns) against tAR (10 .. 25 ns): the at-limit gap of tAR is unreachable by any legal host. `-1` is killed.
* `tDQSD:min:-1` (NV-DDR, NV-DDR2/3): the minimum is 0 ps and the measured gap is unsigned, so lowering it to -1 ps changes no outcome.
* `tDQSQ:min:+-1`: the checker only reads the maximum of tDQSQ (a DQ valid window has no minimum in any table); the mutated side is never read.
* `tJITper(DQS):max:+-1`, `tJITper(RE_n):max:+-1`: the checker builds the absolute period limit tDSC(abs) / tRC(abs) from the MINIMUM jitter only
  (a minimum period); the maximum is never read. The minimum sides are killed.

Killed since the previous report (the four formerly non-equivalent pairs, 8 mutants): `tDQSH (abs):max`, `tDQSL (abs):max`, `tREH(abs) (with training):max`,
`tRP(abs) (with training):max`, each +1 and -1 ps. ONFI 5.2 Tables 4-77 / 4-79 give these a maximum of 0.545 tDSC(avg) / tRC(avg) in NV-DDR3 modes 20..22
(checked against the text extract: lines "tDQSH (abs) 0.455 0.545", "tRP(abs) (with training) 0.455 0.545"); `checker_ddr.rs` now judges the maximum
(`chk_max`, the read preamble pulse excluded), the DDR2/3 host moves the maximum side with the same `nv_clk_max` knob the NV-DDR host uses, and
`ddr3_pulse_maximum_ps_exact` (`tests/ddr2_rules.rs`: 5 cases x modes 20, 21, 22 x max - 1 / max / max + 1 ps) kills them. Result of the final run
(`tools/onfi/mutate.sh`, 312 mutants, rule binaries `sdr_rules ddr2_rules nvddr_rules sdr_extra sdr_func ddr2_func nvddr_func`, 7 binaries): 242 killed,
62 NA, 8 survived, every survivor equivalent as listed above. The run is not the SV / E2E gate: `tools/onfi/run_all.sh` was not rerun on these commits; no E2E
configuration uses modes 20..22, where the new maximum checks apply (reasoning, not a measurement).

Mutants killed that needed new tests during this run: tDQSCK min and tDQSRE min (device faults `TdqsckEarly`, `TdqsreEarly`: an edge 1 ps early), the
RE_n pulse rules tRP / tREH / tRC(abs) in NV-DDR2/3 (cases `Trp`, `Treh`, `Trc` of `tests/ddr2_rules.rs`, NV-DDR3 modes up to 22), `tRC(avg) or tRC`
(burst-end timeout of the DDR2/3 checker: the host's idle return is later than twice that time, so a 1 ps shift of the timeout cannot change an
outcome - it survived once as `tRC(avg) or tRC:min` and is killed after the burst-end rewrite only through the RE_n period case).

History: the first run left 29 survivors (DDR rules had no case for the RE_n pulses, the early edges, or modes above 12).

## ZQ calibration, ODT Configure (2026-12-07)

Targeted run (`LIMIT_ONLY='^t(ZQCL|ZQCS|ODT)$' ID_RE='^ONFI-(V14|O[123])$' tools/onfi/mutate.sh`, binaries now include `zq_odt` and `training`, 9 binaries):
13 mutants, 10 killed, 3 NA (tODT max, tZQCL min, tZQCS min: the tables give no such side), 0 survived. Rows appended to `tools/onfi/mutation-results.tsv`
(the earlier 312 rows were produced before these rules existed and were not rerun).
