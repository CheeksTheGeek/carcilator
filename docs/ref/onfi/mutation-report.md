<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. -->
# ONFI checker mutation report (SDR, NV-DDR2/3, NV-DDR)

`tools/onfi/mutate.sh` (feature `mutation`, env `ONFI_MUTATE`): for every table limit the checker applies (SDR, NV-DDR2/3 and NV-DDR checker sources
plus the spec.rs helper names), +1 ps and -1 ps on the minimum and on the maximum; the vendor tCCS and the tRST deadline; and every rule switched
off. The test binaries `sdr_rules sdr_extra sdr_func ddr2_rules ddr2_func nvddr_rules nvddr_func` run unmutated first (baseline must pass), then once
per mutant (rule binaries first) under `prlimit --as=8 GiB` and a 300 s timeout. Results: `tools/onfi/mutation-results.tsv`.

| Status | Count | Meaning |
|---|---|---|
| KILLED | 234 | a test binary fails |
| NA | 62 | the tables give the limit no minimum (or no maximum): the mutant would change nothing (`tests/limit_probe.rs`) |
| SURVIVED | 16 | explained below |

Survivors and why each is not a missing test of a checked behaviour:

* `tAR:min:+1` (SDR): ALE falls tALH after the last address cycle and RE_n may fall only tWHR (80 .. 120 ns) after it, so the gap ALE-fall to RE-fall
  is at least tWHR - tALH (>= 55 ns) against tAR (10 .. 25 ns): the at-limit gap of tAR is unreachable by any legal host. `-1` is killed.
* `tDQSD:min:-1` (NV-DDR, NV-DDR2/3): the minimum is 0 ps and the measured gap is unsigned, so lowering it to -1 ps changes no outcome.
* `tDQSQ:min:+-1`: the checker only reads the maximum of tDQSQ (a DQ valid window has no minimum in any table); the mutated side is never read.
* `tJITper(DQS):max:+-1`, `tJITper(RE_n):max:+-1`: the checker builds the absolute period limit tDSC(abs) / tRC(abs) from the MINIMUM jitter only
  (a minimum period); the maximum is never read. The minimum sides are killed.
* `tDQSH (abs):max`, `tDQSL (abs):max`, `tREH(abs) (with training):max`, `tRP(abs) (with training):max` (+-1): NOT equivalent, a known gap. ONFI
  5.2 gives these a maximum (0.545 tDSC / tRC(avg)) in NV-DDR3 timing modes 20..22 only; the checker checks their minimum only, and no host knob moves
  the maximum side of a DQS / RE_n pulse in the DDR2/3 host. Listed in `wip/STATE.md` as not done.

Mutants killed that needed new tests during this run: tDQSCK min and tDQSRE min (device faults `TdqsckEarly`, `TdqsreEarly`: an edge 1 ps early), the
RE_n pulse rules tRP / tREH / tRC(abs) in NV-DDR2/3 (cases `Trp`, `Treh`, `Trc` of `tests/ddr2_rules.rs`, NV-DDR3 modes up to 22), `tRC(avg) or tRC`
(burst-end timeout of the DDR2/3 checker: the host's idle return is later than twice that time, so a 1 ps shift of the timeout cannot change an
outcome - it survived once as `tRC(avg) or tRC:min` and is killed after the burst-end rewrite only through the RE_n period case).

History: the first run left 29 survivors (DDR rules had no case for the RE_n pulses, the early edges, or modes above 12).
