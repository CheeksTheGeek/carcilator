# LiteDRAM DDR4 controller + PHY as the independent third-party driver for E2E-DDR4

Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.

Purpose: docs/design/ddr4.md gate E2E-DDR4 asks for an independent third-party controller + PHY (LiteDRAM's DDR4)
to drive our from-scratch DDR4 device model, to catch misreadings shared by us and our own controller. This note
records what was generated, how it builds, what blocks, and what remains. Nothing generated and no Xilinx source is
committed; everything lives in `/mnt/bulk/carc-scratch-models/litedram` and is rebuilt by the scripts in
`tools/litedram/`.

## Versions (pinned)

| item | pin |
|---|---|
| litedram | `17c5b519091b4b13e53b3df00c9be17f70139ecd` (package 2026.8) |
| litex | `cb7527b6a2e731e6e126d34756ba2c1d9fb86f0a` (2026.8) |
| migen | `e19524c963a8342952840983047557707fbe0b6a` (0.9.2) |
| Python | 3.12 venv via `uv`, `tools/litedram/setup.sh` |
| Xilinx unisims | Vivado 2025.2 `data/verilog/src/unisims` + `glbl.v`, read from `/mnt/ct101` and staged into scratch |
| Carcilator | `/mnt/bulk/carc-target/models-bin-e97c/release/carcilator` (frontend reports Verilator 5.053 diagnostics) |
| Verilator / iverilog | 5.032 / system iverilog, for comparison only |

## Generated configuration

`tools/litedram/x16_usp_wb.yml`, built with `tools/litedram/gen.sh tools/litedram/x16_usp_wb.yml <outdir>`:

* one MT40A512M16 (x16, 8 Gb, 2 bank groups x 4 banks, 64K rows, 1K columns), `sdram_module_nb: 2` (DQ[15:0],
  two DQS pairs), 1 rank, DDR4-1600 (sys 200 MHz, DDR CK = 4 x sys = 800 MHz), CL 11 / CWL 9 (from the PHY defaults for
  tCK = 1.25 ns), 1:4 rate (4 DFI phases), `USPDDRPHY` (UltraScale+), `cmd_latency: 0`, RTT_NOM 40, RTT_WR 120, Ron 34;
* `cpu: None`: no soft CPU, the CSR space is exposed as a Wishbone slave (`wb_ctrl_*`); user ports `native_0` (128-bit,
  26-bit word address) and `axi_0` (128-bit data, 4-bit ID, 30-bit byte address);
* output: `litedram_core.v` (16 129 lines, one module `litedram_core`), `csr.csv`/`csr.json`, and
  `software/include/generated/{csr,sdram_phy,soc,mem}.h` (the C init sequence, see below).
  `PHY_MODULES 2`, `PHY_DELAYS 512`, `PHY_BITSLIPS 8`, `DQ_DQS_RATIO 8`, RDPHASE 1, WRPHASE 3.

`gen.sh` applies one documented post-generation patch: the CRG's power-on-reset counter is `input_clk_freq * 100 ms`
(10 000 000 cycles) and gates `BUFGCE`/`BUFGCE_DIV` (so sys_clk); it is rewritten to `POR_CYCLES` (default 64) because
nothing can simulate 100 ms of an 800 MHz MMCM.

USDDRPHY (UltraScale, same RTL with `SIM_DEVICE = ULTRASCALE`) differs only in IDELAYCTRL/MMCM flavour and a
`>= 200 MHz` instead of `>= 300 MHz` IODELAY reference; USPDDRPHY is the default here. The PHY supports DDR4-1333/1600/1866.

## Xilinx primitives in the generated core

`BUFG`, `BUFGCE`, `BUFGCE_DIV`, `FDCE`, `FDPE`, `IDELAYCTRL`, `IDELAYE3` (16, DQ), `ODELAYE3` (46 = 1 CK + 25 cmd/addr + 16 DQ + 2 DQS + 2 DM), `IOBUF` (16, DQ), `IOBUFDSE3` (2, DQS), `ISERDESE3` (16, DQ), `MMCME4_ADV`, `OBUFDS` (CK),
`OSERDESE3` (46). `tools/litedram/setup.sh` copies exactly these plus `glbl.v` into scratch.

**The unisims are NOT all plain Verilog.** `OSERDESE3` and `ISERDESE3` are thin wrappers around IEEE-1735 encrypted SecureIP blocks
(`SIP_OSERDESE3_D1/_K2`, `SIP_ISERDESE3_D1/`, `SIP_ISERDESE3`; `data/secureip`). No open simulator can read them; we did not decrypt them.
`tools/litedram/models/sip_serdes.v` provides those four module names with identical ports so the real wrappers are used unchanged.

### SERDES stand-in validation (`tools/litedram/serdes_check/run_check.sh`)

The same bench (`tb_serdes.sv`: OSERDESE3 and ISERDESE3, DATA_WIDTH 8 and 4, CK 800 MHz, CLKDIV = CK/4 edge-aligned) runs under
xsim from the Vivado 2025.2 mount (the vendor models as a black-box oracle; stimulus in, waveforms out) and under iverilog with the
stand-ins; `serdes_cmp.py` extracts bit order, latency and reset recovery and compares. Result: `SERDES-MATCH` for DATA_WIDTH 8 and 4;
raw OQ/Q/T_OUT change times differ only in same-time event order. Whole-core check: the MPR scan of the generated core gives the same
result under xsim with the vendor SecureIP and under iverilog with the stand-ins.

| property | UG571 v1.9 | vendor model (xsim) | stand-in (after fix) |
|---|---|---|---|
| OSERDES bit order | D0 is the first bit transmitted (Ch.2 OSERDESE3 TIP; Table 2-8: D7..D0 for DDR 8:1) | D[0] first | D[0] first |
| ISERDES bit order | first serial bit received is Q0 (Ch.2 ISERDESE3 TIP, Table 2-5) | Q[0] oldest | same |
| OSERDES latency | Figure 2-14: first OQ bit appears 6 DDR slots (3 CK) after the CLKDIV edge that samples D (DW 8) | 6 slots, OQ moves 100 ps after the CLK edge | was 0, now 6 slots + 100 ps (was WRONG) |
| ISERDES word | Q registered, no figure for FIFO_ENABLE=FALSE | word at CLKDIV edge E holds the 8 samples up to and including a sample coincident with E, Q 100 ps after E (also with CLKDIV 1 ps early/late) | same (was: coincident sample in the next word; no 100 ps) |
| T to T_OUT | Table 2-9: combinational 3-state path | combinational | was registered by CLKDIV (WRONG), now combinational |
| RST | "deassert synchronously for best results" (Tables 2-6, 2-9) | OQ/Q cleared at once; the first 3 CLKDIV words after RST falls are lost | now identical (was: no recovery time) |

`SERDES_RD_EXTRA` no longer exists (the old tuning knob; the stand-ins are now vendor-exact).

### F8 (resolved): `always @(*)` is not evaluated at time 0

LiteX registers every combinational output with a reset initialiser (`reg [7:0] dqspattern_o = 8'd0`) and drives it from an `always @(*)`
block, which (IEEE 1800 9.2.2.2) does NOT run at time 0: the output keeps 8'd0 where the logic says 8'h55 until the first input event.
Visible effect: after a CSR-only bring-up that never exercised the write-leveling path, every write burst had NO DQS toggles (DQS low
preamble, then Z; `LITEDRAM: FAIL`), while the full leveling flow happened to trigger the block. `fix_comb_glitch.py` therefore also turns
every `always @(*)` into `always_comb` (evaluated at time 0). Verified: FAST_CAL (below) FAILs 0/4096 bytes before and passes 4096/4096 after.

### F7: LiteDRAM needs a non-zero FPGA-IO + board round trip (zero-delay bench: read data arrives too early)

With vendor-exact SERDES and a DRAM that answers at exactly CL after the command, the MPR read data lands 1 DDR slot before the earliest
window the PHY's read bitslip can reach (`litedram.common.BitSlip`: window `r[v+1:v+9]` of {previous, current} ISERDES words; read_latency =
cl_sys_latency + 5 = 8 sys cycles), so no (bitslip, delay) point is clean (and an unaligned burst edge reads X). A real board adds
the output buffer, trace and input buffer delays (>1.25 ns round trip). The bench therefore delays the DRAM's read data/DQS by
`BOARD_RT_PS` = 2000 ps (`tDQSCK_PS` of the shell; `DLY` of `ddr4_mini`). With it, vendor xsim and stand-ins both find MPR windows of ~150
taps at bitslips 2-5 (this is the PHY's design assumption, not a model bug).

### Driver bug worth knowing (mine, fixed): `cdelay`

A DFII read returns data `read_latency` = 8 sys cycles after the command; BIOS `cdelay(15)` is ~50 CPU cycles but a naive
`n/10`-cycle wait returned the PREVIOUS read's data (symptom: only the first neg-edge byte of the first read after each pattern
change was stale). `cal_driver.svh` waits at least `CD_MIN` = 14 cycles.

