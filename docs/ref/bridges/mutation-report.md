<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. -->
# Bus bridges, crossbars and coherent systems: mutation report

The bridges (AXI <-> Wishbone, Avalon-MM, TileLink; `crates/amba/src/bridge.rs` and the bridge modules of `wishbone`, `avalon`, `tilelink`), the
interconnects (`wishbone/intercon.rs`, `tilelink/xbar.rs`, `amba/ahb/ic.rs`, `amba/chi_fabric.rs`) and the coherent systems (ACE / CHI) have no
checker of their own: they are judged by the protocol monitors of the families they connect, placed on both sides of the device under test. The
mutation work therefore has two layers.

1. **Monitor layer.** Every rule, report site, limit and guard of those monitors is mutated (`docs/ref/amba/`, `wishbone/`, `avalon/`,
   `tilelink/` `mutation-report.md`: 0 unexplained in each); the bridge, crossbar and coherent-system test binaries (`bridges`, `wb_intercon`,
   `tl_bridges`, `tl_net`, `tl_coherent`, `av_models`, `ace_system`, `ace_pins`, `chi_system`, `chi_pins`) are part of the census of those runs, so a
   monitor mutation is also checked through the bridge and system traffic (the network rules `N-1` .. `N-7` and the scoreboard lines are killed by
   `tl_net`, `ace_system`, `ace_pins`, `chi_system`, `chi_pins`).
2. **Carcilator negatives.** `tools/bridges/run_all.sh` (24 clean topologies, 20 fault runs), `tools/amba/run_coh.sh` (23 clean, 51 fault runs) and the
   family gates run reference RTL and the model under Carcilator; a fault run (a pin fault in the bridge, or a reference-RTL defect built with
   `--bug N`) counts as caught only when `BRIDGE E2E FAIL` / `AMBA E2E FAIL` is present, the PASS line is absent AND the defect's own rule ID or
   scoreboard line is in the log; a timeout is never a catch.

## Source mutation of the bridge and crossbar logic (`tools/mutate/logic.py`)

Rule-off does not apply to a bridge or a crossbar (they report nothing), so their code is mutated directly: every mutable token of the files below is changed one at a time
(`tools/mutate/logic.py`; the generic checker driver `mutate.py` is not suited: it mutates report sites).

| kind | mutation |
|---|---|
| `lit` | an integer literal +1 / -1 (address constants, burst limits, 4 KB / 1 KB boundaries, widths, queue depths) |
| `cmp` | `<` `<=` `>` `>=` `==` `!=` moved to the boundary twin |
| `logic` | `&&` <-> `||` |
| `arith` | `+` <-> `-`, `&` <-> `|`, `^` -> `|`, `<<` <-> `>>`, `*` -> `+` |
| `minmax` | `min` <-> `max` |
| `bool` | `true` <-> `false` |
| `invert` | the condition of an `if` (or a guard of a match arm) negated |
| `delete` | an assignment / compound assignment / `push` statement removed |

Files (the logic of address translation, burst splitting, ID / source remapping, arbitration and response merging): `amba/src/bridge.rs` (AHB -> APB, AXI-Lite -> APB, AXI -> AHB),
`amba/src/ahb/ic.rs` and `ahb/addr.rs` (AHB decode, multiplexor, arbiter, burst address helpers), `wishbone/src/bridge.rs` (WB <-> AXI, burst merging), `wishbone/src/intercon.rs` (shared bus / crossbar arbitration,
`LOCK_O`), `avalon/src/bridge.rs` (Avalon-MM <-> AXI, 4 KB splitting, line wrap), `tilelink/src/bridge.rs` (TL <-> AXI, atomics, denied / corrupt mapping), `tilelink/src/xbar.rs` (routing by address, source / sink prefix remap,
round-robin arbitration, decode errors). **Not mutated, with the reason**: the coherent agents and systems (`tilelink/{cache,hub,topo,sys}.rs`, `amba/{ace,chi}_*.rs`: they are coherency protocol engines, not bridges or crossbars, and their tests are not deterministic
(hash iteration order), so no pin is possible), `amba/src/chi_fabric.rs` (a request node, not a fabric), `avalon/src/mm/*` (the agent / host models and the checker), the monitors (judged in the monitor layer above).

**What judges a mutant.** `cargo test --release` of the package, restricted to the binaries that link the mutated module (`PKG`, `FILE_FAST` in `logic.py`), under `prlimit --as=8589934592` and a timeout: a mutant that fails a test, panics,
aborts, runs out of its 8 GB address space or does not end within the timeout is KILLED (a "resource limit" kill is recorded as such: 38 of them, non-terminating or runaway mutants). The tests are:
the existing end-to-end suites (every interface of the topology has its protocol monitor, a scoreboard and the pinned counters), and since this work **monitor-pin digests**: `amba::trace` (a per-thread FNV-1a digest of the pins every monitor
`sample` sees, off unless a test enables it) is pinned by every deterministic test of `bridges`, `ahb_models`, `wb_models`, `wb_intercon`, `av_models`, `tl_bridges`, `tl_net`, `tl_models`: any change of the behaviour of a bridge or crossbar in any
cycle of those scenarios changes a digest. New scenarios for it: reset of the bridge alone in flight (`reset_in_flight_*`, the bridge reset for two cycles at four points of busy traffic), configuration sweeps with a cycle cap (`sweep_*`: AHB -> APB over all APB versions, bus widths and error windows, AXI -> AHB, AXI -> WB, WB -> AXI,
AXI <-> Avalon, TL <-> AXI over levels, widths, AXI-Lite and AXI5 atomics, the Wishbone interconnect over shared / crossbar, priority / round robin, slices and locks) and AXI error-response sweeps (SLVERR / DECERR windows under the AXI subordinate), plus exhaustive known-answer tests of the
AHB address helpers (`ahb_addr_exact`, against independent restatements of Tables 3-7, 3-8, 6-1 .. 6-3). The digests are pinned constants: when a bridge behaviour changes on purpose they are regenerated (run the suites with the placeholder `check(0x0)`; the failure message prints the value).
Pinning a digest is a characterisation test, not an independent oracle: the independent judges remain the monitors, scoreboards and the Carcilator runs (`tools/bridges/run_all.sh` etc.).

