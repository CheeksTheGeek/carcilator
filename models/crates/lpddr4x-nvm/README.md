<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. -->
# lpddr4x-nvm

The JESD326-4A LPDDR4X-NVM device at the pins (`docs/design/lpddr4x-nvm.md`): a read-only LPDDR4X port (four alternative read transactions: Legacy,
Modified, Modified + PRE-ACTIVATE, NVR; MRR / MRW, command bus training, RD DQ calibration, ZQ calibration, power-down), a QSPI port that programs, erases
and reads (Table 134 mandatory commands, Read Any / Write Any Register, STATUS BUSY / WEL), the Bank Allocation Register that gives each of the 8 banks to
one port, the interrupt output, DEVRST_n / LP4RST_n, and the full timing checker. No dependencies; `Device::eval(t_ps, &PinsIn) -> PinsOut`.

* `rules.rs`: the rule registry (`Rule::ALL`, 78 timing-bound rules + the protocol / state / four-state rules), every rule with a JESD326-4A citation, and
  `classify_param` that binds every `timing.toml` parameter to a rule, a device output, an analog quantity or a documented gap.
* `Config`: protocol, burst support, density, speed grade, `tck_ps` (>= the grade minimum), the manufacturer values of READ-ID (`msv`) and the SPI-side
  choices (`nvm`, defined here in the design document LD10).
* Every `max(x ns, n nCK)` limit is two independent conditions (Table 95 note 1): `Limit { ps, nck }` is met only when both elapsed.
* Features: `mutation` (test only, `tools/lpddr4x-nvm/mutate.sh`).

## Tests

| Suite | What |
|---|---|
| `tests/chk.rs` (+ `tests/chk/*.rs`) | CHK-LP4NVM: for every rule a negative case (the limit missed by one picosecond or one clock: exactly that rule is reported) and an at-limit case (clean), at the slowest and fastest clock and with large and small MSV where a `max(MSV, n nCK)` has both arms; `catalogue_gate` fails when a rule has no case |
| `tests/exact.rs` | picosecond-exact boundaries of the command-spacing rules by moving tCK itself |
| `tests/kat.rs` | table hashes of the generated files, hand-typed limits of 3 clocks, burst order, RL bands, temperature code, command decode round trip, RD DQ CAL bit order, CBT reflection |
| `tests/scenario.rs` | SPI program -> BAR -> LPDDR4X read round trip of every protocol and burst length through the address tables |
| `tests/smoke.rs` | power-up + MRR |

The CHK harness (`tests/common`) places CKE, CS, reset and SPI pins at picosecond positions between clock edges (`Bench::advance_to`), so the ps arm of a
limit is missed by exactly 1 ps and the nCK arm by exactly one clock edge.
