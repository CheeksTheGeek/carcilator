<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. -->
# amba

Simulator-independent AMBA AXI3 / AXI4 / AXI4-Lite / AXI5 and AXI4-Stream models, written from the Arm specifications
(`docs/ref/axi/`, sources and scope in its `README.md`).

| Module | What |
|--------|------|
| `addr` | burst addresses (spec pseudocode and closed-form equations, cross-checked), byte lanes, 4 KB rule, atomic operators and layouts |
| `check` | protocol checker: 63 named `Rule`s (catalogue IDs `RST-`, `HS-`, `REQ-`, `EX-`, `LK-`, `W-`, `B-`, `R-`, `AT-`, `UQ-`, `LT-`, `SYS-`), each with its citation |
| `mgr` | Manager: configurable random traffic (outstanding, IDs, FIXED/INCR/WRAP, narrow, unaligned, strobes, exclusive sequences, atomics, unique ID, data before address, AXI3 write interleave) with a shadow-memory scoreboard |
| `sub` | Subordinate: memory, latency, per-channel backpressure, reordering across IDs, read interleaving, error injection, exclusive monitor, atomics |
| `lite` | AXI4-Lite / AXI5-Lite scripted Manager, self-checking `LiteDriver`, register-block Subordinate |
| `stream` | AXI4-Stream (and AXI5-Stream `TWAKEUP`): 11-rule checker, packet source, sink, scoreboard |
| `harness` | Manager + Subordinate + checker wired back to back |

Cycle contract (`types.rs`): a model's registered drive for the coming cycle is `model.sig`; `model.clock(reset_n, &other.sig)` consumes
the other side's values at the edge and computes the next drive; `Checker::sample` is shown both at the same edge. The Carcilator
foreign modules in `crates/amba-carc` call exactly these functions.

Tests: `tools/amba/test.sh` (cargo test, clippy `-D warnings`). `tests/check_rules.rs` holds one negative test per rule (a clean trace plus one
mutation) and the coverage gate that compares `docs/ref/axi/rules.md` with the `Rule` enums.