## Pin list of the generated core against JESD79-4C

| generated port | width | JESD79-4C pin | note |
|---|---|---|---|
| `ddram_clk_p` / `ddram_clk_n` | 1/1 | CK_t / CK_c | OBUFDS, ODELAYE3 (write-leveling tap) |
| `ddram_cke` | 1 | CKE | |
| `ddram_cs_n` | 1 | CS_n | no CS1_n, no C[2:0] (no 3DS/RDIMM here) |
| `ddram_act_n` | 1 | ACT_n | |
| `ddram_ras_n`, `ddram_cas_n`, `ddram_we_n` | 1 each | RAS_n/A16, CAS_n/A15, WE_n/A14 | shared with the row address when ACT_n is high; the PHY drives them as ordinary pins |
| `ddram_a[13:0]` | 14 | A[13:0] | row bits A14-A16 ride on we_n/cas_n/ras_n; 8 Gb x16 needs A0-A15 |
| `ddram_ba[1:0]` | 2 | BA[1:0] | |
| `ddram_bg[0]` | 1 | BG0 | x16 has one bank-group bit; BG1 absent |
| `ddram_odt` | 1 | ODT | |
| `ddram_reset_n` | 1 | RESET_n | driven low until the init sequence releases it |
| `ddram_dq[15:0]` | 16 inout | DQ[15:0] | IOBUF |
| `ddram_dqs_p[1:0]` / `ddram_dqs_n[1:0]` | 2/2 inout | DQS_t / DQS_c (LDQS, UDQS) | IOBUFDSE3 |
| `ddram_dm[1:0]` | 2 out | DM_n / DBI_n (LDM_n, UDM_n) | active low: the PHY drives `~wrdata_mask` (a masked byte drives 0); output only, so read DBI is unused |

Absent from the core: ALERT_n, PAR, TEN, ZQ (analogue), VREFCA, VPP. CA parity and write CRC are not generated, so
a model with CRC/parity enabled in MR5 is never exercised by this driver. Control/status: `clk`, `rst` (input clock
100 MHz and reset), `pll_locked`, `init_done`, `init_error` (CSR-driven), `user_clk`, `user_rst`, the Wishbone
`wb_ctrl_{adr[29:0],dat_w[31:0],dat_r[31:0],sel[3:0],cyc,stb,we,ack,err,cti,bte}` and the user ports.

## Init / calibration story (what is needed, exactly)

