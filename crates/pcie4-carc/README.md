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
* The D8 bridge features all work on the fast path: `+PCIE4_HOST=vfio_user` (socket bound at time 0, `+PCIE4_VFIO_HOLD_LINK`
  holds the modelled link-up too), the 4 KB configuration space (extended Type-0 requests reach the endpoint's configuration
  space as on the composed path), the DSN capability (`cfg_dsn`), MSI-X and INTx (their TLPs go over the modelled link like any
  endpoint TLP), and FLR / `DEVICE_RESET` (`cfg_flr_done` makes `endpoint_fast` re-seed the configuration space, as the engine
  does). Quiescence (the vfio-user idle sleep) also waits for the fast path's queues and in-flight TLPs. Nothing is refused.
  `tests/irq_rust.rs` runs on both paths (`PCIE4_TEST_PATH=fast`).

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

`src/vfio.rs` replaces the Rust test program with a QEMU guest (PLAN.md D8, full system). The `Bridge` (vfio-user server, the
guest's view of the device, interrupt state) is created with the core, so the socket is **bound at simulation time 0**, before
the link trains; the core's clock edge serves it (`Core::pump_vfio` -> `Bridge::poll`). QEMU may be started before the link is
up, after enumeration, or any time later (`QEMU_DELAY` in `tools/guest/run_bar_test.sh`; `+PCIE4_VFIO_HOLD_LINK` keeps the link
in reset until the client's first config/BAR access, so the realize-time traffic provably arrives while it is down).

* Realize-time traffic (VERSION, DMA_MAP, region/IRQ info, ...) is answered by the server at once. Config reads and BAR accesses
  are queued (their replies deferred, `ReadStatus::Deferred` + `complete_read`) until the root complex has enumerated the
  endpoint, then executed in order. The run prints how many commands were answered before that
  (`PCIE4: vfio_user: serving ... N client commands answered before the link was up ...`).
* The RC enumerates the endpoint first (it owns the simulated BAR addresses and, as the host kernel does for a vfio device,
  programs the endpoint's MSI-X table with `host::MSIX_ADDR` / `MSIX_DATA | vector`), clears the command register and MSI
  enable, then serves the queue.
* Config space: Type-0 CfgRd/CfgWr for the whole 4 KB (reads are pipelined, 16 outstanding); the BAR registers 0x10..0x28 are
  emulated for the guest (sizing, written values) and never forwarded. MSI capability and Device Control writes are re-read so
  the bridge knows the MSI address/vector count and the MPS/MRRS the RC must honour. Extended space: the shell seeds a Device
  Serial Number capability at 0x100 (`pf0_dsn_cap_enable`, value = the `cfg_dsn` port); every other extended word reads 0 and is
  read-only.
* BAR region offset -> MRd/MWr at (simulated BAR base + offset); reads are deferred until the CplD returns.
* Endpoint DMA: MRd -> `Server::dma_read` of guest memory (guest physical = PCIe address), CplDs split by the usual host path;
  MWr -> `dma_write`.
* Interrupts: an MWr to the guest-programmed MSI address -> `Server::trigger(Msi, data & (2^MME-1))`; an MWr of
  `MSIX_ADDR`/`MSIX_DATA | v` (the message the RC wrote into the endpoint's table) -> `trigger(Msix, v)` (QEMU keeps the guest's
  MSI-X table itself and only sends the eventfds, as vfio-pci does); Assert_INTx / Deassert_INTx messages -> the INTx eventfd
  (index 0): raised once per assertion, and raised again after the client's mask + unmask (its end of interrupt) while the
  line is still asserted.
* Function-level reset: a guest write of Device Control bit 15 (Linux `pcie_flr`) or `DEVICE_RESET` (QEMU sends one at realize)
  starts the shell core's FLR sequence: `cfg_flr_in_process[0]` high to the application until it pulses `cfg_flr_done[0]`, then
  the engine writes the seeded configuration space (values and masks) back. The RC then waits for that, re-programs the BARs,
  MPS/MRRS, MSI and the MSI-X table, and hands the guest a fresh device (command register 0, MSI off), as after enumeration.
* Client disconnect ends the run (`PCIE4: PASS (vfio_user: <n> checks)` if no check failed).
* **Idle behaviour.** The simulation never sleeps while anything is open: a queued or running operation, a deferred read, a TLP
  queued, in transmission or awaiting its completion in either engine or the core, an outstanding endpoint request, an interrupt
  or FLR in progress, a beat on an AXI interface. Once all of that has been closed for `core::QUIET_TICKS` (8) `user_clk` cycles (a
  TLP just handed to a lane needs that long to reach the other engine's callback) it sleeps in `poll` for up to 1 ms between
  bursts of `vfio::IDLE_BURST` (16) cycles and wakes the moment the client sends something; while anything is open it polls
  without waiting every `vfio::POLL_EVERY` (8) cycles. Simulated time is never frozen, so an application's internal activity that
  shows nothing on a port still completes (at a few kHz in the worst case): there is no quiet-clock heuristic and no deadlock.
* **Time limit.** The generated testbench's simulated-time limit (`gen_tb.py --limit-ns`, default 2 ms) is switched off when the
  run has `+PCIE4_VFIO_SOCK=` (`$test$plusargs`): a guest runs as long as it needs; the wall-clock bound is the caller's
  `timeout`. No `--limit-ns` is needed for guest runs.
* `PCIE4_VFIO_TRACE=1` (environment) logs every command and operation.
* End to end: `tools/guest/run_rtl_drv_test.sh [widths]` (guest driver `carc_ref_drv`, module parameters via `DRV_ARGS`:
  `msix=1`, `intx=1`, `flr=1`, `ext=1`, `big_kib=1024`, `dma_timeout_s`); `tools/guest/run_rtl_drv_matrix.sh` runs every mode.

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
* `cfg_msg_transmit`, power management, `cfg_fc_*`, VF/SR-IOV, per-vector MSI masking, the PBA and the core-held MSI-X table
  are not modelled (tied off; list in the generated shell header). The Command register's INTx Disable bit is not honoured by the
  `cfg_interrupt_int` path.
* MSI-X (`pf0_msix_enabled`): the external-table interface only (`cfg_interrupt_msix_address/data/int`, `..._enable/_mask`). The
  Vivado-generated port table (`docs/ref/pcie4_uscale_plus_ports.md`, 137 ports) was made with MSI-X off; with it on, the shell
  appends the PG213 5.6 MSI-X group (9 ports, `gen_shell.MSIX_ROWS`, from the PG213 text, not from a Vivado template).
  `cfg_interrupt_msix_int` with MSI-X disabled in the capability fails (`cfg_interrupt_msi_fail`); the function mask is the
  application's to honour. Parameters (`.xci` names): `pf0_msix_enabled`, `PF0_MSIX_CAP_TABLE_SIZE` (hex, vectors - 1),
  `PF0_MSIX_CAP_TABLE_BIR` / `PF0_MSIX_CAP_PBA_BIR` (`BAR_0`..), `PF0_MSIX_CAP_TABLE_OFFSET` / `PF0_MSIX_CAP_PBA_OFFSET` (hex
  bytes, 8-aligned). Also `PF0_INTERRUPT_PIN` (`INTA`..) and `pf0_dsn_cap_enable`.
* FLR: the application must pulse `cfg_flr_done` or the reset never ends (as on the block). Interrupts queued at the start of an FLR
  are dropped; completions still due after it reach the application as invalid-tag RC completions.
* `sys_reset` assertion after link-up is not modelled (no re-training).
* Fast path: the host program runs in user_clk ticks (one tick = the TL3 symbol-clock count in its engine-clock timeouts), no
  lane-level effects (replay, NAK, DLLP timing, ordering relaxations) exist there; TLPs are strict FIFO per direction.
