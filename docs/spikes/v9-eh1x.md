# v9-eh1x: VeeR-EH1 cmark_iccm X at the end of the program (LRM default)

Base main 493a63b8. Partial (2 steps): the first X is now located in the LSU (`lsu_store_stall_any`, cycle 6541137), the flop/operator origin below it is not. No engine change. Build budget (3) spent in the second step: p4 and p5 were built with a leftover `$test$plusargs`/`$dumpvars` block that forced the trace layout (3000 cycles in 57 s, run never finished), p6 without it ran 6.54 M cycles in 49 s.

## Method
Probe testbench copy `tools/bench/v9/EH1x_probe_tb_top.sv` (EH1_tb_top.sv + `$display` probes of `ifu_ifc_ctl` and `ifu_aln_ctl` over `+probe_lo/+probe_hi` cycles, a first-X detector, an optional `+vcd` window dump), built with `FILE_SUBST=tb_top.sv=...` for `VeeR-EH1:default` at the LRM default. Runs use `+iterations=29` (6.54 M cycles): the same X at the same place as the 50-iteration run of v9-tmo (the sweep's asic/default configs differ only in the iteration count). Harness builds: 3 (the first failed on a wrong argument before compiling; probe v2 with the ifc/aln probes; probe v3 with `$dumpvars`).

## The X chain (cycle = testbench `cycleCnt`, 6 541 143 is the first X)
1. 6541142 and before: every probed signal in `ifu_ifc_ctl` / `ifu_aln_ctl` is known; `f0val=00000001 f1val=00001111`, `dec` consumes both instruction slots.
2. 6541143: `ibuffer_room1_more`/`ibuffer_room2_more` are X (`ifu_aln_ctl.sv` 1174-1175: `~dec_ib0_valid_eff_d | ~dec_ib1_valid_eff_d`, `~..& ~..`), hence `i0_shift`/`i1_shift` (1165/1167), `shift_2B/4B/6B/8B` (1188-1197) and `ifu_fb_consume1` (509: `consume_fb0 & ~consume_fb1 & ~exu_flush_final`, `sf0val` has X bits, line 604) are X. The inputs are `dec_ib0_valid_eff_d = i0_valid_d & ~dec_i0_decode_d` and `dec_ib1_valid_eff_d` (`dec_decode_ctl.sv` 1408-1409); one of the terms of `dec_i0_decode_d` (line 1399: `i0_block_d`, `flush_lower_wb`, `flush_final_e3`, `freeze`; `i0_block_d` has 14 terms, line 1328) or `dec_i1_decode_d` (1405) is X. Not pinned (needs the decoder probes).
3. 6541144: `f0val`, `f1val`, `sf*val`, `aligndata` X (`ifu_aln_ctl.sv` 604-611, 704).
4. 6541144-45: `ifu_ifc_ctl`: `fb_full_f1`/`fb_write_f1` X (`fb_right/left` from `ifu_fb_consume1/2`, lines 140-160 of `ifu_ifc_ctl.sv`), `ns` X (`next_state`), `dma_stall` X, `flush` X at 6541147, `req1/req2` X at 6541148-49, `ic_hit_f2`/`miss_state` X after that. This is the `ifc_fetch_req_f2` X of v9-tmo: it is the end of the chain, 6 cycles after the first X, not its origin.

So the hang is a decoder-side X reaching the fetch pipe as the program returns from `main`, not a fetch-control or tag-valid power-up.

## LRM decision: not made
No RTL line of the decoder terms was identified, so neither "unreset flop (6.8)" nor "ours (native != interpreter)" is established. Evidence so far only says the X is produced in `dec_decode_ctl` (or an input to it from the LSU/TLU: `freeze = lsu_freeze_dc3`, `lsu_idle`, the load/store stalls) at the first instruction after the last `ret`.

## Negative / blocked
* `$dumpvars` in a testbench switches the design to the `--trace` layout: the 6.54 M-cycle run did not finish in 590 s (the dump file holds the header only) against about 45 s for the probe build without it. Do not use `+vcd` on EH1; add `$display` probes instead.

## Next step
One build with probes on `dec.decode`: `i0_valid_d, i1_valid_d, dec_i0_decode_d, dec_i1_decode_d, i0_block_d` and its 14 terms, `flush_lower_wb, flush_final_e3, freeze`, then walk the X term back (`lsu_idle`, `lsu_freeze_dc3`, `prior_csr_write`, `*_stall_d`). Run `+iterations=29 +max_cycles=6541150 +probe_lo=6541135 +probe_hi=6541146` (about 45 s). Then check the term's RTL for an unreset flop, and a cut-down interpreter reducer if it is an operator.


## Step 2 (v9-eh1x2): the decoder terms, first X is in the LSU
Probe tb `tools/bench/v9/EH1x_probe_tb_top.sv` (no `$dumpvars`; `D`/`F` lines = 41 + 38 decoder signals of `rvtop.veer.dec.decode` over `+probe_lo/hi`, same again over `+probe2_lo/hi`). Run `+iterations=29 +max_cycles=6541150 +probe_lo=6541130 +probe_hi=6541146 +probe2_lo=2 +probe2_hi=6` (49 s). Cycles 2-6: none of the 79 signals is X (the terms are not X since power-up).

Chain (cycle = tb cycleCnt):
1. 6541130-36: every decoder probe known.
2. **6541137: `lsu_store_stall_any` X** (decode input from the LSU; `lsu.sv` 277 `lsu_stbuf_full_any | lsu_bus_buffer_full_any`). Every other probed term is still known.
3. 6541139: `lsu_idle` X (`lsu.sv` 293-294: `lsu_bus_buffer_empty_any & lsu_stbuf_empty_any` and the `lsu_pkt_dcN.valid` terms).
4. 6541142: `i0_store_stall_d` (1285: `i0_dp.store & (lsu_store_stall_any | dma_dccm_stall_any)`) X -> `i0_block_d` (1328) X -> `dec_i0_decode_d` (1399) and `dec_i1_decode_d` (1405) X.
5. 6541143: `dec_ib0_valid_d`/`dec_ib1_valid_d`, `i0_dp`/`i1_dp` (decoded instruction), `lsu_load_stall_any` X (`lsu_bus_buffer_full_any` = `buf_numvld_any >= DEPTH-1`, `lsu_bus_buffer.sv` 750), then the aligner/fetch chain of step 1 (6541143-49).
So the decoder is a victim: the X enters through the LSU stall signals about 6 cycles before the decoder blocks.

Instruction stream at the time (aligner `ald`, cycles 6541138-43): `auipc x1,0xee008; jalr x1,320(x1)` (call), `auipc x5,0xd0580; addi x5,x5,-28; addi x6,x0,255; sb x6,0(x5)` (mailbox 0xff = end of test), then `c.li x6,1; sw x0,0(x3)`. The first X appears while the `sb` to the mailbox is in the LSU pipe, i.e. the sim should be finishing on that write.

Candidate origins in the LSU (not yet probed, RTL):
* `stbuf_specvld_any = stbuf_numvld_any + stbuf_specvld_dc1 + _dc2 + _dc3` (`lsu_stbuf.sv` 279): the specvld terms come from `lsu_pkt_dcN.valid`/`ldst_dual_dcN`, i.e. from the store's address bits (dual = address[2] vs address + size);
* `buf_numvld_any` (`lsu_bus_buffer.sv` 732-744) from `lsu_pkt_dc1.valid & ldst_dual_dc1` and `buf_state`;
* `stbuf_data_vld` (`rvdffsc`, line 222) and `buf_state` flops.
Neither "unreset flop (LRM 6.8, consumed first here)" nor "our operator bug" is decided yet: the origin flop/operator is below `lsu_store_stall_any`.

## Step 3 (v9-eh1x2, continued): origin found, LRM decision (a)
Builds ~65 s each (p7 lsu/gpr/bus probes, p8 stbuf probes, p9 DCCM probes, fix = testbench fix). Probes: `L`/`M`/`N` lines of `tools/bench/v9/EH1x_probe_tb_top.sv`.

Full X chain, origin first (cycle = tb cycleCnt):
1. **Origin: a DCCM load of an unwritten SRAM word.** At 6541134 a load (`lsu_pkt_dc2.load`) at address `f00415dc` (bank 7, row 0xae) reads `rvtop.mem.Gen_dccm_enable.dccm.mem_bank[7].dccm_bank.ram_core[0xae]` = all X. The DCCM pre-load (`DCCM pre-load from f0040000 to f00415c0`) stops 28 bytes earlier, and nothing ever wrote that word. RTL: `mem_lib.sv` `ram_2048x39`: `reg [38:0] ram_core [2047:0]` has no initialiser (4-state variable, X until written, LRM 6.8) and `Q <= ram_core[ADR]`. RTLMeter's two-state Verilator top gives it 0 (data 0 / ECC 0 is a valid codeword, and the tb's own `preload_dccm` writes `data == 0 ? 0 : {ecc,data}`).
2. 6541135-36: `dccm_bank_dout`/`dccm_rd_data_lo` X -> `dccm_data_lo_dc3`/`dccm_data_ecc_lo_dc3` X (`lsu_dccm_ctl.sv` 164-191) -> `single_ecc_error_lo_dc3` X (`lsu_ecc.sv` 147-151) at 6541136 -> `load_stbuf_reqvld_dc3` X (`lsu.sv` 309: `... & lsu_single_ecc_error_dc3 ...`) -> `ldst_stbuf_reqvld_dc3` X (`lsu_stbuf.sv` 201-202), `stbuf_wr_en[5]` X (207), `WrPtr`/`WrPtrPlus1` X (262-263).
3. 6541137: `stbuf_data_vld[5]` X (`rvdffsc`, `lsu_stbuf.sv` 222; `beh_lib.sv` 70) -> `stbuf_numvld_any`/`stbuf_specvld_any` X (269-279) -> `lsu_stbuf_full_any`/`lsu_stbuf_empty_any` X (281-282) -> `lsu_store_stall_any` X (`lsu.sv` 277), `lsu_idle` X at 6541139 (293). (`stbuf_reset`, `RdPtr`, `lsu_commit_any` follow at 6541139-40.)
4. 6541142-43: `i0_store_stall_d` -> `i0_block_d` -> `dec_i0_decode_d`/`dec_i1_decode_d` X (`dec_decode_ctl.sv` 1285/1328/1399/1405), `dec_ib*_valid_eff_d` X (1408-09).
5. 6541143-49: aligner / `ifu_fb_consume` / `ifu_ifc_ctl` X (step 1 above), `ifc_fetch_req_f2` X; the mailbox 0xff store never completes, sim hangs.
(`rvtop.veer.dec.arf.gpr_out[1][*]` is X only because GPR_BANKS=1 makes index 1 out of range; gp x3 in bank 0 is known, so the earlier gp guess was wrong.)

Decision (a): unreset state (`ram_core`) holding X since time 0, first consumed here -> LRM-correct (6.8), not our bug (the probes show the same value in the DCCM array; no operator produced X from known inputs). Testbench-copy fix `tools/bench/v9/EH1_tb_top_dccminit.sv` = `EH1_tb_top.sv` + a zero fill of the 8 DCCM `ram_core` banks at the start of `preload_dccm` (what the two-state Verilator top does implicitly).

Result with the fix (native, LRM default, nothing else changed): cmark_iccm `+iterations=29` (asic) PASS, minstret 8089033, mcycle 6541151, 47 s = Verilator exactly. `+iterations=50` (default config) PASS, minstret 13934771, mcycle 11267515, 81 s = Verilator exactly (Verilator: 95.7 s).
Lesson: the other sweep hangs of the same pattern (Servant `phil`, EH1 asic) should be re-checked for an unwritten memory read the same way (probe the first X backwards; RTLMeter two-state makes it invisible). Lesson for probes: a `$dumpvars`/per-cycle `$test$plusargs` in the tb switches the build to the slow trace layout.
