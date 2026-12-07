<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. -->
# Intel F-tile Avalon-ST IP for PCI Express shell (`ftile-carc`, `ftile-axis`)

A user design that instantiates Intel's F-Tile Avalon-ST IP for PCI Express (Agilex 7) runs unmodified under Carcilator: `tools/ftile/gen_shell.py` writes a module with the IP's name and
exactly its ports (`docs/ref/intel_ftile_ports.md`, generated from the guide's tables by `tools/ftile/ports.py`), and the foreign module `ftile_carc::FtileCore` is the IP behind them.

Source: Intel/Altera 683140, UG-20331, document version 2026.10.08 (Quartus Prime 25.3), `/root/hw-specs/vendor/altera-agilex/F-Tile-Avalon-ST-IP-for-PCIe-UG-683140.pdf`, text copy
`/mnt/ssd/carc-models-specs/vendor-new/F-Tile-Avalon-ST-IP-for-PCIe-UG-683140.txt`. One revision of the guide is on disk; its own revision history (2021.08.27 initial release to 2026.10.08) is
summarised below.

## Relationship to the P-tile shell

The F-tile's Avalon-ST interface is the P-tile's (guide Tbl 5-6 / 5-8: per segment a 32-bit prefix, a 128-bit header with DW0 in [127:96], 256 bits of data, `sop` / `eop` / `valid`, TX readyLatency
three, RX readyLatency 27; `tx_cdts_limit` credit limits; `tl_cfg` configuration output, Tbl 3-14, bit for bit the P-tile's Tbl 74; the FLR, CII, hot plug, parity and TLP Bypass interfaces). So `ftile-carc`
is the P-tile shell core (the pcie4 transaction core behind `ptile_carc::bridge`) with the F-tile's own checker and port set, and `rtl/ftile_*` are generated from `rtl/ptile_*` (`tools/ftile/mk_ftile_ref.py`).
What the F-tile guide changes, found by reading its text against the P-tile's, is in `docs/ref/intel_ftile_ports.md` ("Differences from the P-tile") and `docs/ref/intel_ftile_rules.md`:

* ports: `refclk0..3` (by mode), `pcie_systempll_clk`, `p#_hip_reconfig_clk`, the optional `xcvr_reconfig_*` (generated with `phy_reconfig_enabled`), `p#_` prefix of the VF error user inputs,
  `cpl_timeout_o` only, `p#_hip_reconfig_*` without `_i` / `_o`;
* modes (Tbl 3-1): x16, x8, x4 (new: Topologies H, R, Q), 2x8, 4x4; roles per topology; TLP Bypass topologies of Tbl 4-26 (no UP/EP, EP/UP instead); Lite space at 0x14190 / 0x14194;
* no Strip ECRC (FT-BP-06 removed), `rx_st_tlp_abort_o` never asserted;
* two rules the F-tile text has and the P-tile's catalogue does not: FT-FR-11 (`tx_st_hdr_i[127]` = 0) and FT-FL-09 (`flr_completed_vf_i` pulses 4 clocks apart); the FLR time limit (FT-FL-01 / 06) is
  PCIe Base 6.0 6.6.2, the guide gives none.

## Rules, checker, tests

89 rules `FT-*` (`docs/ref/intel_ftile_rules.md`, `crates/ftile-axis/src/check.rs`), each citing the guide's table / figure or heading (the guide's chapter 5 headings are unnumbered) or the PCIe Base clause.
`tests/rules_gate.rs` ties the document, the catalogue and one negative per rule together and checks that each negative fires exactly its rule (fault isolation) at every Base revision (`spec_rev`);
`tests/boundary.rs` and `tests/pins.rs` pin every constant from both sides (at-limit tests); `tests/kat.rs` the codecs. Version history of every rule: `docs/ref/pcie-versions.md` (crate `pcie-rev`, FT rules
added to `tools/pcie-rev/{ids.txt,spec.py,anchors.py}`).

## Gaps (recorded so nothing is claimed)

* The 2x4 bifurcation (Topology J) and Gen3 x16 with a 256-bit single segment; PTM, PRS, VirtIO and the VF error flags are documented only (the shell ties them off, like the P-tile's).
* `hip_reconfig` reads of an Endpoint's configuration space (EP: tied; Root Port / TLP Bypass: served); the Hard IP reconfiguration register map beyond the Lite space.
* Table 5-20 prints `cii_vf_num_o[6:0]`, Fig. 5-1 `[10:0]`: the shell follows the figure (11 bits); Fig. 5-1 draws `refclk[3:0]`, Tbl 5-3 refclk0..3: the shell follows the table.
* The Appendix C forwarding table is taken to be the P-tile / R-tile one (`docs/ref/intel_bypass_forwarding.md`); it was not re-extracted from the F-tile text.

## UG-20331 revision history that touches the modelled behaviour

2021.08.27 initial release (IP 2.0.0); 2021.10.22 RX Flow Control description updated, the "Credit Advertised by F-Tile PCIe Hard IP" table and the 10-bit Tag Support interface added;
2021.12.17 TLP Bypass Mode section added; 2022.04.04 Avalon-MM usage for TLP Bypass; 2022.07.14 Hard IP Reconfiguration Interface; 2022.10.04 / 2023.10.11 Configuration Modes (Topologies, Q);
2023.04.27 `i_gpio_perst#_n` note; 2024.05.15 `p#_surprise_down_err_o` direction corrected, Hard IP Status table; 2024.08.19 Topology H / R, Gen4 x4 Root Port; 2025.10.16 VF to PF mapping limitations
removed, SR-IOV address table updated, CII and VirtIO signal tables; 2026.02.11 / 2026.09.02 / 2026.10.08 Hard IP reconfiguration and MSI figure updates.

## Run

`tools/ftile/test.sh` (unit level), `tools/ftile/prebuild.sh <scratch>` then `SKIP_BUILD=1 tools/ftile/run_all.sh <scratch>` (Carcilator end-to-end: pio_smoke, dma_e2e, MSI / MSI-X, FLR, SR-IOV, CII,
bifurcation, Root Port, TLP Bypass, parity, with TX jitter and RX readyLatency extremes; fault runs by rule ID).
