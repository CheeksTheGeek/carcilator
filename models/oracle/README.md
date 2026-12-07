# The oracle: the C pcieVhost under Verilator

`run_oracle.sh [scenario ...]` builds and runs each `verilog/test/usercode*` scenario of the fork (oracle worktree
`/root/lab/pcievhost-oracle`, detached at `da59299` + the `PVH_TRACE` patch in `verilog/pcieVHost/pcieVHost.v`) with Verilator
5.032 and writes `runs/<scenario>/{log.txt, trace_0.txt.zst, trace_1.txt.zst}` and a line of `runs/summary.txt`.

Trace records (per node file, `pvh_trace_<node>.txt`):

| record | meaning |
|---|---|
| `O <t> <ElecIdleOut> <LinkOut0..15>` | settled outputs at each falling edge of `clk_main` (the G3 comparison) |
| `X <t> <node> <we> <lane> <out> <in>` | a lane exchange (`VWrite(LINKADDR0+lane)`): symbol written, symbol read |
| `L <t> <node> <we> <data> <DataIn>` | a `LINK_STATE` access: electrical-idle write, `{RxDetect, ElecIdleIn}` read |

## Results (2026-11-26)

(The count 45 is the fork's own scenarios; the four Gen7 extras below make 49.)

44 of 45 scenarios end with `$finish` and every scenario that prints a scoreboard prints `PASS`. `usercodeSiEq` (the SI
equalisation convergence run) exceeds the 900 s cap the fork's own matrix uses; it needs a longer run for a golden trace.

## Extra scenarios: PCIe Gen7 (beyond the fork's 45; 49 scenarios in total)

None of the fork's 45 scenarios trains at Gen7 (`TS_DATA_RATE_GEN7` 0x3F / `CONFIG_DATA_RATE_GEN7` 45: precoding + flit
mode), so four were written for this port. Sources are committed under `oracle/extra-scenarios/<name>/`
(`VUserMain0.cpp` + `VUserMain1.c`, written exactly like their Gen6 / Flit parents); the Rust ports are
`crates/pcievhost-scenarios/src/uc_gen7*.rs`.

