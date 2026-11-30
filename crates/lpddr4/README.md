<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. -->
# lpddr4

JESD209-4E LPDDR4 / LPDDR4X SDRAM die model at the pins (design: `docs/design/lpddr4.md`, data: `docs/ref/lpddr4/`). Pure Rust, no simulator: the
caller feeds the time and every pin to `Device::eval` and gets the outputs back; protocol and timing violations are collected as named, cited
`Rule`s.

```rust
let mut cfg = lpddr4::Config::new(3200, 8, 2, 625)?;       // LPDDR4-3200, 8 Gb per channel, two channels, tCK 625 ps
let mut dev = lpddr4::Device::new(cfg);
let out = dev.eval(t_ps, &pins);                           // PinsIn -> PinsOut (DQ/DQS/DMI values and output enables)
for v in dev.take_violations() { println!("{v}"); }
```

## Modules

| module | content |
|---|---|
| `spec` | the generated timing rows (`generated.rs`, from `docs/ref/lpddr4/timing.toml` by `tools/lpddr4/gen_timing.py`), latency bands (Tables 100/101/167), density geometry |
| `mr` | mode registers with two frequency set points, latency / nWR resolution, VREF and MR4 helpers |
| `rules` | the 100 named rules with citations; `for_param` maps a `timing.toml` row to its rule |
| `device`, `exec` | clock / CKE / RESET_n handling; command assembly, decode (Table 175) and execution with the checker |
| `data` | read bursts (DBI, RD DQ calibration, MRR, FIFO), write bursts (DQS edge capture, DBI, data mask, TdIVW), output pins |
| `train` | command bus training, write leveling, DQS oscillator, ZQ calibration |
| `mutation` | test-only limit offsets (cargo feature `mutation`, `tools/lpddr4/mutate.sh`) |

## Conventions (all "defined here" where the specification is silent)

Commands are stamped with the edge of their last cycle; CS/CA/CKE are sampled as they were before the time step of the edge; read outputs change on the CK edge
(tDQSCK = 0); write DQ is sampled at its DQS edge; the DQS interval oscillator period is 1000 ps (`Options::dqsosc_ps`); the burst order is sequential with wrap
inside the burst length; MR4 temperature codes follow `mr::rate_code_for_temp`. See `docs/ref/lpddr4/features.md`.

## Tests

`tests/chk.rs` (one negative and one at-limit positive variant per rule and per timing row; `catalogue_covers_every_rule_and_row` fails when a rule or a mapped
row has no case), `tests/func.rs` (data path and features through the pins), `tests/kat.rs` (tables and encodings against `docs/ref`), `tests/smoke.rs`.
Rules that cannot be violated alone name the rules that fire with them in the case (`case_b`): tRC (implied by tRAS + tRP), tFAW (4 x tRRD = tFAW), tSR, tXP,
tCSCKE, the maxima of tCH(abs) / tCL(abs), tDSH.
