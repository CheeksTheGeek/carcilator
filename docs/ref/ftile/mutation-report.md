<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. -->
# Mutation report: F-tile checker (`crates/ftile-axis/src/check.rs`)

Driver `tools/mutate/mutate.py --pkg ftile-axis --files crates/ftile-axis/src/check.rs` (disable / cond / invert / literal +-1 / comparison / `&&` `||` mutants of every rule emission and its guards), tests
`cargo test -p ftile-axis` under `--cap-as 8589934592`, 900 s timeout. Results: `docs/ref/ftile/mutation-results/ft-run1.tsv` (first run), `ft-run2.tsv` (rerun of the survivors after the new tests).

| run | mutants | killed | compile failures (not counted) | survived |
|---|---|---|---|---|
| 1 | 610 | 586 | 9 | 15 |
| 2 (the 15 survivors of run 1, after `boundary.rs` gained `power_state_write_back_before_the_completion` and `undefined_type_in_bypass_mode`) | 15 | 5 | 0 | 10 |

Final: 601 compiling mutants, 591 killed, **10 survivors, all with an equivalence argument below, none unexplained**. The five killed in run 2: the four FT-BP-09 sites (`d & 3 != 0` on the Power State
of PMCSR: D1 / D2 / D3hot fire, D0 and the bits above [1:0] do not; the guard is the three-way `&&` with the address and the pending Completion) and the `&&` of FT-FR-10's bypass exemption (a TX TLP of an
undefined Fmt / Type in TLP Bypass mode is still reported, an RX one is the receive filter's business).

The ten survivors are the same sites, with the same arguments, as in the P-tile checker (`docs/ref/pcie-tl/mutation-report.md`, "P-tile"):

| site | mutant | reason |
|---|---|---|
| 818, 929, 932 | `t.hdr.len() >= 3` -> `>= 2` (three) | `hdr` comes from `bus_to_hdr` / the codec, which returns 3 or 4 DWs by Fmt: the length test is always true. |
| 934 | the limit register mask `0xfff0` -> `0xfff1` | Bit 0 of the register becomes bit 16 of the limit, which `\| 0xf_ffff` already sets. (The same change on the base register is killed.) |
| 1096 x2 | `nf == 1` -> `nf == 0`, `key == (0, 0)` -> `(1, 0)` | With one function `next_func` is `((prev.0 + 1) % 1, 0) == (0, 0)`: the clause is redundant; a key with `key.0 >= funcs` is also reported as FT-CF-01 in the same cycle by `tl_func >= funcs`, which comes first, and `v` keeps one report per (rule, cycle). |
| 1118 x2 | `tl_ctl & 7 > 5` -> `& 6 > 5` (and the Max Read Request twin) | `x > 5` for a 3-bit value means bits 2 and 1 set; bit 0 does not matter. |
| 1196 x2 | `cycle > 1` -> `>= 1` / `> 0` | `int_since[f] != 0` is checked first and means the cycle is at least 2: the test is always true. |

Nine mutants did not compile (`CFAIL`; the `31 -> 32` shift of FT-FR-11 is one of them, the list is in `ft-run1.tsv`): they are not counted.
