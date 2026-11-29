<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. -->
# ptile-carc

The Intel P-tile Avalon-ST IP for PCI Express shell (`docs/ref/intel_ptile_ports.md`) as a Carcilator foreign module,
`ptile_carc::PtileCore`, built on the pcie4 transaction core (`pcie4_carc::core::Core`: the endpoint engine linked to a root complex
running the host program, composed or fast path). A user design that instantiates the P-tile IP runs under Carcilator with no
vendor model; `tools/ptile/gen_shell.py` writes the shell module with the IP's name and exactly its ports.

* `src/core.rs`: `PtileCore::tick`, one call per `coreclkout_hip` edge. The application's Avalon-ST TX cycles are parsed into TLPs (by the
  checker, `ptile-axis`), converted to CC (completions) or RQ (requests) items for the inner core; the inner core's CQ / RC beats become
  TLPs again and are laid onto the RX segments by `ptile_axis::Packer`, throttled by the application's `rx_st_ready_i` with a readyLatency
  (default 27, `+PTILE_RX_LAT=0..27`). `tx_st_ready_o` is low while the link is down, while the shell's queue is full
  (`+PTILE_TX_STALL=<period>,<low>` adds backpressure). `tx_cdts_limit_o` is the engine's absolute transmit flow-control limit (the
  partner's UpdateFC counts) as a TDM stream. `tl_cfg_*` is the endpoint's configuration space (MPS, MRRS, bus-master, MSI address, data,
  enable, MSI-X enable/mask, link speed/width) in the guide's multiplexing (Tbl 74); INTx is `app_int_i[0]` -> `cfg_interrupt_int` of the inner
  core; FLR is `flr_rcvd_pf_o[0]` held until `flr_completed_pf_i[0]`.
* `src/conv.rs`: TLP <-> PG213 item conversions. `src/lib.rs`: the `Foreign` glue (ports by name, 4-state checks, outputs).
* Plusargs: everything `pcie4_carc::build_core` reads (`+PCIE4_HOST=<program>`, `+PCIE4_PATH=fast|composed`, link options) plus
  `+PTILE_CHECK`, `+PTILE_INFER_WARN`, `+PTILE_RX_LAT`, `+PTILE_TX_STALL`. A run prints `PTILE-CHK: PASS (...)` or stops with
  `PCIE4: FAIL (PTILE-CHK <rule>, instance ...)`.
* Build / run: `tools/ptile/build.sh <config.json> <out dir>`, `tools/ptile/run_all.sh <scratch>`; unit tests `tools/ptile/test.sh`.

## Gaps

* One physical function, no SR-IOV; TLP prefixes are accepted and dropped; 10-bit tags are stripped and restored by the bridge (`src/bridge.rs`, shared with
  `rtile-carc`); messages from the application other than what an RQ descriptor can carry are refused; the RX flow control interface (`rx_buffer_limit_i`)
  is taken as an unlimited application buffer; hard-IP reconfiguration, completion timeout, hot plug, CII, PRS, power-management and error interfaces are tied
  off (see the header of a generated shell).
* The LTSSM output is `S_L0` (0x11) once the link is up and a coarse code before; TLPs are delivered with TD/EP bits of the CQ descriptor (not carried by it) cleared.
* Requests are delivered one TLP per segment slot sequence; the `empty` value of a TLP without payload is 7 (`[I]`).
* `+PTILE_TRACE` logs every TLP at the Avalon-ST boundary (cycle, CQ/RC item or TX TLP, header, data) and the FLR handshake; `src/programs.rs` has the host programs
  `ptile_intx`, `ptile_flr`, `ptile_msi`, `ptile_msi_off`, `ptile_msix_vec`, `ptile_tag10` (also used by `rtile-carc`).
