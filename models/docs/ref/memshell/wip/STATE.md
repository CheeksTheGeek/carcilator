<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. -->
# Memory-controller shells (lane memshell): state and resume note

Task order: (1) Versal Soft DDR4 (PG353), (2) Agilex 5 EMIF + Agilex 7 M-Series EMIF (AXI4, DDR4 first), (3) Agilex 7 F/I-Series EMIF (Avalon-MM), (4) PG313 NoC DDRMC user refresh,
(5) DDR5 / LPDDR4 / LPDDR5 controller cores on `crates/dfi-phy`. Port tables of all five are in `docs/ref/memshell/*-ports.{json,md}` (`tools/memshell/ports_{amd,altera}.py`).

## Step 1: Versal Soft DDR4 (PG353): DONE (see docs/design/versal-ddr4-shell.md)

* `crates/versal-ddr4-ecc` (register file, rules V4-ECC-1..11, 14 faults), `crates/versal-ddr4` (shell core `core.rs`, port monitor `chk.rs`, 25 faults `fault.rs`, rules `rules.rs`,
  bench `bench.rs`, scripts `scenario.rs`), `crates/ddr4-mig-carc/src/versal.rs` (foreign module `VersalMc`), `rtl/versal_ddr4/` (foreign decl, `tb_versal.sv` = the SV reference),
  `tools/memshell/{gen_shell.py,check_ports.py,test_check_ports.py,build_versal.sh,run_all.sh,versal_faults.txt}`.
* Gates: `cargo test --release -p versal-ddr4 -p versal-ddr4-ecc -p ddr4-mig`, `python3 -I tools/memshell/test_check_ports.py`, `tools/memshell/run_all.sh <scratch>`.
* The pattern for steps 2-4: a pure-Rust core (front end + controller wrapper) + a port monitor with its OWN shadow + a `Fault` enum with one fault per rule + a Carcilator foreign module +
  an SV bench whose expectations are derived by hand from the guide + `run_all.sh` (port check both directions, clean composed / fast, one run per fault, 20-seed sweep).
  The monitor attributes a mismatch to a rule by the hypothesis the observation fits and then adopts the faulty behaviour in its shadow (one fault = one report): reuse `chk.rs` structure.

## Facts read from the guides (primary source, for the rules of steps 2-4)

* **Agilex 5** (UG-817467): the user port is **AXI4** (`s0_axi4_*`, 256-bit data, up to 7-bit ARID/AWID), not Avalon; `s0_axi4_reset_n` (interface `s0_axi4_ctrl_ready`) = calibration complete;
  `s0_axi4_clock_out` (SYNC) / `s0_axi4_clock_in` (ASYNC) user clocks; `core_init_n`; `s0_axi4lite_*` is the sideband to the IOSSM; pins `mem_0_*`, `mem_0_ck_t/c`, `mem_0_reset_n`, `oct_rzqin_0`, `ref_clk`.
  Rules in the text: unaligned access unsupported (ARADDR/AWADDR must be a multiple of the data bus width in bytes, Table 13; "might result in a data error"); narrow reads unsupported in lockstep and
  on two OPNs (Table 12), "supports 32-bit aligned transfers only" for the AXI-Lite side; DDR4 burst length BL8.