LiteDRAM's DDR4 bring-up is software: the BIOS (`litex/soc/software/liblitedram/sdram.c`, with the generated
`sdram_phy.h`) writes CSRs. With `cpu: None` nothing runs it, so a testbench (or a CPU) must perform the same CSR writes:

1. Reset the PHY (`ddrphy_rst` CSR 0x800), take DFII to software control (`sdram_dfii_control` = 0).
2. `init_sequence()` as generated for this config: release RESET_n (`DFII_CONTROL_ODT|RESET_N`), wait, CKE high, then
   MRS commands through `sdram_dfii_piX_{address,baddress,command,command_issue}` in the order MR3 (0), MR6 (0),
   MR5 (A10, 0x400), MR4 (0), MR2 (0x200, CWL 9), MR1 (0x301: DLL enable, Ron 34 ohm, RTT_NOM 40 ohm; write leveling bit 7 clear),
   MR0 (0x310: CL 11, BL8, DLL reset 0x100), ZQCL (A10). The waits are CPU-cycle `cdelay`s (50 000 and 10 000 for
   reset and CKE, 200 after MR0 and ZQ); a model with strict JEDEC timers (tPW_RESET, tXPR, tMOD, tZQinit)
   must be tolerant or the harness must stretch them: LiteDRAM spaces MRS by CSR write latency, not by nCK.
3. `sdram_leveling()` (all via CSRs `ddrphy_*`, with the DRAM in the mode it needs):
   * write leveling: MR1 bit 7 on (`DDRX_MR_WRLVL_*`), `ddrphy_wlevel_en`, `wlevel_strobe` pulses a DQS burst, DQ[i]
     returned by the DRAM is read through the DFII read path and the ODELAYE3 of DQS/DQ is stepped over up to 512 taps;
   * read leveling through MPR (`SDRAM_MPR_READ_LEVELING` is defined for DDR4): MR3 MPR on, read pattern 0-1-0-1,
     scan IDELAYE3 taps x 8 bitslips per byte lane, pick the window centre;
   * write latency calibration: write a known pattern, read back, scan the write bitslip per byte;
   * (USDDRPHY has no ckphase/write DQ-DQS training stage.)
4. Switch DFII to hardware control, set `ddrctrl_init_done` (CSR 0x0) so the user ports unblock.
   `init_error` is the CSR at 0x4.

So the DRAM model must implement, in addition to normal read/write: write-leveling mode (MR1[7], DQ feedback sampled
by DQS vs CK), the MPR pattern read (MR3, page 0 serial 0101...), and honour the DLL-reset/MRS ordering above.

Options to run it, in order of effort:
* **A (no CPU, recommended first)**: a testbench task library issuing the Wishbone CSR accesses. Steps 1-2 are a flat
  list of ~40 CSR writes (readable straight off `sdram_phy.h`); step 3 is the leveling loops, ~900 lines of C in
  sdram.c that must be ported to SV or driven from a C program through DPI.
* **B (hardware sequencer)**: `cpu: serv` or `picorv32` in the YAML includes a RISC-V core whose ROM holds the BIOS, which
  runs steps 1-4 by itself and sets `init_done`. The generator builds the BIOS with a RISC-V toolchain, which this host
  lacks (no `riscv*-gcc`; `clang` has the riscv32 target and `ld.mold` links `elf32lriscv`, so a clang+mold shim for
  `riscv32-unknown-elf-{ld,objcopy,gcc-ar}` plus picolibc is the likely route; untested). A 5-10 min CPU simulation of the BIOS
  at 200 MHz is also the slowest option.
* **C (native)**: skip calibration by writing known-good delays/bitslips through the CSRs; useful for a model checker run
  but it bypasses precisely the write-leveling/MPR features we want exercised.

## Build recipe

```
S=/mnt/bulk/carc-scratch-models/litedram
tools/litedram/setup.sh                                                # venv, pinned installs, stage unisims into $S/unisims
tools/litedram/gen.sh tools/litedram/x16_usp_wb.yml $S/gen_wb          # litedram_core.v + csr.csv + C headers
tools/litedram/patch_unisims.sh $S/unisims $S/unisims_u                # Carcilator workarounds F1, F2, F3, F5
mkdir -p $S/unisims_v && cp $S/unisims_u/*.v $S/unisims_v/ && rm $S/unisims_v/MMCME4_ADV.v   # F4: our MMCM instead
CORES=1-4 EXTRA_MODELS=$PWD/tools/litedram/models/mmcm_sim.v \
  tools/litedram/build_carc.sh $S/run_c6 tools/litedram/tb_wb_idle.sv $S/gen_wb/build/gateware/litedram_core.v $S/unisims_v
$S/run_c6/obj/Vtb                                                      # Carcilator model: ~45 s wall for 12 us (iverilog: 6 s)
```

iverilog equivalent (slow, used as the oracle): `iverilog -g2012 -s tb tools/litedram/tb_wb_idle.sv
tools/litedram/models/{sip_serdes,mmcm_sim}.v litedram_core.v $S/unisims_v/*.v` (stock unisims also work there).

`tb_wb_idle.sv` instantiates `glbl glbl();` inside `tb` (so `glbl.GSR` resolves upward in every simulator), clocks the
core at 100 MHz, leaves the DDR4 pins on plain nets, idles the user ports and does one CSR write/read pair.

## What builds where (state at the time of writing)

