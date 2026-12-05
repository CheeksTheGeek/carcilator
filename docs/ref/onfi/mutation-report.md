<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. -->
# ONFI checker mutation report (SDR, common and device rules)

`tools/onfi/mutate.sh` (feature `mutation`, env `ONFI_MUTATE`): for every table limit the checker applies, +1 ps and -1 ps on the minimum and on the
maximum; the vendor tCCS and the tRST deadline; and every rule switched off. The test binaries `sdr_rules`, `sdr_extra`, `sdr_func`, `tables` run
unmutated first (baseline must pass), then once per mutant under `prlimit --as=8 GiB` and a 300 s timeout. Results: `tools/onfi/mutation-results.tsv`.

| Status | Count | Meaning |
|---|---|---|
| KILLED | 108 | a test binary fails |
| NA | 35 | the tables give the limit no minimum (or no maximum): the mutant would change nothing (`limit_exists`, `tests/limit_probe.rs`) |
| SURVIVED | 1 | explained below |

Survivor `tAR:min:+1`: ALE falls tALH after the WE_n rising edge of the last address cycle and RE_n may fall only tWHR (80 .. 120 ns) after that
edge, so the gap ALE-fall to RE-fall is at least tWHR - tALH (>= 55 ns in every mode) against tAR (10 .. 25 ns): the at-limit gap of tAR is unreachable
by any legal host, and raising the limit by 1 ps changes no legal waveform. `-1` is killed (a forced early RE_n fall, which also reports tWHR: the
documented shadow in `tests/sdr_rules.rs`).

History: the first run left 6 survivors; five were fixed by tests (a non-Read-ID tCR2 scenario, an exact tRLOH fault of `tRLOH - fault_ps`, and the
host's own copy of tCCS so the checker's mutated value no longer moves the stimulus with it). NV-DDR2/3 and NV-DDR rules are not in this run
(`wip/STATE.md`).