| scenario | parent | what it adds |
|---|---|---|
| `usercodeGen7` | `usercodeGen6` | same closed-loop traffic, Gen7 rate |
| `usercodeGen7Pam4` | `usercodeGen6Pam4` | SI mode on, `CONFIG_DATA_RATE_GEN7` switches the SI sublayer to PAM4 (`pcie.c`; `si_gen7.c`'s `SiGen7Eval` is only called from `test_si_gen7.c`, not from the model) |
| `usercodeGen7Degrade` | `usercodeGen6Degrade` | `CONFIG_GEN6_LANE_FAIL` 0xFF00, trains to x8 at Gen7 |
| `usercodeGen7Flit` | `usercodeFlit` | Flit scenario's traffic and explicit `enableFlitMode()`, at Gen7 instead of Gen3 |

Regenerate the golden runs (never touches `/root/lab/pcievhost-oracle`; it copies the oracle and VProc to
`$SCR`, default `/mnt/bulk/carc-scratch-models/gen7`, installs the scenarios there, applies
`oracle/extra-scenarios/patches/*.patch` if any, and runs them like `run_oracle.sh` does, into `oracle/runs/<name>/`):

    oracle/run_extra.sh [usercodeGen7 ...]

Result (C pcieVhost, Verilator 5.032, no C patch needed): all four train to L0 at 0x3F ("Recovery: negotiated data rate
0x3f" on both nodes), end with `$finish` and `SCOREBOARD: PASS`. G3 (`oracle/g3.sh <name>`): all four PASS, 2279/2279
edges equal on both nodes, same end edge (2280). Carcilator result follows.

Findings on the C fork at Gen7: it needs no patch (so `oracle/extra-scenarios/patches/` is empty). Gen7 differs from Gen6
only in the rate ID the TS exchange negotiates (0x3f vs 0x2f); the PAM4/flit/precoding paths are shared via
`IS_GEN6_PLUS`. Cosmetic: the "Gen6 link config APPLIED" print is not renamed for Gen7 (it prints `rate 0x3f`).
`si_gen7.c` (`SiGen7Eval`, loss rescale only) is a standalone preview used by `test/kat/test_si_gen7.c`, never by the
live model.

Carcilator (e97c, `carc/build_foreign.sh`, one build, `+PVH_SCENARIO=<name>` `PVH_TRACE_DIR=.`, `oracle/compare.py`): all
four G3 PASS, 2279/2279 edges equal on both nodes, same end edge, `SCOREBOARD: PASS`. The Gen2 clkmux caveat below does
not apply (no clock switch). So 48 of the 49 scenarios pass edge for edge under Carcilator.

## Timing contract (measured on `usercode`, Gen1)

* **Lanes.** An exchange at posedge T reads exactly the partner's settled output of posedge T-1 (1990/1990 exchanges on
  node 0, 1991/1991 on node 1): the testbench registers each direction on the falling edge (`ifdef VERILATOR` path of
  `test.v`). LRM-defined, so any simulator running the same testbench reproduces it.
* **Electrical idle is NOT symmetric.** Under Verilator `ElecIdleIn` is a one-bit port wired straight to the partner's
  `ElecIdleOut` (no register). At the first edge (t=12000) node 0 writes `LINK_STATE`=0 and reads `ElecIdleIn`=1 (partner
  still idle), node 1 writes in the same time step and reads 0: node 0's exchange runs first and node 1 sees node 0's
  same-edge write. A simulator that orders the two wrappers differently shifts node 1's view by one edge; the Rust glue can
  impose "node 0 first" if the G3 traces show it matters.
* **First exchange** of each node at t=12000 (the first `clk_main` posedge after `notReset` is sampled by the model).

## Known difference: usercodeGen2 under Carcilator (testbench clock semantics, not the model)

All 45 scenarios pass G3 in the b2b harness, which clocks the nodes in the oracle's order. Under Carcilator, 44 of 45 pass
edge for edge. usercodeGen2 passes its scoreboard but its lane trace is offset. It is the only scenario that switches
`clkmux` mid-run (Gen2ClkSel: div-2 clock -> full-rate clock). Its clk_main starts three Clk periods early under the
LRM: the time-0 X->1 of `Clk` and `clk_div2` is a posedge (LRM 9.4.2), and `clkmux`'s select flops have no reset value.
Verilator 5.032 (the oracle) is two-state and produces no time-0 edge; Carcilator, its LRM interpreter and Icarus 12
agree with each other (checked by the Carcilator session, 2026-11-26). Initialising the selects does not help, because
the time-0 edge alone starts the pipeline early. In the other scenarios the extra edges fall before reset and the
compare's alignment absorbs them.

## G4 speed (2026-11-26, single pinned core, best of 3, no tracing, logs to file)

`oracle/g4.sh` measures every scenario three ways: the C pcieVhost + VProc under Verilator 5.032, with the C at `-O0` (as
the fork's makefiles ship it) and at `-O2`; and the Rust pcieVhost under Carcilator (native, default PGO). Full table:
`oracle/g4-results.txt`.

* 44 finishing scenarios: Rust + Carcilator is **5.6x - 23.5x faster** than C + Verilator. `-O2` barely changes the C
  side, so its time goes to Verilator, VProc's thread handoffs and display output, not the protocol engine.
* usercodeSiEq never finishes, so it is timed to a fixed edge: 120,000 edges in **68.9 s for C -O2**, **61.8 s for Rust**
  (b2b harness). Its time is 98% in the SI channel FIR (256 taps x 512 samples per symbol). The port had computed that FIR
  as one latency-bound add chain per output, 14x slower than gcc's -O2 code. It now computes 16 outputs side by side, each
  summing in the C's exact order, so it stays bit-exact (diff_si_* against the C and G3 on every SI scenario).
* Measurement traps found on the way: the C's `$fwrite` trace and stdout are block-buffered, so counts from a time-capped
  (killed) C run are meaningless (the G4 oracle copy flushes per edge); and uprobe counting makes both sides trap-bound, so
  compare event counts per tick, never per second.
