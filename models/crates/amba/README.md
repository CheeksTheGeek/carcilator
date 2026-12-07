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
| `ace` | ACE / ACE-Lite / ACE5-Lite event checker, 47 rules (`docs/ref/ace/rules.md`, cited to IHI0022 H.c with the Issue E table numbers and Issue L for ACE5-Lite): per-(manager, line) possible-state sets from the bus evidence plus an optional cache-state report (`Ev::Trans`) that enables the exact H D4 / D5 table checks |
| `ace_sys` | coherent ACE system: snoop-filter interconnect, N caching managers + ACE-Lite I/O managers, memory, random traffic, golden data / single-writer scoreboard, four injectable faults |
| `chi` | AMBA 5 CHI (Issue E.b) flit-level checker, 39 rules (`docs/ref/chi/rules.md`): L-credit and LINKACTIVE link layer, request / response / snoop flows, retry, TxnID / DBID, cache-state reports |
| `chi_sys` | coherent CHI system: RN-F caches, RN-I, HN-F directory with Request Retry, SN-F, flits moving under real L-credits, golden scoreboard, five injectable faults |
| `ace_pin` | pin-level ACE: caching managers (cache + AC / CR / CD, RACK / WACK), ACE-Lite I/O manager, snoop-filter interconnect with memory, and the pin-to-event monitor adapter (`AceMon`: AR / AW / R / B / RACK / WACK / AC / CR / CD handshakes -> `ace::Ev`); the cache-state reports and the golden scoreboard live in a shared `World` whose use is evaluation-order independent (tested); four injectable faults |
| `chi_pin` | CHI flit packing / unpacking at the pins, bit-exact to IHI0050 E.b Tables 13-6 .. 13-9 (REQ 135, RSP 65, SNP 96, DAT 370 bits), known-answer and round-trip tests |
| `chi_fabric` | CHI link at the pins: `ChiFabric` (the `chi_sys` RN-Fs, HN-F, SN-F, scoreboard behind one RN-I interface + `PinMon`, the pin-to-event adapter for flits, `LCRDV` pulses and `LINKACTIVE` changes, + link bring-up / drain / credit-return shutdown / stall detector) and `ChiRni` (pin-level Request Node, the twin of `rtl/amba_ref/chi_rni.sv`) |
| `bridge` | `AhbApb` (AHB to N APB Completers, PSLVERR to ERROR), `AxiLiteApb` (AXI4-Lite to APB), `AxiAhb` (AXI4 / AXI5 to AHB: INCR split at 1KB, WRAP, FIXED, narrow, sparse strobes; uses the AHB Manager as its engine) |

Cycle contract (`types.rs`): a model's registered drive for the coming cycle is `model.sig`; `model.clock(reset_n, &other.sig)` consumes
the other side's values at the edge and computes the next drive; `Checker::sample` is shown both at the same edge. The Carcilator
foreign modules in `crates/amba-carc` call exactly these functions.

Tests: `tools/amba/test.sh` (cargo test, clippy `-D warnings`). `tests/check_rules.rs`, `tests/apb_rules.rs`, `tests/ahb_rules.rs`, `tests/ace_rules.rs`, `tests/chi_rules.rs` hold one negative
test per rule (a clean trace plus one mutation) and the coverage gate that compares each `docs/ref/*/rules.md` with its `Rule` enum (both
directions, match counts printed). `tests/ahb_addr.rs` has the known-answer tests (burst addresses of the specification figures, 1KB rule, lane tables
6-1/6-2/6-3, Table 3-7 memory types). `tests/apb_models.rs`, `tests/ahb_models.rs`, `tests/bridges.rs` run the models back to back, including defects
the scoreboard or checker must catch.

Bridge gaps (deliberate): AXI4-to-AHB does not bridge unaligned starts, atomics, AXI exclusives or write data ahead of its address (the traffic
generator is configured off those); AHB-to-APB supports word-or-narrower transfers on an APB4 target only for sub-word writes (APB2 / APB3 have no
`PSTRB`: use word accesses); AXI4-Lite-to-APB is 32-bit only, one transaction at a time.

Coherence: `tests/ace_system.rs` and `tests/chi_system.rs` run 4M ACE and 4M CHI random coherent operations (40 seeds each, varied topology and contention) with the
checker and the golden scoreboard clean, and show that each injected bug (stale data, illegal state, missing snoop, missing acknowledge / credit leak) is caught by its expected rule
or scoreboard line while the same seed without the fault is clean. `tests/ace_pins.rs` and `tests/chi_pins.rs` run the same checks at the pins (ACE: 40 seeds x 20k operations per manager, clean; the four faults and evaluation-order independence; CHI: RTL-equivalent RN-I on a real credit / `LINKACTIVE` link with every flit packed and unpacked, the five faults plus a flit sent without a credit). Carcilator side: `crates/amba-carc` (`AceManager`, `AceLiteManager`, `AceInterconnect`, `AceMonitor`, `ChiFabricF`, `ChiLinkMonitor`), RTL `ace_lite_dma.sv` and `chi_rni.sv`, `tools/amba/run_coh.sh`.
Not done: DVM, CHI DCT / atomics / stash / exclusives, ACE5 / barriers on the pin-level models; CHI RN-F / HN-F / SN-F are separate models only inside `chi_sys` (at the pins they sit behind one `ChiFabricF` foreign module: only the RN-I link, which RTL drives, is pin-level; the RN-F / HN-F / SN-F links are modelled flit queues with the same credit machinery); X / Z on ACE or CHI pins reads as 0 (no D4 rule yet for these two protocols).