| tool | result |
|---|---|
| iverilog | elaborates; with our SERDES stand-ins and either MMCM it locks at ~0.4-0.9 us and the Wishbone CSR bus answers; ~30 s wall for 9 us on one core when stdout is line-buffered (`stdbuf -oL`; piped vvp output is block-buffered and looks stuck) |
| Verilator 5.032 | **does not elaborate the stock unisims**: `Unsupported: Verilog 1995 deassign` (FDCE, FDPE, IDELAYE3, ODELAYE3, BUFGCE_DIV, MMCME4_ADV), repro `tools/litedram/repro/v1_deassign_verilator_only.sv`; and `assign (weak1,strong0) glbl.PLL_LOCKG` (F2). Not pursued further |
| Carcilator, stock unisims + stand-ins | frontend rejects (F1, F2); see findings |
| Carcilator, patched scratch copies (`patch_unisims.sh`: F1, F2, F3, F5) + our `mmcm_sim.v` (F4) + `sip_serdes.v` | **builds** (rc=0, 19.2 MB of generated Rust, ~28-35 min wall on 4 shared cores) and **matches iverilog on every quantity compared** up to the first DRAM refresh (compared: lock time, `sys`/`sys4x`/`user` edge counts every us, three Wishbone CSR reads; the DDR pins were not compared): lock at 435 ns, `sys` = 200 edges/us, `sys4x` = 4 x `sys` (e.g. 73/292, 273/1092, ..., 873/3492 at 1..5 us), Wishbone CSR reads answer; then both simulators enter the same zero-delay loop at ~9.17 us (see F6) |
| same, core regenerated with `with_refresh: False` (`x16_usp_wb_norefresh.yml`) | iverilog and Carcilator both run the bench to completion (12.016 us, `done:`) and print byte-identical non-warning output (all heartbeats, lock time, CSR reads). Speed on the same two cores: iverilog 6.3 s wall for 12 us, Carcilator native model 44.9 s wall (15.3 s CPU), i.e. Carcilator is ~7x slower than iverilog on this design (timing-heavy unisim threads), after a ~35 min build |

## Carcilator findings (all reduced; none worked around inside Carcilator, nothing in /root/carcilator was edited)

Repros are in `tools/litedram/repro/`; `run3.sh <name>` builds one with Carcilator, Verilator and iverilog,
`run_with_files.sh <name> <extra .v files>` adds files.

* **F1, z-literal test on an input makes the frontend call it a tristate IO.** `assign x = (CLR ^ inv) && (CLR !== 1'bz)`
  (the idiom of FDCE/FDPE/BUFGCE/BUFGCE_DIV/OSERDESE3/MMCME4_ADV, ~80 sites) with the instance port tied to a constant
  or an expression gives `%Error-UNSUPPORTED: tristate in top-level IO: 'CLR'` (also `'CE'`, `'PRE'`, `'T'`/`__pinNumber7`,
  `'CLKIN1'`, `'RST'`, `'PWRDWN'`). Repro: `f1_z_compare_tristate.sv` (self-contained FDCE reduction). Real Verilator 5.032
  reports the same class on a simpler form. LRM semantics to preserve: an *unconnected* input reads z, so the z test is
  how the unisims detect unconnected pins; rewriting to constants (our first patch) broke MMCME4_ADV
  (unconnected DCLK/DEN/DI became x). The patch now rewrites `!== 1'bz` to `(X===0||X===1||X===x)`, which the frontend accepts.
* **F2, hierarchical strength-qualified driver of a tri net.** MMCME4_ADV has
  `assign (weak1, strong0) glbl.PLL_LOCKG = ...`; Carcilator: `Unsupported tristate construct: hierarchical driver of
  non-interface tri signal: 'PLL_LOCKG'`. Repro `f2_hier_strength_driver.sv` (Verilator: also unsupported; iverilog fine).
  Workaround: delete the line (nothing reads PLL_LOCKG).
* **F3, generated code size is per instance and `specify` blocks dominate it.** The native codegen emitted a
  **46.6 MB** `main.rs` for this ~16K-line core + unisims; rustc (opt-level=3, 16 CGUs, a single crate) used >110 CPU-minutes
  and had not finished after 46 min wall on 4 cores (killed by PID). An ODELAYE3 costs ~360 KB of Rust per instance
  (`f3_size_odelaye3.sv`, N=1: 389 KB, N=16: 5.8 MB), an OSERDESE3 wrapper ~300 KB, while our own 30-line OSERDES core
  costs 23 KB (`tb_oserdes_core_probe.sv`; the Xilinx wrapper version is `f3_size_oserdese3.sv`). Removing the `specify...endspecify` blocks from 16 x OSERDESE3 shrinks the Rust 5x
  (4.8 MB -> 0.95 MB); stripping them from all unisims took the full core to 19.5 MB and a build that finishes (c4/c5:
  ~35-40 min wall on 2-4 cores). `CARCILATOR_INLINE_HIER=0` changed nothing material (5.0 vs 5.8 MB for 16 ODELAYE3).
  Ask: do not generate code for `specify` path delays/timing checks (or share one body per module), and stop duplicating a
  module's code per instance.
* **F4, a one-shot made of two NBAs in one process is mostly lost: LOCKED never rises on MMCME4_ADV.**
  `always @(posedge c or negedge c) begin p <= 1; p <= #100 0; end` followed by `always @(posedge p) n = n + 1;`:
  iverilog and Verilator see every pulse (9), Carcilator sees 1 (`f4_nba_pulse.sv`; a counter reset by `posedge p`
  then runs unreset, cnt=7 vs 0). MMCME4_ADV's `clkfbin_p`/`clkin_p` use exactly this idiom, so its feedback-lost detector
  (`clkfbstopped_out1`) fires, `pll_unlock` stays 1 and `LOCKED` stays 0 although CLKOUT0/1 toggle at the right rate
  (1875/3749 edges in 5 us, same as iverilog; `f4_mmcm_lock_unisim.sv`). This is a wrong-simulation bug, not a
  gap: the unisim MMCM cannot be used under Carcilator until it is fixed. Workaround: `tools/litedram/models/mmcm_sim.v`,
  our own 40-line MMCM (frequency synthesis only, LOCKED 16 input clocks after RST falls; checked in iverilog:
  400/800 edges per us for the LiteDRAM parameters).
