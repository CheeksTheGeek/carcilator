<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. -->
# pcie4_ref_ep: reference endpoint for the pcie4_uscale_plus user interface

Device-under-test for the end-to-end (G-TL) tests of the Rust model of the AMD UltraScale+ PCIe integrated block
(`docs/design/pcie-tl-shell.md`). Written from scratch from `docs/ref/pcie4_uscale_plus_ports.md` (port names, widths)
and `docs/ref/pg213-axis.md` (descriptors, tuser, alignment, handshake). Port names are the block's with the directions
reversed: the block's `m_axis_cq_*` are this module's inputs, its `s_axis_rq_*` are this module's outputs, and so on.

Files: `pcie4_ref_ep.sv` (module `pcie4_ref_ep` and its sub-modules `ep_rx_deser`, `ep_rx_strad`, `ep_tx_pkt`, `ep_pio`, `ep_dma`),
`tb/tb_pcie4_ref_ep.sv`, `run_tb.sh`.

## Parameters

| parameter | default | meaning |
|---|---|---|
| `AXI_W` | 64 | 64, 128, 256 or 512; sets tdata/tkeep/tuser widths exactly as the port table |
| `ALIGN` | `"DWORD"` | CQ/CC alignment: `"DWORD"` or `"ADDRESS"` (`"ADDRESS_ALIGNED"` is accepted too). RQ/RC are always Dword-aligned (PG213 allows the pairs to be set separately). Forced to Dword-aligned when `AXI_W` = 512 |
| `CQ_STRADDLE` | 0 | 1: the CQ input is a straddled stream (512 bits only, up to 2 TLPs per beat, `tlast`/`tkeep` ignored); set from `AXISTEN_IF_EXT_512_CQ_STRADDLE` |
| `RC_STRADDLE` | 0 | 1: the RC input is a straddled stream (256 bits: 2 TLPs, 512 bits: up to 4); ignored at 64/128; set from `AXISTEN_IF_RC_STRADDLE` (256) / `AXISTEN_IF_EXT_512_RC_STRADDLE` (512) |
| `RC_4TLP` | 0 | RC 512 four-TLP mode (`AXISTEN_IF_EXT_512_RC_4TLP_STRADDLE`). The decoder takes the start/end counts from `is_sop`/`is_eop` in either mode (STRADDLE.md S15), so the parameter changes no logic; it is accepted so the shell's generator can pass the option through |
| `MSIX_NV` | 1 | MSI-X table entries mirrored from BAR0 writes (the shell's table size; at most 256). The gen_tb generator passes `PF0_MSIX_CAP_TABLE_SIZE` + 1 |
| `MSIX_TBL_OFF` | `'hE000` | byte offset of the MSI-X table in BAR0 (the shell's `PF0_MSIX_CAP_TABLE_OFFSET`; the testbench generator passes it) |
| `DSN` | `64'h0123_4567_89AB_CDEF` | driven on `cfg_dsn` (the shell seeds the Device Serial Number capability from it) |
| `USE_SEQ_NUM` | 0 | 1: after the last write-back TLP wait for the matching `pcie_rq_seq_num*` echo before raising the MSI (PG213 3.6). Default 0 because a model that never drives the echo would hang the DMA. With 0 the MSI may overtake the last write-back MWr inside the block (PG213 3.6 ordering hazard); the testbench exercises the 1 path (config `64:0:1:1` etc.) |

## Ports

Every CQ/CC/RQ/RC port of the block at width `AXI_W` (including the 4-bit `s_axis_{cc,rq}_tready`, which is AND-reduced),
`user_clk`/`user_reset`/`user_lnk_up` (inputs here, the block drives them), `pcie_rq_seq_num0/1`+`vld`, `pcie_rq_tag0/1`+`vld`,
`pcie_rq_tag_av`, `pcie_tfc_nph_av`, `pcie_tfc_npd_av`, `pcie_cq_np_req` (driven `2'b11`: no selective backpressure),
`pcie_cq_np_req_count`, `cfg_max_payload`, `cfg_max_read_req`, and the MSI group `cfg_interrupt_msi_{enable,mmenable,mask_update,data,
select,int,pending_status,pending_status_data_enable,pending_status_function_num,sent,fail,attr,tph_present,tph_type,tph_st_tag,
function_number}`, the legacy interrupt (`cfg_interrupt_int`, `_pending`, `_sent`), MSI-X (`cfg_interrupt_msix_{enable,mask,address,
data,int}`, external table), function-level reset (`cfg_flr_in_process`, `cfg_flr_done`) and `cfg_dsn`. Everything else of the
137-port set (serial lanes, `cfg_mgmt_*`, `cfg_fc_*`, power, ...) is not part of this application; a wrapper ties them off. The
MSI-X ports exist on the shell only when the IP has MSI-X enabled; the testbench generator ties them off otherwise. Inputs read but not used: `user_lnk_up`, `pcie_rq_tag*`, `pcie_rq_tag_av`,
`pcie_tfc_*_av`, `pcie_cq_np_req_count`, `cfg_interrupt_msi_{enable,mmenable,mask_update,data}`.
`user_reset` (active high) synchronously resets every register; RAM and the TX packet buffer are zeroed by `initial`
(allowed for memories), so no X can propagate from reset.

## BAR0 and the register map

BAR0 is a 64 KiB RAM (`ram[0:16383]` dwords). A 64-byte register window overlays it at PIO offsets `0xF000..0xF03F`
(16 dwords; the registers below occupy the first 6, the other 10 read as 0 and ignore writes). PIO writes into the window never
touch the RAM beneath; PIO accesses at `0xF040..0xFFFF` are plain RAM. The DMA engine itself accesses the full 64 KiB RAM array
(including the 64 bytes shadowed from PIO). Only BAR ID 0 is served; the BAR aperture field is ignored (low 16 address bits index the RAM).

| offset | name | access | meaning |
|---|---|---|---|
| 0xF000 | SRC_LO | RW | host source address [31:0], dword aligned |
| 0xF004 | SRC_HI | RW | host source address [63:32] |
| 0xF008 | LEN | RW | bytes, non-zero multiple of 4 |
| 0xF00C | DST_OFFSET | RW | byte offset in BAR0 RAM, dword aligned, DST_OFFSET+LEN <= 0x10000 |
| 0xF010 | CTRL | W | bit 0 = GO (self-clearing; ignored while BUSY; clears DONE/ERROR/MSI_FAIL/EC) |
| 0xF018 | IRQ_CTRL | RW | what a completion raises: bit0 = MSI-X (vector in bits[15:8]), bit1 = INTx (INTA); both 0 = MSI vector 0 (reset value). Written only while not BUSY |
| 0xF01C | IRQ_STATUS | RO / W1C | bit0 = interrupt pending: set with DONE when the completion raises its interrupt, cleared by writing 1 or by GO. With INTx selected it is the level of `cfg_interrupt_int[0]` |
| 0xF014 | STATUS | RO / W1C | bit0 DONE, bit1 ERROR, bit2 BUSY, bit3 MSI_FAIL, bits[7:4] first error code (RC error code, `0x6` invalid tag, `0xD` bad configuration, `0xE` short or long completion, `0xF` poisoned/discontinue/excess data). Writing 1 to bit0/1/3 clears DONE/ERROR(+EC)/MSI_FAIL |

SRC/LEN/DST writes are ignored while BUSY. Misaligned/zero LEN or an out-of-range destination sets ERROR (code 0xD) and goes straight
to the MSI, no transfer.

### DMA sequence

On GO: (1) read phase: split `[SRC, SRC+LEN)` at `cfg_max_read_req` and at 4 KiB boundaries; one memory read on RQ per chunk with a
client tag from a 32-entry pool (tags 0..31, lowest free first; stalls when all 32 are outstanding; client-tag mode, so the core
tag outputs are not needed); (2) RC completions are matched by tag (out of order across tags, in order within a tag), payload is written to
RAM at the tag's running pointer; the "Request Completed" bit frees the tag. Any non-zero error code, non-SC status, poisoned or
discontinued completion, invalid tag, excess data, or short data at "Request Completed" sets ERROR and stops issuing new reads;
outstanding reads are drained, the write-back is skipped. (3) write-back phase: the same RAM bytes are written to `SRC+LEN` as memory
writes on RQ, split at `cfg_max_payload` and 4 KiB boundaries (sequence numbers = chunk index mod 64 in the RQ tuser); (4)
DONE is set and one interrupt is raised, by IRQ_CTRL: MSI (`cfg_interrupt_msi_int[0]` pulsed for one cycle), MSI-X (the entry of the
selected vector is read from the table mirror, `cfg_interrupt_msix_address/data` driven and `cfg_interrupt_msix_int` pulsed; skipped with
MSI_FAIL set when MSI-X is disabled, the function mask is set, the vector's mask bit (entry control bit 0) is set or the vector is
outside the table), or INTx (`cfg_interrupt_int[0]` held high until IRQ_STATUS is cleared; BUSY clears at once). For MSI and MSI-X
`sent` or `fail` is awaited (up to 16 tries; on exhaustion MSI_FAIL is set); BUSY clears after `sent`. DONE precedes the interrupt so a
host that wakes on it sees it.

### MSI-X table

The host writes the table through BAR0 (the PIO path writes the RAM); the endpoint also mirrors the writes to the table
(`MSIX_TBL_OFF`, `MSIX_NV` entries of 16 bytes: address low/high, data, vector control) in a register array and raises MSI-X from the
mirror. The PBA (`PF0_MSIX_CAP_PBA_OFFSET`, 0xF800 in the samples) is not modelled in the RTL. Behind QEMU the guest's table is
QEMU's own; the vfio-user bridge's root complex writes the table the endpoint uses (`host::MSIX_ADDR`, `MSIX_DATA | vector`).

### Function-level reset

While `cfg_flr_in_process[0]` is high every register and state machine of the endpoint is held in reset (the RAM and the MSI-X
mirror, being memory, keep their contents); `cfg_flr_done[0]` pulses once per FLR, 8 cycles after the reset starts.

## PIO target

* CQ memory write, BAR0: bytes are stored honouring `first_be`/`last_be` (single-dword requests use `first_be` only); zero-length writes
  (first_be = 0) store nothing; writes into the register window go to the registers.
* CQ memory read, BAR0: CplD on CC, byte count and lower address per completion. Split rule: a completion ends at the earlier of the end of
  the request and the largest 64 B (RCB) boundary not beyond `start + max_payload` (so every split is at an RCB multiple and no payload
  exceeds `cfg_max_payload`; a naturally aligned start therefore gets full max-payload completions). RCB is fixed at 64 B (`cfg_rcb_status` is not an input).
  Zero-length read (dword count 1, first_be = 0): one completion, byte count 1, 1 null dummy dword.
* Payload bytes outside the requested byte range are driven as null (0) bytes.
* IO read/write, atomics, locked read, and memory reads to a BAR other than 0: a UR completion (status `001`) as the 8-dword packet of PG213 3.3
  (3-dword CC descriptor, then dword 4 = request `first_be`/`last_be` copy, then the four request descriptor dwords; dword count field 0,
  byte count field 4). Completion Status/Requester ID/Tag/TC/Attr are copied from the request.
  Posted requests that cannot be served (memory write to another BAR, messages of every kind, config requests) are dropped silently.
* The descriptor of a CC completion: Completer ID Enable = 0, Target Function = request target function, Address Type copied for CplD.

## Interface behaviour

* Receive (CQ, RC): one beat register, `tready` high only when it is empty; a beat is consumed dword by dword (so full-rate input is
  not possible; this is a correctness reference). Any valid/ready timing is accepted.
* Transmit (CC, RQ): a whole packet is built in an internal buffer first (RAM reads, masking), then streamed at one beat per cycle with
  `tvalid` held for the whole packet, data/tkeep/tlast/tuser stable while `tready` is low, `tlast` on the last beat, `tkeep` contiguous
  from dword 0 (including the null gap dwords of address-aligned mode), a short last beat only when the packet does not fill the bus.
* Alignment: Dword-aligned CQ/CC (payload right after the 16 B CQ / 12 B CC descriptor, `n = (12 + A mod 4) mod w` for CC). Address-aligned CQ/CC
  (payload starts in a new beat at lane `A mod w`; CC error completions use lane 0), implemented at 64/128/256. RQ and RC: Dword-aligned only
  (RQ `addr_offset` = 0).
* RQ descriptor: request type, 62-bit dword address, dword count, client tag, requester ID enable = 0 (requester function/bus 0), TC/attr 0,
  `first_be = 0xF`, `last_be = 0xF` (0 for one-dword TLPs), per PG213 3.2.

## Widths covered

| AXI_W | tuser (CQ/CC/RQ/RC) | Dword-aligned | Address-aligned (CQ/CC) | status |
|---|---|---|---|---|
| 64 | 88/33/62/75 | yes | yes | fully tested |
| 128 | 88/33/62/75 | yes | yes | fully tested |
| 256 | 88/33/62/75 | yes | yes | fully tested |
| 512 | 183/81/137/161 | yes, straddle on or off | no (PG213 128-bit sub-beat rule not implemented; `ALIGN` is forced to Dword) | tested Dword-aligned |

Not supported at any width: multi-function/VF, atomics, ECRC, TPH, the MSI-X PBA, per-vector MSI masking.

### Straddle

Input straddle is implemented (`ep_rx_strad`, rules of `crates/pcie4-axis/STRADDLE.md`, PG213 3.4): the CQ stream at 512 bits
(`CQ_STRADDLE`; `is_sop[1:0]`/`is_sop0_ptr`/`is_sop1_ptr`, `is_eop[1:0]`/`is_eop0_ptr`/`is_eop1_ptr`, per-slot `first_be`/`last_be`
nibble k = k-th start of the beat, `discontinue` attached to the TLP that ends last in the beat), the RC stream at 256 bits
(`is_sof_0/1`, `is_eof_0/1`; no start pointer: lane 0, or lane 16 behind a TLP that continues into the beat) and at 512 bits
(`is_sop[3:0]` + 4 start pointers, `is_eop[3:0]` + 4 end pointers). With straddle the stream is continuous: `tkeep` and `tlast` are
ignored and TLP boundaries come only from the markers (a TLP may continue over beats, gaps between TLPs are ignored). The decoder
walks a beat one dword per cycle, so a straddled beat is still consumed at less than one beat per cycle (a correctness reference).
RC `byte_en` is not used (payload validity comes from the descriptor dword count).

**CC and RQ outputs are never straddled**, at any width and whatever the `*_CC_STRADDLE`/`*_RQ_STRADDLE` options say: one TLP per
packet, `tlast`/`tkeep` framing plus the single-TLP markers at 512 (`is_sop` = 01 on the first beat, `is_eop` = 01 and the last-dword
offset on the last beat). Every second-TLP field is driven 0 (`is_sop[1]`, `is_sop1_ptr`, `is_eop[1]`, `is_eop1_ptr`, RQ
`first_be[7:4]`/`last_be[7:4]`/`seq_num1`/second `tph_*`); the block accepts both forms when straddle is enabled, and the testbench
checks these fields. Output straddle is therefore the one remaining straddle gap (GAP 8).

## GAP list

Marked `// GAP:` in the source where applicable.

1. `m_axis_cq_tuser[87:85]` (64/128/256): port width 88, fields defined to bit 84. Bits 87:85 are ignored.
2. `s_axis_cc_tuser` / `s_axis_rq_tuser` parity fields and `m_axis_*_tuser` parity, `byte_en`, `tph_*`, `is_sof_*`/`is_eof_*`: not generated (driven 0) / not checked.
   Payload validity comes from tkeep + descriptor dword count (+ first/last BE on CQ).
3. CQ/RC `discontinue` handling: RC discontinue sets ERROR. CQ discontinue is captured but writes are applied while streaming, so a discarded TLP is not rolled back.
4. UR completion dword 4 (copy of `first_be`/`last_be`/TPH): PG213 does not give the bit positions; assumed `{tph_st_tag, tph_type, tph_present, last_be, first_be}` LSB-first, TPH = 0.
   In address-aligned mode the 5 trailing UR dwords (dword 4 + the 4 request descriptor dwords) are placed in a new beat at lane 0 after a null gap (PG213 3.1: non-read completions use lane 0; the doc only says "one packet of 8 Dwords"). The testbench uses the same placement rule, so it does not independently confirm it.
5. CC descriptor bit 47 and RC descriptor bits 31 and 47 have no documented field: driven 0 / ignored.
6. The byte count of a UR completion is 4 (PG213 lists 4 for I/O completions; for UR on a memory read the value is not specified).
7. 512-bit CC/RQ `is_sop`, `is_eop`, pointers: only the single-TLP-per-packet encodings are driven (`is_sop=01` on the first beat, `is_eop=01` and the last-dword offset on the last beat); CC/RQ straddle is not implemented (see Straddle).
8. CC/RQ output straddle and 128-bit address-aligned mode at 512 are not implemented. (CQ and RC input straddle are.) A discontinued straddled CQ TLP is flagged but, as in GAP 3, not rolled back.
9. Core-managed tag mode (`pcie_rq_tag*`) is not used; the design needs the IP configured with client tags. Extended tags (> 32 tags) are not used.
10. `cfg_function_status` (bus master enable), `cfg_rcb_status`, MSI enable/mask are not consulted (MSI-X enable and function mask are): the DMA does not check Bus Master Enable and the MSI is raised even if `cfg_interrupt_msi_enable[0]` is low (a model that fails the MSI is retried up to 16 times).
11. No completion timeout: a read whose completion never arrives and never produces an RC timeout descriptor (error code `1001`) hangs the DMA (BUSY stays set).
12. `s_axis_cc_tready` / `s_axis_rq_tready` are 4 bits wide in the generated ports; PG213 says all four are equal, so they are AND-reduced.

## Testbench

`tb/tb_pcie4_ref_ep.sv` (parameters `AXI_W`, `ADDR_MODE`, `BP`): hand-built CQ descriptors (writes with partial byte enables, reads of every
small length/alignment, reads crossing RCB boundaries at three max-payload settings, zero-length read, IO/atomic-style UR, BAR1 read UR, dropped posted
requests, register window), per-packet CC parser with an independent split model, tkeep/tlast/tvalid-hold/stable-data checks on CC and RQ, and a
behavioural root complex (host memory, completions in random sizes and order across tags, UR injection) driving seven DMA runs: 8 KiB with 128 B
reads (more than 32 reads, so the tag pool stalls) crossing a 4 KiB boundary, unaligned sources, large MRRS, MSI `fail` then retry, a 16-byte run,
an injected UR (ERROR, no write-back, one MSI), a rejected LEN = 0, and a clean run after an error. The testbench also queues TLPs and sends them as one stream (`enq_read`/`enq_write`/`batch_run`: two reads in one beat with different tags, byte-enable writes in each half, a long write ending in the lower half with the next TLP starting in the upper half, a dropped BAR2 write between reads, random batches); with `CQ_ST` they are packed by `st_pack` into straddled CQ beats, otherwise they go one packet at a time, so the expected values are validated on the non-straddled DUT too. With `RC_ST` the host model batches 1 to 4 completions per flush (also bursts of 1-dword completions, four per 512-bit beat) and packs them into straddled RC beats (256 bits: 2 TLPs, the lane-16 start of S9; 512: `RC_4` selects 2 or 4 TLPs); it counts beats with 2/3/4 starts and checks the counts are non-zero. It checks that CC/RQ never drive a second-TLP field.
`run_tb.sh` builds and runs it under Verilator
5 and iverilog -g2012 for every configuration (`W:ADDR_MODE[:BP[:USE_SEQ[:CQ_ST[:RC_ST[:RC_4]]]]]`; BP = 0 turns random backpressure off; USE_SEQ = 1 enables the
sequence-number wait, with the testbench echoing `pcie_rq_seq_num0` for every write-back TLP and checking it equals the chunk index).
Last line printed: `TB RESULT: PASS (...)`. Check counts differ slightly between simulators (shared random draw order); only PASS/FAIL is comparable.
