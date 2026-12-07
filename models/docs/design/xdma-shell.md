# xdma-shaped DMA/Bridge shell (PLAN.md section 5.2, following `pcie-tl-shell.md`)

Proprietary (owner, 2026-11-26). Reimplements the *behaviour* of AMD's DMA/Bridge Subsystem for PCI Express (`xdma`, PG195) ourselves;
no vendor simulation model is used. Vivado was used only to learn the port lists (`docs/ref/xdma_ports.md`, `tools/xdma/ports.sh`).

## What it is for

A user's FPGA design instantiates `xdma` (module name chosen in Vivado, e.g. `xdma_0`) and talks to it through an AXI4 memory-mapped
master (H2C/C2H by descriptors) or AXI4-Stream channels, an AXI4-Lite master (the PCIe-to-AXI-Lite BAR) and slave, `usr_irq_req/ack`,
`axi_aclk/axi_aresetn`. The host runs AMD's Linux driver (`dma_ip_drivers` XDMA, GPL) against it. The shell is a drop-in replacement:
same module name and ports, same register space and descriptor format as the driver sees them (`docs/ref/xdma-pg195.md`); behind it a
Rust PCIe endpoint linked to a Rust root complex that runs either a scripted host program or a QEMU guest (vfio-user).

## Ground truth
* Ports and widths: `docs/ref/xdma_ports.md` (Vivado 2025.2, `xdma` v4.2, xcu250), 64/128/256/512-bit x AXI-MM / AXI-ST, AXI4-Lite master
  and slave, bypass, MSI-X.