* Checked and fine (not findings): procedural `assign`/`deassign` (`v1`, `v2`: Carcilator matches iverilog; only Verilator
  5.032 rejects it), `always @(d) q <= #delay d` transport delay (matches iverilog; used by IDELAYE3/ODELAYE3), `$realtime`
  and real-valued delays in our stand-ins.
* Frontend warnings worth knowing, not errors: `PINMISSING` for every unconnected unisim port (by design in the
  generated core), `COMBDLY` ("`<=` in a combinational process is executed as blocking") at BUFGCE.v:325,
  IDELAYE3.v:738, ODELAYE3.v:635. The latter two carry the programmable delay itself, `tap_out <= #delay_value data_mux`;
  the transport delay was verified with the small probe above, but check the DQ/DQS tap delays with the real bench.

* **F5, same-time wake order: BUFGCE_DIV came out undivided.** BUFGCE_DIV.v has two `always @(trig_attr) begin #1; ...`
  blocks; the second reads `BUFGCE_DIVIDE_BIN` written by the first. iverilog runs them in source order, Carcilator (and
  Verilator 5.032) do not, so the toggle counts stayed 1 and `sys_clk` was 800 MHz (sys == sys4x edge count, then a zero-delay
  storm). Repro `f5_same_time_wake_order.sv` (iverilog b=4, Carcilator and Verilator b=1) and the unisim-level
  `f5_bufgce_div.sv`. The LRM does not order such processes, so this is a unisim race that only some schedulers hide; the
  patch changes the reader's delay to `#2`. ODELAYE3 and IDELAYE3 have the same `#1` attribute-latch pattern; probe `f5b_delay_attr_race.sv` (DELAY_VALUE 312 ps TIME mode) gives identical results in iverilog and Carcilator (latched count 78, CNTVALUEOUT 78, measured delay 456 ps for ODELAYE3 and 439 ps for IDELAYE3), so those are not affected.

## F6 (resolved): the first refresh sent every event-driven simulator into a zero-delay loop

Root cause, proven in iverilog with change counters on the handshake signals (`tools/litedram` scratch `mon.sv`): LiteX emits each
combinational FSM as ONE `always @(*)` block that assigns a default to each output first and overrides it later, all with blocking
assignments (`main_cmd_ready = 1'd0; ... main_cmd_ready = 1'd1;`). Every blocking assignment is a separate value change, so an output
whose final value equals its previous one still goes 1 -> 0 -> 1 inside one evaluation, and every process sensitive to it wakes up.
The refresher FSM (`main_cmd_valid`/`main_cmd_last` out, `main_cmd_ready` in) and the multiplexer FSM (`main_cmd_last` in,
`main_cmd_ready` out) read each other's glitching outputs: at 9 170 625 ps (refresher state 2, multiplexer state 2, `cmd_ready = 1`,
`cmd_last = 1`, both state registers unchanged) the counters showed `cmd_last` 2000 changes, `cmd_ready` 2001, `cmd_valid` 2004 and the
multiplexer's `next_state` 2002 without simulation time advancing (the loop ran until the bench stopped it). Verilator and hardware
never see the intermediate values (levelised evaluation / no glitches), which is why LiteDRAM works there. It is not a simulator bug
and not specific to our stand-ins or unisims (the earlier bisect found no dependence on them).

Fix (a post-generation patch, `tools/litedram/fix_comb_glitch.py`, applied by `gen.sh`): inside every `always @(*)` block that assigns
a variable more than once, each whole-variable output `X` is replaced by a shadow `X_cmb` and `X = X_cmb;` is executed once at the end of
the block, so each output changes at most once per evaluation. 537 outputs in 241 blocks of this core; blocks whose outputs are only
indexed (`x[i] = ...`) are left alone. RTL semantics are unchanged (the final values are identical); the shadows are plain module-level
regs declared right before their block. Result with refresh ENABLED (`x16_usp_wb.yml`): iverilog runs the bench to 12.016 us and the
refresher runs; Carcilator: see the status table.

Other observation: `ddrphy_half_sys8x_taps` reads X until `ddrphy_en_vtc` is cleared (the ODELAYE3 model returns X on CNTVALUEOUT while EN_VTC=1).
This is by design in the unisim and identical in iverilog and Carcilator; the BIOS clears EN_VTC before reading.

## E2E bench: CSR driver, our DDR4 model, traffic (state)

Files (all under `tools/litedram/`): `cal_driver.svh` + `cal_levels.svh` (the driver, included in `tb_litedram_ddr4.sv`),
`models/ddr4_mini.sv` (debug-only behavioural DRAM for iverilog/xsim), `build_e2e.sh` (Carcilator build with our `crates/ddr4-carc` model behind
the `tools/ddr4/gen_shell.py 16 8 DDR4-1600K` shell), `fix_comb_glitch.py` (F6), `serdes_check/`.

