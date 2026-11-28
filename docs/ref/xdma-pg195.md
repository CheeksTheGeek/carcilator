# xdma (DMA/Bridge Subsystem for PCI Express, PG195 v4.2): what the host driver sees

Reference for `crates/xdma-carc` (design: `docs/design/xdma-shell.md`). Every item carries its source:

* **[PG195 *page*]**: AMD PG195 v4.2, `https://docs.amd.com/r/en-US/pg195-pcie-dma/<page>` (fetched 2026-11-27; page names are the URL
  tails: `Descriptors`, `H2C-Channel-Registers-0x0`, `H2C-Channel-Control-0x04`, `H2C-Channel-Status-0x40`,
  `C2H-Channel-Control-0x04`, `IRQ-Block-Identifier-0x00`, `IRQ-Block-User-Interrupt-Request-0x40`, `Config-Block-Identifier-0x00`,
  `Poll-Mode`, `Legacy-Interrupts`, `MSI-Interrupts`, `MSI-X-Interrupts`, `User-Interrupts`).
* **[drv *file*]**: AMD's open-source Linux driver, `github.com/Xilinx/dma_ip_drivers` commit `a918c5196a09`,
  `XDMA/linux-kernel/xdma/<file>` (GPL; what the guest runs unchanged). The driver is the ground truth for what a host program must
  do and observes; where PG195's web page is silent (the register pages list names only), the driver's `libxdma.h` register
  structs and bit definitions are cited.
* **[I]**: our interpretation where both are silent (flagged so it can be revisited against hardware).

PG195's web pages do not give a register's text for every register (several pages are navigation only); nothing below is quoted
from memory of a different document.

## 1. Address map of the DMA ("config") BAR

The driver finds it by reading the identifiers at 0x2000 and 0x3000 (`is_config_bar`, [drv libxdma.c]: `(irq_id & 0xffff0000) ==
0x1fc20000` and `(cfg_id & 0xffff0000) == 0x1fc30000`), requires >= 0x8000 bytes (`XDMA_BAR_SIZE`) and maps 0x8000. Other BARs: the
AXI4-Lite master ("user") BAR before it and the bypass BAR after it (`identify_bars`, [drv libxdma.c]).

| offset | block | source |
|---|---|---|
| `0x0000 + ch*0x100` | H2C channel `ch` (0..3) | [drv libxdma.c probe_for_engine: "read channels at 0x0000, write channels at 0x1000, channels at 0x100 interval"] |
| `0x1000 + ch*0x100` | C2H channel `ch` | same |
| `0x2000` | IRQ block | [drv libxdma.h `XDMA_OFS_INT_CTRL`] |
| `0x3000` | Config block | [drv libxdma.h `XDMA_OFS_CONFIG`] |
| `0x4000 + ch*0x100` | H2C SGDMA `ch` | [drv libxdma.h `SGDMA_OFFSET_FROM_CHANNEL`] |
| `0x5000 + ch*0x100` | C2H SGDMA `ch` | same |
| `0x6000` | SGDMA common (credit mode) | [drv libxdma.c engine_init_regs: `0x6 * TARGET_SPACING`] |
| `0x8000..0x81FF` | MSI-X vector table (32 vectors x 16 B), PBA at `0x8FE0` | [PG195 MSI-X-Interrupts: "32 MSI-X tables, one per interrupt source ... MSI-X Vector Table and PBA register range"]; offsets 0x8000/0x8FE0 are the IP defaults ([I] for the constants) |

