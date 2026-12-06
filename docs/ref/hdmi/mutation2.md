<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. -->
# Mutation of the HDMI 2.0 / 2.1 models and checkers (`HDMI2-*`, `HDMI21-*`)

This report merges the per-slice reports (the FRL slice, the ALLM / EMP / VRR / FVA / eARC slice, the TMDS / SCDC lead slice). Two drivers, two kinds of mutant. Every mutant is built and run in a private copy of the tree under
`prlimit --as=8589934592` and a timeout (LANE-RULES); a mutant is **killed** when a test fails, **survives** when every test passes, and is **CFAIL** when it does not compile (never counted as killed; the type or the
shape of the code pins it).

| Driver | What is mutated | Mutants |
|--------|-----------------|---------|
| `tools/hdmi2/mutate.sh` (feature `mutation`, `crates/hdmi/src/mutation.rs`) | every numeric limit read through `lim("V20.*" / "V21.*", v)` is moved by +1 and -1 (one unit of the limit: ps, character, line ...); every rule id `HDMI2-*` / `HDMI21-*` is switched off | 351 |
| `tools/hdmi2/mutate_src.sh` (`tools/mutate/mutate.py`) | the source of the checkers and models: every rule emission site (disable / condition false / guard inverted / literal +-1 / comparison to its boundary twin / `&&` <-> `||`), and the model files without an emission call (SCDC register file, descrambler, scrambler, 4:2:0 mapping) token by token over their non-test lines | see below |

Groups of `mutate_src.sh`: `lead` (`link20 scdc descr scramble ycc420 hf_vsdb`), `frl`, `ext`, `earc`. Every survivor is closed by a new test that cites the clause, or by a written equivalence argument below. **No unexplained survivor
remains.** The first source-mutation pass of the lead group left 328 survivors; the tests written for them are `tests/link20_mut.rs`, `tests/scdc_mut.rs`, `tests/hdmi20_mut2.rs` and additions to `tests/frl_neg.rs`.

## 1. Limit and rule-off mutants (`mutate.sh`)

Run on the final tree (rule: a mutant is killed when any test binary of the `hdmi` crate fails; `na` = the mutated value was never consulted).

| Target kind | Mutants | Killed | Survived (equivalent) | `na` |
|-------------|---------|--------|-----------------------|------|
| `V20.*` limits (15), +1 and -1 | 30 | 28 | 2 | 0 |
| `V21.*` limits (75), +1 and -1 | 150 | 149 | 1 | 0 |
| rules `HDMI2-*` / `HDMI21-*` switched off | 171 | 171 | 0 | 0 |
| total | 351 | 348 | 3 | 0 |

Equivalent mutants (the three survivors):

* **`V21.max_len` + 1** (Map Length upper limit 1023 -> 1024): the Map Length is a 10 bit field (6.5.1: "10-bit FRL Packet Length field"), so a parsed length is at most 1023 and `len > 1024` can never be true. The test
  `the_map_length_field_cannot_exceed_1023` pins the field width. The -1 mutant (1022) is killed.
* **`V20.char_rate_limit_hz` +1 and -1** (the 340 Mcsc boundary of 6.1.2 / 6.1.3.2, in Hz): the rate is derived from an integer period in ps, `k * 1e12 > limit * period`; the nearest integer period to the limit rate is at least 6e7 away
  (`k` = 1) or 1e8 away (`k` = 4) in this inequality, so a limit moved by one Hz (one period in the product) never changes a verdict for any period an integer ps can express. The exact boundary (a 2941 ps period is 340.02 Mcsc, 2942 ps is below)
  is tested by `r1_r2_the_340_mcsc_boundary_in_ps` in `tests/link20_limits.rs`.

Slice history of the limit runs: the FRL slice reported 62 targets (30 `V21` limit mutants + 32 rule switches, 61 killed, the `max_len` +1 equivalent); the ext slice 207 (60 `V21.*` limits x 2 + 87 `HDMI21-*` switches: 207 killed; its first run left one survivor,
`V21.dm_ppm_div` -1 (the 1000 ppm accuracy divisor read as 999 let a sub-frame error of 1001 .. 1006 ppm through), killed by `tests/dmac_neg.rs::bit_rate_error_is_judged_at_ps_resolution_around_1000_ppm`); the lead slice's `V20.ced_threshold`,
`ced_window_ps`, `hpd_reset_ps`, `rr_holdoff_ps`, `rr_tbuf_ps` and `rr_timeout_ps` were survivors / `na` in the early slice runs and are all killed and reached now (`tests/scdc_mut.rs`, `tests/link20_limits.rs`).

## 2. Source mutants (`mutate_src.sh`)

@@SRC_TABLE@@

## 3. Survivors closed by tests (what kills what)

@@KILLERS@@

## 4. Equivalent mutants (written arguments)

An equivalent mutant is one whose behaviour is identical for every input the code can receive. Each argument is about the code as it stands (file and line of the mutated source).

@@EQUIV@@

## 5. Not compiled (CFAIL)

`CFAIL` mutants are mutants of types and array lengths that no longer compile (for example `[u8; 3]` -> `[u8; 4]` of a parameter whose callers pass three octets), of suffixes and of shifts whose operand type changes; they are
not counted as killed and have nothing to kill. `scdc.rs:465` (`set_manufacturer(oui: [u8; 3] ...)` -> 4) is such a mutant: the new test `manufacturer_block` calls the function with a three octet array, so the mutant cannot be built.

## 6. Model and testbench bugs found on the way

@@BUGS@@
