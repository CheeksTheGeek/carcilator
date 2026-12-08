Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.

# The Versal NoC DDRMC user refresh port (PG313 v1.1)

What PG313 defines (section "User Refresh and ZQ Periodic Calibration", pages 75-78): the four ports of **Table 14** (`ref_req_*` "Obsolete input - unused", `ref_rank_en_<channel>_<controller>[3:0]` input,
`ref_ack_<channel>_<controller>[3:0]` output, `ref_usr_port_available/cal_done` output), the register sequence that switches from internal to user refresh (`DDRMC_MAIN.reg_config1`: `ref_en_0/1` to 0,
`ref_mode` 0 -> 1, `ref_en_0/1` to 1, completed inside the 9*tREFI postponement window), the six-step handshake that increments a per-rank "pending refresh counter", **Figure 23 / Table 15**
(`t_EN_HOLD` min 0, `t_ACK_DLY` max 16 `mc_clk` cycles; the figure draws `t_ACK_DLY` from `ref_rank_en` rise to `ack` rise and from `ref_rank_en` fall to `ack` fall, `t_EN_HOLD` from ack to the next `ref_rank_en` edge) and eight notes.

What it does not define, and so is "defined here" (`docs/ref/memshell/versal-uref-rules.md`, STATE.md): the NoC data path (the NMU/NSU ports are the AXI NoC IP's, not in this guide), the address of `reg_config1`, the exact delay from a counted
request to the REF ("as soon as the controller can halt system traffic and DRAM timing is safe"), `mc_clk`'s period, and whether `ref_usr_port_available/cal_done` is one port or two (taken as two: Note 7 says "are deasserted").

## Layers

```
tools/memshell/gen_shell.py versal_noc_uref  ->  ddrmc_uref  (8 ports = Table 14 for 2 channels x 1 controller; mc_clk generated inside)
  ddrmc_uref --> versal_uref_core (foreign: crates/ddr4-mig-carc/src/uref.rs)
                  |-- Ps       (crates/versal-uref bench.rs)  the reg_config1 script: ref_en off, ref_mode on, ref_en on; ref_en off for 100 cycles after the first ack
                  |-- Model    (model.rs) 2-flop synchroniser, handshake FSM, pending counters, REF scheduler (one REF per channel per tRFC)
                  `-- Monitor  (chk.rs)   rules UR-1..13 on timestamped pin snapshots + the register writes + the REF commands
```

The port monitor is the one place the rules live; the model is only the DDRMC. `crates/versal-uref/src/bench.rs` is a Rust PL master + PS script, the unit of the fault-isolation tests; `rtl/versal_uref/tb_uref.sv` is the
independent SV master and reference checker for the Carcilator run (it checks the rules visible on the ports; UR-5/6 need the register and UR-10/11/12 the REF commands, which only the Rust monitor sees).

## Data path against the DDR4 device model

`crates/versal-uref/tests/dram.rs`: the model's REF events for (channel 0, rank 0) drive `ddr4-mig`'s controller through `AppIn::ref_req` with the new `Controller::internal_refresh = false` (the MIG default `true` is unchanged:
PG313 "In user mode, the MC does not track tREFI"), through DFI and the DFI PHY into the DDR4 component models of `ddr4` (composed pin-level bench). Every counted request becomes exactly one REF at the DRAM
(one request in flight at most), the device model reports no violation over 12 tREFI, and when the user stops requesting the device model's postponement limit fires. The controller refreshes all its ranks per request and the bench's DRAM has one rank; ranks 1..3 and channel 1 are
counted by the monitor but have no DRAM behind them.

## Decisions where the guide is silent (written down, tested)

* ack latency in the model: 2 synchroniser cycles + 4 = 6 cycles up, 6 down (limit 16, so UR-7/8 have margin); the faults use 17.
* `ref_usr_port_available` = `ref_mode` and calibration done; `ref_usr_port_cal_done` = calibration done; `ref_en` gates only the REF execution (so it cannot race the master).
* A request seen while the port is unavailable is held and starts when it becomes available (Note 7 only says no refresh is executed).
* The pending counter is not bounded in the model; UR-4 keeps a conforming PL at <= 6 postponed.
* UR-5 requires `ref_en` low both before and after the `ref_mode` write; UR-11's limit is tREFI/4 and pauses while `ref_en` is low.
