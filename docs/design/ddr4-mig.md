# The MIG-shaped DDR4 memory interface: controller, DFI, PHY, devices (PLAN.md D1/D2/D4)

Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.

A user design that instantiates AMD's DDR4 SDRAM IP (PG150, UltraScale+) runs under Carcilator with no vendor simulation
model: the shell `ddr4_0` (generated, port-exact, `docs/ref/mig_ddr4_ports.md`) contains our controller, our DFI PHY and,
on the pins, our DDR4 device models. Everything is written from the public specifications and from port lists read in
Vivado; no vendor RTL or model is read, copied or run.

## Layers (D1)

```
user RTL -- app_* / AXI4 --> ddr4_mig_mc / ddr4_mig_axi_mc   (crate ddr4-mig, foreign, clocked ui_clk)
                                  | DFI 4.0, 1:4 (docs/ref/dfi)
                             ddr4_dfi_phy   = DfiPhy (pins)  or  DfiMem (+DDR4_PATH=fast)   (crate ddr4-dfi, foreign)
                                  | DDR4 pins (JESD79-4C)
                             ddr4_comp x lanes (crate ddr4 via ddr4-carc, the device model + timing checker)
```

A user with his own controller attaches at DFI: `rtl/ddr4_mig/ddr4_mig_cores.sv` module `ddr4_dfi_phy` (DFI ports in the
`DFI_C2P/DFI_P2C` bundle of `ddr4_dfi.svh`, DRAM pins out, `dfi_clk` generated inside). A user whose RTL is a controller
attaches at the pins with `ddr4_comp` (docs/design/ddr4.md).

## Fast path and composed path (D2)

Both are selected at run time by `+DDR4_PATH=fast`: the same DFI bundle, the same controller, the same DFI checker.

* Composed: `DfiPhy` turns DFI cycles into pin events (CK, command at tIS = tCK/2, write DQS/DQ with preamble and postamble,
  read capture) for the 8 or 9 `ddr4_comp` devices on the shell's pins; the devices check every JESD79-4C rule.
* Fast: `DfiMem` decodes the commands off the DFI bus, keeps open rows and a sparse store and returns read data with the
  PHY's exact latency (`dfi_rddata_en + tphy_rdlat`). No CK, no pin activity: the shell only toggles `dfi_clk`.
* Proof they agree: `crates/ddr4-dfi/tests/diff.rs` (random legal DFI traffic at ratios 1:1, 1:2, 1:4: identical read data at
  identical DFI phase slots, 0 DFI and 0 device violations) and the Carcilator runs (identical results and identical ui cycle
  counts on both paths).

## DFI timing convention of the model (docs/ref/dfi/README.md; the DFI PDF is login-gated, see there)

`tctrl_delay = R` memory clocks, `tphy_wrlat = CWL + AL`, `tphy_wrdata = 0`, `trddata_en = CL + AL`, `tphy_rdlat = 2R`.
Cycle semantics: the controller's signals of cycle n are latched by the PHY mid-cycle; the PHY's signals of cycle n are
what the pins delivered up to the start of cycle n and are registered on the falling `dfi_clk` edge so the controller
samples them at the end of the cycle (no zero-delay race between clocked foreign modules).

## Shell clocking

`ddr4_dfi_phy` generates the memory clock (period `TCK_PS`) and `ui_clk` = memory clock / 4; `c0_sys_clk_*` are accepted
and ignored (the board reference). `sys_rst` (active high) resets the controller; `ui_clk_sync_rst` is `sys_rst`
synchronised to `ui_clk` (4 stages). `RESET_PS` / `CKE_PS` shorten the DRAM power-up waits (200 us / 500 us) and must equal
the devices' `FAST_RESET_PS` / `FAST_CKE_PS`.

## Controller (crate `ddr4-mig`)

Request queue of 8, open-page policy with row hits first, one DRAM command per memory clock phase, every timing a
per-bank / bank-group / global ready time resolved by `ddr4` (`DramParams`), refresh every tREFI (PREA + REF), ZQCS every
`ZQ_EVERY` refreshes, user refresh / ZQ requests (`app_ref_req`, `app_zq_req`), write data FIFO of 8 words (data may precede
or follow its command), read data returned in request order (reorder buffer, deadlock-free), SECDED(72,64) for x72,
AXI4 slave adapter (FIXED/INCR/WRAP, 8..64 byte beats, strobes as byte masks).

