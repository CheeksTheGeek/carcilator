# PCIe transaction-level shell: `pcie4_uscale_plus`-shaped (PLAN.md section 5.2)

Proprietary (owner, 2026-11-26), built on the Rust pcieVhost (PLAN.md section 7 working rule).

## What it is for

A user's FPGA endpoint design instantiates AMD's UltraScale+ Integrated Block for PCI Express (`pcie4_uscale_plus`, PG213)
under a module name the user chose in Vivado (e.g. `pcie4_uscale_plus_0`) and talks to it through four AXI4-Stream interfaces
(CQ/CC/RQ/RC) plus configuration/status/interrupt ports. In RTL simulation that IP needs AMD's encrypted model, which
Carcilator cannot run. This shell is a drop-in replacement: same module name, same 137 ports and widths, same descriptor
formats and handshake rules; behind it, a Rust PCIe endpoint (the hard block's PL/DL/TL) linked to a Rust root complex that
runs the user's host program. Driver-level tests of the user's RTL then run in Carcilator at full speed.

## Ground truth

* Ports and widths: `docs/ref/pcie4_uscale_plus_ports.md`, generated from the Vivado 2025.2 IP at 64/128/256/512 bits
  (`tools/pcie4_ports.sh`). Only `{s,m}_axis_{cq,cc,rq,rc}_{tdata,tkeep,tuser}` and the serial lanes change with width.
* Descriptor formats and rules: `docs/ref/pg213-axis.md` (cited; where it disagrees with the port table, the table wins).
* Behaviour: written from scratch from the PG213 descriptor/handshake rules and the PCIe protocol the Rust pcieVhost already
  implements (no vendor simulation model is used or needed). Verified by the independent checks in Gates.

## Decisions

**TL1. Shell generation.** `tools/pcie4/gen_shell.py <user .xci>` reads the user's IP configuration (module name, AXI width,
link width/speed, `axisten_freq`, PF0 IDs and BAR sizes, alignment modes, straddle options, tag mode) and writes
`<module_name>.sv`: a module with the IP's exact name and port list for that width, containing (a) the user clock and reset
generation in SV (`user_clk` free-running at `axisten_freq`, `user_reset` high until the model's link-up, `user_lnk_up`), and
(b) one Carcilator foreign module `Pcie4Core` (crate `pcie4-carc`) clocked on `user_clk`, with the configuration as
parameters. Ports the model does not drive are tied to their reset values; inputs it does not read are documented as such.

**TL2. Inside the foreign module: two pcieVhost engines, no SV between them.** Node 1 is the endpoint (the hard block),
node 0 the root complex running the user's host program (a Rust `async` program, the scenario API: enumeration config
accesses, memory reads/writes, MSI/MSI-X reception, completions to the endpoint's requests). The lanes between them are a
Rust array exchanged each symbol clock: the composed path of D2, proven lane-exact by G3. A fast path (the root complex
injecting TLPs straight into the endpoint TL, no DL/PL) comes second, differential-tested against the composed path.

**TL3. Clock ratio.** One engine `clock` is one symbol per lane. Per `user_clk` the core steps both engines
`ratio = link bytes/s / (axi bytes per beat x user_clk)` symbol clocks (Gen3 x16 at 250 MHz / 512 bits: 1 GB/s x 16 lanes /
(64 B x 250 MHz) = 1, accumulated fractionally so any configuration's throughput matches the hard block's). The AXI side moves
at most one beat per interface per `user_clk`.

**TL4. Endpoint engine in pass-through mode.** Engine changes (all C-faithful defaults unchanged, new options only):
* split `CONFIG_DISABLE_MEM` into `CONFIG_DISABLE_MEM_SERVICE` (memory/IO/messages to the callback, no internal RAM, no
  auto-completion) and keep config space in the model (it owns enumeration: the IDs, BARs and capabilities from the `.xci`);
* `send_raw_tlp(header: &[u32], payload: &[u8], queue)` and `send_raw_tlp_q` (the survey's minimal design: framing, seq,
  ECRC/LCRC, credit stall, replay, all through the existing `tlp_issue` path);
* receive credits returned by consumption, not by the timer: `consume_credits(fc_type, hdr, data)` called when the RTL takes a
  CQ beat with `tlast` (P/NP/Cpl by TLP type), the periodic `update_consumed_fc` timer disabled in this mode; NP requests are
  additionally gated by `pcie_cq_np_req` exactly as PG213 section 4 describes;
* the received-TLP callback delivers header and payload as DWs (no frame bytes) to the shell.

**TL5. AXI adapters (one module each, pure, unit-tested against PG213 tables).** CQ: TLP -> descriptor + payload beats
(alignment mode, `first_be`/`last_be`, BAR ID/aperture from the model's BAR decode, target function, 512-bit straddle when
enabled), driven only while `m_axis_cq_tready`. CC: beats -> descriptor -> completion TLP (`send_raw_tlp`), `s_axis_cc_tready`
from the engine's TX credit/queue state. RQ: beats -> request TLP; tag management per `axisten_if_enable_client_tag` (client
tags taken from the descriptor; core tags allocated and reported on `pcie_rq_tag*`), `pcie_rq_seq_num*` reported. RC: completion
TLP -> descriptor + beats (error codes, byte count, request-completed bit), 512-bit RC straddle (2 or 4 TLPs) when enabled.

**TL6. Configuration/status ports.** `cfg_max_payload`, `cfg_max_read_req`, `cfg_function_status`, `cfg_negotiated_width`,
`cfg_current_speed`, `cfg_phy_link_status` follow the model's config space and LTSSM; `cfg_mgmt_*` reads/writes the model's
config space; `cfg_interrupt_msi*`/`msix*`/INTx send the corresponding Msg/MWr TLPs from the endpoint engine. Everything
else is tied off at its documented reset value, and the shell's header lists each tied-off port.

**TL7. Four-state.** An X/Z on any AXI input while `tvalid` is high, or on `tvalid` itself, is a reported protocol error with
the port, cycle and bit (D4), never silently 0.

## Gates

* KAT-TL: every descriptor field encode/decode against the PG213 tables, every width, both alignment modes.
* CHK-TL: a from-scratch AXI4-Stream protocol checker for all four interfaces (every PG213 handshake, ordering, tkeep/tlast,
  straddle and discontinue rule, as executable assertions) runs on every shell test; any violation by the shell or by the user's
  RTL is reported with the rule, cycle and beat.
* G-TL (end to end): Rust root-complex programs drive enumeration, PIO memory reads/writes of every length and alignment, DMA
  (RQ/RC) in both tag modes and MSI/MSI-X against a reference endpoint written in SystemVerilog (a PIO + DMA engine on the
  CQ/CC/RQ/RC ports), run under Carcilator; every transfer is checked byte for byte by the root-complex program's scoreboard,
  over the composed path whose lane engine is G3-exact against the C oracle.
* G3 stays green: none of TL4's options changes a default.

## Order

1. Engine TL4 changes + KATs (no scenario change; G3 re-run).
2. `pcie4-carc` core with the 64-bit adapters, shell generator, PIO-like Rust root-complex program; G-TL at 64 bits.
3. 128/256-bit, then 512-bit with straddle; RQ/RC with both tag modes; interrupts; `cfg_mgmt`.
4. The fast path (TL2) and its differential harness against the composed path.
