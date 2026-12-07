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
  `enum_only`, `irq_check`, `intx_disable` (the Command register's Interrupt Disable bit against an application holding INTA),
  `flr_only` (an FLR, for the FLR guard), `msix_pba` (the reference endpoint's MSI-X pending bit array: masked vector, unmask,
  function mask, MSI-X disabled), `vfio_user`, `retrain`, `retrain_seq` (`+PCIE4_HOST=<name>`).
* `src/lib.rs`: the `Foreign` glue (ports by name, TL7 X/Z checks, outputs).
* Shell: `tools/pcie4/gen_shell.py`; testbench: `tools/pcie4/gen_tb.py`; build: `tools/pcie4/build.sh`; everything:
  `tools/pcie4/run_all.sh <scratch> 64 128 256 512` (every width: pio_smoke, dma_e2e, dma_e2e with address-aligned CQ/CC/RQ/RC; 512:
  dma_e2e with CQ/CC address-aligned and RC straddle on the Dword-aligned RQ/RC pair; 64: the MSI-X pending-bit program `msix_pba` and
  the FLR guard run; `STRADDLE=1` adds the straddled runs, including output straddle of CC/RQ with a coverage gate); Rust-level
  tests and the generator's port / tie-off re-check: `tools/pcie4/test.sh`.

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
* link-up (`FastCfg::default_link_up`), from the composed path's measured training (`explore`d at x1-x16, 62.5-500 MHz, Gen1-7):
  Gen1: `1088 + 110/lanes` symbol clocks from `sys_reset` release (x1 1188, x2 1128, x4 1098, x8/x16 1083 at 250 MHz); Gen2 and
  up: 1384 symbol clocks at the Gen1 rate to Recovery.Speed (every width), then `base + 110/lanes` at the target rate with base 128
  at Gen2 and 660 at Gen3-7 (Gen3 x1 768, x16 665 symbol clocks; Gen2 x1 240, x16 136); each part divided by its own
  symbols-per-`user_clk`, less 5 cycles (the reset sequence and the core's counter);
* both paths run `END_DRAIN` = 512 `user_clk` after the host program ended (the composed path needs it to deliver the last TLPs;
  the fast path keeps the same minimum so a run ends alike on both).

Result (total `user_clk` cycles, fast/composed): `tests/diff_paths.rs` prints `CYCLES ...` for every differential run and
asserts [0.9, 1.1] (default timing only; the tight-credit/slow-link test changes the timing on purpose), and
`fast_default_timing_across_links` asserts the same for Gen1-4 at every width x1-x16 with the engines really training at each
(and Gen5-7 at x1 and x16), 62.5-500 MHz (`enum_only`, `pio_smoke`, `dma_e2e`). Observed range 0.946-1.039. Not modelled (composed neither exposes them as latency): replay, ACK/NAK and UpdateFC DLLP timing.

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

## Link training and speed

Both engines train through the real LTSSM, to the speed and width of the configuration (`PL_LINK_CAP_MAX_LINK_SPEED` =
`LINK_GEN` 1..8: 2.5, 5, 8, 16 GT/s of the block, and 32, 64, 128, 256 GT/s accepted for forward use (256 GT/s is the model's own Gen8, `docs/design/pcie-gen8.md`); `PL_LINK_CAP_MAX_LINK_WIDTH` =
`LINK_WIDTH`: that many lanes carry the symbols), as the `pcievhost-scenarios` `uc_gen*` programs do (`ep::train_link`):

| target | sequence on both engines |
|---|---|
| Gen1 | `init_link_gen` at 2.5 GT/s: Detect, Polling, Configuration, L0 |
| Gen2 | that, then `ltssm_change_rate`: L0 -> Recovery -> L0 at 5 GT/s (8b/10b stays) |
| Gen3..Gen8 | `CONFIG_DATA_RATE_GENn` (Gen8: `pcievhost::gen8::CONFIG_DATA_RATE_GEN8`) + `init_link_gen` at the target: Gen1 training, then one pass through Recovery: speed change, Recovery.Equalization phases 0..3, the switch to 128b/130b (flit mode, PAM4 FEC at Gen6/7); skip ordered sets every 20000 symbol times on the root complex |

**Symbol clocks per `user_clk`.** Measured (`tests/diff_paths.rs::engine_clock_carries_one_byte_per_lane`: a TLP queued on an idle
link reaches the other engine's TL `ceil(wire bytes / lanes) + 1` engine clocks later at x1, x4 and x16 for every rate Gen1-5):
**one engine clock moves one data byte on every lane at every rate.** At 8b/10b that byte is one 10-bit symbol; at 128b/130b the
16-byte block's 2-bit sync header costs no clock of its own (the engine clocks the 128 data bits; the 130/128 overhead is in
the *period* of the symbol clock); in flit mode (Gen6/7) a clock moves one byte of the 256-byte flit, 236 of whose bytes are TL
bytes (measured: a 292-byte TLP costs 24 clocks over its columns at x1, a 24-byte one 13). So

`symbol clocks per user_clk = GT/s x 1e9 x enc / 8 / (user_clk_khz x 1e3)`, enc = 8/10 at Gen1-2, 128/130 at Gen3-5, 1 at Gen6-8 (flit)

(`cfg::symbol_ratio_at`; at 250 MHz: Gen1 1, Gen2 2, Gen3 3.938, Gen4 7.877, Gen5 15.75, Gen6 32, Gen7 64, Gen8 128). The core uses the
ratio of the rate the link runs at now: Gen1 while it trains, the target's from Recovery.Speed on, so a run at Gen3 spends its
Detect..Recovery part at 1 symbol clock per `user_clk` (250 MHz) and the rest at 3.94. Training takes longer in `user_clk`
cycles than when the whole link ran at the configured ratio: Gen3 x1 at 250 MHz is up after 1579 cycles (it was 304), Gen4
x16 after 1469 (was 143).

**`cfg_current_speed`, `cfg_negotiated_width`, `cfg_ltssm_state`** report the endpoint engine's LTSSM live (`pcievhost`'s
`LtssmObs`, written by the engine at every sub-state, read by the core each `user_clk`): the PG213 section 5.3 encodings
00 Detect.Quiet, 01 Detect.Active, 02 Polling.Active, 03 Polling.Compliance, 04 Polling.Configuration, 05..0A Configuration.*,
0B Recovery.RcvrLock, 0C Recovery.Speed, 0D Recovery.RcvrCfg, 0E Recovery.Idle, 10 L0, 17/18 L1, 20 Disabled, 21..23 Loopback,
27 Hot_Reset, 28..2B Recovery.Equalization phases 0..3. A sub-state shorter than one `user_clk` is not seen (Recovery.Speed
without an equalization after it, Detect.Active). The speed is 00/01/10/11 for 2.5/5/8/16 GT/s and saturates at 11 for the
32/64/128/256 GT/s of the forward-use rates (the port is 2 bits); it changes at Recovery.Speed, before the equalization phases,
which run at the new rate. The width is the lane count once the link has reached L0 (x1 code before). The fast path has no
LTSSM: 00 in reset, 02 from `sys_reset` release until the modelled link-up, then 10 with the settled speed and width.

**A retrain** runs from a host program: `Host::change_rate(gen)` (the `retrain` program, `+PCIE4_RETRAIN_TO=<gen>`) makes both
engines run L0 -> Recovery -> L0 at the new rate (`ltssm_change_rate`), `Core::request_rate_change` does the same from a
harness; the status ports leave L0, pass Recovery and the equalization phases and come back with the new speed, and the symbol
ratio follows (composed path only). The link stays "up" (`user_lnk_up`) through it; the engines do not serve the application
while they retrain, so it must be idle.

**Downward speed changes (opt-in).** `CoreCfg::allow_downshift` (`+PCIE4_ALLOW_DOWNSHIFT=1`, `ALLOW_DOWNSHIFT`) makes
`Host::change_rate` / `Core::request_rate_change` / the `retrain` and `retrain_seq` (`+PCIE4_RETRAIN_SEQ=3,2,4`) programs accept
a lower target: Recovery.Speed then also leaves 128b/130b for 8b/10b (below Gen3), leaves flit mode (below Gen6) and re-runs the
TS2 handshake in the new coding so the 8b/10b scrambler resynchronises. Without it a lower target is refused with an error
(the engine's Recovery only supported upward changes). Rules and what is the model's own definition:
`docs/design/pcie-downshift.md`.

**Width negotiation (opt-in).** `CoreCfg::negotiate_width` (`+PCIE4_NEGOTIATE_WIDTH=1`) makes the LTSSM's Configuration state
negotiate the width from the lanes that work at both ends: `rc_link_width` (`+PCIE4_RC_WIDTH=<1|2|4|8|16>`, the root complex's
own port width, default the endpoint's) and `lane_fail` (`+PCIE4_LANE_FAIL=<hex lane mask>`, the `CONFIG_GEN6_LANE_FAIL` bitmap, a
failed lane carries nothing in either direction) give the widest of x16/x8/x4/x2/x1 over the lowest contiguous good lanes
(`CoreCfg::negotiated_width`). The engines' data path then stripes over exactly those lanes (measured: a TLP on an idle x16-
configured link negotiated to x4 takes ceil(wire bytes / 4) + 1 engine clocks), `cfg_negotiated_width` and the Link Status
register report it, and the fast path uses the same width. Off, the configured width is the link's. `docs/design/pcie-downshift.md`.

**Speed changes through the PCI Express capability, and Link Status.** `Host::retrain_via_config(target)` (the `retrain_cfg`
program, `+PCIE4_RETRAIN_SEQ=3,2,4`) writes the Target Link Speed of Link Control 2 and then 1 to Link Control's Retrain Link bit;
the endpoint program sees the bit (it reads 0 afterwards), the core starts the change on both engines (the target is capped at
`link_gen`; a lower target retrains at the current speed unless `allow_downshift`) and Link Status (current speed, negotiated width,
Link Training while out of L0, Link Bandwidth Management Status, write-1-to-clear) and Link Status 2 (equalization bits, retimer
bits) follow every training and retrain (`cfgspace::sync_link_status`). The capability is the endpoint's and stands for the link's
registers; the fast path keeps the seeded values and refuses `retrain_via_config`. Rules: `docs/design/pcie-downshift.md`, section 3.

**Recovery.Speed with electrical idle and a fallback (opt-in).** `CoreCfg::speed_ei` (`+PCIE4_SPEED_EI=1`, `SPEED_EI`): a speed change
sends the Speed Change bit, EIOS, holds electrical idle for at least 800 ns of the rate it leaves (symbol times), switches the rate
and coding, and runs RcvrLock/RcvrCfg again at the new rate with a bounded lock; a lock that fails returns both ends to the previous
rate and raises Link Bandwidth Management Status. `speed_fail_rate` (`+PCIE4_SPEED_FAIL=<gen>`, `SPEED_FAIL_RATE`, endpoint only)
injects the failure. Section 5 of the design note.

**Autonomous changes (opt-in).** `CoreCfg::autonomous` (`+PCIE4_AUTONOMOUS=1`, `AUTONOMOUS`): `Core::request_autonomous_change(gen)` /
`request_autonomous_width(lanes)` make the endpoint ask for a change on its own; both engines run it, the Autonomous Change bit goes
out in the training sequences, Link Status shows Link Autonomous Bandwidth Status (bit 15; Link Bandwidth Management Status, bit 14, is
for retrains started through Retrain Link and for changes that correct unreliable operation, i.e. the speed fallback) afterwards.
Hardware Autonomous Speed Disable (Link Control 2 bit 5) and Width Disable (Link Control bit 9) refuse the request (an error). A
plain width change is `Host::change_width(lanes)`. Section 4.

**Lane reversal and x12 (opt-in, need `negotiate_width`).** `CoreCfg::lane_reversal` (`+PCIE4_LANE_REVERSAL=1`): the board crosses the
lowest `negotiated_width` lanes (root complex lane i meets endpoint lane W-1-i), the endpoint finds the reversal in Configuration and
runs its logical lanes in reverse; `CoreCfg::x12` (`+PCIE4_X12=1`, `LINK_WIDTH` / `RC_LINK_WIDTH` may be 12; x16, x12, x8, ... in
the ladder, not at Gen6 and above; `cfg_negotiated_width` code 5). Section 6. Known limitation W9 there: with 8b/10b and a very long
skip interval a narrowed link's scramblers stay out of step until the next SKP.

**Mismatched capabilities.** `CoreCfg::rc_link_gen` (`RC_LINK_GEN`, `+PCIE4_RC_GEN=<gen>`, 0 = the endpoint's) caps the root
complex; the link settles at the lower of the two (`CoreCfg::negotiated_gen`) and `cfg_current_speed`, the symbol ratio, the
Link Status register and the fast path's timing all use it. When both ends reach Gen3+ the engines negotiate it themselves (the
TS data-rate symbols and the minimum in Recovery); when one end is capped below Gen3 both train as the lower rate, because the
engine's `init_link_gen` has no way to hand a higher-capable end over to a partner that never enters Recovery.

## Behaviour notes

* TL3: symbol clocks per `user_clk` = per-lane symbol rate (GT/s x encoding / 8) / `user_clk` (Gen3 x16 at 250 MHz: 3.94),
  so lanes x symbols per cycle equals the hard block's link bytes per cycle. The design doc's example ratio (1 for Gen3
  x16/512) is the ratio of link to AXI throughput, not engine clocks per `user_clk`. See "Link training and speed" below
  for how the engines reach the configured speed and for the per-rate formula.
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
* `cfg_msg_transmit`, power management, `cfg_fc_*`, VF/SR-IOV, per-vector MSI masking and the core-held MSI-X table and PBA are not
  modelled (tied off; list in the generated shell header; `tools/pcie4/check_ports.py` re-derives the tie-off bookkeeping from the
  generated text and the ports table on every generation and `tools/pcie4/test_check_ports.py` shows it catches a deleted or
  mis-sized tie, a stale header list and a wrong core port; the application owns the table and the PBA through the external
  interface). INTx Disable: the Command register's Interrupt Disable bit (bit 10) forces the level of `cfg_interrupt_int` the engine
  acts on to 0, so setting it while a line is asserted sends Deassert_INTx and clearing it with the application still asserting
  sends Assert_INTx again (the run prints `PCIE4: INTx Disable gated N line change(s)`; host program `intx_disable`, Rust test
  `tests/irq_rust.rs::intx_disable_gates_cfg_interrupt_int`).
* MSI-X (`pf0_msix_enabled`): the external-table interface only (`cfg_interrupt_msix_address/data/int`, `..._enable/_mask`). The
  Vivado-generated port table (`docs/ref/pcie4_uscale_plus_ports.md`, 137 ports) was made with MSI-X off; with it on, the shell
  appends the PG213 5.6 MSI-X group (9 ports, `gen_shell.MSIX_ROWS`, from the PG213 text, not from a Vivado template).
  `cfg_interrupt_msix_int` with MSI-X disabled in the capability fails (`cfg_interrupt_msi_fail`); the function mask is the
  application's to honour. Parameters (`.xci` names): `pf0_msix_enabled`, `PF0_MSIX_CAP_TABLE_SIZE` (hex, vectors - 1),
  `PF0_MSIX_CAP_TABLE_BIR` / `PF0_MSIX_CAP_PBA_BIR` (`BAR_0`..), `PF0_MSIX_CAP_TABLE_OFFSET` / `PF0_MSIX_CAP_PBA_OFFSET` (hex
  bytes, 8-aligned). Also `PF0_INTERRUPT_PIN` (`INTA`..) and `pf0_dsn_cap_enable`.
* FLR: the application must pulse `cfg_flr_done` or the reset never ends (as on the block). The FLR guard turns that into an error:
  after `FLR_TIMEOUT` (shell parameter, default 100 000 `user_clk` cycles = 400 us at 250 MHz, `+PCIE4_FLR_TIMEOUT=<cycles>` at run
  time, 0 = unbounded) the run stops with `PCIE4: FAIL (pcie4: FLR: the application did not pulse cfg_flr_done within N user_clk
  cycles ...)` instead of hanging (tests: `tests/irq_rust.rs::flr_without_done_times_out_with_a_reason`; under Carcilator the
  `flr_only` job of `run_all.sh`, whose testbench ties the application's `cfg_flr_done` off, `gen_tb.py --no-flr-done`). Every
  fatal error of the core is also printed as a `PCIE4: FAIL (...)` line. Interrupts queued at the start of an FLR
  are dropped; completions still due after it reach the application as invalid-tag RC completions.
* `sys_reset` assertion after link-up is not modelled (no re-training). Speed changes are requested by the application
  (`Host::change_rate`), by Link Control 2 / Link Control writes (`Host::retrain_via_config`) or, opt-in, by the endpoint
  (`Core::request_autonomous_change`); downward changes need `allow_downshift` (see "Link training and speed").
  Recovery.Equalization carries payload without computing coefficients (engine behaviour). Width: without `negotiate_width` the
  lane count is the configured one (`cfg_negotiated_width`, no downtraining); with it the width is negotiated in Configuration
  (lane reversal and x12 are options of it) and can be changed on a running link by `Host::change_width` /
  `Core::request_autonomous_width`; a lane failure after L0 is not acted on and nothing starts a width change by itself. Not
  modelled: the retimer cases of Recovery.Speed, a failed lock at the previous rate after a fallback (the engine's watchdog to
  Detect only), asymmetric (one-direction) lock failures, reversal together with failed lanes. The PCI Express capability sits in
  the endpoint only (the model's root complex has no configuration space), so Retrain Link and the autonomous-disable bits are the
  endpoint's; the retrain/width-change/autonomous APIs need the composed path and an idle link.
* Fast path: the host program runs in user_clk ticks (one tick = the TL3 symbol-clock count in its engine-clock timeouts), no
  lane-level effects (replay, NAK, DLLP timing, ordering relaxations) exist there; TLPs are strict FIFO per direction.