Application rules `MIG-CMD-1, MIG-CMD-2, MIG-WR-1, MIG-WR-2, MIG-WR-3, MIG-WR-4, MIG-X-1, MIG-X-2` (docs/ref/mig_ddr4_ports.md, from PG150 v7.1) are checked in the controller foreign module.
`+MIG_NEG=<1..10>` shaves one controller timing value by one clock (the device must report that rule).

## Gates

| gate | command |
|---|---|
| DFI catalogue + negatives (31 rules) | `cargo test -p ddr4-dfi --test catalogue` |
| composed vs fast differential | `cargo test -p ddr4-dfi --test diff` |
| controller on both paths, ECC, AXI, injected bugs | `cargo test -p ddr4-mig --release` |
| ports of the six generated shells | `tools/mig/check_ports.py` (run by `tools/mig/run_all.sh`) |
| Carcilator E2E | `tools/mig/run_all.sh <scratch>` |

## Four-state (D4)

On the native interface: read data carries X from the device (never-written or corrupted cells) through `DfiPhy` / `DfiMem`, the controller and out on
`app_rd_data` / `s_axi_rdata`; the application's write data X bits (native interface) travel to the DRAM pins as X. An X or Z on a control
input is never read as 0: on the application interface it is reported as `MIG-X-1` and the request is not issued, on the DFI
control bundle the phase is deselected and `DFI-X-1` is reported. On the AXI4 slave an X or Z on a valid / ready, or on the fields of a
valid channel (address, id, len, size, burst, `wstrb`, `wlast`), is reported as `MIG-X-2` and the channel is treated as idle for that
cycle; unknown `s_axi_wdata` bits are carried (to the DRAM pins as X, read back as X on `s_axi_rdata`) and are not an error.
E2E: `tb_mig_axi.sv` `+MISUSE=1..5` (fault runs) and `+XDATA=1` (carry). Never-written cells read X on both paths
(`+DDR4_UNINIT=x|zero|<hex>`, default X, applies to the devices and to the fast path alike).

## Known gaps

* **DFI spec not on disk**: the DFI PDF is login-gated (ddr-phy.org account); nothing could be downloaded. docs/ref/dfi/ has no
  section citations, its rule set (31) is written from public DFI 4.0/5.x knowledge and marked `[verify]`; the owner must supply the PDF
  at `/mnt/ssd/carc-models-specs/dfi/` to close it. Single rank, no 3DS, no DBI/CRC/parity movement, instant-success training only
  (no real leveling at the pins).
* PG150: read from the public v7.1 PDF (2015) at `/mnt/ssd/carc-models-specs/pg150/`; the current 1.4 guide on docs.amd.com could
  not be read (JavaScript site). The AXI4 slave details and the ECC / AXI4-Lite control registers are `[verify]`/`[newer?]` rows; the
  control port is a stub. `app_autoprecharge` (a Vivado option, absent in the generated configurations) is not modelled.
* ECC `wr_bytes` read-modify-write serializes the interface while it runs (`app_rdy` low). AXI writes with partial strobes on the x72
  channel become `wr_bytes`.
* `MIG-X-2` gating ("the channel is treated as idle for the cycle") lives in the Carcilator glue (`ddr4-mig-carc`); the Rust tests assert the
  report and the carry of `s_axi_wdata` unknowns through `AxiAdapter`, the Carcilator runs (`+MISUSE=1..5`) assert the report, but nothing
  asserts the channel really stays idle (a run that loses a handshake to an X ends by the testbench's own misuse timer, not by a check).
* The x16-part (`mig_x64_x16part`) and single-ended-clock (`mig_x64_se`) configurations are port-checked but not simulated with x16
  devices.
* `ddr4_dfi_phy` (the attach-at-DFI shell) is exercised only through our own controller; no third-party controller has driven it.
