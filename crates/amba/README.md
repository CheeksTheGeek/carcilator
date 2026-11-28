<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. -->
# amba

Simulator-independent AMBA AXI3 / AXI4 / AXI4-Lite / AXI5, AXI4-Stream, APB2-APB5 and AHB-Lite / AHB5 models, written from the Arm
specifications (`docs/ref/axi/`, `docs/ref/apb/`, `docs/ref/ahb/`; sources and scope in each `README.md`).

| Module | What |
|--------|------|
| `addr` | burst addresses (spec pseudocode and closed-form equations, cross-checked), byte lanes, 4 KB rule, atomic operators and layouts |
| `check` | protocol checker: 63 named `Rule`s (catalogue IDs `RST-`, `HS-`, `REQ-`, `EX-`, `LK-`, `W-`, `B-`, `R-`, `AT-`, `UQ-`, `LT-`, `SYS-`), each with its citation |
| `mgr` | Manager: configurable random traffic (outstanding, IDs, FIXED/INCR/WRAP, narrow, unaligned, strobes, exclusive sequences, atomics, unique ID, data before address, AXI3 write interleave) with a shadow-memory scoreboard |
| `sub` | Subordinate: memory, latency, per-channel backpressure, reordering across IDs, read interleaving, error injection, exclusive monitor, atomics |
| `lite` | AXI4-Lite / AXI5-Lite scripted Manager, self-checking `LiteDriver`, register-block Subordinate |
| `stream` | AXI4-Stream (and AXI5-Stream `TWAKEUP`): 11-rule checker, packet source, sink, scoreboard |
| `harness` | Manager + Subordinate + checker wired back to back |
| `apb` | APB2 / APB3 / APB4 / APB5 (`PREADY`, `PSLVERR`, `PPROT`, `PSTRB`, `PWAKEUP`, `PNSE`, user signals): 24-rule checker (`docs/ref/apb/rules.md`), Requester (random traffic, shadow-memory scoreboard, wake-up lead), Completer (memory, wait states, error windows, `PREADY` / `PSLVERR` noise, `PWAKEUP` gating), `Pair` harness |
| `ahb` | AHB-Lite / AHB5: `ahb::check` 43-rule checker (`docs/ref/ahb/rules.md`), `ahb::addr` (burst addresses, 1KB rule, LE / BE8 / BE32 lanes, HPROT memory types), `ahb::mgr` Manager (all HBURST / HSIZE, BUSY, waited-transfer changes, ERROR cancel, locked and exclusive sequences, scoreboard), `ahb::sub` Subordinate (memory, wait states, two-cycle ERROR, exclusive monitor), `ahb::ic` decoder / multiplexor / default Subordinate and a multi-Manager arbiter honouring HMASTLOCK, `ahb::harness` |
| `bridge` | `AhbApb` (AHB to N APB Completers, PSLVERR to ERROR), `AxiLiteApb` (AXI4-Lite to APB), `AxiAhb` (AXI4 / AXI5 to AHB: INCR split at 1KB, WRAP, FIXED, narrow, sparse strobes; uses the AHB Manager as its engine) |

Cycle contract (`types.rs`): a model's registered drive for the coming cycle is `model.sig`; `model.clock(reset_n, &other.sig)` consumes
the other side's values at the edge and computes the next drive; `Checker::sample` is shown both at the same edge. The Carcilator
foreign modules in `crates/amba-carc` call exactly these functions.

Tests: `tools/amba/test.sh` (cargo test, clippy `-D warnings`). `tests/check_rules.rs`, `tests/apb_rules.rs`, `tests/ahb_rules.rs` hold one negative
test per rule (a clean trace plus one mutation) and the coverage gate that compares each `docs/ref/*/rules.md` with its `Rule` enum (both
directions, match counts printed). `tests/ahb_addr.rs` has the known-answer tests (burst addresses of the specification figures, 1KB rule, lane tables
6-1/6-2/6-3, Table 3-7 memory types). `tests/apb_models.rs`, `tests/ahb_models.rs`, `tests/bridges.rs` run the models back to back, including defects
the scoreboard or checker must catch.

Bridge gaps (deliberate): AXI4-to-AHB does not bridge unaligned starts, atomics, AXI exclusives or write data ahead of its address (the traffic
generator is configured off those); AHB-to-APB supports word-or-narrower transfers on an APB4 target only for sub-word writes (APB2 / APB3 have no
`PSTRB`: use word accesses); AXI4-Lite-to-APB is 32-bit only, one transaction at a time.
