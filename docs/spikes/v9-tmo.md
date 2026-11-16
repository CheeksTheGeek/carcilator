# v9-tmo: tests that time out at the LRM default on small designs

Base main 94fc9c46 (v114). RTLMeter harness builds at the LRM default (`RTLMETER_COMPAT=0`, native-only), runs pinned to CPUs 12-15,28-31 inside carc-lanes.slice. No engine change in this lane: both findings are four-state power-up dependencies of the test (LRM 6.8), not a performance pathology. Only a testbench copy was added.

## 1. Servant `phil` (serv and qerv): not slow, it never boots

The 10x of the sweep (479 s vs 48 s) is the harness cap: `run_timeout = 10 x Verilator elapsed` (478.8 s). The simulator itself runs at the normal rate (serv `phil` 1.65 M cycles/s, the same as `dhry`: 10 M cycles 6.1 s, 60 M 36.5 s, 130 M 79 s with `+max_cycles`), but the program makes no progress: in 130 M cycles ours prints only `Iterations: 20`, no Zephyr banner, while Verilator's UART text starts within the first 0.5 M cycles and the run is complete at 122 144 087 cycles.

Mechanism, bisected by zeroing state in `servant_sim.v` (hierarchical initial writes, each variant a separate build, 20 M-cycle run, banner printed or not):

| zeroed at time 0 | boots |
|---|---|
| nothing (LRM default) | no |
| all RAM | no |
| all RAM + rf_ram memory/rdata/regzero | no |
| `csr.mstatus_mie, mstatus_mpie, mcause*, timer_irq_r` | no |
| RAM + all of the CSR regs | yes |
| RAM + `mstatus_mie` + `mstatus_mpie` only | yes |
| RAM word 7871 only + `mstatus_mpie` | yes |
| RAM word 7871 only + `mstatus_mie` | no |
| RAM word 7871 only, no CSR | no |
| `--x-initial 0` (whole design) | yes |

Two power-up reads are needed, and both are RTL/firmware assumptions of a two-state model:

1. `rtl/serv_csr.v`: `mstatus_mpie` has no reset and "is not readable or writable from sw" (comment in the file). The firmware's first `mret` executes `mstatus_mie <= mstatus_mpie` (line 118), so `mstatus_mie` becomes X, `timer_irq = i_mtip & mstatus_mie & mie_mtie` (line 90) is X once the kernel enables the timer, `o_new_irq` (line 102) is X and the core's trap decision is X from there on. Verilator starts `mpie` at 0.
2. `servant_ram`: the image is 7871 words (`program.hex`, `@00000000` then 7871 lines) in an 8192-word RAM; the firmware reads word 7871 (the first word after the image) before writing it. Verilator reads 0.

`+iterations` is set at `mem[8191]` by `servant_sim.v` after `$readmemh`; unaffected.

Fix: no rule can remove the X (LRM 6.8: a four-state variable starts at X; 6.4 / 9.2 give no reset). Testbench copy `tools/bench/v9/Servant_servant_sim.v` (use `FILE_SUBST=servant_sim.v=<path>`; LRM-quoted comment inside) zeroes the RAM before `$readmemh` and `mstatus_mpie`, the values the two-state reference has. Same convention as `EL2_tb_top.sv`, `EH1_tb_top.sv`, `EH2_tb_top.sv`.

Results with the copy (harness builds `serv1`, `qerv1`, full run, `perf stat` user-mode, CPUs 12-15,28-31, lane alone on them; Verilator is the reference binary of the sweep, run right after):

| test | pass | stdout vs Verilator (timestamps stripped) | instructions ours / Verilator | cycles ours / Verilator |
|---|---|---|---|---|
| serv phil | pass (`Test complete`, 117 lines) | identical | 667.16 G / 588.00 G = 1.13x | 194.22 G / 168.93 G = 1.15x |
| qerv phil | pass (116 lines) | identical | 581.81 G / 419.62 G = 1.39x | 174.28 G / 122.91 G = 1.42x |

These are in line with the other Servant tests (serv dhry 1.59x instr / 1.71x cycles, qerv dhry 1.86x / 2.06x in the sweep). EL2 dhry and serv dhry are not affected: no engine, generator or runtime file changed.

## 2. VeeR-EH1 `cmark_iccm`: an X hang at the end of the program, not slowness

Decision from bounded runs: ours runs at the normal rate (7.3 s per M cycles: 2 M 14.5 s, 4 M 29 s, 8 M 58 s, 12 M 81 s; Verilator's run is 11 267 521 cycles) and the program completes correctly (CoreMark output byte-identical, "Correct operation validated") at about 11.25 M cycles, but the testbench's `$finish` (mailbox write of 0xff, `tb_top` line 329) never happens; the harness then waits for the 956 s cap. With `--x-initial 0` the same test ends at cycle 11 267 515 (`mcycle`, `TEST_PASSED`), 6 cycles from Verilator's.

Where the X enters (probes in a testbench copy, `rvtop.veer.*` through `trace_rv_i_*`): the last commits are the returns from `main` (`ee000aea: ret`) into the reset stub at `0x1c`/`0x20` (outside the ICCM, so fetched through the icache/AXI path). At cycle 11 267 509 `ifu_mem_ctl.ic_tag_valid = 000x`, with `ic_tag_valid_unq = 0001` and the qualifier `{fetch_uncacheable_ff, ifc_fetch_req_f2} = 0x`: `ifc_fetch_req_f2` is X (not the tag-valid array, whose 64 entries are all known), so `ic_hit_f2` is X, `miss_state` becomes X at 11 267 510 and every later PC is X. The first X is therefore in `ifu_ifc_ctl.sv`'s fetch-request logic on the first redirect to a never-fetched address after the last flush; I did not pin it to one flop (it needs `fetch_ns` / `reset_ff` / `exu_flush_final` waveforms).

Two testbench-only attempts did not remove it and were reverted: (a) forcing `dec_tlu_fence_i_wb` for two cycles in reset (clears all tag valid bits through `reset_all_tags`): the `release` of a net driven through an instance output port does not restore the driver value in carcilator (see 3), so the invalidate stayed asserted; (b) giving `rst_l`/`porst_l` a real falling edge at t = 1 (the flops reset on `negedge rst_l`, which `assign rst_l = cycleCnt > 5` never produces): resets the tag-valid bits (verified known) but `cmark_iccm` still goes X at the same cycle, so the X is not a tag-valid power-up. EH1 `asic` `cmark_iccm` is the same test and the same RTL (not run).

## 3. Side finding: `release` of a variable driven through an instance port keeps the forced value

Reducer (`t.sv` in the lane scratch, 17 lines): `module sub(input clk, output logic q); always_ff @(posedge clk) q <= 0; endmodule`, top `logic w; sub s(clk, w);`, `force w = 1; ... release w;`. iverilog prints `w=0` immediately after the release and later; carcilator (native) prints `w=1` after the release and at every later time. With `assign w = r;` and `wire w3 = q;` the result matches iverilog (`0`), so the bug is the single-storage alias of a port-connected variable (`body.rs` `emit_force`, comment "the bits stop being forced and keep their value (LRM 10.6.2)"). LRM 10.6.2 restores a net or a continuously driven variable to its driver's value at the release. Not fixed here (outside the lane, no test in `crates/carc-codegen-native/tests/force*.rs` covers the port case).

## 4. Not done

OpenTitan `hello` timeout: not examined (needs a full OpenTitan build; the budget went to 1 and 2). Next step as above: one bounded run with `+max_cycles` and a check of whether the UART text appears (hang) or the rate is below the cap (slow).
