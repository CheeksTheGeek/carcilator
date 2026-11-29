<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. -->
# tilelink

Simulator-independent TileLink 1.8.0 models written from the SiFive specification (`docs/ref/tilelink/`; rule catalogue `docs/ref/tilelink/rules.md`).
Pure Rust; depends on `crates/amba` for `Memory`, `Rng` and the AXI signal bundles of the bridges.

| Module | Content |
|--------|---------|
| `types` | `TlCfg` (level UL / UH / C, widths), `Beat`, per-channel drives (`MOut`, `SOut`), `Link`, opcode / parameter constants, `Perm` and the Cap / Grow / Prune / Report encodings |
| `check` | the link checker: 42 named `Rule`s over channels A-E (handshake and burst rules, per-channel opcode / parameter / alignment / mask / size legality, inflight source / sink tracking, response matching, permission transitions, Grant / GrantAck), each with its TL section citation (`rules.md` <-> `Rule` gate in `tests/tl_rules.rs`, one negative scenario per rule) |
| `master`, `slave` | uncached TL-UL / TL-UH: Get, PutFullData, PutPartialData, ArithmeticData, LogicalData, Intent / HintAck, bursts, many outstanding sources, out-of-order responses, denied / corrupt windows, shadow-memory scoreboard |
| `cache`, `hub`, `sys` | TL-C: `Cache` (client: AcquireBlock / AcquirePerm, Probe handling, Release / ReleaseData, GrantAck, the concurrency rules of 8.2), `Hub` (directory, memory, one transaction per block, Probe / Grant / GrantAck, ReleaseAck), `TlSystem` (N clients, one checker per link) with the `Golden` data / single-writer scoreboard (like `amba::ace_sys` / `chi_sys`) and injectable defects. The hub also serves **uncached** TL-UL / TL-UH masters on its links: their Get / Put / atomics to a block caches hold probe the holders first (Trunk down to Branch for a read, everybody to None for a write; ProbeAckData brings dirty data home) and execute on the memory, or are **forwarded on channel B** to a single Trunk owner (Get / Put / atomic / Intent on B, AccessAck(Data) / HintAck on C, TL 8.4), which executes them on its copy; a hub link may carry several agents (`agents_per_link`, `agent_shift`) |
| `access`, `xbar`, `net`, `topo` | `access`: the effect of a Get / Put / atomic / Intent on a byte store (shared by the hub and a caching client that serves a forwarded access). `xbar`: a crossbar agent (N master-side links, M slave-side links, address map, source remapping `(master << w) \| source` on A / C, sink remapping `(slave << b) \| sink` on D / E, B / D routed back by the source prefix, per-input FIFOs, bursts never interleaved) for TL-UL, TL-UH and TL-C links. `net`: the crossbar monitor, independent of the model, with the six rules N-1 .. N-6 (`docs/ref/tilelink/net-rules.md`). `topo`: `XbarSystem` (masters -> crossbar -> slaves, per-master shadow memories) and `HierSystem` (caching clients and uncached masters -> crossbar -> several hubs, one per coherence domain, golden scoreboard across all of them) |
| `bridge` | `TlToAxi` (TL-UL to AXI4-Lite, TL-UH to AXI4), `AxiToTl` (AXI4-Lite to TL-UL, AXI4 bursts to aligned TL-UH operations), `ScriptMaster` |
| `harness` | `Pair`: Master + Slave + checker back to back |

Cycle contract: a model's registered drive for the coming cycle is `model.out`; `model.clock(rst, &other.out)` consumes the other side's drive at the edge.
`reset` is active HIGH (TileLink); the reset rules need at least 100 reset cycles.

