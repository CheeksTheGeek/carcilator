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
4. **PG313 Versal NoC DDRMC user refresh port:** `ref_rank_en_*[3:0]` / `ref_ack_*` / `ref_usr_port_available` / `ref_usr_port_cal_done` (Table 14) on top of the MIG controller's user refresh (`app_ref_req`
   refreshes every rank in series, tRFC/2 apart); refresh internal until `DDRMC_MAIN.reg_config1` switches to user mode (a register model is needed: the PS register block is not in PG313's tables, read AM012 first).
5. **DDR5 / LPDDR4 / LPDDR5 controllers** on `crates/dfi-phy` (DDR5, LPDDR5, LPDDR6 PHYs exist; no controller crate does): each needs the JEDEC command encoding (device crates `ddr5`, `lpddr4`, `lpddr5`),
   timing from the device models' `DramParams`-like tables, init/MRS scripts, refresh, ZQ/training handshakes, a checker and a Carcilator E2E against the existing device models. Largest item by far.
6. For every shell: mutation to zero unexplained (workers <= 8, delete `/mnt/bulk/carc-target/memshell-mut*` after each round), version history, compliance map.

## Open items of step 1 (resume HERE first)

* E2E on the FINAL chk.rs: the last edits of `chk.rs` (response-rule fallback, literal-burst hypothesis for error words) passed `cargo test -p versal-ddr4` (faults 25/25, clean, monitor tests) but the
  Carcilator gate was last run (ALL PASS, 51 runs, docs/ref/memshell/versal-ddr4-e2e-results.txt) on the previous chk.rs. Rerun: `CARC_TAG=memshell tools/memshell/run_all.sh /mnt/bulk/carc-scratch-models/memshell`
  (build ~7 min incremental, gate ~10 min; it rebuilds when `v1/obj/Vtb` is missing; a build may still be running from this lane: check `v1.build.log` for `done 0`).
* Mutation of `chk.rs` (final code, 748 lines): partial run `docs/ref/memshell/versal-ddr4-mutation-partial.tsv` = 142 of ~484 mutants (127 killed, 9 do not compile, 6 survived). Resume:
  `MUT_CORES=.. CARGO_TARGET_DIR=/mnt/bulk/carc-target/memshell-mut python3 tools/mutate/mutate.py --pkg versal-ddr4 --files crates/versal-ddr4/src/chk.rs --region crates/versal-ddr4/src/chk.rs:241-748:chk --workers 8 --cargo-args=--release --stage1 "chk.rs=clean,monitor,monitor_rules" --cap-as 8589934592 --out <tsv> --new-only <partial.tsv>`
  then close survivors with tests in `crates/versal-ddr4/tests/monitor_rules.rs` (hand-made pin sequences, helpers in `tests/common/mod.rs`) WITHOUT editing chk.rs (line numbers), write
  `docs/ref/memshell/versal-ddr4-mutation-report.md`. Known equivalent classes (argue in the report): counters only compared with 0 (`s.reads/rmws += 1 -> 2`), the `or_insert(([0;64],0))` literals of
  the literal-burst shadow (unknown bytes read as 0 either way), `343` hypothesis-constant mutants (an alt poison that predicts the clean word cannot fit a mismatch), `420 ==->!=` (both arms give V4-DEC-1).
* The ECC register file mutation is done (docs/ref/memshell/versal-ddr4-ecc-mutation-report.md).
* Delete `/mnt/bulk/carc-scratch-models/memshell` and `/mnt/bulk/carc-target/memshell*` when finished.

* Mutation of `crates/versal-ddr4/src/chk.rs` and of `crates/versal-ddr4-ecc/src/lib.rs` (the old 156/7 report is stale after V4-ECC-10/11): see docs/ref/memshell/versal-ddr4-mutation-report.md if present, else not run.
