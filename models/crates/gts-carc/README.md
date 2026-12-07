<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. -->
# gts-carc

The Intel GTS AXI Streaming IP for PCI Express shell (`docs/ref/intel_gts_ports.md`) as a Carcilator foreign module, `gts_carc::GtsCore`, on the pcie4 transaction core through
`ptile_carc::bridge::Bridge`. `tools/gts/gen_shell.py` writes the shell module with the IP's name and exactly its ports for the mode (`g4x8`, `g4x4`, `g3x8`, `g3x4`; Endpoint, inline header, port 0).
See `docs/design/gts-shell.md`.

* `src/core.rs`: `GtsCore::tick`, one call per `p0_axi_st_clk` edge: the AXI4-Stream inline-header TLP stream (`gts_axis::pack` / `Unpacker`), the transmit flow control credit interface, the FLR
  interfaces, the AXI4-Lite CSR responder serving the PF 0 configuration space in the guide's layout, the control shadow interface, the status and reset handshake outputs.
* Plusargs: everything `pcie4_carc::build_core` reads plus `+GTS_CHECK` (the checker `gts-axis`, rules `docs/ref/intel_gts_rules.md`), `+GTS_INFER_WARN`, `+GTS_TX_STALL=<period>,<low>`,
  `+GTS_RX_GAP=<period>,<low>`, `+GTS_TRACE`, `+GTS_FLR_LIMIT`.
* Build / run: `tools/gts/build.sh <config.json> <out dir>`, `tools/gts/prebuild.sh` + `tools/gts/run_all.sh <scratch>`, `tools/gts/sweep.sh <scratch> 20`; unit tests `tools/gts/test.sh`.
