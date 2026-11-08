# v8-nvdla5: NVDLA anet past Verilator (cycles, not instructions)

Lane v8-nvdla5, branch `lane/v8-nvdla5` from `lane/v8-nvdla4` 3e01e3c. CPUs 22-31, everything under
`/mnt/ssd/carc-lanes/v8-nvdla5`. Input: after v8-nvdla4 NVDLA runs 0.38x (gnet) / 0.47x (anet) Verilator's
instructions but IPC 0.62 against 1.02 on gnet and anet is still 0.71-1.61x Verilator's time.

## 1. Where the cycles stall (measurement, before any code change)

Binary: the kept v8-nvdla4 `N` build (`/mnt/ssd/carc-lanes/v8-nvdla4/od/N/NVDLA/default/nat/Vsim`, not rebuilt) and
the RTLMeter Verilator `Vsim`, both on anet (`+iterations=1`), one run of each at the same time on CPUs 27 / 26,
`perf stat -x, :u`; three event sets (Zen4 has 6 counters, so each set is multiplexed, the counts are perf's scaled
values; cycles and instructions are in every set). Script: `docs/spikes/v8-nvdla5/run.sh`.

| anet | ours | Verilator |
|---|---:|---:|
| instructions | 391.4 G | 837.7 G |
| cycles (set A / B / C) | 1 458 / 1 309 / 1 333 G | 1 264 / 1 105 / 1 107 G |
| IPC (A / B / C) | 0.27 / 0.30 / 0.29 | 0.66 / 0.76 / 0.76 |
| dispatch slots with no op from the frontend `de_no_dispatch_per_slot.no_ops_from_frontend` (share of 6 x cycles) | 7.91 T (90 %) | 6.32 T (83 %) |
| dispatch slots lost to the backend `.backend_stalls` | 309 G (3.5 %) | 236 G (3.1 %) |
| `ex_no_retire.empty` (cycles nothing retires because the window is empty) | 1 026 G (70 %) | 713 G (56 %) |
| `ex_no_retire.load_not_complete` | 244 G (17 %) | 165 G (13 %) |
| L1i misses `ic_tag_hit_miss.instruction_cache_miss` | 42.4 G (0.108 / instr) | 109.4 G (0.131 / instr) |
| code lines missing the L2 `l2_cache_req_stat.ic_fill_miss` | 25.2 G (0.064 / instr) | 44.1 G (0.053 / instr) |
| demand data fills from L2 / L3 (`local_ccx`) / DRAM (`ls_dmnd_fills_from_sys`) | 1.35 G / 0.45 G / 0.51 G | 3.11 G / 1.42 G / 0.30 G |
| L1 dTLB misses (L2 TLB misses) | 311 M (3.4 M) | 341 M (2.4 M) |
| max RSS | 310 MB | 1 196 MB |
| seconds (user, unloaded neighbours not guaranteed) | 403 / 362 / 368 | 351 / 305 / 306 |

* **Both simulators are frontend bound, ours far more.** 90 % of our dispatch slots receive no op from the
  frontend, 3.5 % are lost in the backend. Data is not the problem: the whole state struct is about 2.4 MB of
  scalar fields (531 groups of `D0`, counted from the generated source) plus a few small nested arrays, and the demand fills
  from L3 and DRAM are 0.96 G for 1.3 T cycles. TLBs are not the problem either (L2 TLB misses 3.4 M).
* **The stall is instruction fetch from the L3.** The code that runs every clock period is spread over thousands of
  functions: cycle samples of a gnet run (`perf record -e cycles:u -c 2000003`, 84 k samples, `cls.py`):
  unit functions 25.6 %, Level bodies 24.7 %, fused cluster functions 20.8 %, `crun` 10.0 %, libc 7.8 %, other 9.3 %;
  samples of `ic_tag_hit_miss.instruction_cache_miss` (436 k samples) split the same way (units 25.5 %, clusters 25.5 %,
  Level bodies 20.7 %, `crun` 11.9 %, libc 4.9 %): the misses are as flat as the cycles, no function owns them.
  The functions that carry a sample add up to about 10 MB of code (units 2.5 MB, Level bodies 2.5, clusters 3.5, `crun` 2.5;
  `foot.py`), against a 32 KB L1i and a 1 MB L2. 25.2 G code lines miss the L2, at roughly the L3 latency each that is
  all of our 1.33 T cycles (an upper bound: misses overlap); Verilator misses more lines (44 G) but executes 2.1x the
  instructions per cycle at that rate, so its code is a straighter line that the prefetchers cover. The
  `no_ops_from_frontend` row alone proves little (at IPC 0.3 about 95 % of 6-wide slots are empty whatever the cause),
  so the mac16 reducer (same symptom, 0.2 s) was split further: 15.4 M code lines filled from the L3/DRAM
  (`ic_cache_fill_sys`) and 23.3 M from the L2 per 458 M instructions, 58 % of the ops decoded by the legacy decoder
  (`de_src_op_disp.decoder` 319 M) against 42 % from the op cache (228 M), 4.8 M branch mispredicts and 2.4 M indirect
  ones (about 15 % of the cycles at 20 cycles each). The fetch/decode side, not branches or data, is the larger cost.
* So the lever is **fewer code bytes executed per period**, not fewer instructions: the v8-nvdla4 change cut the
  instructions 2.1x and cycles only 1.1x because the remaining code is as large as before.

### 1.1 What the code is made of: Level wrappers

The `mac16` reducer (2 MACs, `docs/spikes/v8-nvdla4/mac16_tb.sv`) shows the same symptoms at a small scale (IPC 0.79,
81 % of dispatch slots empty, 41 M L1i misses for 459 M instructions) and its cycles split the same way (Level bodies
35 %, unit functions 28 %, clusters 18 %), so it is a valid stand-in. Its unit `u0_5444` (`NV_NVDLA_CMAC_CORE_mac`'s
128-wide `always @(...)` block that copies 64 slices) is the shape of most of the hot code:

* The body `u0_5444_b` is 64 loads and 64 stores.
* The wrapper around it (stat.rs, `UnitClass::Level`) holds a memo of the **129 event terms**: 129 loads, an `||`
  chain of 129 compares against the stored copy, and the 129 stores updating the copy, **twice** (once in the first-call
  branch, once in the changed branch). It is about 7x the code of the body it guards and is executed on every call; 44 %
  of the `u_mul` calls change nothing, so those pay the whole compare chain for no work.
* A Level unit is never fused into its cluster function (`unit.class == Level` is excluded from `fuse_unit`), so its
  variables stay in the state struct and it stays a call.

Experiment (hand edit of the generated reducer source, not a change to carcilator): replacing every Level wrapper
of `mac16` by a direct call of its body, same `acc`: **instructions 459.2 M -> 423.3 M (-7.8 %), cycles 579 M -> 368 M
(-36 %), L1i misses 41.9 M -> 31.7 M (-24 %)**, three runs each within 1 %. That is the upper bound of removing the memo
where it is valid; the fix below does it only where it is exact.