* Registers, descriptor, write-back, interrupts: `docs/ref/xdma-pg195.md` (PG195 pages and the driver's own definitions, each cited).
* The acceptance test is the **unmodified** driver: `tools/xdma/build_driver.sh` builds `xdma.ko` from a fresh clone against
  `/lib/modules/7.0.6-2-pve/build` (the one `-I include` flag the driver's Makefile cannot resolve out of tree is passed as `KCFLAGS`) and the
  `dma_to_device` / `dma_from_device` / `reg_rw` tools; `tools/guest/mkinitrd.sh` adds them to the guest initramfs.

## Decisions

**X1. Layering.** `xdma_carc::XdmaCore` (a Carcilator foreign module clocked on `axi_aclk`) owns one `pcie4_carc::core::Core` and one
`dev::Xdma`. The `Core` is the endpoint pass-through transaction layer of `pcie-tl-shell.md`: it enumerates (IDs, BARs, MSI/MSI-X
capabilities from the `.xci`), keeps link training, flow control and the Split Completion Table, and presents the PG213 CQ/CC/RQ/RC
interfaces. `Xdma` is the *application* on those interfaces, exactly as RTL would be: it consumes CQ (BAR requests), produces CC
(completions to BAR reads), RQ (descriptor fetch, data movement, write-back, poll-mode counters) and consumes RC. The core is
configured with client tags, DWORD alignment and no straddle (the engine's own choice of internal interface, independent of the user-side
AXI width, which is the IP's `axi_data_width`). The vendor shell's internal width equals `axi_data_width`, so throughput limits match.

**X2. BARs.** In the order the driver's `identify_bars` expects: AXI4-Lite master BAR (if enabled), DMA register BAR (>= 32 KB; 64 KB
with MSI-X so the MSI-X table at 0x8000 and PBA at 0x8FE0 fit), bypass BAR (if enabled). Role by BAR index; the CQ descriptor's BAR ID and
aperture (from the core's BAR decode) give the offset.

**X3. Register file (`dev.rs`).** Channel, SGDMA, IRQ, config blocks and the MSI-X table as in `xdma-pg195.md`. Reads of unmodelled
offsets return 0, writes are ignored. The AXI4-Lite slave `s_axil_*` reaches the same register file (offsets = the BAR offsets).

**X4. Channel engine (`engine.rs`), one per channel.** Run 0->1 (or a write with Run while idle) clears the RW1C status and the completed
count and fetches descriptors: blocks of `Dsc_Adj + 1` (then the last descriptor's `Nxt_adj + 1`) in MRRS/4 KB-limited reads, the next
block prefetched while the last descriptor of the current one executes. A descriptor with a bad magic logs `magic_stopped` (if enabled)
and stops. Per descriptor:
* *H2C MM*: host reads (up to 8 in flight, tagged) fill a byte FIFO; AXI4 INCR write bursts (<= 256 beats and never crossing 4 KB,
  first/last beats with `wstrb` for unaligned addresses, `awid = channel`) drain it; the descriptor completes on the last `B`; `bresp` 2/3 set
  write-error bits 15/14.
* *C2H MM*: AXI4 read bursts fill the FIFO (`rresp` 2/3: error bits 10/9), MWr TLPs (<= MPS, not crossing 4 KB) drain it; completes when the
  last write has been queued.
* *H2C ST*: host reads -> stream beats on `m_axis_h2c_*`, `tkeep` marks the bytes of a short last beat, `tlast` on the last beat of a
  descriptor with EOP.
* *C2H ST*: `s_axis_c2h_*` beats fill the host buffer until it is full or `tlast`; then (unless control bit 27) the 8-byte metadata
  write-back `{0x52B4_0000 | EOP, length}` goes to the descriptor's source address; a beat that overflows the buffer continues in the
  next descriptor.
After a descriptor: completed count++, `Completed` bit -> `descriptor_completed` (+ poll-mode write-back when enabled), `Stop` ->
`descriptor_stopped`, Busy cleared and the engine halts; Run cleared -> halts after the current descriptor (`idle_stopped`). Error
status bits are logged and stop the engine only when their control enable bits are set.

**X5. Requester (`req.rs`).** One FIFO of RQ beats carries reads and writes in program order. Reads are DW-aligned, <= MRRS, inside one
4 KB page, tagged from a pool of 32 client tags; RC completions are reassembled per tag (byte count, split completions, error codes ->
read error). Writes are split at MPS and 4 KB, with first/last byte enables for unaligned heads/tails. `cfg_max_payload` /
`cfg_max_read_req` follow the host's programming.

**X6. Interrupts.** `request = source AND enable`; a source's 0 -> 1 transition queues one message (vector from the IRQ block vector
registers). MSI-X (when the host enabled it): the entry is read from the table in BAR memory (the host or vfio-user bridge programs it
through BAR writes the engine stores) and sent by the core's `cfg_interrupt_msix_*` path; masked entries and function-masked tables wait
in the PBA. MSI: `cfg_interrupt_msi_int`. Legacy: `cfg_interrupt_int` level while any request is up. A message is issued only after the RQ
FIFO has drained, so it cannot overtake the data it announces. `usr_irq_ack[i]` pulses when user interrupt i's request is accepted.
FLR: `cfg_flr_in_process` resets the registers and engines and the engine reports `cfg_flr_done`.

**X7. AXI4-Lite master (BAR) and bypass.** A BAR request becomes one AXI4-Lite access per DW with byte enables as `wstrb` (zero-strobe DWs
skipped); reads wait for `rvalid` and are completed (<= 64-byte chunks on 64-byte boundaries); an `rresp` error returns a Completer Abort.
The bypass BAR is a plain AXI4 master (`m_axib_*`): one 4-byte single-beat burst per DW on the byte lane of its address.

**X8. Four-state.** An X/Z on a user-driven valid/ready/request while out of reset stops the simulation naming the port and cycle
(TL7's rule applied to the xdma user ports).

**X9. Descriptor bypass** (PG195 "Descriptor Bypass Mode", Tables 35 / 36; Vivado `dsc_bypass_rd` = H2C channels, `dsc_bypass_wr` =
C2H channels, one bit per channel, LSB = channel 0; the ports are `h2c_dsc_byp_{ready,load,src_addr,dst_addr,len,ctl}_<n>` and the
`c2h_` twins, confirmed by Vivado for 1 and 4 channels, `docs/ref/xdma_ports.md`). A bypass channel never fetches: `step_fetch` is
skipped and a load (`*_dsc_byp_load` with `src_addr` / `dst_addr` / `len` / `ctl`) pushes a descriptor into the channel's buffer
(8 deep). `ready` is high while the channel is running (Control Run set: "the Control register 'Run' bit must be asserted before the
channel accepts descriptors") and the buffer holds fewer than 2; after it falls exactly one more load is accepted ("one additional
descriptor can be written"); a load beyond that, or on a channel without bypass, is a fatal protocol error naming the channel.
`ctl[0]` Stop, `ctl[1]` Completed, `ctl[4]` EOP are the descriptor control bits; "NextDescriptorAddress, NextAdjacentCount and Magic
are not used". The buffer survives a Stop, so descriptors written after a Stop descriptor run at the next Run. Everything after the
descriptor is the normal engine (status, completed count, interrupts, poll-mode write-back). The user design `xdma_user_dsc`
(`rtl/xdma_ref`) is the injector: registers in the AXI4-Lite user BAR (H2C channel i at 0x20 + 0x20 i, C2H at 0xA0 + 0x20 i) queue
descriptors and a registered `load` follows each `ready` seen, so the "one more" rule is exercised.

**X10. AXI Bridge mode** (`functional_mode AXI_Bridge`; PG195 only says "see PG194", so the behaviour is PG194's "BAR and Address
Translation", "AXI Bridge Operations" and the Bridge register map, Table 19). Ports from Vivado (`xdma_bridge128` column): `m_axib_*`
(AXI4 master, PCIe to AXI), `s_axib_*` (AXI4 slave, AXI to PCIe, with `awregion`), `s_axil_*` (AXI4-Lite slave = the bridge registers),
`interrupt_out`, `usr_irq_req/ack` (1 bit), `cfg_ltssm_state`, `axi_ctl_aresetn`; no DMA channels, no DMA BAR (`crates/xdma-carc/src/bridge.rs`).
* PCIe to AXI: a memory request to BAR n becomes INCR bursts on `m_axib_*` at `PCIEBAR2AXIBAR_n + offset`, full bus width ("the size of the
  data burst on the Master AXI interface will always equal the width of the AXI data bus"), first/last byte enables as `wstrb`, bursts
  <= 256 beats and never across 4 KB; reads become AXI reads cut to the DWs asked and returned as 64-byte-chunk completions; SLVERR /
  DECERR give a Completer Abort completion and Interrupt Decode bits 27 / 26.
* AXI to PCIe: a burst inside AXI BAR n (`axibar_n ..= axibar_highaddr_n`, a power-of-two window >= 4 KB) goes to
  `(AXIBAR2PCIEBAR_n & ~mask) | (addr & mask)`; writes become MWr runs of contiguous strobed bytes (MPS / 4 KB split, 32- or 64-bit
  header by address), reads MRd split at MRRS / 4 KB with the completions reassembled and returned as R beats. Outside every window,
  or a non-INCR burst (Interrupt Decode bit 25), is SLVERR. Narrow bursts are placed by address lane.
* Registers (AXI4-Lite, offsets of PG194 Table 19): 0x130 Bridge Info (Gen2 / Gen3 capable), 0x134 Status/Control (Global Disable bit 8),
  0x138 Interrupt Decode (RW1C), 0x13C Interrupt Mask (EP-writable bits only), 0x140 Bus Location, 0x144 PHY Status, 0x208..0x234
  AXIBAR2PCIEBAR_nU/L (read/write, reset = the parameter). `interrupt_out = decode & mask != 0 && !Global Disable`. 0x00 / 0x08 read the
  ID and class words ([I]; the rest of the configuration header mirror and the Root Port registers read 0). The one user interrupt
  (`usr_irq_req` / `ack`, [I]: PG194's `intx_msi_*` handshake is the Gen3 bridge's, the xdma bridge variant has the usr_irq pair) is MSI
  vector 0 or INTx.
* Reference user design: `xdma_user_bridge` (`rtl/xdma_ref`): the m_axib memory (BAR0) plus a command block in BAR1 (AXI address bit
  28) that makes an AXI4 master and an AXI4-Lite master on the bridge do a scripted run (program AXIBAR2PCIEBAR_0, write a pattern,
  read it back and compare, FIXED burst, interrupt_out sequence) and report in the BAR0 memory; the Rust twin is
  `tests/model/bridge.rs`; the host program is `xdma_bridge` (`bridge_programs.rs`).

## Gates
* Rust level (`tools/xdma/test.sh`): host programs drive the whole shell through the real endpoint core against the Rust user model
  (`crates/xdma-carc/tests/model`: AXI4 memory with jittered ready/valid and 4 KB-crossing / `wlast` assertions, AXI4-Lite slave, stream
  loopback): descriptor chains of different shapes (single page, odd lengths, unaligned, 4 KB crossing, 16 x 4 KB, >4 GB host address),
  both directions, byte-for-byte; 64/128/256/512 bits; MM and ST; user interrupts and the AXI4-Lite BAR; composed and fast paths.
* Carcilator (`tools/xdma/run_all.sh`): the generated shell + `rtl/xdma_ref` (BRAM, lite registers, stream loopback) with the same host
  programs: H2C then C2H and every byte compared.
* D8 (`tools/xdma/run_guest.sh`): a QEMU guest loads the unmodified `xdma.ko`, `dma_to_device` / `dma_from_device` move a random file
  through the card memory (or the stream loopback) and `cmp` checks it.

**X11. Other PG195 features.**
* Performance monitor (0xC0 / 0xC4 / 0xC8 / 0xCC / 0xD0): per channel, Run arms, Clear zeroes, Auto stops at a Stop descriptor and clears when
  Control Run is set; cycles count while armed and the engine is busy, data counts AXI beats moved (`xdma_perf`).
* SGDMA common block (0x6000): descriptor halt (0x10 / 0x14 / 0x18) stops fetching for a channel; descriptor credit mode (0x20 / 0x24 /
  0x28) with SGDMA 0x8C credits limits fetching to the credits written (whole `Nxt_adj + 1` blocks), credits clear on Run falling or credit
  mode off; they accumulate before credit mode is enabled because libxdma writes them first (`enable_st_c2h_credit=1`).
* 1..4 H2C and C2H channels at once: identifiers, interrupt bits (H2C first, then C2H), per-channel stream loopbacks (`xdma_multi`).
* `non_inc_mode` (Control bit 25) on C2H memory mapped: FIXED read bursts of <= 16 beats at the bus-aligned source address.
* `cfg_mgmt_*` (PG195 Table 34): passes to the core's configuration management port (DW address [9:0], debug access [18], [I]); the user
  design `xdma_user_mgmt` drives it from the lite BAR.
* Interrupt modes MSI / MSI-X / INTx for channel and user interrupts were already modelled (X6) and are exercised by the unmodified driver.

**SR-IOV.** XDMA has no SR-IOV: PG195 lists "SR-IOV" under "Unsupported Features" of the DMA/Bridge subsystem (SR-IOV is QDMA /
the MQDMA subsystem). Nothing is built for it; the Vivado property dump still contains `PF*_SRIOV_*` / `SRIOV_CAP_ENABLE = false` parameters
because the same `xdma` v4.2 IP wrapper hosts the MQDMA flavours.

## Not modelled (documented gaps)
SR-IOV / VFs (not in XDMA), power management, multiple user clock domains, the Root Port flavour of the bridge (received INTx / MSI,
error FIFO, registers 0x148..0x15C read 0, no `interrupt_out_msi_vec*` pins), the bridge's configuration-header mirror beyond the ID and
class words, PG194's ordering rules between AXI reads and PCIe writes (the bridge serves one transaction per direction at a time), more
than the one `usr_irq` bit in bridge mode, Vivado port columns for bridge widths other than 128 (the data / strobe ports of the other widths are
scaled from the 128-bit column), the performance monitor's "maxed" flags (a 42-bit counter never gets there), the credit-mode C2H stream
semantics beyond fetch limiting (what the driver needs). Config-block registers beyond those in `xdma-pg195.md` read 0.

## Results (2026-11-27)
* `tools/xdma/test.sh`: 12 Rust-level tests pass on the composed and on the fast path (`PCIE4_TEST_PATH=fast`).
* `tools/xdma/run_all.sh <scratch> mm64 mm256 mm512 st64 st128 st256 st512` (mm128 run by hand): every Carcilator run `PCIE4: PASS` and
  `CHK-TL: PASS, 0 violations`.
* `tools/xdma/run_guest.sh`: AMD's unmodified driver (commit `a918c5196a09`) under QEMU: mm128 (MSI), mm128_msix (MSI-X, `PCI-MSIX`
  vectors in `/proc/interrupts`), st128, 128 KB x 2, `interrupt_mode=2` (INTx), `poll_mode=1`, st 32 KB x 2: `GUEST: PASS`.
* Bugs the driver found that the scripted programs did not: poll-mode write-back condition (section 7 of `xdma-pg195.md`).

## Results (2026-11-28, gap-closing pass)
* `tools/xdma/test.sh`: 28 Rust-level tests pass on the composed and on the fast path; new: descriptor bypass (MM 128 / 512, ST 64 / 256),
  AXI Bridge (64 / 128 / 512 bit, jittered), 4 x 4 channels MM and ST, 2 x 3 MM, performance counters + descriptor halt + credits (128 / 512),
  cfg_mgmt (64 / 256), `non_inc_mode` (64 / 512). A mutated translation in the bridge fails the bridge test (checked).
* `tools/xdma/run_all.sh` (Carcilator, rtl/xdma_ref): mm128 {regs, mm, irq, perf, mgmt, noninc}, mm64 (the same), st128 {st, irq},
  mm128_4ch + st128_4ch {multi}, mm128_dsc {dsc_mm}, st128_dsc {dsc_st}, bridge128 {bridge}: every run `PCIE4: PASS` and
  `CHK-TL: PASS, 0 violations`.
* D8, AMD's unmodified driver (commit `a918c5196a09`) in the QEMU guest, `GUEST: PASS` for: mm128 (auto = MSI), st128, mm128 16 KB x 2,
  `interrupt_mode=2` (INTx, 3 INTx asserts), `poll_mode=1`, st128 with `enable_st_c2h_credit=1` (descriptor credits written before credit
  mode, as libxdma does), mm128_4ch and st128_4ch (all four H2C then all four C2H channels at once, every file compared), mm128_msix
  (MSI-X vectors in `/proc/interrupts`), plus the user interrupt through `/dev/xdma0_events_0` and the AXI4-Lite user BAR in every MM run.
  The driver has no descriptor-bypass or bridge mode (it needs host-memory descriptors and the DMA BAR), so those two are checked only by
  the host programs (Rust + Carcilator).