* **Agilex 7 M-Series** (UG-772538): `s0_axi4_*` AXI4 (Table 31): FIXED burst not supported (awburst 'b00 reserved, 'b01 INCR, 'b10 WRAP), awlen 0..255; `usr_clk`, `usr_async_clk`, `usr_rst_n`, `core_init_n`,
  `ref_clk`; DDR4 / DDR5 / LPDDR5 sections.
* **Agilex 7 F/I-Series** (UG-683216): Avalon-MM `ctrl_amm_*` (Table 28) with `local_cal_success`/`local_cal_fail`, `emif_usr_clk`, `emif_usr_reset_n`, ECC interface `ctrl_ecc_*` (Tables 32-34),
  `ctrl_mmr_slave`, AFI interface (Table 25), `local_reset_req/status`.
* **Versal NoC + DDRMC** (PG313): the guide tabulates the DDR pin configurations (Tables 1-3), AXI feature support of the NMU (Table 6), the user refresh ports (Table 14: `ref_rank_en_<channel>_<controller>[3:0]`,
  `ref_ack_*`, `ref_usr_port_available/cal_done`; refresh is internal until the PS switches to user refresh mode through `DDRMC_MAIN.reg_config1`), ECC error injection / reporting (Tables 8-13).
  The NoC ports are the AXI NoC IP's NMU / NSU interfaces, whose signal lists are not in this guide.

## RESUME: what is left, in order

2. **Agilex 5 / Agilex 7 M-Series EMIF, DDR4.** Reuse `ddr4-mig` + `AxiAdapter` behind a new crate `crates/emif-axi` (rules from the quoted limits: FIXED unsupported (M-Series: 'b00 reserved), unaligned address
   rule (Agilex 5 Table 13), narrow reads unsupported in lockstep, awlen 0..255 on the M-Series; 256-bit data on Agilex 5 = a 256-bit view of the 512-bit adapter (x32 BL8 = 32-byte word: either a width
   converter or an x32 lane count in `ddr4-mig-carc`; the first is cheaper); calibration-complete as reset (`s0_axi4_reset_n`); the AXI4-Lite sideband `s0_axi4lite_*` (32-bit aligned only). First: extend
   `tools/memshell/ports_altera.py` with the pins and clocks the guide names (`mem_0_*`, `ref_clk`, `oct_rzqin_0`, `core_init_n`), then `gen_shell.py agilex5_ddr4 | agilex7m_ddr4`, a monitor, faults, `tb_*.sv`, `run_all.sh`.
   NOTE `AxiAdapter` implements FIXED; the M-Series does not support it: decide (guide silent) between "treated as INCR like PG353" and "protocol violation reported" and write it as "defined here".
3. **Agilex 7 F/I-Series EMIF, DDR4:** new Avalon-MM front end (`ctrl_amm_*` -> `app_*`: `amm_ready`, `amm_read`, `amm_write`, `amm_address`, `amm_burstcount`, `amm_byteenable`, `amm_readdatavalid`; the
   `crates/avalon` crate has the Avalon-MM rules/checker to reuse) + `ctrl_ecc_*` reporting + `local_cal_success`. Same bar.
5. **DDR5 / LPDDR4 / LPDDR5 controllers** on `crates/dfi-phy` (DDR5, LPDDR5, LPDDR6 PHYs exist; no controller crate does): each needs the JEDEC command encoding (device crates `ddr5`, `lpddr4`, `lpddr5`),
   timing from the device models' `DramParams`-like tables, init/MRS scripts, refresh, ZQ/training handshakes, a checker and a Carcilator E2E against the existing device models. Largest item by far.
6. For every shell: mutation to zero unexplained (workers <= 8, delete `/mnt/bulk/carc-target/memshell-mut*` after each round), version history, compliance map.

## Step 1 closed (lane versal2, 2026-12-08)

* `chk.rs` mutation: 523 mutants, 412 killed, 15 do not compile, 96 survivors closed (60 killed by `tests/monitor_regs.rs` / `monitor_regs2.rs`, 36 equivalent with written arguments): `versal-ddr4-mutation-report.md`, rows in `versal-ddr4-mutation-results/`.
  The old `267 &&->||` survivor was a real gap (bvalid or bready alone counted as a B handshake): killed. A debug-only overflow in `tests/common/mod.rs` (`i as u8 * 7`) was fixed first (the false-kill trap; baseline now green in debug and release).
* `tools/memshell/run_all.sh` rerun on the final `chk.rs`: results in `versal-ddr4-e2e-results.txt` (see the commit).

## Step 4 DONE: PG313 user refresh port (crate `versal-uref`, `docs/design/versal-uref-shell.md`, `versal-uref-rules.md`)

* Shell `ddrmc_uref` generated by `tools/memshell/gen_shell.py versal_noc_uref` (8 ports = Table 14 for 2 channels x 1 controller), checked by `tools/memshell/check_uref_ports.py` straight from the PG313 text extract (0 differences, self-test 5 damages).
* Model + monitor with rules UR-1..13 (negative / at-limit / ps-exact tests in `tests/rules.rs`), 13 faults each caught by exactly its rule (`tests/faults.rs`), DRAM data path against the DDR4 device model (`tests/dram.rs`, `Controller::internal_refresh` added to `ddr4-mig`, default unchanged),
  Carcilator E2E `tools/memshell/run_uref.sh <scratch>` (34 runs: clean + 13 faults + 20 seeds; SV reference `rtl/versal_uref/tb_uref.sv`), mutation of its monitor 0 unexplained (`versal-uref-mutation-report.md`).
* NOT defined by PG313 (recorded, not modelled): the NoC data path (NMU/NSU ports are the AXI NoC IP's); the address / width of `DDRMC_MAIN.reg_config1` (the register is a script inside the foreign core: `ref_en_0/1`, `ref_mode`); `mc_clk` period (3000 ps here); the REF scheduling latency (tREFI/4 limit
  "defined here", UR-11); whether `ref_usr_port_available/cal_done` is one port or two (taken as two); balance of requests across ranks (Note 6) and the 3DS all-ranks rule (Note 4) need the rank population; per-bank LPDDR4 (Note 3), `block_periodic_cal_*` / ZQ (Note 8).
* Known limits: the DRAM behind the refresh is one rank (the MIG controller refreshes all its ranks per request); channel 1 and ranks 1..3 are counted by the monitor but have no DRAM; UR-5/6/10/11/12 are not on the ports, so the SV reference cannot see them (only the Rust monitor in the foreign core).
* Resume ideas: per-rank refresh in `ddr4-mig` (a rank mask on `AppIn::ref_req`) would let a 4-rank DRAM sit behind the 4 request bits; a register-bus model once AM012 gives the `DDRMC_MAIN` address.
