<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. -->
# wishbone

Simulator-independent Wishbone B4 models, written from the OpenCores specification (`docs/ref/wishbone/`; rule catalogue
`docs/ref/wishbone/rules.md`). Pure Rust; depends on `crates/amba` for `Memory`, `Rng` and the AXI4 signal bundles of the bridges.

| Module | Content |
|--------|---------|
| `types` | `WbCfg` (width 8..64, standard / pipelined, `ERR`, `RTY`, `CTI` / `BTE`, tags), `WbM` / `WbS` signal bundles, `WbXf` X/Z flags, `next_adr` (B4 Table 4-3) |
| `check` | the protocol checker: 25 named `Rule`s, each with its B4 RULE / PERMISSION citation (`docs/ref/wishbone/rules.md` <-> `Rule` enum gate in `tests/wb_rules.rs`, one negative scenario per rule) |
| `master` | the Master: SINGLE, BLOCK, RMW and registered-feedback burst cycles (constant, incrementing, wrap 4 / 8 / 16, end of burst), standard or pipelined (outstanding requests), gaps, tags, `ERR` abort, `RTY` restart, shadow-memory scoreboard |
| `slave` | the Slave: word memory, wait states or pipelined latency / `STALL` / depth, anticipated acknowledge inside bursts, `ERR` windows, random `RTY` |
| `bridge` | `WbToAxi` (Wishbone Slave to AXI4 Manager, single beats, `SEL` to `WSTRB`, `SLVERR` to `ERR`), `AxiToWb` (AXI4 Subordinate to a Wishbone Master: INCR bursts become CTI bursts, strobe changes split a burst into runs of constant `SEL`) |
| `harness` | `Pair`: Master + Slave + checker back to back |

Cycle contract: a model's registered drive for the coming cycle is `model.sig`; `model.clock(rst, &other.sig)` consumes the other side's
value at the edge. `RST_I` is active HIGH (Wishbone), unlike the AXI `aresetn`. `ADR` is a word address.

Tests (`cargo test`): `wb_rules` (negative per rule, catalogue gate with match counts, pipelined variants), `wb_models` (model-to-model runs for
every cycle kind and mode, error / retry runs, scripted known answers, the AXI4 bridges against `amba::check::Checker` and the `amba`
Manager / Subordinate).

Carcilator: `crates/wishbone-carc` (`WbMaster`, `WbSlave`, `WbMonitor`), `rtl/wishbone_ref/wb_mem.sv`, `tools/wishbone/` (`gen_shell.py`,
`build.sh`, `run_all.sh`, `test.sh`).

## Gaps

* Bridges are model level only (no Carcilator foreign module for them; the pin-level E2E runs use the Wishbone models and the RTL slave).
* `AxiToWb` does not bridge FIXED / WRAP bursts, narrow or unaligned transfers; `WbToAxi` turns every beat into a single AXI transfer.
* `LOCK_O`, multi-master arbitration (`INTERCON`), SYSCON, big-endian lanes and non-byte granularity are not modelled (rules.md NC rows).
* The RTL slave pipeline answers in order with a single response per cycle and has no tag outputs.
