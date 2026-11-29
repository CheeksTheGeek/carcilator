<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. -->
# avalon

Simulator-independent Avalon models written from the Intel / Altera Avalon Interface Specifications 22.3 (`docs/ref/avalon/`; rule catalogue
`docs/ref/avalon/rules.md`). Pure Rust; depends on `crates/amba` for `Memory`, `Rng` and the AXI4 signal bundles of the bridges.

| Module | Content |
|--------|---------|
| `mm` | Avalon-MM: `AvmCfg` (properties and signal presence), `AvM` / `AvS` bundles, `Checker` (29 named rules), `Host` (reads, writes, bursts, locked read-modify-write, `waitrequest` / allowance, pending limits, fixed-latency reads, response scoreboard), `Agent` (memory with random / forced `waitrequest`, latency spread, `readdatavalid` gaps, error windows), `harness::Pair` |
| `st` | Avalon-ST: `StCfg`, `Tracker` (what a transfer is under `readyLatency` / `readyAllowance`), `Checker` (12 rules), packet generator, `Source`, `Sink` with end-to-end data / `empty` / `channel` / `error` scoreboard |
| `irq` | interrupt `Checker` (2 rules), `Sender`, `Receiver` |
| `bridge` | `AvmToAxi` (Avalon-MM agent that is an AXI4 manager), `AxiToAvm` (AXI4 subordinate that is the Avalon-MM `Host`; strobes with gaps become runs of adjacent `byteenable`) |

Rule counts: Avalon-MM 29, Avalon-ST 12, interrupts 2 (43 in `rules.md`, 16 not-checkable rows). Cycle contract as the other crates: a model's
registered drive for the coming cycle is `model.sig`; `model.clock(reset_n, &other.sig)` consumes the other side's value at the edge. Reset is
`reset_n` (active LOW).

Tests (`cargo test`): `av_rules` (one negative scenario per rule, catalogue gate with match counts), `av_models` (model-to-model runs: widths, bursts with
constant / non-constant behaviour and boundaries, fixed latency, allowance, response latency, pending limits, errors, lock, ST over latency / allowance /
packets / channels / errors, interrupts, both bridges against the `amba` checker and models).

Carcilator: `crates/avalon-carc` (`AvmHost`, `AvmAgent`, `AvmMonitor`, `AvstSource`, `AvstSink`, `AvstMonitor`), `rtl/avalon_ref/avm_mem.sv` (Avalon-MM agent
memory) and `avst_fifo.sv` (Avalon-ST FIFO), `tools/avalon/` (`gen_shell.py`, `build.sh`, `run_all.sh`, `test.sh`).

## Gaps

* Fixed wait states without `waitrequest`, line-wrapped bursts, byte addressing / symbol burst units, Avalon-ST credit interfaces, `beatsPerCycle` > 1, clock and
  reset interfaces, conduits (no protocol): rules.md NC rows.
* `rtl/avalon_ref/avm_mem.sv` (with `LINEWRAP` for line-wrapped bursts) serializes commands (one command in its response phase at a time); the PIPELINED RTL agent is `avm_pipe.sv` (`mm_pipe` topology: several reads
  outstanding, `waitrequestAllowance`, fixed read latency). The interrupt models have no Carcilator foreign module (model-level tests only); the bridges are `AxiToAvmF` / `AvmToAxiF`
  (`tools/bridges/`: `axi2av`, `av2axi`).
* `AxiToAvm` bridges every AXI burst type (FIXED, WRAP -- one line-wrapped Avalon burst on a `linewrapBursts` interface --, narrow and unaligned beats) but not atomics; `avm_mem.sv` has `LINEWRAP` (`axi2av_lw*` runs).
