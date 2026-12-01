# qdma (QDMA Subsystem for PCI Express, PG302 v5.1): behaviour reference for the shell

Sources (all public): the PG302 v5.1 product guide (November 20, 2025; downloaded with the docs.amd.com `khub` API to
`/mnt/ssd/carc-models-specs/pg302/pg302-v5.1.pdf`, 225 pages, text in `pg302-v5.1.txt`), the AMD "Register Reference File" zip that PG302
links (`qdma-v5-1-register-map.zip`, public at download.amd.com, unpacked to `/mnt/ssd/carc-models-specs/pg302/regmap/`: `qdma_v5_1_pf_registers.csv`,
`qdma_v5_1_vf_registers.csv`, `qdma_v5_1_bridge_registers.csv`), the AMD Linux driver `Xilinx/dma_ip_drivers` `QDMA/linux-kernel` (commit
`a918c5196a09`, the same commit as the XDMA driver; used only to cross-check bit positions the guide gives), and the Vivado 2025.2 `qdma` v5.1
IP property dump / instantiation templates for port lists (`docs/ref/qdma_ports.md`, `tools/qdma/ports.sh`). Citations are "PG302 Table N, p. P" /
"CSV `<register>`". **[I]** marks every detail the guide leaves open and the model therefore chooses. The register offsets of the
CSV are relative to the DMA BAR; PG302 section "QDMA PF Address Register Space" (Table 84, p. 141) adds the BAR position:
the CSV mailbox offsets 0x2400.. are the guide's 0x22400.. (the guide adds the 0x20000 mailbox block base).

## 1. Functions, BARs, queues

* **Functions.** 4 PFs (PF0..PF3) and, with SR-IOV, up to 252 VFs in the Vivado IP (`PFn_SRIOV_CAP_INITIAL_VF` per PF, default 4; the
  properties `PFn_SRIOV_FIRST_VF_OFFSET` = 1, 4, 7, 10 and `PFn_SRIOV_VF_DEVICE_ID` = A03F, A13F, A23F, A33F in the Vivado dump;
  PF device IDs 903F, 913F, 923F, 933F, vendor 10EE). Function numbers: PF0..3 = 0..3; the model numbers the VFs after them, PF0's first ([I]: PG302 gives the VF routing-ID arithmetic of the SR-IOV capability, not a flat QDMA function number; the Vivado dump of the SR-IOV variant sets `PFn_SRIOV_FIRST_VF_OFFSET` / `VF_DEVICE_ID` as above; the real numbering reaches the model as the CQ requester function).
* **BARs** (Vivado dump, defaults): PF BAR0 = DMA register space (64-bit, 256 KB with the MSI-X table in it at 0x30000), BAR2 = AXI4-Lite master (4 KB),
  optional AXI bridge master BAR. VF: `pf0_sriov_bar0_type = DMA` (32 KB, VF DMA space), `sriov_bar2 = AXI_Lite_Master` (4 KB) (CSV `pfN_sriov_barX_*`).
