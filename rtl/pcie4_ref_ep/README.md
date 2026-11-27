<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. -->
# pcie4_ref_ep: reference endpoint for the pcie4_uscale_plus user interface

Device-under-test for the end-to-end (G-TL) tests of the Rust model of the AMD UltraScale+ PCIe integrated block
(`docs/design/pcie-tl-shell.md`). Written from scratch from `docs/ref/pcie4_uscale_plus_ports.md` (port names, widths)
and `docs/ref/pg213-axis.md` (descriptors, tuser, alignment, handshake). Port names are the block's with the directions
reversed: the block's `m_axis_cq_*` are this module's inputs, its `s_axis_rq_*` are this module's outputs, and so on.

Files: `pcie4_ref_ep.sv` (module `pcie4_ref_ep` and its sub-modules `ep_rx_deser`, `ep_tx_pkt`, `ep_pio`, `ep_dma`),
`tb/tb_pcie4_ref_ep.sv`, `run_tb.sh`.

## Parameters

| parameter | default | meaning |
|---|---|---|
| `AXI_W` | 64 | 64, 128, 256 or 512; sets tdata/tkeep/tuser widths exactly as the port table |
| `ALIGN` | `"DWORD"` | CQ/CC alignment: `"DWORD"` or `"ADDRESS"` (`"ADDRESS_ALIGNED"` is accepted too). RQ/RC are always Dword-aligned (PG213 allows the pairs to be set separately). Forced to Dword-aligned when `AXI_W` = 512 |
| `USE_SEQ_NUM` | 0 | 1: after the last write-back TLP wait for the matching `pcie_rq_seq_num*` echo before raising the MSI (PG213 3.6). Default 0 because a model that never drives the echo would hang the DMA. With 0 the MSI may overtake the last write-back MWr inside the block (PG213 3.6 ordering hazard); the testbench exercises the 1 path (config `64:0:1:1` etc.) |

## Ports

Every CQ/CC/RQ/RC port of the block at width `AXI_W` (including the 4-bit `s_axis_{cc,rq}_tready`, which is AND-reduced),
`user_clk`/`user_reset`/`user_lnk_up` (inputs here, the block drives them), `pcie_rq_seq_num0/1`+`vld`, `pcie_rq_tag0/1`+`vld`,
`pcie_rq_tag_av`, `pcie_tfc_nph_av`, `pcie_tfc_npd_av`, `pcie_cq_np_req` (driven `2'b11`: no selective backpressure),
`pcie_cq_np_req_count`, `cfg_max_payload`, `cfg_max_read_req`, and the MSI group `cfg_interrupt_msi_{enable,mmenable,mask_update,data,
select,int,pending_status,pending_status_data_enable,pending_status_function_num,sent,fail,attr,tph_present,tph_type,tph_st_tag,
function_number}`. Everything else of the 137-port set (serial lanes, `cfg_mgmt_*`, `cfg_fc_*`, legacy INTx, MSI-X, power, FLR, ...) is
not part of this application; a wrapper ties them off. Inputs read but not used: `user_lnk_up`, `pcie_rq_tag*`, `pcie_rq_tag_av`,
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
DONE is set and one MSI is raised: `cfg_interrupt_msi_int[0]` is pulsed for one cycle, then `sent` or `fail` is awaited (up to 16
tries; on exhaustion MSI_FAIL is set). BUSY clears after `sent`. DONE precedes the MSI TLP so a host that wakes on the interrupt sees it.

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
| 512 | 183/81/137/161 | yes, straddle off | no (PG213 128-bit sub-beat rule not implemented; `ALIGN` is forced to Dword) | tested Dword-aligned |

Not supported at any width: straddle (CQ/CC/RQ 512, RC 256/512; the descriptors' `is_sop*`/`is_eop*` straddle fields are only driven for the single-TLP-per-beat case at 512),
multi-function/VF, atomics, MSI-X, INTx, ECRC, TPH.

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
7. 512-bit RQ `is_eop0_ptr`, `is_sop` etc.: only the single-TLP-per-beat encodings are driven (`is_sop=01` on the first beat, `is_eop=01` and the last-dword offset on the last beat).
8. Straddle (see above) and 128-bit address-aligned mode at 512 are not implemented.
9. Core-managed tag mode (`pcie_rq_tag*`) is not used; the design needs the IP configured with client tags. Extended tags (> 32 tags) are not used.
10. `cfg_function_status` (bus master enable), `cfg_rcb_status`, MSI enable/mask are not consulted: the DMA does not check Bus Master Enable and the MSI is raised even if `cfg_interrupt_msi_enable[0]` is low (a model that fails the MSI is retried up to 16 times).
11. No completion timeout: a read whose completion never arrives and never produces an RC timeout descriptor (error code `1001`) hangs the DMA (BUSY stays set).
12. `s_axis_cc_tready` / `s_axis_rq_tready` are 4 bits wide in the generated ports; PG213 says all four are equal, so they are AND-reduced.

## Testbench

`tb/tb_pcie4_ref_ep.sv` (parameters `AXI_W`, `ADDR_MODE`, `BP`): hand-built CQ descriptors (writes with partial byte enables, reads of every
small length/alignment, reads crossing RCB boundaries at three max-payload settings, zero-length read, IO/atomic-style UR, BAR1 read UR, dropped posted
requests, register window), per-packet CC parser with an independent split model, tkeep/tlast/tvalid-hold/stable-data checks on CC and RQ, and a
behavioural root complex (host memory, completions in random sizes and order across tags, UR injection) driving seven DMA runs: 8 KiB with 128 B
reads (more than 32 reads, so the tag pool stalls) crossing a 4 KiB boundary, unaligned sources, large MRRS, MSI `fail` then retry, a 16-byte run,
an injected UR (ERROR, no write-back, one MSI), a rejected LEN = 0, and a clean run after an error. `run_tb.sh` builds and runs it under Verilator
5 and iverilog -g2012 for every configuration (`W:ADDR_MODE[:BP[:USE_SEQ]]`; BP = 0 turns random backpressure off; USE_SEQ = 1 enables the
sequence-number wait, with the testbench echoing `pcie_rq_seq_num0` for every write-back TLP and checking it equals the chunk index).
Last line printed: `TB RESULT: PASS (...)`. Check counts differ slightly between simulators (shared random draw order); only PASS/FAIL is comparable.
