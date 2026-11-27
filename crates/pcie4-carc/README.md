<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. -->
# pcie4-carc

The `pcie4_uscale_plus`-shaped transaction-level shell core (`docs/design/pcie-tl-shell.md`: TL1, TL2 composed path, TL3,
TL5 integration, TL6, TL7) as a Carcilator foreign module, `pcie4_carc::Pcie4Core`.

* `src/core.rs`: `Core::tick(&Inputs) -> Outputs`, one call per `user_clk` rising edge, no simulator dependency. Node 1 is the
  endpoint engine (pass-through + FC by consumption, config space from `cfgspace.rs`), node 0 the root complex running the
  host program; lanes exchanged as `pcievhost-scenarios` `bin/b2b.rs` does. CQ/CC/RQ/RC through the `pcie4-axis` packers,
  unpackers and (with `+PCIE4_CHECK`) the CHK-TL checker.
* `src/ep.rs`: the endpoint program and the core <-> engine mailbox. `src/host.rs`: the root-complex API (`cfg_read/write`,
  `enumerate`, `mem_read/write`, host memory, `wait_msi`, scoreboard). `src/programs.rs`: `pio_smoke`, `dma_e2e`, `rq_echo`,
  `enum_only` (`+PCIE4_HOST=<name>`).
* `src/lib.rs`: the `Foreign` glue (ports by name, TL7 X/Z checks, outputs).
* Shell: `tools/pcie4/gen_shell.py`; testbench: `tools/pcie4/gen_tb.py`; build: `tools/pcie4/build.sh`; everything:
  `tools/pcie4/run_all.sh <scratch> 64 128 256 512`; Rust-level tests: `tools/pcie4/test.sh`.

## Fast path (TL2, `+PCIE4_PATH=fast`)

`+PCIE4_PATH=composed` (default) is the path above. `fast` skips DL/PL: the host program's TLPs go straight to the endpoint's
transaction layer (the same `TlTlp` the TL callback produces) and the endpoint's TLPs (completions, DMA requests, MSI writes)
straight back; everything above (AXI adapters, CHK-TL, `cfg_mgmt`, host API, vfio_user) is shared code. `src/fast.rs`:

* latency `+PCIE4_FAST_LATENCY=<user_clk cycles>` (one way, may be fractional; default `1 / symbols-per-user_clk`, i.e. one engine
  symbol clock, see "Fast path timing"); throughput in bytes per `user_clk` per direction =
  symbols per `user_clk` x lanes (TL3: link width and speed), override `+PCIE4_FAST_BPC=<bytes>`; a TLP costs header + payload +
  8 bytes of framing, rounded up to whole symbol columns (lane count), and the next one starts when it has left the wire; a TLP
  is delivered in the `user_clk` cycle its last byte arrives (floor of send time + wire time + latency);
* credits (P/NP/Cpl header and data), `+PCIE4_FAST_CREDITS=ph,pd,nph,npd,cplh,cpld` = what the endpoint advertises (the host's
  sends wait), `+PCIE4_FAST_HOST_CREDITS=...` = what the host advertises (0 = infinite, the default, as the composed engines);
  receive credits return when the RTL takes the TLP's last beat (the composed path's consumption events), one latency later;
  `pcie_tfc_nph_av/npd_av` report the host-side pool;
