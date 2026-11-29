<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. -->
# Intel R-tile Avalon-ST IP for PCI Express: where the interface differs from P-tile

**Source document**: Intel/Altera 683501, "R-Tile Avalon Streaming IP for PCI Express User Guide", version 26.1.1, dated 2026-10-23
(HTML topics of https://docs.altera.com/r/docs/683501/; no PDF obtainable; local copy
`/mnt/ssd/carc-models-specs/intel-pcie/rtile-683501-26.1.1.txt`). No shell is built for the R-tile (it needs its own segment/credit
shapes, see `intel_ptile_rules.md` "R-tile deltas"); this file records the ports so one can be added. Names are the guide's; `X` = port
number 0..3 (`p0` x16 core, `p1` x8, `p2`/`p3` x4), `N` = segment 0..3. Everything not listed equals the P-tile (`intel_ptile_ports.md`)
apart from the `_o`/`_i` suffix conventions and the clock domain noted per row. Widths are for Port 0 1x16 double-width mode (Tbl 49-51).

| port | dir | width | source (683501 v26.1.1) | vs P-tile |
|---|---|---|---|---|
| `pX_rx_stN_data_o` | out | 256 (x4: 128) | 4.3.1.3 Tbl 56 | one 256-bit slice per segment instead of one wide bus |
| `pX_rx_stN_hdr_o` | out | 128 | Tbl 56 | |
| `pX_rx_stN_prefix_o` | out | 32 | Tbl 56 | named `prefix` (P-tile `tlp_prfx`) |
| `pX_rx_stN_sop_o`, `_eop_o` | out | 1 | Tbl 56 | per segment |
| `pX_rx_stN_dvalid_o`, `_hvalid_o`, `_pvalid_o` | out | 1 | Tbl 56 | **new**: data, header and prefix valid are separate |
| `pX_rx_stN_empty_o` | out | 3 | Tbl 56 | |
| `pX_rx_stN_bar_o` | out | 3 | Tbl 56 | named `bar` (P-tile `bar_range`) |
| `pX_rx_stN_pfnum_o`, `_vfnum_o`, `_vfactive_o` | out | 3, 11, 1 | Tbl 56 | |
| `pX_rx_stN_data_par_o`, `_hdr_par_o`, `_prefix_par_o` | out | 1 per 32 bits | Tbl 56 | parity: one bit per DW (P-tile: per byte) |
| `pX_rx_st_ready_i` | in | 1 | Tbl 56 | must be tied 1 |
| `pX_tx_stN_data_i`, `_hdr_i`, `_prefix_i` | in | 256, 128, 32 | 4.3.1.4 Tbl 58 | |
| `pX_tx_stN_sop_i` (N = 0, 2 only), `_eop_i` | in | 1 | Tbl 58 | sop only in segments 0 or 2 (x16) |
| `pX_tx_stN_dvalid_i`, `_hvalid_i`, `_pvalid_i` | in | 1 | Tbl 58 | **new** |
| `pX_tx_st_ready_o` | out | 1 | Tbl 58 | 16-cycle allowance |
| `pX_rx_st_hcrdt_update_i` / `_cnt_i` / `_init_i` / `_init_ack_o` | in/in/in/out | 3 / 6 / 3 / 3 | 4.3.1.2.4 Tbl 54 | **new**: replaces `rx_buffer_limit` |
| `pX_rx_st_dcrdt_update_i` / `_cnt_i` / `_init_i` / `_init_ack_o` | in/in/in/out | 3 / 12 / 3 / 3 | Tbl 54 | |
| `pX_tx_st_hcrdt_update_o` / `_cnt_o` / `_init_o` / `_init_ack_i` | out/out/out/in | 3 / 6 / 3 / 3 | 4.3.1.2.5 Tbl 55 | **new**: replaces `tx_cdts_limit` |
| `pX_tx_st_dcrdt_update_o` / `_cnt_o` / `_init_o` / `_init_ack_i` | out/out/out/in | 3 / 12 / 3 / 3 | Tbl 55 | |
| `coreclkout_hip` | out | 1 | 4.1.1 Tbl 46 | Gen3/4 250/275/300 MHz, Gen5 400..500 MHz |
| `slow_clk` | out | 1 | Tbl 46 | divide-by-2 or 4; interrupt, MSI-pending, PM and status ports run on it |
| `pX_reset_status_n_o`, `pX_slow_reset_status_n_o`, `pX_cold_perst_n_i`, `pX_warm_perst_n_i`, `pX_ip_rst_n_o`, `pin_perst_n_o` | | 1 | 4.1.2 Tbl 47 | per-controller cold/warm resets (new) |
| `pX_app_int_i[7:0]` / `pX_app_int_ready_o[7:0]` | in/out | 8 | 4.3.4.1 | **new** ready handshake; slow_clk |
| `pX_msi_pnd_func_i/_addr_i/_byte_i`, `pX_msi_pnd_ready_o` | in/in/in/out | 3/2/8/1 | 4.3.4.2 | ready handshake; Ports 0 and 1 only |
| `pX_link_up_o`, `pX_dl_up_o`, `pX_ltssm_state_delay_o[5:0]` | out | | 4.3.10 | LTSSM state is delayed |

Differences that matter for a shell: (1) no cumulative credit-limit bus: init/ack/update handshakes; (2) separate hdr/data/prefix valids
and up to four segments; (3) RX ready tied high; (4) **no `tl_cfg` bus**: the guide (4.3.8, Note) says the Configuration Intercept
Interface (`pX_cii_*`) replaces it, and the MSI capability is read through the Hard IP reconfiguration interface or CII (4.3.4.2); (5)
EP IDs are inserted by the IP. The R-tile guide has no port table for a "Hard IP status" beyond 4.3.10 and no cumulative-credit signal.
Open points (**I**) are the same as P-tile's, plus: the exact `hdr` field order when "PCIe Header format" is disabled (little endian,
Fig. 27, a bitmap), and the segment occupation of a TLP shorter than a segment on RX.