**Driver (option A).** An SV Wishbone master performing what `litex/soc/software/liblitedram/sdram.c` + `accessors.c` do (litex
`cb7527b6`, with this core's generated `init_sequence()`): `sdram_init()` (RDPHASE/WRPHASE, `sdram_software_control_on` incl. EN_VTC=0,
`ddrphy_rst`, `init_sequence`), `sdram_leveling()` = per-module delay/bitslip reset (`write_rst_delay`: the US PHY wraps the DQ delay round to
512), `sdram_write_leveling` (data scan with DQ feedback, fast final pass + `validate_delays`), `sdram_read_leveling_mpr` (MR3 MPR, fast
bitslip candidates, `sdram_leveling_center_module`), `sdram_write_latency_calibration` (fast path), final `sdram_read_leveling`, then
`sdram_software_control_off` and `ddrctrl_init_done`. `memtest()` is replaced by the scoreboarded native-port traffic phase.
Deviations (parameters in `cal_driver.svh`): tap stride `TS` = 16 (BIOS: 1; its own fast paths use 8) because a BIOS-exact scan is hours
of simulated time; the CK/command-delay scan is skipped (`_sdram_write_leveling_cmd_scan = 0`, a BIOS-supported path); `cdelay` scaled
(see above); validation loop counts reduced (16 fast / 32 deep instead of 16 / 128); ties between equally wide MPR windows fall to the
BIOS's own exhaustive scorer.

**Verified result (iverilog/xsim, `ddr4_mini`, vendor SecureIP under xsim):** write leveling finds the DQS/CK transition at tap 80 on both modules
(longest 1-window 176 taps = tCK/2 at 312 taps/tCK), MPR read leveling `m0/m1: bitslip 4, delay 256 +- 64 taps`.

**Our device model, Carcilator** (`build_e2e.sh`, ~45 min on 2 cores; run: `taskset -c 1-2 obj/Vtb [+INIT_ONLY|+FAST_CAL] +DDR4_FAST_INIT=500000,20000000`).
Refresh stays ENABLED: the first refresh (9.17 us, F6) and every later one run without a loop. Modes: default = full CSR calibration (hours under
Carcilator: ~16 ms of simulated time at ~1.2 s per us), `+FAST_CAL` = JEDEC init + the training results of the debug-model run written through the
same CSRs (write delay 80 taps, read bitslip 4 / delay 256) + traffic, `+INIT_ONLY` = init + 40 us of hardware control.
The bench holds RESET_n/CKE low (board pull-downs) until the driver has put RESET_n high with CKE low (`dram_pwr`), see V1-V4.

Findings against our DDR4 model (classification of the V rows; counts of the PASSing `+FAST_CAL` run below; the reporter prints the first 3 per rule (`+DDR4_PRINT_PER_RULE=<n>`) and a count table):

