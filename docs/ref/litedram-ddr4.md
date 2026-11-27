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

`BUFG`, `BUFGCE`, `BUFGCE_DIV`, `FDCE`, `FDPE`, `IDELAYCTRL`, `IDELAYE3` (16, DQ), `ODELAYE3` (46: CK, 3 x
cmd/addr groups, DQ, DQS, DM), `IOBUF` (16, DQ), `IOBUFDSE3` (2, DQS), `ISERDESE3` (16, DQ), `MMCME4_ADV`, `OBUFDS` (CK),
`OSERDESE3` (46). `tools/litedram/setup.sh` copies exactly these plus `glbl.v` into scratch.

**The unisims are NOT all plain Verilog.** `OSERDESE3` and `ISERDESE3` are thin wrappers around IEEE-1735 encrypted
SecureIP blocks (`SIP_OSERDESE3_D1`, `SIP_OSERDESE3_K2`, `SIP_ISERDESE3_D1`, `SIP_ISERDESE3`;
`data/secureip/*/*.vp`, all `pragma protect`-encrypted). Neither Carcilator, Verilator nor iverilog can read them, for
both PHYs. We did not attempt to decrypt them. `tools/litedram/models/sip_serdes.v` (ours, written from the
plaintext port lists and the documented behaviour) provides those four SIP module names with identical ports, so the
real Xilinx wrappers are used unchanged. Modelled: DATA_WIDTH 8 and 4, DDR, D[0] first on the wire (usddrphy packs
`D[n]` = DDR slot n), Q[0] first received, word loaded/published on the rising CLKDIV edge, T registered by CLKDIV or
bypassed. Not modelled: FIFO mode, ODDR_MODE TRUE, IDDR, TBYTE_CTL. **Unvalidated against silicon or the encrypted
model**: absolute latency (zero here; the PHY's `read_latency = cl_sys_latency + 5` and `write_latency` were tuned on
real SERDES latency; `SERDES_RD_EXTRA` is the tuning knob) and the sampling slot order within the ISERDES word.
Bitslip absorbs a slot rotation but not a reversed order or a whole-cycle latency error, so this must be re-checked as
soon as read data is observed (xsim, if it can run from the mount, is the oracle for an OSERDES-to-ISERDES loopback).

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
   MR5 (A10, 0x400), MR4 (0), MR2 (0x200, CWL 9), MR1 (0x301 = DLL on, RTT_NOM 40, Ron 34 ... WL bit 7 clear, ID 0x301),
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
tools/litedram/setup.sh                                               # venv, pinned installs, stage unisims into scratch
tools/litedram/gen.sh tools/litedram/x16_usp_wb.yml /mnt/bulk/carc-scratch-models/litedram/gen_wb
tools/litedram/patch_unisims.sh <scratch>/unisims <scratch>/unisims_p # Carcilator workarounds (F1, F2 below)
TMPDIR=/mnt/ssd/carc-ia/x1/tmp CARCILATOR_CODEGEN=native CARCILATOR_TARGET_DIR=/mnt/bulk/carc-target/litedram-1 \
  taskset -c 5-8 carcilator --binary --build --no-self-profile -Mdir obj --top-module tb -Wno-fatal \
  tools/litedram/tb_wb_idle.sv tools/litedram/models/sip_serdes.v litedram_core.v unisims_p/*.v
```

`tb_wb_idle.sv` instantiates `glbl glbl();` inside `tb` (so `glbl.GSR` resolves upward in every simulator), clocks the
core at 100 MHz, leaves the DDR4 pins on plain nets, idles the user ports and does one CSR write/read pair.

RESULTS_PLACEHOLDER
