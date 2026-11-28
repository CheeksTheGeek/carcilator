<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. -->
# pcie4_ref_ep: reference endpoint for the pcie4_uscale_plus user interface

Device-under-test for the end-to-end (G-TL) tests of the Rust model of the AMD UltraScale+ PCIe integrated block
(`docs/design/pcie-tl-shell.md`). Written from scratch from `docs/ref/pcie4_uscale_plus_ports.md` (port names, widths)
and `docs/ref/pg213-axis.md` (descriptors, tuser, alignment, handshake). Port names are the block's with the directions
reversed: the block's `m_axis_cq_*` are this module's inputs, its `s_axis_rq_*` are this module's outputs, and so on.

Files: `pcie4_ref_ep.sv` (module `pcie4_ref_ep` and its sub-modules `ep_rx_deser`, `ep_tx_pkt`, `ep_pio`, `ep_msix`, `ep_dma`),
`ep_strad.sv` (the straddle helpers `ep_rx_strad` and `ep_tx_strad`, shared with `rtl/pcie4_pio`; compile it with the application),
`tb/tb_pcie4_ref_ep.sv`, `run_tb.sh`.

## Parameters

| parameter | default | meaning |
|---|---|---|
| `AXI_W` | 64 | 64, 128, 256 or 512; sets tdata/tkeep/tuser widths exactly as the port table |
| `ALIGN` | `"DWORD"` | CQ/CC alignment: `"DWORD"` or `"ADDRESS"` (`"ADDRESS_ALIGNED"` is accepted too); at 512 bits it is the 128-bit address-aligned mode |
| `RQ_ALIGN` | `"DWORD"` | RQ/RC alignment, the same values (PG213 lets the two pairs be set separately; address-aligned RC needs address-aligned RQ, which this parameter gives both) |
| `CQ_STRADDLE` | 0 | 1: the CQ input is a straddled stream (512 bits only, up to 2 TLPs per beat, `tlast`/`tkeep` ignored); set from `AXISTEN_IF_EXT_512_CQ_STRADDLE` |
| `CC_STRADDLE` | 0 | 1: the CC output is a straddled stream (512 bits only; `ep_tx_strad`, see Straddle); set from `AXISTEN_IF_EXT_512_CC_STRADDLE` |
| `RQ_STRADDLE` | 0 | 1: the RQ output is a straddled stream (512 bits only); set from `AXISTEN_IF_EXT_512_RQ_STRADDLE` |
| `RC_STRADDLE` | 0 | 1: the RC input is a straddled stream (256 bits: 2 TLPs, 512 bits: up to 4); ignored at 64/128; set from `AXISTEN_IF_RC_STRADDLE` (256) / `AXISTEN_IF_EXT_512_RC_STRADDLE` (512) |
| `RC_4TLP` | 0 | RC 512 four-TLP mode (`AXISTEN_IF_EXT_512_RC_4TLP_STRADDLE`). The decoder takes the start/end counts from `is_sop`/`is_eop` in either mode (STRADDLE.md S15), so the parameter changes no logic; it is accepted so the shell's generator can pass the option through |
| `MSIX_NV` | 1 | MSI-X table entries mirrored from BAR0 writes (the shell's table size; at most 256). The gen_tb generator passes `PF0_MSIX_CAP_TABLE_SIZE` + 1 |
| `MSIX_TBL_OFF` | `'hE000` | byte offset of the MSI-X table in BAR0 (the shell's `PF0_MSIX_CAP_TABLE_OFFSET`; the testbench generator passes it) |
| `MSIX_PBA_OFF` | 0 | byte offset of the MSI-X PBA in BAR0 (the shell's `PF0_MSIX_CAP_PBA_OFFSET`; the generator passes it when the IP has MSI-X); 0 = no PBA window |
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
| 0xF018 | IRQ_CTRL | RW | what a completion raises: bit0 = MSI-X (vector in bits[15:8]; a masked vector stays pending in the PBA), bit1 = INTx (INTA); both 0 = MSI vector 0 (reset value). Written only while not BUSY |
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
selected vector is requested from `ep_msix`: its PBA bit is set and the message of the table entry goes out as soon as MSI-X is enabled,
the function mask is clear and the vector's mask bit (entry control bit 0) is clear, so a masked vector stays pending and is delivered
when it is unmasked; MSI_FAIL is set only when MSI-X is disabled or the vector is outside the table; BUSY clears at once), or INTx
(`cfg_interrupt_int[0]` held high until IRQ_STATUS is cleared; BUSY clears at once). For MSI `sent` or `fail` is awaited (up to 16 tries;
on exhaustion MSI_FAIL is set); BUSY clears after `sent`; an MSI-X message that fails is retried by `ep_msix` the same way (MSI_FAIL
when it gives up). DONE precedes the interrupt so a host that wakes on it sees it. Without the sequence-number echo
(`USE_SEQ_NUM` = 0) the interrupt waits until the packet engine has sent the last write-back (`D_FLUSH`), which matters when it holds an
open straddled beat.

### MSI-X table

The host writes the table through BAR0 (the PIO path writes the RAM); the endpoint also mirrors the writes to the table
(`MSIX_TBL_OFF`, `MSIX_NV` entries of 16 bytes: address low/high, data, vector control) in a register array and raises MSI-X from the
mirror. The PBA (`MSIX_PBA_OFF` = `PF0_MSIX_CAP_PBA_OFFSET`, 0xF800 in the samples; one bit per vector, 32 vectors per dword) is a
read-only window in BAR0 backed by the pending bits of `ep_msix` (PIO writes there are dropped). A request sets the vector's bit; a scan
over the vectors delivers every pending vector that is unmasked (per-vector mask bit of the mirrored table honoured, function mask
`cfg_interrupt_msix_mask[0]`, enable `cfg_interrupt_msix_enable[0]`) with `cfg_interrupt_msix_int` and the entry's address / data, and
clears the bit when `cfg_interrupt_msi_sent` answers (the shell core answers MSI and MSI-X on the same port); on `fail` the message is
retried up to 16 times. Unmasking (a BAR0 write of the entry's control dword) therefore delivers a pending message. Behind QEMU the
guest's table is QEMU's own (accesses to the table range of BAR0 never reach the endpoint); QEMU keeps its own PBA region disabled
for this device, so a guest read at the PBA offset does reach the endpoint's PBA, which stays 0 there: the endpoint's table is
programmed by the vfio-user bridge's root complex (`host::MSIX_ADDR`, `MSIX_DATA | vector`), not by the guest, and is never masked
(`tools/guest/carc_ref_drv.c` therefore checks QEMU's masked-vector behaviour: no interrupt while the guest has the vector masked,
delivery on unmask). The endpoint's own PBA is checked by the `msix_pba` host program (`tools/pcie4/run_all.sh`, the table written
through BAR0 by the root complex) and by the testbench.

### Function-level reset

While `cfg_flr_in_process[0]` is high every register and state machine of the endpoint is held in reset (the RAM and the MSI-X
mirror, being memory, keep their contents); `cfg_flr_done[0]` pulses once per FLR, 8 cycles after the reset starts.

## PIO target

* CQ memory write, BAR0: bytes are stored honouring `first_be`/`last_be` (single-dword requests use `first_be` only); zero-length writes
  (first_be = 0) store nothing; writes into the register window go to the registers. A write is buffered until its TLP ends and
  committed only if it was not discontinued: the payload dwords go into a 256-dword buffer, and when the last beat arrives without
  `discontinue` they are replayed one dword per cycle into the RAM / register window, so a discontinued write changes nothing, not
  even the register window (a discontinued write of GO does not start a DMA). The next TLP is not consumed until the replay is over
  (and not while an earlier read is still filling its completion), so TLP order is preserved.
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
* Transmit (CC, RQ), not straddled: a whole packet is built in an internal buffer first (RAM reads, masking), then streamed at one beat
  per cycle with `tvalid` held for the whole packet, data/tkeep/tlast/tuser stable while `tready` is low, `tlast` on the last beat,
  `tkeep` contiguous from dword 0 (including the null gap dwords of address-aligned mode), a short last beat only when the packet does
  not fill the bus. Straddled: see Straddle.
* Alignment (two pairs, `ALIGN` for CQ/CC and `RQ_ALIGN` for RQ/RC): Dword-aligned (payload right after the 16 B CQ / 12 B CC / 16 B RQ /
  12 B RC descriptor, `n = (12 + A mod 4) mod w` for CC). Address-aligned CQ/CC: below 512 bits the payload starts in the beat after the
  descriptor at dword `A mod (w/4)` (`A` = request address for CQ, lower address for CC; CC error completions use dword 0); at 512
  bits (128-bit address-aligned) it starts in the descriptor's beat after the 128-bit sub-beat holding the descriptor, at dword
  `4 + (A/4 mod 4)`. Address-aligned RQ/RC: RQ `addr_offset` = the host address dword modulo the same modulus (`tuser[10:8]` below 512,
  `[19:16]` at 512; reads carry 0), the RQ payload placed as for CQ; an RC completion's payload is placed at the offset of its lower
  address (descriptor bits 11:2) the same way (what the shell core's RC packer does). Straddle needs the Dword-aligned mode of its pair
  (PG213 3.4: a configuration error otherwise, `$fatal` at elaboration).
* RQ descriptor: request type, 62-bit dword address, dword count, client tag, requester ID enable = 0 (requester function/bus 0), TC/attr 0,
  `first_be = 0xF`, `last_be = 0xF` (0 for one-dword TLPs), per PG213 3.2.

## Widths covered

| AXI_W | tuser (CQ/CC/RQ/RC) | Dword-aligned | Address-aligned (CQ/CC) | status |
|---|---|---|---|---|
| 64 | 88/33/62/75 | yes | yes | fully tested |
| 128 | 88/33/62/75 | yes | yes | fully tested |
| 256 | 88/33/62/75 | yes | yes | fully tested |
| 512 | 183/81/137/161 | yes, straddle on or off | yes, 128-bit address-aligned (no straddle) | fully tested |

Not supported at any width: multi-function/VF, atomics, ECRC, TPH, per-vector MSI (not MSI-X) masking.

### Straddle

Input straddle is implemented (`ep_rx_strad`, rules of `crates/pcie4-axis/STRADDLE.md`, PG213 3.4): the CQ stream at 512 bits
(`CQ_STRADDLE`; `is_sop[1:0]`/`is_sop0_ptr`/`is_sop1_ptr`, `is_eop[1:0]`/`is_eop0_ptr`/`is_eop1_ptr`, per-slot `first_be`/`last_be`
nibble k = k-th start of the beat, `discontinue` attached to the TLP that ends last in the beat), the RC stream at 256 bits
(`is_sof_0/1`, `is_eof_0/1`; no start pointer: lane 0, or lane 16 behind a TLP that continues into the beat) and at 512 bits
(`is_sop[3:0]` + 4 start pointers, `is_eop[3:0]` + 4 end pointers). With straddle the stream is continuous: `tkeep` and `tlast` are
ignored and TLP boundaries come only from the markers (a TLP may continue over beats, gaps between TLPs are ignored). The decoder
walks a beat one dword per cycle, so a straddled beat is still consumed at less than one beat per cycle (a correctness reference).
RC `byte_en` is not used (payload validity comes from the descriptor dword count).

**CC and RQ outputs** are straddled streams (`ep_tx_strad`) when `CC_STRADDLE` / `RQ_STRADDLE` is set (512 bits); with the option off
they are one TLP per packet with `tlast`/`tkeep` framing plus the single-TLP markers at 512 (`is_sop` = 01 on the first beat, `is_eop` =
01 and the last-dword offset on the last beat), every second-TLP field 0, which the testbench checks. The straddled output: TLPs are
built dword by dword into a 64-beat ring (the packet-engine interface is the same, `done` pulses when the TLP is in the ring) and placed
greedily by the rule of STRADDLE.md S11 (each TLP starts at the first 8-dword granule at or after the end of the previous one, lane 0
or lane 32, the latter only behind a TLP that ends in the same beat at dword <= 7). A beat whose last TLP ends at dword <= 7 is held
back (`busy` low, at most 32 cycles, at most 20 queued beats) until the next job has been placed, so TLPs that follow each other
closely share a beat (completions of back-to-back reads, the read requests of the DMA engine, write-backs); then the whole stream is
driven (`tvalid` held, `tkeep` all ones, `tlast` 0, null dwords between TLPs, markers by slot ordinal: `is_sop0_ptr` / `is_sop1_ptr`,
`is_eop0_ptr` / `is_eop1_ptr`, RQ `first_be`/`last_be` nibble k and `seq_num0`/`seq_num1` of the k-th start of the beat). A job that arrives
while the engine leaves the held beat for the stream in the same cycle is not lost (the job strobe is held until `accept`). The
testbench deframes both streams itself, checks every rule above (granule, S6, thermometer codes, unused second-slot fields 0, nulls
between TLPs) and requires beats with two starts and with two ends on each straddled output.

## GAP list

Marked `// GAP:` in the source where applicable.

1. `m_axis_cq_tuser[87:85]` (64/128/256): port width 88, fields defined to bit 84. Bits 87:85 are ignored.
2. `s_axis_cc_tuser` / `s_axis_rq_tuser` parity fields and `m_axis_*_tuser` parity, `byte_en`, `tph_*`, `is_sof_*`/`is_eof_*`: not generated (driven 0) / not checked.
   Payload validity comes from tkeep + descriptor dword count (+ first/last BE on CQ).
3. CQ/RC `discontinue` handling: RC discontinue sets ERROR (the completion's data may already have been written to the RAM when the
   flag arrives on the last beat: the run fails, nothing is rolled back). CQ discontinue is rolled back (writes are buffered until the
   TLP ends, see the PIO target); a discontinued CQ read is not specified (no payload) and not treated specially.
4. UR completion dword 4 (copy of `first_be`/`last_be`/TPH): PG213 does not give the bit positions; assumed `{tph_st_tag, tph_type, tph_present, last_be, first_be}` LSB-first, TPH = 0.
   In address-aligned mode the 5 trailing UR dwords (dword 4 + the 4 request descriptor dwords) are placed in a new beat at lane 0 after a null gap (PG213 3.1: non-read completions use lane 0; the doc only says "one packet of 8 Dwords"). The testbench uses the same placement rule, so it does not independently confirm it.
5. CC descriptor bit 47 and RC descriptor bits 31 and 47 have no documented field: driven 0 / ignored.
6. The byte count of a UR completion is 4 (PG213 lists 4 for I/O completions; for UR on a memory read the value is not specified).
7. 512-bit CC/RQ `is_sop`, `is_eop`, pointers: without straddle the single-TLP-per-packet encodings are driven (`is_sop=01` on the first beat, `is_eop=01` and the last-dword offset on the last beat); with straddle the slot-ordinal encodings of STRADDLE.md S7/S12 (see Straddle). `discontinue` is never driven on CC/RQ and `tph_*` is 0.
8. The straddled output holds a beat that ends a TLP at dword <= 7 for up to 32 cycles waiting for a follower: a lone TLP is therefore delayed by that long, and an interrupt that must follow the last write-back waits for the stream to drain (`D_FLUSH`, or the sequence-number echo). The straddled CQ stream's `discontinue` is attached to the TLP that ends last in its beat (S14), which the testbench respects when it packs discontinued writes (a discontinued TLP is never the second start of a beat and nothing starts behind it in its last beat).
9. Core-managed tag mode (`pcie_rq_tag*`) is not used; the design needs the IP configured with client tags. Extended tags (> 32 tags) are not used.
10. `cfg_function_status` (bus master enable), `cfg_rcb_status`, MSI enable/mask are not consulted (MSI-X enable and function mask are): the DMA does not check Bus Master Enable and the MSI is raised even if `cfg_interrupt_msi_enable[0]` is low (a model that fails the MSI is retried up to 16 times). The Command register's INTx Disable bit is honoured by the shell core (it forces `cfg_interrupt_int` to 0), not by this application. MSI and MSI-X share the `cfg_interrupt_msi_sent/fail` answers, so an MSI raised while an MSI-X message is in flight could take its `sent`.
11. No completion timeout: a read whose completion never arrives and never produces an RC timeout descriptor (error code `1001`) hangs the DMA (BUSY stays set).
12. `s_axis_cc_tready` / `s_axis_rq_tready` are 4 bits wide in the generated ports; PG213 says all four are equal, so they are AND-reduced.

## Testbench

`tb/tb_pcie4_ref_ep.sv` (parameters `AXI_W`, `ADDR_MODE`, `BP`, `USE_SEQ`, `CQ_ST`, `RC_ST`, `RC_4`, `RQ_ADDR`, `CC_ST`, `RQ_ST`): hand-built CQ descriptors (writes with partial byte enables, reads of every
small length/alignment, reads crossing RCB boundaries at three max-payload settings, zero-length read, IO/atomic-style UR, BAR1 read UR, dropped posted
requests, register window), per-packet CC parser with an independent split model, tkeep/tlast/tvalid-hold/stable-data checks on CC and RQ, and a
behavioural root complex (host memory, completions in random sizes and order across tags, UR injection) driving seven DMA runs: 8 KiB with 128 B
reads (more than 32 reads, so the tag pool stalls) crossing a 4 KiB boundary, unaligned sources, large MRRS, MSI `fail` then retry, a 16-byte run,
an injected UR (ERROR, no write-back, one MSI), a rejected LEN = 0, and a clean run after an error. The testbench also queues TLPs and sends them as one stream (`enq_read`/`enq_write`/`batch_run`: two reads in one beat with different tags, byte-enable writes in each half, a long write ending in the lower half with the next TLP starting in the upper half, a dropped BAR2 write between reads, random batches); with `CQ_ST` they are packed by `st_pack` into straddled CQ beats, otherwise they go one packet at a time, so the expected values are validated on the non-straddled DUT too. With `RC_ST` the host model batches 1 to 4 completions per flush (also bursts of 1-dword completions, four per 512-bit beat) and packs them into straddled RC beats (256 bits: 2 TLPs, the lane-16 start of S9; 512: `RC_4` selects 2 or 4 TLPs); it counts beats with 2/3/4 starts and checks the counts are non-zero. Without `CC_ST`/`RQ_ST` it checks that CC/RQ never drive a second-TLP field; with them (512 bits) it deframes the straddled output itself and checks it (see Straddle) and counts beats with two starts / two ends (required non-zero). `RQ_ADDR` makes the RQ/RC pair address-aligned independently of `ADDR_MODE` (the RC responder places payloads at the lower-address offset, the RQ monitor takes the payload from `addr_offset` and checks it); at 512 bits `ADDR_MODE` is the 128-bit address-aligned mode.
After the batches: discontinued writes (alone, in a stream where the stream packer keeps S14, to a RAM range that is read back afterwards, and a discontinued write of GO whose effect would be an ERROR + MSI), and after the DMA runs the MSI-X block: a 16-entry table written through BAR0, PBA reads at `PBA_OFF`, an unmasked vector (message with the entry's address/data, PBA clear), a masked vector (nothing sent, PBA bit set, STATUS DONE without MSI_FAIL, PBA write ignored, delivery on unmask, PBA clear), the function mask, MSI-X disabled and a vector outside the table (MSI_FAIL, nothing pending) and a message that fails once (retried).
`run_tb.sh` builds and runs it under Verilator
5 and iverilog -g2012 for every configuration (`W:ADDR_MODE[:BP[:USE_SEQ[:CQ_ST[:RC_ST[:RC_4[:RQ_ADDR[:CC_ST[:RQ_ST]]]]]]]]`; BP = 0 turns random backpressure off; USE_SEQ = 1 enables the
sequence-number wait, with the testbench echoing `pcie_rq_seq_num0` for every write-back TLP and checking it equals the chunk index; `ep_strad.sv` is compiled with the application).
Last line printed: `TB RESULT: PASS (...)`. Check counts differ slightly between simulators (shared random draw order); only PASS/FAIL is comparable.