| # | rule (model) | count | what the controller does | verdict, JESD79-4C |
|---|---|---|---|---|
| V1-V3 | `INIT(CKE low before RESET_n)`, `INIT(RESET_n to CKE)`, `INIT(clock stable)` (only WITHOUT the `dram_pwr` gate) | 3 | the PHY's OSERDES outputs RESET_n and CKE high at 0.67 us, and again when `ddrphy_rst` is released at 1.7 us (pins seen: reset_n=1 cke=1 cs_n=1, then 0/0/0 during the PHY reset, then 1/1 again), CKE falls only at the DFII write 2.3 us | LiteDRAM/PHY: spec-forbidden power-up edges (§3.3.1 steps 1-3, §3.3.3); a board needs pull-downs |
| V4 | `INIT(incomplete)` + `X(command/address)` NOP | 24 + 13 before the gate | between PHY release and the first MRS the idle bus is NOP with CS_n low and undefined A | LiteDRAM idles with NOP (CS_n low) instead of DES (§3.3.1 steps 6-8); the X address is a unisim ODELAYE3 artifact until EN_VTC |
| V5 | `mr_tccd_l` | 1 | MR6 written with tCCD_L code 0 (4 nCK) | LiteDRAM: DDR4-1600 needs tCCD_L >= 5 nCK (§3.5 Table 32) |
| V6 | `odt_mrs`, `odt_low` | 48, 1023 | DFII control keeps ODT high during MRS to MR0/MR1 (RTT_NOM/DLL change) and during ZQCL | LiteDRAM: ODT must be low DODTLoff+1 before such an MRS and during ZQ (§3.4.1, §4.12 Fig 27) |
| V7 | `tREFI_postpone` | 1 | software control (leveling) runs ~70 us without REF (the BIOS flow takes milliseconds) | LiteDRAM: more than 8 postponed refreshes (§4.26 Fig 158); harmless for training data |
| V8 | `tRFC` (RESOLVED, model changed) | 837 before, 0 now | the controller issues NOP (CS_n low) after REF; the model counted a NOP as a command inside tRFC | JESD79-4C Table 35 defines NOP as a command encoding and note 10 says it "should be used" in Gear Down and Max Power Saving exit; Fig 157 draws DES in tRFC but nothing forbids NOP there. A NOP is therefore no longer a command for tRFC, tMOD, tXS/tXP, init completion, tCMD_GEAR, tPGMPST or tMOD_tCAL (`device.rs`, `features/{gear_down,ppr,cal}.rs`; tests `crates/ddr4/tests/f_nop.rs`, chk case `NOP(use)`) |
| V8b | `nop_use` (NEW rule `NOP(use)`) | 17 193 | LiteDRAM idles with NOP, not DES, outside gear-down | reported apart from every spacing rule: Table 35 note 10 (NOP should be used in Gear Down / MPSM exit) and Table 36 note 12 (SRX with NOP only for those two modes). "Should" makes it a controller-quality finding, not a timing violation; it is still counted in `DDR4 VIOLATIONS` so the gate sees it |
| V9 | `x_cmd` | 2045 (the iverilog pin monitor with `ddr4_mini` counted 2 043 X-address NOPs and 0 on ACT/RD/WR/PRE/REF/MRS; the other 2 of the model's count are not identified) | NOP with X address bits in hardware control | classified: a VIOLATION by the truth table. Table 35 shows `V` in the BG, BA, C and A12/A13/A10/A0-A9 cells of the NOP row, and note 4 defines V as "H or L (but a defined logic level)". The X is produced by the PHY/bench (unisim ODELAYE3 outputs X until EN_VTC is cleared, F8), i.e. a controller/bench finding, not a model bug; the model keeps reporting it (test `nop_with_an_undefined_address_is_still_an_x_cmd_violation`) |
| W1 | `mr_combination` (full flow only) | 2 (once per write-leveling entry) | write leveling is entered with MR2 A11:A9 = RTT_WR 120 ohm (LiteDRAM's init writes MR2 0x200 and its BIOS never clears it) | LiteDRAM: §4.7.1 Table 39 note 2, dynamic ODT must be 000 before write leveling. Controller finding |
| W2 | `tWLMRD` (full flow only) | 2 | first DQS 31 ns after the write-leveling MRS (< 40 nCK = 50 ns): the testbench's `wlevel_en` CSR write follows the MRS by one Wishbone write | bench timing: the BIOS's CPU needs longer between the two writes; not modelled (a wait between `mode_register_write` and `wlevel_en` fixes it; not done, would need a rebuild + a rerun of the whole flow) |
| W3 | `tWLDQSEN` (full flow only) | 2 | `wlevel_en` raises ODT and enables DQS 0.4 ns apart; the DRAM needs DODTLon + tADC after ODT before DQS | LiteDRAM PHY (§4.7.2 NOTE 8); the BIOS has the same ordering |
| W4 | `tDQSL`, `tDQSH` (full flow only) | 2 + 2 | the write-leveling DQS pulse is 556 ps low / 443 ps high, below the model's tDQSL / tDQSH minimum (Table 169/170) | PHY pulse shaping through ODELAYE3 / stand-in OSERDES (rise/fall delays differ by 70-180 ps); the model correctly reports pulses narrower than a regular write strobe (§4.7.2 NOTE 6); source not isolated |
| M1 | (model bug, FIXED) `mr_combination` at MR2 | 1 per init | JEDEC init order loads MR2 (RTT_WR) before MR1; the model treated an unwritten MR1 as "DLL off" | model bug: `crates/ddr4/src/features/odt.rs` now requires MR1 written; test `rtt_wr_in_mr2_before_mr1_is_not_a_dll_off_violation` (fails without the fix) |
| M2 | (ddr4-carc bug, FIXED) `PinsIn.alert_n` missing | build | lead's `ddr4-carc` lib.rs predates the `alert_n` field; superseded by lead's own fix, merged | |

No tMRD/tMOD/tXPR/tZQinit violations: the DFII CSR spacing (120 ns between MRS = 96 nCK) is far above the minima.

**Traffic result.**
* iverilog (and xsim with the vendor SecureIP, full calibration) + `ddr4_mini`: with FAST_CAL `LITEDRAM: PASS (4096 bytes checked)` (128 words x 2 passes
  over 8 banks, native port, refresh on). The full calibration under xsim (vendor SecureIP) printed `CALIBRATION: PASS` (WL tap 80, MPR m0/m1 bitslip 4
  delay 256, write latency 0), then traffic failed only because the then mini model dropped overlapping writes (fixed afterwards; FAST_CAL
  re-verified, the full flow was not re-run with the final mini model/core).
* Our DDR4 model under Carcilator, `+FAST_CAL +WDLY=128` (taps of the debug model for read bitslip 4 / delay 256, write delay 128 = the transition
  the real model's write leveling found): **`LITEDRAM: PASS (4096 bytes checked)`** after the shell fix below (before it: `FAIL (ok=0 bad=4096)`, every beat X).
  Violations of that run (264 us simulated, 20 311 counted): `NOP(use)` 17 193, `X(command/address)` 2 045, `ODT(low)` 1 023, `ODT(MRS)` 48, `MR(tCCD_L)` 1,
  `tREFI(postpone)` 1; no tRFC, no write/read-timing, no INIT rule (the `dram_pwr` gate removes V1-V3).

**Root cause of the X reads (F9, evidence in order; a bench/shell defect, NOT the device model).**
1. `+DDR4_TRACE` (new, `ddr4-carc`: decoded commands, committed write bursts with captured DQ/DM_n, read bursts with the beats it schedules) around the first
   traffic: every WR was captured by both lanes with the right data, no `poisoned`/`strobe_bad`/`duplicate`; every RD had `bad=false` and scheduled the exact
   expected beats (`0000 5a5a ca6b dfb1 94d6 518d 5f41 cb99` for word 0, all `unk` = 0). A `+DDR4_DUMP` of the memory image agrees (rows 1/2 of 16 banks hold
   known data in columns 0..63, the rest is the uninitialised X). So the model stored and returned the right data.
2. An iverilog run with `ddr4_mini` and a pin monitor (`/mnt/bulk/carc-scratch-models/ldx/mon.sv`) found 0 of 256 WR and 0 of 256 RD with an X address bit
   (only the NOPs, 2 043 of 17 041): the controller's commands were not the problem.
3. The pin tracer (`tb_litedram_ddr4.sv`, `+PINTRACE_FROM/_TO` in ns, `+define+PINDBG` adds the model's `dq_oe`/`dq_o` and the PHY's `dq_t`) of one read:
   the model's `dq_oe` = all ones and `dq_o` = the 8 beats from 248 780 ps (RL = 11 clocks after the RD at 248 766 ps), but the pad `dq` stayed
   `zzzzzzzzzzzzzzzz`, later only `zz0zzzzzzzzzz0zz` / `zz01zzzzzz0zz0zz` (bits that happened to hold one value for >= 3 beats), and `dqs_p`/`dqs_n` never left `zz`.
4. Cause: the shell drove the pads with `assign #(tDQSCK_PS) PIN = oe ? v : 1'bz;` and this bench sets `tDQSCK_PS` = `BOARD_RT_PS` = 2000 ps (finding F7) against
   beats 625 ps apart. IEEE 1800 10.3.3: a continuous-assignment delay is inertial (a new value deschedules the pending one), so every pulse shorter than
   2000 ps is rejected: DQS never appears, a DQ bit appears only when it holds its value for 2000 ps. Reduced in `tools/litedram/repro/f9_inertial_assign_delay.sv`:
   iverilog and Carcilator both give 0 changes for `assign #2000` on an inout with another driver and 16 (2000 ps late) for the non-blocking form. Write
   leveling worked because its DQ feedback is static. `tools/ddr4/run_all.sh` never hit it (its board skews are all below a beat).
5. Fix: `tools/ddr4/gen_shell.py` now delays the output enable and the value with non-blocking assignments (transport) and muxes with a delay-free assign
   (plain `assign` when the delay is 0, so the run_all shells are unchanged in structure). No model change was needed or made for this.
Ruled out on evidence: untrained read taps (the stand-in's taps work with the real model once the pads carry data), a read-path gap in the model (trace), X
addresses on RD/WR (monitor), IDELAYE3 mishandling a 625 ps stream under Carcilator (`tools/litedram/repro/f10_idelaye3_stream.sv`: MATCH in both). Side finding:
the `gen_wb` core of the build recipe is stale (generated before the F6/F8 patches of `gen.sh`: zero-delay loop at 9.17 us under both simulators); `build_e2e.sh` now defaults to
`$S/gen_f7` = `gen.sh tools/litedram/x16_usp_wb.yml $S/gen_f7` (refresh on, F6/F8 patched); regenerate `gen_wb` the same way (the `tb_wb_idle` recipe above should use the same core).
Carcilator finding F9b (`tools/litedram/repro/f9b_assign_delay_plain_wire.sv`): `assign #2000` on a plain single-driver wire is a TRANSPORT delay in Carcilator (16 changes) but inertial in iverilog and
the LRM (0); on an inout port with a second driver Carcilator is inertial (F9). The two cases disagree inside one tool.

**Full CSR flow against the real model (one bounded background run, measured; `tb_litedram_ddr4.sv` without `+FAST_CAL`, Carcilator, one core, `+DDR4_FAST_INIT=500000,20000000`).**
Scan density is unchanged from the debug-model runs (tap stride TS = 16, 16 fast / 32 deep write-leveling loops, 3 seeds per read-leveling probe); nothing was shortened beyond the
documented BIOS deviations of `cal_driver.svh`, because the scans' cost is per probe and the cheap way to cut them (TS = 32) was not needed to start the run. Measured on a
quiet core (about 1 wall-second per simulated microsecond in this phase):

| phase | simulated | wall | result against the real model |
|---|---|---|---|
| power-up + `init_sequence` (MR3,6,5,4,2,1,0, ZQCL) | 0 - 129 us | about 4 min | JEDEC init clean (V5-V7 below only) |
| write leveling (`wl m0/m1`: 27 probes at TS 16, validate 16 probes at step 4) | 129 - 1343 us (1.21 ms) | about 50 min | DQS/CK transition at tap 128 on both modules (window of 5 probes), validated 120; `tCK equivalent taps: 312` |
| MPR read leveling, module 0 | from 1343 us | about 95 min | candidates at bitslips 2-5 (one group), windows of 3 / 9 / 10 / 10 probes, best `b4`, delay 256 +- 64 taps: exactly what `ddr4_mini` gave, i.e. the PHY finds the same operating point against the real model |
| MPR read leveling, module 1 | | about 95 min (projected, same scan) | candidates at bitslips 2-5 (one group) |
| write latency calibration, final read leveling, traffic | | full3 run (54000 s bound), finished 2026-11-29 03:53 | `write latency: m0:0 m1:0`, `CALIBRATION: PASS (bitslips: write-latency m0=0 m1=0; leveling failures 0)`, **`LITEDRAM: PASS (4096 bytes checked)`**: the whole BIOS training flow plus traffic passes against the real model. The full2 run hit its 25000 s bound before the end (no result line), as projected. Remaining rule counts are the controller/PHY findings of the table above (e.g. `x_cmd` 2025 = V9, `tWLMRD` 2 / `tWLDQSEN` 2 = W2 / W3) |

The expensive step is `center_module` (two sweeps of 32 probes, each probe = 3 write/read seeds through the DFII) and the read-window scans: the full flow is projected at
7-9 hours of one core, so it does not fit one session. Two runs were left in the background (one with a 25 000 s bound that will most likely be cut before the final read leveling, one with 15 h); their logs are the result. A TS = 32 stride (a testbench variable, no model change) roughly halves the scans.

Pins for the optional CPU variant (not generated here): `pythondata-cpu-serv 111947d7ab652c28642d7ff0a528dae293ca4601`,
`pythondata-software-picolibc 6a13ccce7c575b32c102dd9dc52178505b81fe39`,
`pythondata-software-compiler_rt 6eb76609c9627bf26635e57c63fb22cda7115887`.

## Re-run on the final tree of the OSS lane (2026-12-02)

`tools/litedram/build_e2e.sh` (the `gen_f7` core, our `crates/ddr4-carc`) and `taskset -c 3-4 obj/Vtb +FAST_CAL +DDR4_FAST_INIT=500000,20000000`: **`LITEDRAM: PASS (4096 bytes checked)`**, `DDR4 VIOLATIONS: 20165`, the same rule set as the
findings table above and nothing new: `nop_use` 17 049 (earlier run 17 193 / 17 041 NOPs in the notes: the count depends on the controller's idle cadence of the particular run), `x_cmd` 2 043 (V9: 2 045 before), `odt_low` 1 023,
`odt_mrs` 48, `mr_tccd_l` 1, `tREFI_postpone` 1. The MIG E2E gate (`tools/mig/run_all.sh`) on the same tree: `ALL PASS`.
