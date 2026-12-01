<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. -->
# HBM2 checker mutation report

`tools/hbm2/mutate.sh` offsets the limit of every rule of `rules.toml` by +1 and -1 (nCK for rules checked in clocks, ps for rules checked in ps; the
minimum AND the maximum side of a limit move together) through the single accessor `Channel::need` (feature `mutation`, env `HBM2_MUTATE=<rule>:<delta>`),
runs the CHK suite (stage 1) and, if it passes, every other test binary (stage 2). The marker file `HBM2_MUTATE_MARK` is created the first time the mutated limit is
evaluated: `na` = the limit was never evaluated by any test, so an unhooked target cannot pass silently. Raw results: `mutation-results.tsv`.

Result (222 mutants = 111 rules x 2, rerun on the merged tree with the loopback / DCM rules): **killed 162** (all by the CHK suite), **survived 4**, **n/a 56**. The six rules added by the loopback work: tSMISR and tCMISR are killed (ps / nCK limits), `LB(command)` / `LB(both)` / `LB(PL)` / `AWORD(entry)` are protocol rules without a numeric limit (n/a below).

| group | killed | survived | n/a |
|---|---|---|---|
| clock | 6 | 0 | 0 |
| column | 12 | 0 | 0 |
| data-in | 16 | 0 | 4 |
| detect | 0 | 0 | 4 |
| ieee1500 | 18 | 0 | 2 |
| init | 12 | 0 | 0 |
| input | 6 | 0 | 0 |
| mrs | 4 | 0 | 12 |
| power | 24 | 4 | 2 |
| protocol | 2 | 0 | 14 |
| refresh | 12 | 0 | 6 |
| row | 34 | 0 | 0 |
| selfref | 12 | 0 | 4 |

## Survivors (all equivalent mutants, 0 unexplained)

`tREFPDE:-1`; `tACTPDE:-1`; `tPRPDE:-1`; `tREFSBPDE:-1`

These four limits are exactly 1 nCK ("at least one clock between the command and the power-down entry"): the mutated limit 0 can never be violated, and the
violating spacing (0) would put two commands in one bus slot (the CHK harness lists them as STRUCTURAL: positive case only). The +1 mutants of the same rules are killed.

## n/a: rules without a numeric limit (28 rules, nothing to offset)

`act_open`, `aword_entry`, `bg_bl2_legacy`, `bus_pairing`, `ca_parity_error`, `cke_cnop`, `dm_ecc_combo`, `dq_parity_error`, `dq_unknown`, `fckbg`, `lb_both`, `lb_cmd`, `lb_pl`, `mrs_reserved`, `mrs_state`, `pc_bl4`, `prea_impre`, `rdwr_idle`, `ref_not_idle`, `refsb_cycle`, `refsb_not_idle`, `reserved_cmd`, `sre_not_idle`, `srx_extra_ref`, `trr_ref`, `wdqs_missing`, `wsp_protocol`, `x_pin`

They are protocol / state / pin-level checks (open row, reserved encoding, bus pairing, unknown pins, MRS state, parity detection, BL / bank group
combination, ...): each has a CHK negative and positive case (`tests/chk.rs` catalogue gate) but no limit that +-1 could move.

## Notes on how the suite was made to kill

* ps limits (tRAS(max), tREFI postponement / burst / temperature, tPD(max), tCKE / tPD, tSLREP, tINIT1, tINIT3, tCKTP*) are exercised with ps steps (`Harness::extra_ps`
  stretches one clock by an exact amount; the IEEE 1500 and power-up cases place their edges at exact ps), not nCK steps.
* The maximum side of a limit (tCK max, tCH / tCL max, tDQSS max) goes through the same accessor, so +-1 mutants of both sides are killed.
* tCPDED is hooked (window length) and checked at its last clock (negative) and the first clock after it (positive).
