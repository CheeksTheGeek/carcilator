<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. -->
# ftile-carc

The Intel F-tile Avalon-ST IP for PCI Express shell (`docs/ref/intel_ftile_ports.md`) as a Carcilator foreign module, `ftile_carc::FtileCore`, built on the pcie4 transaction core through
`ptile_carc::bridge::Bridge` (the F-tile's Avalon-ST interface is the P-tile's: see `docs/design/ftile-shell.md`). `tools/ftile/gen_shell.py` writes the shell module with the IP's name and exactly its
ports for the mode (x16, x8, x4, 2x8, 4x4; Endpoint, Root Port, TLP Bypass Upstream / Downstream).

* Plusargs: everything `pcie4_carc::build_core` reads plus `+FTILE_CHECK` (the checker `ftile-axis`, rules `docs/ref/intel_ftile_rules.md`), `+FTILE_INFER_WARN`, `+FTILE_RX_LAT`, `+FTILE_TX_STALL=<period>,<low>`,
  `+FTILE_TRACE`, `+FTILE_FLR_LIMIT`, `+FTILE_PARTNER_CREDITS=small`.
* Build / run: `tools/ftile/build.sh <config.json> <out dir>`, `tools/ftile/prebuild.sh` + `tools/ftile/run_all.sh <scratch>`, `tools/ftile/sweep.sh ftile <scratch> 20`; unit tests `tools/ftile/test.sh`.
* Gaps: `docs/design/ftile-shell.md`.
