# v9-eh1x: VeeR-EH1 cmark_iccm X at the end of the program (LRM default)

Base main 493a63b8. Partial: the first X is located, the origin inside the decoder is not (build budget spent). No engine change.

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
