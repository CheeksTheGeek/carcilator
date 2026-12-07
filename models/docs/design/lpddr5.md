# LPDDR5 / LPDDR5X SDRAM device model at the pins

Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.

Source of truth: JEDEC JESD209-5C (owner-supplied, kept outside git at /mnt/ssd/carc-models-specs/lpddr5/; never committed beyond short cited
quotes). Extracted, cited data: docs/ref/lpddr5/ (timing.toml, commands.toml, mode_registers.toml, features.md, pinout.md). No vendor model is used.
Built exactly the way DDR4 was (docs/design/ddr4.md): `lpddr5` (pure Rust device model), `lpddr5-carc` (Carcilator foreign module), a generated SV
shell, a reference controller and an E2E gate.

## Decisions

**LD1. Event-driven pins.** `Device::eval(t_ps, &PinsIn) -> PinsOut` is called on every input change (CK, WCK and data crossings), monotonic in time.
No clock is assumed: the device measures the CK period itself (a gap of more than four periods is a clock stop and is not a period; with `Options::clock_stop` the stop and the restart are checked against tSRECK, tCSLCK, tCKCSH and tCKSSR, docs/ref/lpddr5/features.md).

**LD2. Command sampling.** CS and CA[6:0] are sampled at the CK_t rising crossing (R1) and CA at the next falling crossing (F1); the command is
decoded and executed at F1 (`command::decode`, Table 201). The command's *cycle* is that of its R1 edge and every nCK limit is the difference between
R1 cycles. PDE (CS high + CA = 0x40 at R1) needs CS low at the next rising edge (R2); it is resolved there.

**LD3. Latencies are counted from R1.** UI0 of a data burst is at `t(R1) + WL (RL) x tCK` (+ tWCK2DQI / tWCK2DQO, nominal 0, defined here: the
specification gives the offsets as ranges). The UI grid is `tCK / (2 x ckr)`, derived from the measured CK period.

**LD4. WCK.** Write data (DQ, DMI, RDQS_t parity) is sampled on every WCK_t crossing of the byte lane (one UI per crossing); the index of a crossing in
the burst is its time on the UI grid. A burst whose lane misses a crossing is `WCK_toggle` and the missed UIs are stored X. Read data changes on
the WCK_t crossings (output only changes at evaluations, which include every WCK crossing). The WCK2CK synchronization state (`CAS(WS_WR / WS_RD /
WS_FS / WS_OFF)`, Tables 360-363) is tracked as: synchronized from the CAS until the sync-off time of §7.2.2 after the last data command
(`WL/RL + BL/n_max + RU(tWCKPST/tCK)`), forever after CAS(WS_FS) until a data command or CAS(WS_OFF). A write-family command followed by a read-family one
always needs a new CAS (Table 211). The static / toggling WCK pattern before the sync pulse is not checked (only the crossings inside data bursts).

**LD5. Bank architectures.** BG / 8B / 16B from MR3 OP[4:3] of the FSP in use; BL16 or BL32 (8B: BL32 only, RD / WR are the 32-beat commands); BL/n,
BL/n_min, BL/n_max per Table 339. REFpb / RFMpb address the bank pair (n, n + 8) in BG / 16B mode (Tables 235 / 236) and one bank in 8B mode.

**LD6. Rules.** Every check is a named `Rule` (`rules.rs`, 88 of them, each with its JESD209-5C source). Violations: report (default), `Strict`
(first one in `Device::fatal()`), `Panic`. Limits are resolved in nCK of the measured clock from timing.toml (`Timings`); `RU()` is the exact integer
ceil (the specification prints no tolerance, defined here). Where the specification prints two limits that coincide (tCMDPD / tZQPD at 3 nCK,
tPDN / tPDN_DSM) both are reported and the test expects both.

**LD7. Four-state.** X / Z on CS, CA of a command, or on DQ / DMI inside a write burst is `X_cmd` / `X_data`; unwritten cells read X.

**LD8. Memory.** Sparse (bank, row, BL16 block) store, backdoor access, `Uninit::{X, Zero, Pattern}`.

**LD9. Mutation.** The `mutation` cargo feature (off by default, `src/mutation.rs`) offsets one named limit by +-1 (`param:`, `rule:`, `lit:`); the
checker reads its limits through `Timings::nck`, `device::lim` and `device::lit` only. Tests take their boundaries from `Timings::pristine`.

## Gates

* KAT-LPDDR5: commands.toml rows (2200 decodes) and Table 202 operands, encode / decode round trips, link ECC (Tables 331 / 332), Table 339, the
  catalogue (every timing.toml name classified).
* CHK-LPDDR5 (`tests/chk.rs`, `tests/chkb`): for every rule a scenario that violates it by one step (exactly that rule reported) and sits at the
  limit (nothing reported); the gate fails when a rule has neither a scenario nor a documented gap.
* E2E-LPDDR5: see `docs/design/lpddr5.md` section "Order" below.

## Order
1. docs/ref/lpddr5 (done). 2. `lpddr5` crate (done: this document). 3. `lpddr5-carc`, `tools/lpddr5`, `rtl/lpddr5_ref_ctrl`, E2E.
4. Mutation test (`tools/lpddr5/mutate.sh`).
