# GDDR5 SGRAM device model at the pins (owner: DRAM pins first; pattern of docs/design/ddr4.md)

Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.

Source of truth: JEDEC JESD212C.01 (owner-supplied, kept outside git at /mnt/ssd/carc-models-specs/gddr5/; never committed). Extracted, cited data: docs/ref/gddr5/.
Everything is written from the specification; no vendor model is used.

## What it is for

A user's GPU memory controller + PHY RTL drives GDDR5 components at the pins. In simulation it needs devices that behave as JESD212C.01 says, reject every protocol and timing violation
loudly, and run fast. `gddr5` is the pure Rust device model (a pin-event API); `gddr5-carc` wraps it as a Carcilator foreign module with a generated SV shell.

## Decisions

**GD1. Crates.** `gddr5` (no simulator dependency, no dependency on `ddr4`: all state and checks, unit and scenario testable) and `gddr5-carc` (foreign module, run-time plusargs; not a
workspace member, `Cargo.toml.in` as for DDR4). Proprietary.

**GD2. The standard has no timing numbers.** JESD212C.01 Table 54 is blank for almost every parameter. Every `timing.toml` row says where its number comes from: `spec` (printed),
`formula` (a rule the standard prints) or `defined` (DEFINED HERE, a representative value per speed bin, overridable). The five speed bins are defined here as well. A violation is judged
against these values; they are never presented as JEDEC's (docs/ref/gddr5/README.md, "Table 54 has no numbers").

**GD3. Pin timing: an event-driven model.** `eval(t_ps, &PinsIn) -> PinsOut` is called on every input change. Commands are sampled at CK_t rising crossings (first address half at CK_t,
second at the next CK_c rising crossing; the command executes on the second half with the time of the first). Data are sampled / driven at WCK_t and WCK_c rising crossings of each of the
two WCK pairs (every UI boundary of GDDR5 is one of them: UI = tCK / 4): UI k of a burst belongs to the crossing in `[start + k UI - UI/2, start + k UI + UI/2)` with
`start = t_cmd + L x tCK` (ideal WCK2CK alignment; tWCK2DQI = tWCK2DQO = 0, defined here). Read DQ / DBI_n / EDC change AT the crossing (the combinational foreign module is evaluated on
every WCK edge); DQ eyes are centred on the crossings by the controller.

**GD4. Muxed address bus.** The nine address pins of the ball-out (A10/A0 ... A12/A13) are the inputs; ABI inverts a whole half. The device decodes Table 17 from RAS_n / CAS_n / WE_n and A11 / A10 / A8.

**GD5. Four-state.** X/Z on a sampled command pin, address pin or DQ inside a write window is `x_pin`; reading a cell never written returns X (`Options::uninit`).

**GD6. Rules.** Every check is a named `Rule` with a citation (crates/gddr5/src/rules.rs); every `timing.toml` parameter names the rule that enforces it (or `output` / `info`).
Violations are collected (default) or fatal (`CheckMode::Strict` / `+GDDR5_STRICT`).

**GD7. Training is modelled functionally.** Address training (bridge to DQ / DBI_n), WCK2CK training (divide-by-2 phase detector on EDC0 / EDC2, inversion bits, WCK stop reset),
read training (LDFF / RDTR through the READ FIFO), write training (WRTR), the EDC CRC and hold pattern, vendor ID and temperature readout are all digital behaviour of the device and
are implemented; analog quantities (impedance, VREF, PLL bandwidth) are register state.

**GD8. Configuration.** `tools/gddr5/gen_shell.py <width> <mf> <density> <bin>` emits the component module (JEDEC pin names, x32 / x16, MF).

## Gates

* KAT-GDDR5: every table of docs/ref/gddr5 is checked by a test (timing resolution per bin and density, command decode, mode register decode, the CRC, ABI / DBI, the WDM / WSM maps, Table 11).
* CHK-GDDR5: for every rule a negative test (violate it by one clock / ps) that the checker reports, and a positive test at exactly the limit; a catalogue test proves every rule and every
  `timing.toml` row is covered.
* E2E-GDDR5: a reference controller in SV (rtl/gddr5_ref_ctrl: power-up, address training, WCK2CK training, read / write training, traffic with refresh, power-down, self refresh) drives the
  model under Carcilator across widths and speed bins with a scoreboard and 0 violations; one-step negative runs per controller rule are caught by exactly that rule.
* Mutation (tools/gddr5/mutate.sh): each limit of the checker is offset by one clock / ps; every mutant must be killed by a test or explained.

## Results (final numbers, both families)

| | GDDR5 (JESD212C.01) | GDDR5X (JESD232A.01) |
|---|---|---|
| rules (named, cited) | 85 | 97 (DDR + QDR operating modes, address compatibility, training counts) |
| CHK catalogue | a negative, an at-limit positive and a picosecond-exact negative per rule | 112 cases (including QDR cases) x 3 runs, plus the QDR sweep: every DDR case again with the device in QDR mode |
| mutation (`tools/<fam>/mutate.sh`) | 260 mutants, 254 killed, 6 equivalent survivors, 0 unexplained | 278 mutants, 271 killed, 7 equivalent survivors, 0 unexplained, 0 never applied |
| E2E under Carcilator (`tools/<fam>/run_all.sh`) | as recorded in the GDDR5 report | 8 configurations (x32 Q10..Q14, x16 MF 0 / 1) x (DDR plain, DDR +DBI +BG, QDR plain, QDR +DBI +BG +PRE) = 32 positive runs with 0 violations, 7 mode runs (3 in QDR), 6 control runs (2 QDR / DDR mode controls with a data-mismatch signature), 82 one-step negatives each caught by exactly its rule (35 DDR, 35 the same in QDR, 8 QDR-only, 4 DDR-only), 4 gate self-tests |

GDDR5X citations name the Table 54 row and the printed page of every parameter; the shared generator (`tools/gddr5/gen_timing.py`, `gen_tables.py`) changed only in its GDDR5X branches (the GDDR5 outputs regenerate byte-identical).
Unmodelled: analog quantities (impedance, VREF, PLL bandwidth, boundary scan); the QDR / DDR mode switch inside one E2E run (covered by `crates/gddr5x/tests/qdr.rs`).
