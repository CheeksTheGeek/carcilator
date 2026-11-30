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

Not done: the bridge and crossbar code itself (address translation, burst splitting, ID remapping) is not mutated at source level; a defect there is
caught only when a monitor or scoreboard sees it, which is what the fault table below demonstrates for the defects that were injected by hand.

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
