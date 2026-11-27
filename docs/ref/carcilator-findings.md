# Carcilator findings from carc-models

Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.

Issues found in Carcilator (never edited from here; for the Carcilator session to triage). Binary used:
`/mnt/bulk/carc-target/models-bin-e97c/release/carcilator` (Carcilator main e97c5197; source export at
/mnt/bulk/carc-scratch-models/carc-e97c). Status as of 2026-11-27.

| # | Finding | Status | Repro / evidence |
|---|---|---|---|
| 1 | `$fwrite` from a statically scheduled `always` block to a file opened in `initial` wrote 0 bytes (two descriptor tables) | **fixed** by the Carcilator session (9103f0da) | 12-line repro in /mnt/bulk/carc-scratch-models/fw/t.sv |
| 2 | Self-profile training died on SIGSEGV for designs whose plusargs are read from Rust (`Init::plusarg`), not `$value$plusargs` | **fixed** (c527f29b): foreign modules count as reading inputs; use `--self-profile-args` | tools/pcie4/run_all.sh passes `--self-profile-args +PCIE4_HOST=<prog>` |
| 3 | A shared `CARCILATOR_TARGET_DIR` appeared to hand back another design's binary | **not reproduced** by the Carcilator session; per-testbench target dirs kept as a precaution | tools/pcie4/build.sh |
| 4 | LRM time-0 clock edge: clk_main starts 3 Clk periods earlier than under Verilator in pcieVhost's Gen2 testbench | **by design** (Carcilator follows the LRM; Verilator 5.032 is the outlier) | oracle/README.md "Known difference" |
| 5 | Foreign modules are 15-25% slower than DPI on light-traffic designs (BitVec event-path calls) | **queued** by the Carcilator session (typed static foreign path) | crates/pcievhost-carc vs carc/dpi.rs; numbers in oracle/README.md |
| 6 | A combinational foreign module's output that is not set during an evaluation reads **X**, contrary to `carcilator-rt` foreign.rs ("an output you don't set keeps its previous value") | **open** (doc or behaviour) | crates/ddr4-carc: the first version left DQ/DQS at X until every output was set on every eval |
| 7 | `inout` ports of a foreign-module shell must connect to a whole net or a constant `[hi:lo]` select; `+:` part-selects and unconnected inouts are refused | **open** (document if intended) | tools/ddr4/gen_shell.py output |
| 8 | Warnings are errors by default (builds pass `-Wno-fatal`) | note | tools/ddr4/build.sh |
| 9 | Per-evaluation cost of foreign modules: x16 DDR4-2400 (4 instances, ~78k evals/s): our crates 4.8% of samples, generated model 38.6%, carcilator_rt 35.5%, `SmallVec` drop 14.4% — a per-eval `Vec` allocation + clone in `foreign::eval` dominates the runtime share; packing 10 output ports into 2 cut 26.1 s -> 17.0 s on our side | **open** (same item as #5; an eval-heavy benchmark) | tools/ddr4/build.sh + run_all.sh (x16 2400); logs /mnt/bulk/carc-scratch-models/ddr4carc |
| 10 | **F4 (wrong simulation):** a pulse built from two NBAs in one process (`p <= 1; p <= #100 0;`) is mostly lost: `always @(posedge p)` fires once under Carcilator vs 9 times under iverilog and Verilator. Xilinx's MMCME4_ADV unisim uses this idiom, so its feedback-lost detector fires and LOCKED never rises | **open, high priority** | tools/litedram/repro/f4_nba_pulse.sv (`run3.sh f4_nba_pulse` builds it with all three simulators) |
| 11 | **F1:** a z-literal test on an input (`x !== 1'bz`, ~80 sites in the Xilinx unisims) gives `Unsupported: tristate in top-level IO` when the port is tied to a constant; trigger not fully isolated (smaller forms build) | open | tools/litedram/repro/f1_z_compare_tristate.sv |
| 12 | **F2:** `assign (weak1,strong0) glbl.PLL_LOCKG = ...` gives "hierarchical driver of non-interface tri signal" (Verilator 5.032 also rejects it) | open (low) | tools/litedram/repro/f2_hier_strength_driver.sv |
| 13 | **F3:** generated Rust size is per instance and dominated by `specify` blocks: one ODELAYE3 is ~360 KB of Rust; the full LiteDRAM core produced 46.6 MB of `main.rs` and rustc did not finish in ~46 min; stripping `specify` gives 19.5 MB and a 28-35 min build | open (build-time) | tools/litedram/repro/f3_size_*.sv + size_probe.sh |
| 14 | **F5:** same-time wake order of two `always @(trig_attr) #1;` blocks where the second reads what the first writes (Xilinx BUFGCE_DIV): iverilog runs them in source order, Carcilator and Verilator 5.032 do not, so the divided clock came out undivided. The LRM leaves this order unspecified, so it may be a design race rather than a Carcilator bug | open (decide) | tools/litedram/repro/f5_same_time_wake_order.sv, f5_bufgce_div.sv |
| 15 | Speed on the LiteDRAM core: ~7x slower than iverilog (44.9 s vs 6.3 s for 12 us on two cores) | open | tools/litedram/build_carc.sh |