Tests (`cargo test`): `tl_rules` (negative per rule, catalogue gate with match counts), `tl_models` (TL-UL / TL-UH runs over widths, bursts, atomics, hints, backpressure,
denied / corrupt, atomic known answers), `tl_coherent` (coherent systems of 2-4 clients, contention runs, five fault runs caught by rule ID or scoreboard line), `tl_uncached` (uncached masters next to caching clients on one hub, probe and forward paths, faults caught by the golden or by rules U-1 / U-2, the golden tap), `tl_net` (crossbar and hierarchical topologies, six crossbar fault runs, hub / client faults behind a crossbar, negative scenario per rule N-1 .. N-6 and the catalogue gate of `net-rules.md`),
`tl_bridges` (the four bridges against the TileLink checker, the `amba` checker and the `amba` / TileLink models).

Carcilator: `crates/tilelink-carc` (`TlMaster`, `TlSlave`, `TlMonitor` (with the golden tap), `TlCacheC`, `TlHubC`, `TlXbar`, `TlXbarMon`), `rtl/tilelink_ref/tl_mem.sv` (TL-UL / TL-UH slave memory) and `tl_c_cache.sv`
(TL-C caching client), `tools/tilelink/` (`gen_shell.py`, `build.sh`, `run_all.sh`, `test.sh`). Topologies: `ul_mem`, `uh_mem`, `ul_model`, `uh_model`, `coh_model` / `coh_rtl` (optionally with
`--n-uncached` uncached masters and `--fwd-pct`), `xbar_ul` / `xbar_uh` (masters -> crossbar -> slaves), `coh_hier` (clients and uncached masters -> crossbar -> `--n-hubs` hubs).

## Gaps

* The checker's permission tracking is per (agent, block) with an agent being `source >> agent_shift` of the link (`TlCfg::agent_shift`; the crossbar sets it on its outer links); behind a network an Acquire
  that assumes more than the tracked permission is not reported (a ProbeAck or Release may have overtaken it).
* The forwarded updates of the hub go to a single Trunk owner; a block held by several Branch copies is invalidated (probed to None) before a write, there is no update-based multi-copy protocol. An owner that
  released the block while the request was on its way answers "not performed" (AccessAckData with every beat corrupt, AccessAck, HintAck) and the hub executes the access on the memory.
* The crossbar answers a UL / UH request whose address no window covers with a denied response of its own (rule N-7, `XbarStats::decode_errors`); an unmapped TL-C Acquire still goes to outer link 0 (counted in `XbarStats::unmapped`). The crossbar has no combinational path and one FIFO per input
  and channel; arbitration is round-robin per output.
* Hierarchical topologies are trees (one crossbar level); a hub does not itself act as a caching agent towards an outer level (no cache-above-cache).
* In the `coh_rtl` runs the RTL clients own one word each (words 4..7), the model clients words 0..3. The golden covers all eight words: a tap in the `TlMonitor` on each RTL link feeds the store events the RTL
  client reports (`st_valid` / `st_line` / `st_val`) to the golden, compares every word of each of its write-backs and of each GrantData it receives with the golden, and reports its permissions to the
  single-writer check; the RTL client still checks its own word against its own record. The tap sees an RTL store one cycle after it happened (nobody else can read the block meanwhile: the client holds Trunk).
* The bridges are Carcilator foreign modules `TlToAxiF` / `AxiToTlF` (`tools/bridges/`: `axil2tl`, `axi2tl`, `tl2axil`, `tl2axi`, `tl2axi5`); they have no legacy-bus timeout (TL 4.4);
  `AxiToTl` bridges FIXED / WRAP / narrow / unaligned AXI transfers one bus-word TileLink operation per beat (INCR full-width aligned bursts are merged into aligned operations). `TlToAxi` carries TL-UH atomics as AXI5 atomic transactions (`with_axi5_atomics`) or as a
  read-modify-write on an AXI4 subordinate (atomic only with respect to the bridge itself).
* The RTL `tl_mem` serves one request at a time; `tl_mem_q` (`--queue N`) puts an N-beat request FIFO in front of it so several requests are outstanding, answered in order (the out-of-order
  case is run against the Rust `Slave`).
* The uncached masters of the coherent topologies own words 4..7 of every block (at most two), so they run next to caching clients that use words 0..3 (no RTL clients in the same topology).
