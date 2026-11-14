# v9-otrun: OpenTitan earlgrey at the LRM default, end to end, and its speed against Verilator

Lane `v9-otrun` (2026-11-13/14), base main 93121e90 (integ/v89: includes the per-field X guards that fixed the time-0 DIDNOTCONVERGE of the first attempt). CPUs 24-27.
Scratch `/mnt/ssd/carc-lanes/v9-otrun`; harness model `/mnt/bulk/carc-bench/v9-otrun/OpenTitan/default`.

## 1. Result: all five RTLMeter tests pass at the LRM default (stdout identical to Verilator)

Testbench copy `tools/bench/v9/OT_chip_earlgrey_verilator.sv` (RTLMeter sources untouched, `FILE_SUBST`), carrying four fixes, all "the Verilator top relies on two-state power-up":
aon divider reset pulse and `cnt` initialiser (v9-otdyn / v9-xarrf), the flash macro memories zeroed (v9-otboot's diagnosis, LRM 6.8), and the new one below.
`NATIVE_ONLY=1 RTLMETER_COMPAT=0`, native build 646 s wall, 5.0 GB, 188 865 static units, 10 of 228 280 dynamic, 0 forced dynamic.

## 2. New testbench trap found: unconnected `top_earlgrey` inputs read z (LRM 23.3.3.3)

After the flash fix the model booted, printed `765125: ... InBootRom` (as Verilator) and then hung silently after t=930000 (the harness timed out at 10x Verilator with an empty log: stdout is block buffered and lost on kill; use `script -qc` to see it).
Bisect with a lean periodic probe testbench (`tools/bench/v9/OT_chip_sim_tb_lean.sv`: `+probe3` prints the flash init chain and Ibex pc every 2000 ticks, `+tr_from=/+tr_to=` prints the retired-instruction trace via RVFI; the v9-otboot `MON` probe testbench makes the model 200x slower, 200 ticks/s vs 22 000):

* flash init now completes (lcmgr StReadSeeds -> StWait, `initialized` at t<900000): the v9-otboot hypothesis was right but was not the last trap;
* at t=930000 Ibex executes `unimp` (c0001073, the ROM's `shutdown`) with no further fetches: pc_if=0x8814, pc_id=0x966c for ever;
* the retired trace right before: `lw a0, 0x60(a0)` with a0=0x411f0000, `rvfi_mem_rdata = zzzzzzzz`, rd not written (load fault). 0x411f0060 is rv_core_ibex `FPGA_INFO` (hw2reg `fpga_info_i`);
* `chip_earlgrey_verilator` instantiates `top_earlgrey` without connecting `fpga_info_i`, `obs_ctrl_i`, `sram_ctrl_main_cfg_i`, `sram_ctrl_ret_aon_cfg_i`. LRM 23.3.3.3: "If left unconnected, it shall have the value z" (an `input logic` port is a net, 23.2.2.3). Verilator reads 0. The ROM reads FPGA_INFO to see whether it runs on an FPGA; z makes the response a bus error.
Fix in the testbench copy: tie the four inputs to `'0` (with the LRM quote). Not an engine bug: the interpreter agrees with the native model at the compared points (t=20005 PROBE2 line identical).
Also checked and ruled out: bank 0's data memory (not zeroed in the DUT copy because chip_sim_tb's `$readmemh` is an unordered time-0 initial; the probe testbench that zeroes it first behaves identically).

## 3. Per-test table (native vs Verilator `Vsim`, same CPUs, min of 5 interleaved runs, 4 tests in parallel on CPUs 24-27, host load ~10-15: noisy)

| test | pass | stdout vs Verilator | native user+sys s | Verilator s | ratio | native Ginsn:u | Verilator Ginsn:u | ratio | native Gcyc:u | Verilator Gcyc:u |
|---|---|---|---|---|---|---|---|---|---|---|
| hello | pass | identical | 34.4 | 11.2 | 3.08 | 445.5 | 78.2 | 5.69 | 126.2 | 41.0 |
| aes   | pass | identical | 61.3 | 74.8 | 0.82 | 587.9 | 514.8 | 1.14 | 225.1 | 274.7 |
| sha   | pass | identical | 62.5 | 76.4 | 0.82 | 593.0 | 526.5 | 1.13 | 229.0 | 280.4 |
| rsa   | pass | identical | 69.7 | 78.4 | 0.89 | 622.2 | 542.0 | 1.15 | 255.8 | 287.6 |
| cmark | pass | identical | 67.6 | 96.4 | 0.70 | 615.1 | 668.3 | 0.92 | 248.0 | 353.9 |

(`post-hook ok; stdout identical from Verilator` from the harness for all five.) Cycles are fewer than Verilator's on the four long tests (IPC 2.6 native vs 1.9), instructions about equal.
The boot phase (t < ~930 000, ROM check and flash init, mostly X-clearing four-state dynamic work) costs a fixed ~34 s / 445 Ginsn (hello) against Verilator's 11 s / 78 Gins; the program phase after it is cheaper than Verilator's (aes: 143 Ginsn native vs 437 Ginsn).

## 4. Profile of the longest test (cmark, instructions:u samples, `cls2.py`)

dw dirty walk 22.6 %, runtime helpers (BitVec/mem) 21.0 %, other (unclassified `n_cNN::mXXfYYY` units) 17.3 %, libc/sys 11.9 % (malloc/free 4.6 %), std/alloc (smallvec, 8.3 %), crun/ccm clocked 5.0 %, dc dispatch 3.8 %, static_eval 3.5 %, `_f` fast clusters 2.5 %, dirty_scan/run_dirty 1.8 %, event kernel 1.7 %, dc_x 0.3 %, `_s` 0.3 %, X tests 0.07 %; kernel (syscalls) 0.7 %. The BitVec/smallvec/malloc share (about 30 %) is the four-state dynamic path (kmac/keccak, otbn); `BitVec::sel`, `from_planes`, `set_slice` lead.
