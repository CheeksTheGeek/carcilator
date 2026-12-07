<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. -->
# Memory-controller shells (lane vshell2): state and resume note

Task: port-exact shells + controller behaviour + checker + tests + E2E + mutation + sweep + version history for
Agilex 5 EMIF (UG-817467), Agilex 7 M-Series EMIF (UG-772538), Agilex 7 F/I-Series EMIF (UG-683216), Versal Soft DDR4 (PG353), Versal NoC / DDRMC (PG313).
The PG194 AXI Bridge family (done first, `docs/design/axipcie3-shell.md`) consumed the lane; **none of the five memory shells exists yet.** What is on disk:

## Done

* `tools/memshell/ports_altera.py`, `tools/memshell/ports_amd.py` and their outputs `docs/ref/memshell/*-ports.{json,md}`: the guides' own interface tables as port lists
  (names, directions, interface, table number; widths where the guide writes them). Counts: Agilex 5 DDR4 79 / DDR5 120 / LPDDR4 238 / LPDDR5 242 ports (per-channel
  repetitions included), Agilex 7 M DDR4 62 / DDR5 60 / LPDDR5 77, Agilex 7 F/I DDR4 96 (+ QDR-IV 64), Versal Soft DDR4 85 (Tables 15, 32, 34), Versal NoC DDRMC 4 (Table 14 user refresh).

* `crates/versal-ddr4-ecc` (workspace member): the PG353 ECC control / status register file behind `s_axi_ctrl_*` (Tables 35-50) as a pure model: 9 rules `V4-ECC-1..9` (`versal-ddr4-ecc-rules.md`),
  12 faults each caught by exactly its rule (`tests/rules.rs`), boundary tests, mutation 156 killed / 7 equivalent (`versal-ddr4-ecc-mutation-report.md`). Not yet wired to a controller: no foreign module, no shell, no E2E.

## Facts read from the guides (primary source, for the rules)

* **Agilex 5** (UG-817467): the user port is **AXI4** (`s0_axi4_*`, 256-bit data, up to 7-bit ARID/AWID), not Avalon; `s0_axi4_reset_n` (interface `s0_axi4_ctrl_ready`) = calibration complete;
  `s0_axi4_clock_out` (SYNC) / `s0_axi4_clock_in` (ASYNC) user clocks; `core_init_n`; `s0_axi4lite_*` is the sideband to the IOSSM; pins `mem_0_*`, `mem_0_ck_t/c`, `mem_0_reset_n`, `oct_rzqin_0`, `ref_clk`.
  Rules in the text: unaligned access unsupported (ARADDR/AWADDR must be a multiple of the data bus width in bytes, Table 13; "might result in a data error"); narrow reads unsupported in lockstep and
  on two OPNs (Table 12), "supports 32-bit aligned transfers only" for the AXI-Lite side; DDR4 burst length BL8.
* **Agilex 7 M-Series** (UG-772538): `s0_axi4_*` AXI4 (Table 31): FIXED burst not supported (awburst 'b00 reserved, 'b01 INCR, 'b10 WRAP), awlen 0..255; `usr_clk`, `usr_async_clk`, `usr_rst_n`, `core_init_n`,
  `ref_clk`; DDR4 / DDR5 / LPDDR5 sections.
* **Agilex 7 F/I-Series** (UG-683216): Avalon-MM `ctrl_amm_*` (Table 28) with `local_cal_success`/`local_cal_fail`, `emif_usr_clk`, `emif_usr_reset_n`, ECC interface `ctrl_ecc_*` (Tables 32-34),
  `ctrl_mmr_slave`, AFI interface (Table 25), `local_reset_req/status`.
* **Versal Soft DDR4** (PG353): the native `app_*` interface (Table 15) and AXI4 slave (Table 32: "Only INCR/WRAP supported", an unsupported awburst "defaults to an INCR burst type" -- the MIG AXI adapter
  of `crates/ddr4-mig` implements FIXED, so this is a behavioural difference), AXI4-Lite ECC control (Table 34) with the register map of Tables 35-47 (ECC status, interrupt enable, on/off control,
  correctable error counter, first failing address / data / ECC; reads of reserved or write-only registers return 0xDEADDEAD) -- the MIG shell's control port is a stub, this is real work.
* **Versal NoC + DDRMC** (PG313): the guide tabulates the DDR pin configurations (Tables 1-3), AXI feature support of the NMU (Table 6), the user refresh ports (Table 14: `ref_rank_en_<channel>_<controller>[3:0]`,
  `ref_ack_*`, `ref_usr_port_available/cal_done`; refresh is internal until the PS switches to user refresh mode through `DDRMC_MAIN.reg_config1`), ECC error injection / reporting (Tables 8-13).
  The NoC ports are the AXI NoC IP's NMU / NSU interfaces, whose signal lists are not in this guide.

## Plan (what a continuation does, in order)

1. A generic generator `tools/memshell/gen_shell.py <family> <config>`: a port-exact SV wrapper (the table above, widths from the configuration) around the existing MIG shells
   (`tools/mig/gen_shell.py mig_x64_axi` / `mig_x72_axi` / `mig_x64_native`), so the DDR4 controller, DFI PHY and DDR4 device models are reused unchanged. Mismatch to resolve first: the MIG AXI data width is
   512 bit (x64 BL8) while Agilex 5 is 256 bit (x32 BL8; x64 needs the lockstep pair) -- either a width converter in the wrapper or an x32 lane count in `ddr4-mig-carc`.
2. Versal Soft DDR4 first (nearest to the MIG): FIXED -> INCR remap, ECC register file Tables 35-47 as a pure crate with rule IDs (`V4-ECC-*`) and faults, in the `axipcie3` pattern
   (`rules.rs` / `fault.rs` / `conformance.rs` / `chk.rs`); the controller must expose `ecc_single`, `ecc_multiple`, `ecc_err_addr` on the AXI variant (`MigAxiMc` has no such ports today).
3. Agilex 5 and M-Series AXI4 front ends (same wrapper, rules from the quoted limits), then the F/I-Series Avalon-MM front end (new: `ctrl_amm_*` -> `app_*`), then the PG313 user-refresh port.
4. DDR5 / LPDDR4 / LPDDR5 variants of the Altera guides need controllers on top of `crates/dfi-phy` (DDR5, LPDDR5, LPDDR6 PHYs exist, no controller crate does): out of reach of a wrapper.
5. For each shell: E2E on the DDR4 device models (`tools/mig/run_all.sh` pattern), `tools/<family>/run_all.sh`, 20-seed sweep, mutation to zero unexplained, version history from the guide revision history.
