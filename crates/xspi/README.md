<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. -->
# xspi

JEDEC xSPI (JESD251D, JESD251-1.01) NOR flash device model at the pins with SFDP (JESD216H), a controller driver, scripted scoreboard traffic and a
cited-rule checker. Sources, scope, "defined here" choices, gaps and the clause -> rule -> test map: `docs/ref/xspi/README.md`; rule catalogue
`docs/ref/xspi/rules.md` (44 rules: 22 timing, 8 protocol, 14 SFDP); version history `docs/ref/xspi/history.toml`.

## API
* `Device::new(DeviceCfg)`; `Device::eval(t_ps, &PinsIn) -> PinsOut` on every input change, `wake()` for the scheduled outputs and busy timers. `sfdp_bytes()`, `memory()`, `mode()`, `status()`, `busy()`.
* `Controller` (`start(&Xfer, t0)`, `eval`), `Xfer::op(&ProtoCfg, Op, addr, out, nin)` / `Xfer::p2(...)`; `script::Script::{p1, p1_core, p2}` with `judge` / `run_on_rig`.
* `Checker::eval(&Sample)` (`Sample` carries CS#, CK, IO, DS and the controller's and target's output enables), `violations()`, `finish(t)`. `CheckerCfg { grade, proto, boot_mode, x4, decode }`.
* `sfdp::{Builder, Sfdp, default_image, validate, crc32}`; `bench::Rig` (controller + device + checker on an ideal bus).
* `generated.rs` is produced by `tools/xspi/gen_tables.py` from `docs/ref/xspi/{timing,commands,sfdp}.toml`; `tests/catalogue.rs` fails when it is stale.

## Tests
`tests/rules.rs` (22 timing rules, 4 speed grades, at the limit / 1 ps past / far past), `protocol.rs` (P1..P8), `sfdp.rs` (F1..F14, byte-exact comparison with the independent
Python generator), `model.rs` (busy timing to the ps, NOR semantics, gating, wrapped reads, modes, DPD, table decode), `scripts.rs` (the end-to-end scripts on the Rust rig),
`slice.rs`, `catalogue.rs` (every rule has an ID, a citation, a history entry and a covering test; `rules.md` is generated). `tools/xspi/test.sh` runs everything with clippy.