* **Queues.** Up to 2048 queues (`QDMA_GLBL2_CHANNEL_QDMA_CAP.multiq_max` = queues - 1, CSV 0x120; Vivado `num_queues` 512 default, max 2048).
  A queue has an H2C ring and a C2H ring selected by the *software descriptor context* sel (0 C2H, 1 H2C) and (stream C2H only) a completion
  ("CMPT", "WRB") ring; stream/MM selection is the context `is_mm` bit. QID is an absolute physical queue 0..2047 (PG302 p. 141, "Queue number
  is absolute Qnumber [0 to 2047]"); a function addresses its queues through its function-map base (section 5).

## 2. Descriptor formats

| structure | layout | source |
|---|---|---|
| MM descriptor (H2C and C2H), 32 B | `[63:0]` src_addr, `[79:64]` length in bytes (64K-1), `[127:80]` reserved, `[191:128]` dst_addr, `[255:192]` reserved. H2C: src = host, dst = AXI; C2H: src = AXI, dst = host | Table 9, p. 42 |
| H2C ST descriptor, 16 B | `[31:0]` metadata (to `m_axis_h2c_tuser_mdata`), `[47:32]` len, `[63:48]` reserved, `[95:64]` addr_l, `[127:96]` addr_h; in internal mode one descriptor = one packet | Table 11, p. 46 |
| C2H ST descriptor, 8 B | `[63:0]` destination address (buffer size is the per-queue global `QDMA_C2H_BUF_SZ[idx]`, CSV 0xAB0..0xAEC) | Table 13, p. 49 |
| Writeback status (MM and H2C ST), 8 B at ring entry `ring_size-1` | `[1:0]` err (bit 1 descriptor error, bit 0 DMA error), `[31:16]` cidx, `[47:32]` pidx | Table 10 p. 42, Table 12 p. 47 |
| Completion (CMPT) status, at the last CMPT ring entry | `[15:0]` pidx, `[31:16]` cidx, `[32]` color, `[34:33]` int_state (0 ISR, 1 TRIG), `[36:35]` error (0 none, 1 bad CIDX update, 2 descriptor error, 3 CMPT ring overflow) | Table 17, p. 63 |
| CMPT entry | 8, 16, 32 or 64 bytes (`desc_size`); `s_axis_c2h_cmpt_tdata` bytes copied; the optional **color** and **error** bit position come from `s_axis_c2h_cmpt_ctrl_col_idx / err_idx` (index 7 = not stamped) into the CSV `QDMA_C2H_CMPT_FORMAT_0..6` (0xBC4..0xBDC: `[15:0]` color_loc, `[31:16]` desc_err_loc, fixed at IP generation by `c2h_stream_cpl_col_bit_posN / err_bit_posN`) | Table 18, p. 64 |
| Interrupt aggregation ring entry, 8 B | `[63]` coal_color, `[62:39]` qid, `[38]` int_type (0 H2C, 1 C2H), `[37]` reserved, `[36:0]` stat_desc = `{err[1:0], int_st[1:0], color, cidx[15:0], pidx[15:0]}` | Tables 32, 33 p. 92-93 |

The ring has `ring_size` entries from the global table (CSV `QDMA_GLBL_RNG_SZ_1..10` at 0x204..0x240, 16 entries selected by the context `rng_sz`; the
value includes the status entry, reset 511 [I]: the driver programs its own values). Usable entries are `ring_size - 2`; PIDX never equals CIDX
and never uses the last entry (p. 37). Internal-mode queues require 32 B (MM), 16 B (H2C ST), 8 B (C2H ST) descriptors (Table 6 `dsc_sz`).

## 3. Context structures

All contexts are written/read through the indirect registers (section 4). Bit positions below are PG302's; the driver's `qdma_soft_reg.h`
word masks agree (checked for SW, CMPT, prefetch, HW, credit, interrupt and FMAP).

**Software descriptor context** (sel 0 = C2H, 1 = H2C; 256 bits, Table 6 p. 33-34): `[15:0]` pidx, `[16]` irq_arm, `[24:17]` fnc_id, `[32]` qen, `[33]` fcrd_en
(fetch credit; 1 for C2H ST), `[34]` wbi_chk, `[35]` wbi_intvl_en, `[36]` at, `[40:37]` fetch_max (max outstanding fetches; not modelled: descriptors per fetch come from `GLBL_DSC_CFG.Max_dsc_fetch`), `[47:44]` rng_sz, `[49:48]` dsc_sz (0 8B, 1 16B,
2 32B, 3 64B), `[50]` bypass, `[51]` mm_chn (0), `[52]` wbk_en, `[53]` irq_en, `[56:54]` port_id, `[57]` irq_no_last, `[59:58]` err (bit 1 dma, bit 0 dsc),
`[60]` err_wb_sent, `[61]` irq_req, `[62]` mrkr_dis, `[63]` is_mm, `[127:64]` dsc_base (4 KB aligned), `[138:128]` vec, `[139]` int_aggr.
**Hardware descriptor context** (sel 2 C2H, 3 H2C; Table 7 p. 35): `[15:0]` cidx, `[31:16]` crd_use, `[40]` dsc_pnd, `[41]` idl_stp_b (set when enabled),
`[42]` evt_pnd, `[46:43]` fetch_pnd. **Credit context** (sel 4 C2H, 5 H2C; Table 8): `[15:0]` credt. All three are cleared (CLR) before the queue is enabled.
**C2H prefetch context** (sel 7; Table 14 p. 49): `[0]` bypass (simple bypass), `[4:1]` buf_size_idx, `[7:5]` port_id, `[26]` err, `[27]` pfch_en, `[28]` pfch, `[44:29]` sw_crdt, `[45]` valid.
**Completion context** (sel 6; Table 16 p. 60-62): `[0]` en_stat_desc, `[1]` en_int, `[4:2]` trig_mode (0 disabled, 1 every, 3 user, 4 user_timer; PG302 lists 0x2 reserved and 0x5 reserved
here while the CIDX register encodes 2 User_Count and 5 User_Timer_Count, Table 89: [I] the model implements the Table 89 encodings for both), `[12:5]` fnc_id, `[20:17]` counter_idx,
`[24:21]` timer_idx, `[26:25]` int_st, `[27]` color, `[31:28]` qsize_idx, `[89:32]` baddr (bits 63:6 of a 64 B aligned base), `[91:90]` desc_size, `[107:92]` pidx, `[123:108]` cidx, `[124]` valid, `[126:125]` err,
`[127]` user_trig_pend, `[128]` timer_running, `[129]` full_upd, `[130]` ovf_chk_dis, `[131]` at, `[142:132]` vec, `[143]` int_aggr, `[144]` dis_int_on_vf, `[146]` dir_c2h, `[182:180]` port_id.
**Interrupt context** (sel 8; Table 31 p. 91): `[0]` valid, `[11:1]` vec, `[13]` int_st (0 wait trigger, 1 ISR running), `[14]` color, `[66:15]` baddr_4k, `[69:67]` page_size (0 = 4 KB .. 7 = 32 KB), `[81:70]` pidx,
`[82]` at, `[125:114]` func.
**Function map context** (sel 0xC; Table 34 p. 96): `[10:0]` qid_base, `[43:32]` qid_max (the driver writes two words: W0 qbase, W1 qmax).
**Host profile** (sel 0xA): written all zeros once before any other context (p. 96). **Function status / BME** (sel 0xD): per-function bus-master-enable ([I]: `[0]` = enable, modelled so a disabled function's DMA is dropped).
**Timer** (sel 0xB): only INV.

## 4. Indirect context programming and CSR map

* `QDMA_IND_CTXT_DATA[7:0]` 0x804..0x820 (the 256-bit data, word 0 first), `QDMA_IND_CTXT_MASK[7:0]` 0x824..0x840 (bit set = field written; the driver writes all ones), `QDMA_IND_CTXT_CMD` 0x844:
  `[0]` busy, `[4:1]` sel, `[6:5]` op (0 CLR, 1 WR, 2 RD, 3 INV), `[19:7]` qid (function number for FMAP/FNC_STS, ring index for interrupt, host profile index) (CSV, p. 96). A write while busy is dropped. A CMPT context takes 5 words and the SW
  context 5 words ([159:0] used) [I] 8 words are always accepted. CLR zeros the context and, for a descriptor context, emits `tm_dsc_sts` with qinv; INV clears `qen` (descriptor) / `valid` and returns unused credits (p. 97).
* Global CSR (CSV): 0x00 Config block id (`[31:20]` 0x1fd, `[19:16]` 3, `[7:0]` version 1), 0x08/0x0C MPS/MRRS programmed, 0x10 system id, 0x14 MSI-X enable per PF, 0x18 data width (3 = 512), 0x20 MSI enable, 0x100 GLBL2 identifier (`[31:8]` 0x1fd700),
  0x114 CHANNEL_INST (`[17]` c2h_st, `[16]` h2c_st, `[11:8]` c2h MM engines, `[3:0]` h2c MM engines), 0x118 CHANNEL_MDMA, 0x11C CHANNEL_STRM, 0x120 QDMA_CAP `[11:0]` multiq_max, 0x134 MISC_CAP (driver `qdma_get_version`:
  `[31:28]` device id, `[27:24]` vivado release, `[23:20]` ip type, `[19:16]` rtl version), 0x204..0x240 ring sizes, 0x248/0x24C global error status/mask, 0x250 `GLBL_DSC_CFG` (`[2:0]` wb_acc_int: 4 << n descriptors; `[5:3]` max_dsc_fetch: 8 << n),
  0x2C4 legacy interrupt cfg (`[0]` en_lgcy_intr, `[1]` pending, write 1 to clear), 0xA00..0xA3C `C2H_TIMER_CNT[16]`, 0xA40..0xA7C `C2H_CNT_TH[16]` (threshold = value, "2 more than intended" [I]), 0xA80/0xA84 prefetch cfg, 0xAB0..0xAEC `C2H_BUF_SZ[16]`,
  0xAF0.. C2H errors, 0xB04 `GLBL_ERR_INT` (`[11:0]` func, `[22:12]` vec, `[23]` en_coal (must be 0), `[24]` err_int_arm), 0xB50 CMPT coalescing, 0xBC4..0xBDC CMPT formats, 0xE00.. H2C errors,
  0x1004 / 0x1104 / 0x1204 / 0x1304 `C2H_MM0 / MM1 / H2C_MM0 / MM1` control (`[0]` run, `[8]` errc_en), +0x3C status (`[0]` busy, so 0x1040 etc.), +0x44 completed descriptor count, 0x1408 `C2H_PFCH_BYP_QID` / 0x140C `_TAG` (simple-bypass prefetch tag: `[19:8]` qid, `[6:0]` tag).
  Registers the guide describes but this model does not exercise read 0 / ignore writes ([I]).
* **MM engines.** Two MM engines per direction (MM0 / MM1; Vivado dump `mm_chn` ...); a queue's `mm_chn` context bit is 0 (modelled: MM0). Descriptors reach an engine only while its `run` bit is set ("Any descriptor sent to an MM engine that is not running will be dropped", p. 41).
* **Direct queue registers** (Table 85-89, p. 141-144): per queue q at `0x18000 + 16 q` (PF, absolute qid) or `0x3000 + 16 q` (VF, function-relative qid): `+0` INT_CIDX (`[23:16]` ring_idx, `[15:0]` sw_cidx), `+4` H2C_DSC_PIDX (`[16]` irq_arm, `[15:0]`),
  `+8` C2H_DSC_PIDX, `+0xC` CMPT_CIDX (`[28]` irq_en, `[27]` en_sts_desc, `[26:24]` trigger_mode: 0 disabled, 1 every, 2 user_count, 3 user, 4 user_timer, 5 user_timer_count, `[23:20]` timer index, `[19:16]` counter index, `[15:0]` cidx).
  These update the context's pidx / irq_arm / cidx directly. An update to a queue outside the function's FMAP range is dropped and logged (`QDMA_GLBL_TRQ_ERR_STS` bit 5 `qid_range`, CSV; bit 1 is `vf_access_err`: a VF touching global registers or the function map).
* **MSI-X.** PF: table at 0x30000 (16 B per vector, up to 2K), PBA 0x34000; VF: table at 0x4000, PBA 0x4800, 32 vectors (Table 102). Each function has 8 vectors in the user-interrupt interface (p. 138); vectors of the queue contexts index the function's own table range ([I]: the model indexes `function * 8 + vec`
  for the user interface and the context `vec` is the absolute table index for queue interrupts, which is what the driver programs).

**Interrupt-ring ownership (INT_CIDX), rule INTR-OWN [I].** PG302 says nothing about who may write `QDMA_DMAP_SEL_INT_CIDX` for a ring. The model isolates: the write is accepted only if the ring context's `func` is the writer or the writer is that VF's parent PF; otherwise it is dropped, logged as `INTR-OWN` and `TRQ_ERR_STS.qid_range` is set (the closest documented bit).

## 5. Function map (FMAP) and QID-to-function

`FMAP[fn] = {qid_base, qid_max}` (indirect sel 0xC, qid = function number; PF only, p. 95). A function's relative queue `r` (VF direct space, or the qid the driver puts in its commands) is the physical queue `qid_base + r` if `r < qid_max`; "Direct register accesses to queue space beyond
what is allocated to the function ... is canceled and an error is logged". PF direct space is absolute, checked the same way against the PF's own range. The context's `fnc_id` is the function that owns the queue (used in the descriptor-fetch RID, interrupts, bypass `func`).

## 6. Engines

* **Descriptor engine** (p. 32-40). PIDX update -> `tm_dsc_sts` (new descriptors available) -> credits (if `fcrd_en`) -> fetch from `dsc_base + cidx*dsc_size`, up to `Max_dsc_fetch` descriptors, bounded by MRRS and 4 KB, one outstanding fetch per queue -> descriptors to the DMA engine (internal) or the `*_byp_out` port (bypass).
  Writeback / interrupt (internal MM and H2C ST): every `wb_acc_int` descriptors if `wbi_intvl_en`, and when the last descriptor at the current PIDX completed if `wbi_chk`; interrupt additionally needs `irq_en` and `irq_arm` (cleared when sent, a pending interrupt waits for the arm). Descriptor completion = H2C bresp / valid&ready, C2H MM = accepted by the TL.
  Errors invalidate the queue (`qen` cleared, err bits, writeback/interrupt once with the error, `tm_dsc_sts` with error and qinv, p. 40).
* **MM DMA** (p. 40-42): read source (PCIe or AXI) in chunks, write to the destination in order; zero-length / `no_dma` descriptors only produce status updates; `bresp` error -> queue error.
* **H2C ST** (p. 43-47): internal mode, one descriptor = one packet on `m_axis_h2c_*` (`tuser_qid`, `tuser_mdata` = descriptor metadata, `tuser_mty`, `tuser_zero_byte` for a zero-length descriptor, `tuser_err`); `tlast` on the last beat. Bypass: user returns `{addr, len, sop, eop, sdi, mrkr_req, no_dma, qid, cidx, func, port_id}`; a packet may span descriptors (SOP..EOP), the aligner packs them.
* **C2H ST** (p. 47-59): the user sends the packet on `s_axis_c2h_*` (`ctrl_len`, `ctrl_qid`, `ctrl_has_cmpt`, `ctrl_marker`, `mty`) and one CMPT beat on `s_axis_c2h_cmpt_*` (`tdata`, `size`, `ctrl_qid` = completion queue, `cmpt_type`, `wait_pld_pkt_id`, `user_trig`, `col_idx`, `err_idx`, `marker`, `no_wrb_marker`). The prefetch engine pairs
  the descriptors with packets (cache internal / cache bypass / simple bypass, Table 15 p. 50). A packet needs `ceil(len / buf_size)` descriptors of the queue's `buf_size[buf_size_idx]` (limit 31 x buffer); the data is written to the descriptors' addresses. With not enough descriptors the packet is **dropped** (`axis_c2h_status_drop`).
  The data packet ID counts packets from 1 (16-bit); a CMPT of type HAS_PLD (3) / NO_PLD_BUT_WAIT (1) is held until the packet with `wait_pld_pkt_id` was sent; NO_PLD_NO_WAIT (0) is immediate (immediate data). Marker packets / markers write the CMPT and return `qsts_out` op 0 with `{is_mrkr_rsp[26], cookie[25:3] = cmpt[22:0], retry_marker_req[2], err[1:0]}` (Table 82).
  **The model makes the C2H data length visible only through the CMPT entry the user composes** (as in the IP: PG302 says the user data "typically needs to specify the length", p. 59).
* **CMPT engine** (p. 59-70): writes the entry at `baddr + pidx*desc_size` (color = ctx color, flipped when pidx wraps; err bit stamped when `err_idx != 7`), `pidx++`; ring full (pidx+1 == cidx, unless `ovf_chk_dis`) -> drop the entry, `err = 3`, queue invalidated. Status descriptor at the last entry and interrupt per trigger mode
  (every / user / user_count: unread entries >= `C2H_CNT_TH[counter_idx]` / user_timer: `C2H_TIMER_CNT[timer_idx]` ticks / user_timer_count), only one interrupt outstanding per queue: "the way QDMA considers an interrupt serviced is by receiving a CIDX update"; the first CIDX update after reset moves `int_st` ISR -> TRIG ([I]: the model arms on any CMPT_CIDX write). Timer tick =
  `QDMA_C2H_INT_TIMER_TICK` 0xB0C ([I]: model tick = 1 cycle x value).
* **Interrupts** (p. 87-94): direct (context `vec` = MSI-X table index, `int_aggr` = 0) or aggregated: write an entry to the interrupt ring of the function (`ring_idx` = `vec` when `int_aggr`), wait for the write completion, send the MSI-X message of the ring context's `vec`; `int_st` -> 1 until the host writes INT_CIDX equal to the ring pidx; unequal -> another MSI-X.
  Ring size `page_size` 4 KB.. 32 KB, entries >= 3 x queues. Error interrupt: `GLBL_ERR_INT`; legacy: PF only, INTA, `en_lgcy_intr`.
* **User interrupts** (`usr_irq_in_vld/vec/fnc`, p. 138): held until `usr_irq_out_ack` or `usr_irq_out_fail`; MSI-X disabled -> fail; vector masked / function masked -> ack with the PBA bit set.
* **Descriptor bypass** (p. 38, 130-136): `h2c_byp_out_*` / `c2h_byp_out_*` (dsc, st_mm, dsc_sz, qid, error, func, cidx, port_id, pfch_tag, fmt, vld/rdy), inputs `h2c_byp_in_{st,mm}_*`, `c2h_byp_in_{mm,st_csh}_*` (Tables 71-74). A bypass queue's fetched descriptors go out; the user returns the descriptor
  with the CIDX echoed; `sdi` -> writeback / interrupt (if `irq_arm`), `mrkr_req` -> `qsts_out` marker response (op 1 H2C-ST, 2 C2H-MM, 3 H2C-MM, data `{err[16], cidx[15:0]}`, Table 83). Credits: `dsc_crdt_in_{vld,rdy,dir,fence,qid,crdt}` (Table 77).
  **Bypass ports as modelled (PG302 Tables 71-76, p. 130-136; every rule below is the table's own text).**
  * *Which ports exist.* The bypass ports follow the IP configuration (`dsc_byp_mode` = `Descriptor_bypass_and_internal`): `h2c_byp_out_*`,
    `c2h_byp_out_*` (11 + 12 ports), `h2c_byp_in_st_*` (14) and `c2h_byp_in_st_csh_*` (8) with the AXI-Stream interface, plus `h2c_byp_in_mm_*`
    / `c2h_byp_in_mm_*` (13 + 13) with the AXI-MM interface. The AXI-Stream-only IP therefore has **45** bypass ports and no `*_byp_in_mm_*`;
    `tools/qdma/samples/qdma_st512_byp.json` generates exactly the 152 ports of the Vivado 2025.2 instantiation template of that
    variant (`qdma_st512_byp` in `docs/ref/qdma_ports.md`: `CONFIG.dma_intf_sel_qdma AXI_Stream_with_Completion`, `dsc_byp_mode
    Descriptor_bypass_and_internal`; `tools/qdma/test_ports.py`, with mutations) and exactly the ports Xilinx/open-nic-shell's instance of
    its QDMA connects (`tools/oss/ip_ports_check.py`: 0 ports missing, 0 inputs left open).
  * *Out (Tables 75-76).* `dsc` carries the descriptor fetched from the host: H2C MM all 256 bits, H2C ST bits [127:0] (the 16-byte
    descriptor: metadata [31:0], length [47:32], address [127:64], as in internal mode), C2H ST bits [63:0] (the buffer address), C2H MM all 256
    bits. `st_mm` 0 = stream, 1 = MM. `dsc_sz` 0 / 1 / 2 / 3 = 8 / 16 / 32 / 64 B; **a 64 B descriptor takes two valid / ready cycles, the least
    significant 32 bytes first, and "CIDX and other queue information is valid only on the second beat"** (the first beat carries zeros in
    `qid`, `func`, `cidx`, `port_id`, `error`, `pfch_tag`: [I]; `BypOut::beats`). `cidx` is the ring index after the descriptor and must be echoed
    on the way back; `fmt` = 0 (standard descriptor, 1-7 reserved); `pfch_tag` (C2H) is the prefetch tag the user loops back in cache-bypass
    mode. `*_byp_out_rdy` "must be tied to 1 when the interface is not used" (open-nic-shell does).
  * *In, H2C stream (Table 71).* `sop` on the first descriptor of a packet and only there, `eop` on the last; `sdi` and `mrkr_req` "can only be
    set for an EOP descriptor"; a `no_dma` descriptor moves no data, needs `sop` and `eop` both set and ignores address and length; `no_dma` with
    `sdi` makes a status descriptor / interrupt without data, `no_dma` without `sdi` and `mrkr_req` is a NOP "completely consumed inside the
    QDMA"; `error` marks the queue in error and the descriptor is not processed; `cidx` is the status descriptor / interrupt-aggregation CIDX
    (leave it as received). One descriptor (`vld`) per cycle when `rdy`.
  * *In, C2H stream (Table 73).* `c2h_byp_in_st_csh_*` serves both cache bypass (loop `c2h_byp_out_pfch_tag` back) and simple bypass
    (the tag of `MDMA_C2H_PFCH_BYP_TAG` 0x140C); `addr` is where the DMA writes the data, `error` marks the queue.
  * *Rules checked (the model's, from the sentences above).* Each violation is logged as `qdma: <ID>: ...` and **stops the simulation with
    `PCIE4: FAIL`**: `BYP-ST-SOP` (SOP while a packet is open, or no SOP on the first descriptor), `BYP-ST-EOP-ONLY` (`sdi` / `mrkr_req` without
    EOP), `BYP-ST-NODMA` (`no_dma` without SOP and EOP), `BYP-Q` (a bypass-in descriptor for a queue that is not an enabled bypass queue of that
    kind: internal-mode queue, MM vs stream mismatch, disabled queue, qid out of range; the descriptor is dropped). Tests: `queues.rs`
    `bypass_st_rules_are_reported_by_id`, `bypass_in_for_a_queue_not_in_bypass_mode_is_dropped`, `a_64_byte_bypass_descriptor_takes_two_beats`;
    shell level `tests/shell.rs` `descriptor_bypass_stream` and, with the SystemVerilog user design `rtl/qdma_ref/qdma_user_byp_st.sv`,
    `tools/qdma/run_all.sh <dir> st512_byp st512_byp_fault1 .. st512_byp_fault4` (the fault runs must end in `PCIE4: FAIL` with their own rule id).
  * *Not modelled [I].* PG302 notes (after Table 76) that with the bypass option selected in the IDE but the bypass bit of the context clear, the
    `*_byp_out_vld` signals "get asserted with CIDX updates": an internal-mode queue's descriptors are not sent on the bypass-out ports here
    (an interface that ties `rdy` to 1, as open-nic-shell does, cannot tell). The IP's known hang ("QDMA hangs if the last descriptor without `sdi` has an
    error", Table 71: no writeback, `dsc_pend` stays set) is not reproduced: an `error` descriptor invalidates the queue and reports the error status.
* **Traffic manager** `tm_dsc_sts_{vld,rdy,byp,dir,mm,qid,avl,qinv,qen,irq_arm,error,pidx,port_id}` (Table 78 p. 137): one cycle per PIDX update (`avl` = new descriptors since the last update), per irq_arm 0->1, per queue invalidation (`qinv`, `avl` = credits held), per PIDX roll-over error.

## 7. Mailbox, FLR

* **Mailbox** (p. 98-100, Tables 90-111). Each function has a 128 B inbox and a 128 B outbox. VF space 0x5000: status 0x5000 (`[0]` i_msg_status, `[1]` o_msg_status), command 0x5004 (`[0]` msg_send, `[1]` msg_rcv), int vector 0x5008 (`[4:0]`), target fn 0x500C, int ctl 0x5010 (`[0]` int_en), RTL version 0x5014 (`0x1fd3_xxxx`), incoming 0x5800.., outgoing 0x5C00..;
  PF space = the same at 0x22400 + {0,4,8,0xC,0x10,0x14}, ack bits 0x22420..0x2243C (256 functions), FLR control 0x22500, incoming 0x22C00, outgoing 0x23000. VF -> its PF: fill the outbox, write msg_send; the PF sees `i_msg_status` and `cur_src_fn` (status `[11:4]`) at the top of its event queue, reads the PF *incoming* memory
  [I] (the guide says the PF reads its "incoming mailbox memory" for messages from functions, and for VF targets writes the VF's inbox through the target-function register), then writes msg_rcv: hardware clears the sender's o_msg_status and sets the PF ack bit for the sender [I]. PF -> VF: PF sets `target_fn_id`, writes its outbox, msg_send: the model copies the PF's outbox
  into the VF's inbox, sets the VF's i_msg_status; the VF's msg_rcv sets the PF ack bit of the VF and clears the PF's o_msg_status for it. Interrupts: `int_en` and the 5-bit vector of the function (VF: its own MSI-X vector number). The message format is the driver's, not the IP's ("The communication API must be defined by the driver", p. 98).
* **FLR** (PG302 "Function Level Reset" p. 103-104, Table 36, Table 98, Table 70; the p. 103 text resolves what was [I] here). Three steps, all driver-run on the PF:
  (1) **pre-FLR**: software writes 1 to bit 0 of the function's FLR Control/Status register at `MB_base + 0x100` (PF 0x22500, Table 98; VF 0x5100, Table 36 says "PF and VF have different MB_base"); the hardware "resets all QDMA context structure, mailbox, and user logic of the target function", keeps the bit set during the process and clears it when done; software polls it back to 0. The user logic is told through `usr_flr_fnc[7:0]` + `usr_flr_set` (one-cycle pulse, Table 70) and answers with `usr_flr_done_fnc` + `usr_flr_done_vld` (one cycle); the bit clears on the answer ([I]: PG302 does not say the clear waits for the user's done; the model does, which is the only reading that gives the user logic a role). `usr_flr_clr` was removed in this release (revision table). "When a PF is reset, all resources of the PF, including that of its associated VFs, are reset": pre-FLR of a PF raises `usr_flr_set` for the PF and each of its VFs.
  (2) **quiesce**: software polls the PCIe Device Status Transaction Pending bit (PCIe configuration space, not the QDMA).
  (3) **PCIe-FLR**: Initiate FLR (bit 15 of Device Control) of the function; the core's `cfg_flr_in_process` / `cfg_flr_done` (PG213). PG302 gives no QDMA effect of step 3 beyond the core's, so the model resets the function again (idempotent) on it.
  Still [I]: the FMAP entry survives pre-FLR (the guide only says the FMAP "must also be programmed in the Mailbox IP ... needed for the FLR procedure", i.e. the hardware walks the function's queue range to clear its contexts, so the entry has to outlive the reset).

## 8. Features the model does not implement (gaps, all ledgered in `docs/design/qdma-shell.md`)

VirtIO and the `s_axis_c2h_cmpt_ctrl_*` virtio extensions, ATS / PASID, CRC and ECC/parity sideband checks, the `h2c_byp_out` 64 B two-beat descriptor format beyond 32 B, port-ID filtering and host profile effects beyond acceptance, performance counters (the registers read 0),
the AXI4-Lite CSR slave (`s_axil_csr_*`, bit 15 selects bridge / DMA registers, Table 112), the AXI bridge master / slave (`m_axib_*` / `s_axib_*`), VDM, tandem/PR, the second MM engine (accepted, executes as MM0), RAM ECC error injection.

## 9. Linux driver probe path (audit against `eqdma_soft_access.c`, commit a918c5196a09)

`qdma_fetch_version_details` takes ip_type 1 and 2 of a soft device as `EQDMA_SOFT_IP` (the model reports 2 in `GLBL2_MISC_CAP` 0x134 [31:20]
and in the VF version word 0x5014 [7:4]), so the driver uses `eqdma_soft_access.c` and `eqdma_soft_reg.h`. Context word layouts of the model
(`ctx.rs`) were compared field by field with the `*_CTXT_DATA_W<n>_*_MASK` defines of `eqdma_soft_reg.h`: software descriptor context (PIDX,
IRQ_ARM, FNC, QEN .. IS_MM, DSC_BASE, VEC, INT_AGGR), hardware context (CIDX, CRD_USE, DSC_PND, IDL_STP_B, EVT_PND, FETCH_PND), credit
context, prefetch context (BYPASS, BUF_SZ_IDX, PORT_ID, ERR, PFCH_EN, PFCH, SW_CRDT split over W0/W1, VALID W1[13]), completion context (words
W0-W5: trigger mode .. QSIZE_IX, the 58-bit BADDR4 split over W1/W2, DESC_SIZE, PIDX split W2/W3, CIDX, VALID, ERR, USER_TRIG_PEND, W4 flags and
VEC, DIR_C2H, W5 PORT_ID), interrupt-ring context (VALID, VEC, INT_ST, COLOR, BADDR_4K split W0/W1/W2, PAGE_SIZE, PIDX, FUNC) and the function-map
context (QID base 11 bits, QID_MAX 12 bits): every position the model uses is the driver's (the unmodelled fields: PASID, host ID, virtio, shared
completion, are read back as written).

What the probe reads that the model used to return 0 for (all [I]: not in the PG302 register map CSV, taken from the driver):
* `0x12C` `QDMA_GLBL2_CHANNEL_FUNC_RET`: the accessing function's own number (`qdma_get_function_number`); returned 0 for every function.
* `0x10C` `GLBL2_PF_BARLITE_EXT`: `eqdma_get_user_bar` takes bits `[6 f + 5 : 6 f]` of it as the one-hot AXI4-Lite master BAR of PF `f`
  (0 = "not found", the driver then silently uses BAR 0 as the user BAR): BAR2 (value 4) per PF; the VF reads `0x5018` (`EQDMA_OFFSET_VF_USER_BAR`)
  shifted by its parent PF the same way.
* `0x104` `GLBL2_PF_BARLITE_INT`: `eqdma_get_device_attributes` counts the PFs from the non-zero 6-bit fields (BAR0 per PF).
* `0x134` `GLBL2_MISC_CAP`: bit 0 mailbox_en, bit 1 flr_present (the driver's `dev_cap`), [3:2] desc_eng_mode 0.
* The C2H stream completion entry the driver parses (`qdma_st_c2h.c`, `qdma_regs.h`): [0] format (0), [1] color, [2] error, [3] desc_used,
  [19:4] length; the DMA stamps color / error at the positions of `QDMA_C2H_CMPT_FORMAT_0` = Vivado `c2h_stream_cpl_col_bit_pos0 = 1`, `err_bit_pos0 = 2`
  (bit offsets, not 1-based: the driver's constants are the same). The model's default format 0 is (color 1, error 2); it was (0, 1).
* The driver loads and probes unmodified on the 7.0.6-2-pve kernel (module `qdma-pf.ko`, `qdma-vf.ko`; no patch); it needs RDTSCP in the guest CPU
  (`rdtsc_gettime` in its interrupt handler, `-cpu max` under QEMU TCG).