**Result on the final tree** (`docs/ref/bridges/logic-mutation-results.tsv`, one row per mutant): 2646 mutants, 29 do not compile (CFAIL, not counted), **2175 killed**, **442 survive**, each explained in `tools/mutate/logic-explained.tsv` (checked by `tools/mutate/logic_check.py`: 0 unexplained,
0 stale). Passes: pass 1 on the tests of the time; the survivors re-run after each addition of tests (reset, counters, sweeps, error sweeps, address helpers).

| file | killed | survive |
|---|---|---|
| `amba/src/bridge.rs` | 422 | 85 |
| `amba/src/ahb/ic.rs` | 44 | 25 |
| `amba/src/ahb/addr.rs` | 206 | 7 |
| `wishbone/src/bridge.rs` | 426 | 121 |
| `wishbone/src/intercon.rs` | 107 | 14 |
| `avalon/src/bridge.rs` | 325 | 66 |
| `tilelink/src/bridge.rs` | 427 | 82 |
| `tilelink/src/xbar.rs` | 218 | 42 |

**The 442 survivors, by category** (a mutant is "explained" when its line has a recorded category; the categories are not equally strong, and this report says so):
* `RESET` (35 lines), `INIT` (12), `IDLE` (11), `STAT` (13): reset-branch statements that rewrite a value that is already the reset value or is overwritten before use, constructor initial values overwritten before first use, `idle()` / `done()` predicates used only as the
  conjunct of a test loop-exit condition, public statistics counters no scenario reads. These are structural: a mutant changes no pin and no observable the suites read.
* `GAP-DEFENSIVE` (3): the default arm of `TlToAxi::respond` for an opcode no TileLink master of the suites generates.
* `GAP-SCENARIO` (161 lines): lines whose mutants the pinned scenarios do not distinguish: user / wakeup / sideband signals that no scenario drives to a non-default value (`hwuser`, `pauser`, `pwakeup`), sequences the capped sweeps do not reach (atomics with error responses, per-beat errors,
  `MemType` combinations), clears of state that is already clear. **These are coverage gaps, not proofs of equivalence**: a test that drives those signals or sequences would kill them. They are the open work of this item.

Carcilator (`tools/bridges/run_all.sh`, `tools/{amba,wishbone,avalon,tilelink}/run_all.sh`) is not a mutant judge in this run: each Rust bridge model is the DUT of a Carcilator run, but a source mutant needs a Carcilator rebuild per mutant (minutes) and the unit suites
above kill 82 % of the mutants; the Carcilator runs are the independent gate of the unmutated tree (below).

## Bridge fault runs (`tools/bridges/run_all.sh`)

Each run is the clean twin of a topology plus one injected defect and must end in `BRIDGE E2E FAIL` with the signature in the table in the log.

| fault run | signature required in the log |
|---|---|
| `bug_axi2wb_sel` | `AMBA-MGR.*SCOREBOARD read id` |
| `bug_axi2wb_eob` | `WB-MON.*VIOLATION WB CTI-[34]` |
| `bug_axi2wb_rlast` | `AMBA-MON.*VIOLATION AXI R-2` |
| `bug_wb2axi_strobe` | `WB-MST.*SCOREBOARD.*read adr` |
| `bug_wb2axi_awlen` | `AMBA-MON.*VIOLATION AXI W-1` |
| `bug_wb2axi_wrap` | `WB-MST.*SCOREBOARD.*read adr` |
| `bug_axi2av_be` | `AMBA-MGR.*SCOREBOARD read id` |
| `bug_axi2av_rlast` | `AMBA-MON.*VIOLATION AXI R-2` |
| `bug_axi2av_rtl_nowrap` | `AMBA-MGR.*SCOREBOARD read id` |
| `bug_av2axi_strobe` | `AV-HOST.*SCOREBOARD` |
| `bug_av2axi_awlen` | `AMBA-MON.*VIOLATION AXI W-1` |
| `bug_axi2tl_rlast` | `AMBA-MON.*VIOLATION AXI R-2` |
| `bug_axi2tl_mask` | `TL-MON.*VIOLATION TL A-6` or `AMBA-MGR.*SCOREBOARD read id` |
| `bug_tl2axi_strobe` | `TL-MST.*SCOREBOARD` |
| `bug_tl2axi_awlen` | `AMBA-MON.*VIOLATION AXI W-1` |
| `bug_wb_rtl_sel` | `AMBA-MGR.*SCOREBOARD read id` |
| `bug_axi_rtl_strobe` | `WB-MST.*SCOREBOARD.*read adr` |
| `bug_axi_rtl_rlast` | `AMBA-MON.*VIOLATION AXI R-2` |
| `bug_avm_rtl_rd` | `AV-MON.*VIOLATION AVM RD-1` |
| `bug_tl_rtl_source` | `TL-MON.*VIOLATION TL D-3` |

Gate run for this report: all 24 clean topologies and all 20 fault runs matched their expectation (log: 44 `ok` lines, no `FAIL`).
