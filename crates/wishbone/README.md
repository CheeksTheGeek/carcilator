<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. -->
# wishbone

Simulator-independent Wishbone B4 models, written from the OpenCores specification (`docs/ref/wishbone/`; rule catalogue
`docs/ref/wishbone/rules.md`). Pure Rust; depends on `crates/amba` for `Memory`, `Rng` and the AXI4 signal bundles of the bridges.

| Module | Content |
|--------|---------|
| `types` | `WbCfg` (width 8..64, standard / pipelined, `ERR`, `RTY`, `CTI` / `BTE`, tags), `WbM` / `WbS` signal bundles, `WbXf` X/Z flags, `next_adr` (B4 Table 4-3) |
| `check` | the protocol checker: 30 named `Rule`s (25 link rules, `LCK-1` and the four interconnect rules `ARB-1..4` of `Checker::sample_ic`), each with its B4 RULE / PERMISSION citation (`docs/ref/wishbone/rules.md` <-> `Rule` enum gate in `tests/wb_rules.rs`, one negative scenario per rule) |
| `master` | the Master: SINGLE, BLOCK, RMW and registered-feedback burst cycles (constant, incrementing, wrap 4 / 8 / 16, end of burst), standard or pipelined (outstanding requests), gaps, tags, `ERR` abort, `RTY` restart, shadow-memory scoreboard |
| `slave` | the Slave: word memory, wait states or pipelined latency / `STALL` / depth, anticipated acknowledge inside bursts, `ERR` windows, random `RTY` |
| `bridge` | `WbToAxi` (Wishbone Slave to AXI4 Manager, single beats, `SEL` to `WSTRB`, `SLVERR` to `ERR`), `AxiToWb` (AXI4 Subordinate to a Wishbone Master: every burst type (INCR, FIXED, WRAP; full width, narrow, unaligned) becomes runs of constant-address / incrementing / wrapping CTI bursts of constant `SEL` inside one bus cycle) |
| `intercon` | `Intercon`: a multi-master INTERCON (B4 8.2.3 shared bus, 8.2.4 crossbar) with a priority / round-robin arbiter, `LOCK_O` handling and a time slice for unlocked block cycles; `route_with` is its stateless multiplexer, `IcFault` the injectable defects |
| `harness` | `Pair`: Master + Slave + checker back to back |

Cycle contract: a model's registered drive for the coming cycle is `model.sig`; `model.clock(rst, &other.sig)` consumes the other side's
value at the edge. `RST_I` is active HIGH (Wishbone), unlike the AXI `aresetn`. `ADR` is a word address.

Tests (`cargo test`): `wb_rules` (negative per rule, catalogue gate with match counts, pipelined variants), `wb_models` (model-to-model runs for
every cycle kind and mode, error / retry runs, scripted known answers, the AXI4 bridges against `amba::check::Checker` and the `amba`
Manager / Subordinate).

Carcilator: `crates/wishbone-carc` (`WbMaster`, `WbSlave`, `WbMonitor`; the bridges `AxiToWbF` / `WbToAxiF`; the interconnect `WbIcArb` (clocked grant register) + `WbIcRoute` (combinational
multiplexers) + `WbIcMonitor` (a link checker on every master and slave link plus `ARB-*`)), `rtl/wishbone_ref/wb_mem.sv` and `wb_arb.sv` (the RTL shared-bus arbiter, cycle-identical
to the model), `tools/wishbone/` (`gen_shell.py`, `gen_ic.py`, `build.sh`, `run_all.sh`, `test.sh`); the AXI4 <-> Wishbone end-to-end runs (RTL on one side, model on the other,
a checker on both sides) are `tools/bridges/` (`axi2wb`, `wb2axi`).

## Gaps

* `WbToAxi` turns every beat into a single AXI transfer (a Wishbone burst is not merged into an AXI burst).
* The interconnect is standard mode only and a master addresses one slave per bus cycle; there is no RTL crossbar (the crossbar is the model pair `WbIcArb` + `WbIcRoute`; the RTL arbiter is the shared bus).
* SYSCON, big-endian lanes and non-byte granularity are not modelled: at one port width they have no observable effect (a word memory is endian-neutral), they matter at a width converter (rules.md NC-9, NC-10).
* The RTL slave pipeline answers in order with a single response per cycle and has no tag outputs.
