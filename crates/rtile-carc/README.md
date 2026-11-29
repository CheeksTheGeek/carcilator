<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. -->
# rtile-carc

The Intel R-tile Avalon-ST IP for PCI Express shell (`docs/ref/intel_rtile_ports.md`) as a Carcilator foreign module, `rtile_carc::RtileCore`, on the pcie4
transaction core through `ptile_carc::bridge::Bridge`. `tools/rtile/gen_shell.py` writes the shell module with the IP's name and exactly its ports for the
mode (x8: one segment, x16: two, x16w: four); the application sees separate header / data / prefix valids per segment, the RX credit grants it must give
(`rx_st_*crdt_*`: the IP delivers a TLP only against granted credits), the TX credits the IP reports (`tx_st_*crdt_*`), `hip_reconfig` reads of the
configuration space, `app_int_i` / `app_int_ready_o`, `flr_*`. See `docs/design/rtile-shell.md`.

* Plusargs: everything `pcie4_carc::build_core` reads plus `+RTILE_CHECK`, `+RTILE_INFER_WARN`, `+RTILE_TX_STALL=<period>,<low>`, `+RTILE_TRACE`.
* Build / run: `tools/rtile/build.sh <config.json> <out dir>`, `tools/rtile/run_all.sh <scratch>`; unit tests `tools/rtile/test.sh`.
* Gaps: see `docs/design/rtile-shell.md` (CII, bifurcation, SR-IOV, parity, Gen5 as Gen4, prefix dropped).
