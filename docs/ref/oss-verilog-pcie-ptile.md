# alexforencich/verilog-pcie, DE10_Agilex example on the P-tile shell

Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.

Script: `tools/oss/verilog_pcie_ptile.sh`. Same pinned clone as `docs/ref/oss-verilog-pcie.md`
(`25156a9a162c41c60f11f41590c7d006d015ae5a`); nothing cloned is committed.

**Result: PASS** (`OSS verilog-pcie-ptile: PASS`; host program 14 checks, `PTILE-CHK: PASS (75 rules, 0 violations, 91 TLPs from the
application, 118 to it)`; 36 endpoint reads, 40 endpoint writes served). This is the Intel P-tile / Avalon-ST counterpart of the Alveo run:
`example/DE10_Agilex/fpga` (Agilex F-series, `fpga_24B`), Gen4 x16, two 256-bit segments, MSI-X table in the application (BAR4).

## What was inspected, what is unmodified

Inspected: `fpga_24B/Makefile` (a Quartus flow: only its `SYN_FILES` list is used), `rtl/fpga.v`, `ip/pcie.tcl` (read to write
`tools/oss/cfg/vpcie_de10.json`: IDs 1234:0001, subsystem vendor 0x1172, class 0xFF0000, BAR0/BAR2 16 MB and BAR4 64 KB all 64-bit
prefetchable, MSI-X 32 vectors with table and PBA in BAR4 at 0 / 0x1000, MSI 1 vector), `rtl/common/example_core_pcie_ptile.v`. The
design is unmodified. Its two vendor IPs are replaced at the instantiation boundary:

* `pcie` (the P-tile system): `tools/oss/gen_ptile_adapter.py` writes a module `pcie` with exactly the ports `fpga.v` connects (read from
  the instance: lanes as `rx_n_in0`..`rx_n_in15`, `refclk0`/`refclk1`, `p0_*`) around the generated shell (`tools/ptile/gen_shell.py`);
* `reset_release` (Intel Reset Release IP, one output `ninit_done`): `tools/oss/rtl/reset_release.v`, high 50 ns then low.

No vendor simulation model or encrypted IP. The host program is `vpcie_alveo` unchanged: the two examples share `example_core`'s register
map and IDs.

## Failures and shell gaps found

| # | symptom | root cause | disposition |
|---|---|---|---|
| 1 | `PTILE-CHK PT-FR-01 ... tx_st_sop[0] asserted without valid[0]` at the first idle cycle after a TLP | `pcie_ptile_if_tx` keeps `sop` / `eop` of the last TLP high while `valid` is low. PT-FR-01's text (guide Tbl 52 / 56) is "sop and eop are meaningful only when valid is high": a cycle without valid ignores them; the checker reported them as a violation on TX. The design runs on the hardware | **checker bug, fixed**: `crates/ptile-axis/src/check.rs` reports PT-FR-01 only on RX (model-driven); test `tx_sop_eop_without_valid_are_ignored_rx_ones_are_not` (`tests/rules_gate.rs`), and the existing mutation (RX sop without valid) still fires |
| 2 | the design connects `p0_rx_st_tlp_abort_o`, `p0_rx_par_err_o`, `p0_tx_par_err_o` | shell gap: no optional RX-abort / parity groups | **closed**: `tools/ptile/gen_shell.py` options `rx_abort_ports` and `byte_parity_ports` (`tools/oss/cfg/vpcie_de10.json` sets both) generate the groups of `docs/ref/intel_ptile_ports.md` ("Optional interfaces"): `rx_st_tlp_abort_o` and the two parity-error outputs tied 0 (an abort happens in TLP Bypass mode only; the model has no parity error), `rx_st_{data,hdr,tlp_prfx}_par_o` generated in the shell as the XOR of each byte of the bus they cover ([I] even parity: the guide gives no polarity), `tx_st_*_par_i` not read (guide Tbl 56: the IP generates TX parity itself). Re-check `tools/ptile/check_ports.py` (samples `ptile_x16_opt`, `ptile_x8_parity`, 82 mutations caught incl. wrong-bus and tied parity); the adapter now connects the shell's ports instead of tying them. Run again: `OSS verilog-pcie-ptile: PASS` |
| 3 | the real system exports lanes one signal each (`rx_n_in0` ..) and `refclk0/1` | the shell has the guide's vector ports `rx_n_in[15:0]`, `refclk[1:0]` | handled by the adapter; the shell's names follow the guide and are right for a user who instantiates the IP's HDL wrapper |

Everything else (enumeration, BAR0/2/4, MSI-X table through the application, single and block DMA, immediate write, `tl_cfg`-driven payload
sizes, TX credits through `tx_cdts_limit`) ran without change. `pcie_ptile_cfg` reads `tl_cfg` (served by the shell) rather than
`cfg_mgmt`, so the PCI Express capability offset gap of the Alveo run does not arise here.

Carcilator flags as for the Alveo run: `--legacy-star-init --comb-nba-blocking -Wno-fatal` (the design's `always @*` blocks need the time-0
evaluation, see `docs/ref/oss-verilog-pcie.md`); `-Wno-MULTIDRIVEN` as the P-tile testbenches.