* link-up `+PCIE4_FAST_LINKUP=<cycles>` after `sys_reset` release (default: the composed path's training time, see below); the endpoint's configuration space is the
  engine's (seeded by `cfgspace.rs`) without its link: Type-0 configuration requests are serviced there, completions made as
  the engine builds them. The run ends when the host program has ended and its last TLPs have been delivered (both paths).

### Fast path timing (calibration against the composed path)

Measured on the composed path (`tests/diff_paths.rs::measure_timing`, `MEASURE_FAST=1` for the fast path; TLP queued -> TLP
received, per direction): the composed path has no fixed link latency beyond serialization (the engines run inside the tick, no
DL/PL delay model): a TLP is received `ceil(wire bytes / lanes)` symbol columns after it was queued, i.e. 0-1 `user_clk`
at Gen3 x16 and 5-6 at Gen3 x1 for a 24-byte TLP; back-to-back TLPs sustain the link rate (3.7-3.95 B/`user_clk` at Gen3 x1,
14.7-15.7 at x4, 28-30 at x8, 47-56 at x16 against a nominal 63: whole-column rounding and framing). The old default (24
cycles per direction) made a polled read cost 48 cycles instead of ~2, so `pio_smoke` took 3-4x the composed cycles. Defaults now:

* throughput: symbols per `user_clk` x lanes bytes/cycle, a TLP rounded up to whole symbol columns (`lanes` bytes);
* latency: `LATENCY_SYMBOLS / symbols-per-user_clk` = 1 engine symbol clock (0.25 `user_clk` at Gen3/250 MHz); delivered in the
  cycle the last byte arrives, so a small TLP at Gen3 x16 is delivered the cycle it is sent and a round trip costs ~2 cycles as on
  the composed path; credit returns come `ceil(latency)` cycles later;
* link-up: the engines' training takes `1088 + 110 / lanes` symbol clocks from `sys_reset` release (measured x1 1198, x2 1143, x4 1111,
  x8 1102, x16 1095 over Gen1-4 and 62.5-500 MHz), so `round((1088 + 110/lanes) / symbols-per-user_clk) - 5` cycles (5 = the
  reset sequence and the core's counter);
* both paths run `END_DRAIN` = 512 `user_clk` after the host program ended (the composed path needs it to deliver the last TLPs;
  the fast path keeps the same minimum so a run ends alike on both).

Result (total `user_clk` cycles, fast/composed): `tests/diff_paths.rs` prints `CYCLES ...` for every differential run and
asserts [0.9, 1.1] (default timing only; the tight-credit/slow-link test changes the timing on purpose), and
`fast_default_timing_across_links` asserts the same for Gen1-4, 62.5-500 MHz, x1-x16 (`enum_only`, `pio_smoke`, `dma_e2e`).
Observed range 0.96-1.07. Not modelled (composed neither exposes them as latency): replay, ACK/NAK and UpdateFC DLLP timing.

D2 gate: `tests/diff_paths.rs` runs `pio_smoke`, `dma_e2e`, `rq_echo`, `enum_only` on both paths against the same Rust RTL
model (`rtl/pcie4_ref_ep`'s register map and DMA) and requires identical TLP sequences per direction (host sent, delivered to
CQ/RC, endpoint sent, host received; configuration traffic compared as its own sequence), identical host output lines and
host memory; `tools/pcie4/test.sh` also reruns `pio_rust`/`dma_rust` on the fast path (`PCIE4_TEST_PATH=fast`).
`PCIE4_PATH=fast tools/pcie4/run_all.sh <scratch> 64 512` runs the Carcilator tests on the fast path.

## QEMU as the host (`+PCIE4_HOST=vfio_user +PCIE4_VFIO_SOCK=<path>`)

`src/vfio.rs` replaces the Rust test program with a QEMU guest (PLAN.md D8, full system). The RC enumerates the endpoint
first (it owns the simulated BAR addresses), clears the command register and MSI enable, binds a `vfio-user` server on the
socket and serves it while the clocks run (bind happens after link-up and enumeration, so start QEMU once the socket exists).

* Config space: Type-0 CfgRd/CfgWr to the first 256 bytes (the rest reads 0: no extended capabilities); the BAR registers
  0x10..0x28 are emulated for the guest (sizing, written values) and never forwarded. MSI capability and Device Control writes
  are re-read so the bridge knows the MSI address/vector count and the MPS/MRRS the RC must honour.
* BAR region offset -> MRd/MWr at (simulated BAR base + offset); reads are deferred (`ReadStatus::Deferred` +
  `complete_read`) until the CplD returns.
* Endpoint DMA: MRd -> `Server::dma_read` of guest memory (guest physical = PCIe address), CplDs split by the usual host path;
  MWr -> `dma_write`; an MWr to the guest-programmed MSI address -> `Server::trigger(Msi, data & (2^MME-1))`.
* Client disconnect ends the run (`PCIE4: PASS (vfio_user: <n> checks)` if no check failed). The simulation sleeps in `poll`
  once the host has seen no TLP for 200 000 clocks. `PCIE4_VFIO_TRACE=1` (environment) logs every command and operation.
* The testbench's time limit is simulated time and runs while the guest boots: build with `TB_ARGS="--limit-ns 100000000"`.
* End to end: `tools/guest/run_rtl_drv_test.sh [widths]` (guest driver `carc_ref_drv`, `dma_timeout_s` module parameter).

## Behaviour notes

* TL3: symbol clocks per `user_clk` = per-lane symbol rate (GT/s x encoding / 8) / `user_clk` (Gen3 x16 at 250 MHz: 3.94),
  so lanes x symbols per cycle equals the hard block's link bytes per cycle. The design doc's example ratio (1 for Gen3
  x16/512) is the ratio of link to AXI throughput, not engine clocks per `user_clk`. The engines always train at 2.5 GT/s
  internally (8b/10b framing); only the clock ratio and `cfg_current_speed` follow the configured speed.
* Endpoint Type-0 configuration requests are serviced by the engine; their NP credits are returned from the engine's received
  count minus what the TL callback delivered. Everything else returns credits when the RTL takes the TLP's last beat.
* Requests that hit no enabled BAR: Unsupported Request completion (non-posted) or dropped (posted). Received messages are
  consumed by the core (the receive-message interface is off).
* CC and RQ share one transmit queue to the engine (`TX_DEPTH` TLPs); `tready` drops when it is full, and RQ `tready` also
  drops when core-managed tags run out (32 tags, 256 once the host enables extended tags).
* `pcie_rq_seq_num0` echoes posted RQ TLPs when the engine issues them; `pcie_rq_tag0` reports core-allocated tags in request
  order; at most one of each per cycle (the `*1` ports are tied 0).
* Straddle (from the `.xci`): CQ/RC straddled streams pack every TLP pending at the time into one stream; CC/RQ are decoded with
  `push_all`.
* The CHK-TL checker samples only while `user_reset` is low. TL7 X/Z checks also start at link-up; `tdata` is checked only in
  the DWs `tkeep` marks valid.

## Open issues

* `cfg_mgmt` accesses are serviced by the endpoint program, so they complete only after link-up.
* `cfg_msg_transmit`, legacy INTx, MSI-X, power management, FLR, `cfg_fc_*` are tied off (list in the generated shell header).
* `sys_reset` assertion after link-up is not modelled (no re-training).
* Fast path: the host program runs in user_clk ticks (one tick = the TL3 symbol-clock count in its engine-clock timeouts), no
  lane-level effects (replay, NAK, DLLP timing, ordering relaxations) exist there; TLPs are strict FIFO per direction.