Identifier registers: `[31:20] = 0x1fc` subsystem identifier, `[19:16]` target (`0` H2C channel, `1` C2H channel, `2` IRQ block, `3`
config block, `4`/`5` H2C/C2H SGDMA), `[15]` stream (the driver's `engine->streaming = val & 0x8000`), `[11:8]` channel id, `[7:0]`
version (`0x06` = "2017.1 to current release") [PG195 IRQ-Block-Identifier-0x00, Config-Block-Identifier-0x00; drv libxdma.c
engine_init, get_engine_id (`& 0xffff0000 >> 16` must equal `0x1fc0` / `0x1fc1`), get_engine_channel_id (`& 0xf00 >> 8`)].

## 2. Channel registers (H2C at 0x0, C2H at 0x1000; offsets inside the 0x100 block)

Register list: [PG195 H2C-Channel-Registers-0x0] (names/offsets) + [drv libxdma.h `struct engine_regs`] (the 32-bit access rule: "must be
accessed using 32-bit (PCI DWORD) read/writes").

| off | register | notes |
|---|---|---|
| 0x00 | identifier | RO, section 1 |
| 0x04 / 0x08 / 0x0C | control / control_w1s / control_w1c | RW; w1s sets, w1c clears bits of 0x04 |
| 0x40 | status | RW1C bits (`Busy` RO) |
| 0x44 | status_rc | read returns status and clears it ([drv libxdma.c engine_status_read: `clear ? status_rc : status`]) |
| 0x48 | completed descriptor count | RO |
| 0x4C | alignments | `[23:16]` address alignment bytes, `[15:8]` length granularity bytes, `[7:0]` address bits; 0 = "unspecified" and the driver then uses 1/1/64 ([drv libxdma.c engine_alignments]). We report 0: any alignment and length |
| 0x88 / 0x8C | poll mode write-back address lo / hi | [PG195 H2C-Channel-Registers-0x0] |
| 0x90 / 0x94 / 0x98 | interrupt enable mask / w1s / w1c | the same bit positions as the control `ie_*` bits [PG195 H2C-Channel-Control-0x04: "The interrupt only fires if the matching mask is set in ... (0x90)"; drv engine_init_regs] |
| 0xC0 | performance monitor control | bit 2 Run (arm), bit 1 Clear (write 1 clears the counters, reads 0), bit 0 Auto (stop on a Stop descriptor, clear when Control Run is set) [PG195 H2C-Channel-Performance-Monitor-Control-0xC0] |
| 0xC4 / 0xC8 | cycle count [31:0] / [41:32] + bit 16 maxed | read-only, "increments once per clock while running" [PG195 ...-Cycle-Count-0xC4 / 0xC8]; running = armed and the engine busy ([I]) |
| 0xCC / 0xD0 | data count [31:0] / [41:32] + bit 16 maxed | "increments for each valid read data beat while running" [PG195 ...-Data-Count-0xCC / 0xD0]; counted here as AXI data beats moved (H2C: W beats of completed bursts, C2H: R beats, ST: stream beats) ([I]) |

### Control (0x04) [PG195 H2C-Channel-Control-0x04, C2H-Channel-Control-0x04]
| bits | field | meaning |
|---|---|---|
| 0 | Run | 1 starts the SGDMA engine; 0 stops it, "letting any in-progress descriptor complete" |
| 1 | ie_descriptor_stopped | log `Status.descriptor_stopped` |
| 2 | ie_descriptor_completed | log `Status.descriptor_completed` |
| 3 | ie_align_mismatch | log `Status.align_mismatch` |
| 4 | ie_magic_stopped | log `Status.magic_stopped` |
| 5 | ie_invalid_length | log `Status.invalid_length` |
| 6 | ie_idle_stopped | log `Status.idle_stopped` |
| 13:9 | ie_read_error | all ones: log `Status.read_error` and stop the engine on it |
| 18:14 | ie_write_error (H2C only) | likewise for write errors |
| 23:19 | ie_desc_error | likewise for descriptor-fetch errors |
| 25 | non_inc_mode | non-incrementing addressing, `m_axi_araddr` only |
| 26 | pollmode_wb_enable | poll mode write-back of the completed descriptor count when a descriptor with the Completed bit finishes |
| 27 | (C2H stream) | disables the metadata write-back for C2H AXI4-Stream; no effect in memory-mapped mode |

The `ie_*` bits only *log* status; an interrupt additionally needs the 0x90 mask bit (and the IRQ block channel enable).
The driver's start value (`engine_start_mode_config`): `RUN | IE_READ_ERROR | IE_DESC_ERROR | IE_DESC_ALIGN_MISMATCH |
IE_MAGIC_STOPPED | IE_DESC_STOPPED | IE_DESC_COMPLETED`; its stop value is the same without RUN (`xdma_engine_stop`) [drv libxdma.c].

### Status (0x40 / 0x44) [PG195 H2C-Channel-Status-0x40; bit numbers drv libxdma.h `XDMA_STAT_*`]
| bits | field | |
|---|---|---|
| 0 | Busy | RO; set while the SGDMA engine is busy, 0 when idle |
| 1 | descriptor_stopped | after a descriptor with the STOP bit completes (if ie bit 1) |
| 2 | descriptor_completed | after a descriptor with the Completed bit completes (if ie bit 2) |
| 3 | align_mismatch | source and destination not aligned to each other |
| 4 | magic_stopped | descriptor with an invalid magic: the engine stops |
| 5 | invalid_length | length not a multiple of the stream data width (stream) |
| 6 | idle_stopped | engine idle after Run was cleared |
| 13:9 | read_error | H2C: 0 unsupported request, 1 completer abort, 2 parity, 3 header EP, 4 unexpected completion; C2H: bit 9 decode error, 10 slave error ([drv libxdma.h `XDMA_STAT_C2H_R_*`]) |
| 18:14 | write_error | H2C only: bit 14 decode error, 15 slave error (`XDMA_STAT_H2C_W_*`) |
| 23:19 | descr_error | descriptor fetch: 0 unsupported request, 1 completer abort, 2 parity, 3 header EP, 4 unexpected completion |

All status bits but Busy are RW1C and "cleared when the Control register Run bit is set".

## 3. SGDMA registers (H2C 0x4000, C2H 0x5000 + ch*0x100) [drv libxdma.h `struct engine_sgdma_regs`]
`0x00` identifier (target 4/5), `0x80` first descriptor address lo, `0x84` hi, `0x88` first descriptor adjacent count (`Dsc_Adj`, 6
bits), `0x8C` credits (C2H stream credit mode). Common block `0x6000` [PG195 SGDMA-Descriptor-Control-Register-0x10/0x14/0x18, SGDMA-Descriptor-Credit-Mode-Enable-0x20, SG-Descriptor-Mode-Enable-Register-0x24/0x28]:
`0x10` descriptor halt (`h2c_dsc_halt` [3:0], `c2h_dsc_halt` [19:16]: "set to one to halt descriptor fetches"), `0x14` w1s, `0x18` w1c; `0x20` credit
mode enable (`h2c_dsc_credit_enable` [3:0], `c2h_dsc_credit_enable` [19:16]: the fetch engine limits the descriptors fetched to the credits
written), `0x24` w1s, `0x28` w1c. SGDMA `0x8C` Descriptor Credits [9:0]: "writes add descriptor credits ... credits are automatically cleared on the
falling edge of the channel's Run bit or if credit mode is disabled; readable for the remaining credits" [PG195 H2C-SGDMA-Descriptor-Credits-0x8C].
Modelled: a block of `Nxt_adj + 1` descriptors is fetched only when that many credits are left ([I]); libxdma writes the credits before it
enables credit mode (`enable_st_c2h_credit=1`, C2H streams) so writes accumulate in either state ([I], found by reading the driver).

## 4. IRQ block (0x2000) [drv libxdma.h `struct interrupt_regs`; PG195 IRQ-Block-*]
| off | register |
|---|---|
| 0x00 | identifier `0x1fc2_0006` |
| 0x04 / 0x08 / 0x0C | user_int_enable / w1s / w1c |
| 0x10 / 0x14 / 0x18 | channel_int_enable / w1s / w1c |
| 0x40 | user_int_request: "interrupt sources ANDed with the enable mask" [PG195 IRQ-Block-User-Interrupt-Request-0x40] |
| 0x44 | channel_int_request (same rule) |
| 0x48 / 0x4C | user / channel_int_pending ([I]: we return the same value as the request registers) |
| 0x80..0x8C | user vector numbers: byte k of register j = vector of user interrupt 4j+k |
| 0xA0..0xA4 | channel vector numbers: byte k of register j = vector of engine 4j+k |

Channel interrupt bit numbering: engines are numbered in probe order, all H2C channels then all C2H channels
(`engine->irq_bitmask <<= engines_num`, [drv libxdma.c engine_init]); the MSI-X programming of the driver gives engine k vector k and
user interrupt i vector `h2c + c2h + i` (`prog_irq_msix_channel/user`).

## 5. Config block (0x3000) [PG195 Config-Block-Identifier-0x00 (list of registers)]
`0x00` identifier `0x1fc3_0006`, `0x04` BusDev, `0x08` PCIe max payload size, `0x0C` max read request size, `0x10` system ID, `0x14` MSI
enable, `0x18` PCIe data width, `0x1C` PCIe control, `0x40` AXI user max payload, `0x44` AXI user max read request, `0x60` write flush
timeout. Field layouts of these were not retrievable from the web pages; the driver does not read them. We implement `0x04` (bus
number << 8), `0x08`/`0x0C` (the max payload / read request code of the link), `0x14` (bit 0 MSI enabled, bit 1 MSI-X enabled),
`0x18` (data width code), `0x40`/`0x44` (reads 3), everything else reads 0 ([I]).

## 6. Descriptor [PG195 Descriptors; drv libxdma.h `struct xdma_desc`]
32 bytes, 32-byte aligned, little-endian DWs:

| DW | bits | field |
|---|---|---|
| 0 | 31:16 | magic `0xAD4B` (`DESC_MAGIC 0xAD4B0000`) |
| 0 | 13:8 | `Nxt_adj`: adjacent descriptors after the one at the next address (the driver writes it as `control \| next_adj << 8`) |
| 0 | 7:0 | control: bit 0 Stop, bit 1 Completed, bit 4 EOP (others reserved) |
| 1 | 27:0 | length in bytes |
| 2, 3 | | source address (H2C and memory-mapped); for C2H stream: the metadata write-back address |
| 4, 5 | | destination address (C2H and memory-mapped) |
| 6, 7 | | next descriptor address |

PG195's table prints Magic as bits 15:0 and Nxt_adj as 5:0 of the same word, which overlap; the driver (`DESC_MAGIC 0xAD4B0000`,
`xdma_desc_adjacent: control |= next_adj << 8`) fixes magic at 31:16 and `Nxt_adj` at 13:8 [drv libxdma.c].

Rules [PG195 Descriptors]: Stop is only valid on the last descriptor of an adjacent block; Completed interrupts after the descriptor
(requires `ie_descriptor_completed`); the first block size comes from `Dsc_Adj` (SGDMA 0x88), afterwards `Nxt_adj` of the last fetched
descriptor sets the next block's extra count; a block must not cross a 4 KB boundary; blocks of up to 64 are supported
(`XDMA_MAX_ADJ_BLOCK_SIZE 0x40`). The driver builds chains with `xdma_get_next_adj` (blocks aligned so they do not cross 64
descriptors = 4 KB / 32 B... `next_index = ((next_lo & 0xfff) >> 5) % 64`) and sets `STOP | EOP | COMPLETED` on the last descriptor
of a transfer (`transfer_init`) [drv libxdma.c].

## 7. Write-back and status formats
* **Poll mode** [PG195 Poll-Mode]: a single 32-bit word at the write-back address: `Sts_err` (1 bit, the OR of the channel's error status
  bits), 7 reserved bits, `Compl_descriptor_count[23:0]` (the low 24 bits of the completed descriptor count). The page gives widths, not
  positions; the driver's `WB_COUNT_MASK 0x00ffffff` / `WB_ERR_MASK (1 << 31)` fix them (bit 31 error, 23:0 count) [drv libxdma.h]. The page
  says it is written when a descriptor with the Completed bit finishes and `ie_descriptor_completed` and `pollmode_wb_enable` are both
  set; libxdma's poll mode, however, starts the engine with `POLL_MODE_WB` and *without* `IE_DESC_COMPLETED` (`engine_start_mode_config`)
  and polls the word, so the model writes it whenever `pollmode_wb_enable` is set (the driver is the ground truth; found by running the
  unmodified driver with `poll_mode=1`). The count is the total of all descriptors completed since the engine was started.
* **C2H stream metadata** [PG195 C2H-Channel-Control-0x04: bit 27 "disables the metadata writeback"; PG195 Descriptors: "Src_adr ...
  metadata writeback address (C2H)"]: per descriptor the engine writes the driver's `struct xdma_result { u32 status; u32 length;
  u32 reserved_1[6]; }` at the descriptor's source address [drv libxdma.h]; `status` bit 0 is `RX_STATUS_EOP` (packet end received),
  `length` the bytes written to the host buffer for that descriptor. The upper half of `status` is `0x52B4` (`C2H_WB`, drv libxdma.h)
  in our model [I]; the driver reads only bit 0 and `length`.

## 8. Engine behaviour as the driver relies on it [drv libxdma.c]
* Start: the driver writes `first_desc_lo/hi`, `first_desc_adjacent`, then control with RUN (`engine_start`). Status error/stop bits are
  cleared by setting Run (PG195 Status page), the completed descriptor count restarts at 0 (the driver treats the count as per run:
  `desc_dequeued = 0` at each start).
* Completion: the engine stops after the descriptor with STOP (`Busy` = 0 at that time: `engine_service` shuts down when
  `!(status & BUSY)`), raises the interrupt (`descriptor_stopped` and `descriptor_completed` set); the driver's ISR reads and clears the
  status (`status_rc`), reads the completed descriptor count, writes control without RUN (`engine_service_shutdown`) and re-enables the
  channel interrupt (`interrupt_enable_mask_w1s`).
* Errors: with the `ie_*` error fields set the engine logs the error and stops (`XDMA_STAT_H2C_ERR_MASK`/`C2H_ERR_MASK` are checked by
  `engine_service_final_transfer`).
* Memory-mapped H2C reads host memory (PCIe MRd through MRRS and 4 KB limits) and writes the user's AXI4 slave; C2H reads the AXI4 slave
  and writes host memory (PCIe MWr through MPS). Stream H2C drives `m_axis_h2c_*` (`tlast` with a descriptor's EOP), C2H consumes
  `s_axis_c2h_*` until the buffer is full or `tlast`.

## 9. Interrupts [PG195 Interrupt Processing section]
* **User interrupts** [PG195 User-Interrupts]: "User logic must hold `usr_irq_req` active-High even after receiving `usr_irq_ack`" so the
  pending register identifies the source; the driver or software clears the source by deasserting `usr_irq_req`. `usr_irq_ack` pulses
  when the interrupt message for that request has been issued ([I] for the exact cycle).
* **Vector mapping** [PG195 MSI-Interrupts / MSI-X-Interrupts, drv libxdma.c]: the IRQ block's user and channel vector number
  registers (0x80, 0xA0) map each source to a vector; MSI offers 1..32 vectors of which "up to 16 are usable for DMA interrupts and up to
  16 for user interrupts"; "The Linux OS supports only 1 vector" [PG195 MSI-Interrupts], so the driver enables a single MSI vector and
  every source is vector 0; with MSI-X the driver requests `h2c + c2h + user` vectors.
* **Legacy** [PG195 Legacy-Interrupts]: INTA..INTD selected in the configuration; the matching value (A = 0 .. D = 3) must be programmed
  into the IRQ block channel vector (0xA0) and user vector (0x80) registers (the driver does, `irq_legacy_setup`).
* **Delivery** [I]: each source is `request = source AND enable`. MSI / MSI-X: one message per 0 -> 1 transition of a source's request
  (the driver re-arms a channel by disabling and re-enabling its mask), in order, after every posted write the engine queued earlier;
  a masked MSI-X vector (vector control bit 0) or a function-masked table stays pending (PBA bit) until unmasked. Legacy: the INTx
  line is asserted while any request is set.

## 10. Descriptor bypass [PG195 Descriptor Bypass, Descriptor Bypass Mode Tables 35 / 36; Vivado `dsc_bypass_rd` / `dsc_bypass_wr`]
Per channel (`dsc_bypass_rd` = H2C, `dsc_bypass_wr` = C2H, bit k = channel k): ports `h2c_dsc_byp_{ready,load,src_addr[63:0],dst_addr[63:0],len[27:0],
ctl[15:0]}_<k>` and the `c2h_` twins. "A channel with descriptor bypass enabled accepts descriptors from its bypass bus. Before the channel accepts
descriptors, the Control register Run bit must be set. The NextDescriptorAddress and NextAdjacentCount, and Magic descriptor fields are not
used." `ready`: "after ready is deasserted, one additional descriptor can be written". `ctl`: [0] Stop, [1] Completed, [4] EOP, rest reserved.
Source / destination are as in the descriptor (C2H stream: `src` is the metadata write-back address).

## 11. AXI Bridge mode
PG195 covers DMA mode only ("for details about PCIe AXI Bridge mode operation, see PG194"); the bridge register map, address translation and
AXI to PCIe rules are PG194 (v3.0) Tables 19 - 25, 41 - 42 and the "BAR and Address Translation" examples: `docs/design/xdma-shell.md` X10.
