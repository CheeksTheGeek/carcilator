# v8-bpcal: BlackParrot and Caliptra speed (integ/v29 base)

Flags: RTLMeter `BlackParrot/1x1` and `Caliptra/default` compile commands (`tools/bench/rtlmeter_carc.py` argument
translation), native, CPUs 17-21. Verilator = RTLMeter's `Vsim` on this host, CPU 17.

## 1. Results

| design / test | before | after `2ec3a0e` | Verilator | stdout |
|---|---|---|---|---|
| BlackParrot hello | 7.66 s | **3.24 s** | 0.45 s | same lines, but the `bsg_nonsynth_reset_gen` ASCII banner (time 0) prints before `BSG-INFO` instead of after the last `initial` display (a time-0 race, see 3) |
| BlackParrot cmark | ~6100 s est. (3.97 M of 27 M ps in 900 s) | 2.96 M ps in ~500 s (+11 % rate) | 27.6 s | not finished |
| Caliptra hello | ~1100 s (1.10 M `CARC_RT_PROF` samples, 200.8 M activations, 156 782 threads, 0 static evals) | unchanged (no assoc arrays) | 4.3 s | identical except the known `BrkPoint` `$urandom_range` branch (v8-size4 2c) |

## 2. Causes

* **BlackParrot DRAM model** (`bp_nonsynth_dram.sv`: `logic [7:0] mem [int]`, `mem.exists(addr+i)` per byte per cycle):
  `emit_agg` read the aggregate with `get_steps(base, [])`, which clones the whole associative array (a sorted
  `Vec<(Value,Value)>` holding the memory image) for every `exists`/`size`/`first`/`next`. 56 % of hello's samples
  (`Value::clone`, `drop_glue<Value>`, `to_vec`), thread p62611 = `dram.mem_rdata`. Fix: `peek_steps` in place for the
  read-only methods (`2ec3a0e`, switch `CARC_NO_AGG_PEEK=1`; test `read_only_assoc_methods_do_not_copy_the_array`,
  red on the source check, output equality held before and after).
* **BlackParrot steady state (cmark) is the event kernel**: 17 106 dynamic units (`CARC_SCHED_DEBUG` SCHED-ATTR, v29):
  ReadsDynamic 14 756, Incomplete 1 065, FeedsDynamic 722, LatchGlitch 371, SideEffectsInComb 144. 13 267 of them (78 %)
  are the closure of ONE seed, unit 10084/13058 (`be.calculator.pipe_sys.csr.exception_v_lo`/`interrupt_v_lo`/
  `priv_mode_n`), LatchGlitch in a 3-unit feedback group `cyc3:3` (`be.issue_pkt` <-> `detector.issue_pkt_i` <->
  `scheduler.issue_pkt_o`, 264-bit struct; the SCHED-CYCNODE bit ranges differ ([115..169] of `issue_pkt_cast_i`), i.e.
  probably a false loop at bit level). That is v8-settle's rule. Next: `Incomplete` seeds
  `fe.immu.tlb.data_4k_high_r` and `be.calculator.pipe_mem.dmmu.tlb.data_4k_high_r` (689 units each; v8-incomplete),
  `lce_{cmd,req,resp}_link_li`, `mulAddToRaw_preMul.mainAlignedSigC`, FPU `reverseOut`; latch pairs
  `posedge_latch/negedge_latch.data_r` (`NbaInComb`, ~25 units each). Profile of the kernel part: `check_waiter` 18 %,
  `notify_now` 7 %, `SmallVec` drop 5 %, `resolve_net` 3 %; the profile is flat.
* **Caliptra runs entirely on the hierarchical event kernel** (no static plan, 156 782 threads): thread bodies are 87 %
  of the samples, in `BitVec` operations (`SmallVec` drop, `resolve_net`, `BitVec::resize/mask/sext`); no thread above
  0.5 %. The lever is a static path for the hierarchy (v8-size / v8-wide), not a kernel change.

## 3. Banner order (not fixed)

Verilator runs the banner `always @(posedge async_reset_o)` after the untimed `initial` blocks (its settle follows
`_eval_initial`); native prints it first. Four reduced reproductions (the real `bsg_nonsynth_reset_gen`, clock gen,
dram-like initial, submodule consumers; flat, `CARCILATOR_FORCE_FLATTEN`, `CARCILATOR_INLINE_HIER=0`) all print in
Verilator's order, so the ordering seen on BlackParrot comes from something not reproduced there. LRM 4.x leaves the
order of a time-0 net update against `initial` blocks open. The interpreter does not print the banner at time 0 at all.
