# v9-bpx: BlackParrot clusters that are always X, and runs that change nothing

Base 1d44e40e (v9-dwshape). BlackParrot 1x1 cmark `+init_mem=prog.mem +iterations=1`, LRM default (four-state), harness command line (`tools/bench/v9hot/gen.py BP`). Cycles `cycles:u`, **min / median of 11 interleaved runs on CPU 5** (21 idle), Verilator 5.053 in the same set;
instructions exact; stdout md5 equal in every row. CPUs 4-7,20-23. Scratch `/mnt/ssd/carc-lanes/v9-bpx` (deleted at hand-back).

**Result: the X census says the persistent X is real X (85-94 % of the slow runs read X bits), so no narrower guard can help; the 35 % no-change runs are the lever, and slice marks for wide four-state variables take 10.8 % of the cluster runs away:
BlackParrot cycles -4.2 % (3.07x -> 2.95x Verilator), EH1 hiperf -23 %, EL2 -1.0 %, E902 neutral.** Default on, `CARC_NO_SLICE_QUAD=1` / `CARC_NO_SLICE_SELF=1` off.

## 1. Tools added (measurement only, generation-time env)

* `CARC_XCDEP=<file>`: the variable-level dependence graph of the top definition (`U <unit> <nba> W <var>:<lo>-<hi>,.. R <var>,..`, `V <var> <qw> <name>`), for tracing an X back to its roots.
* `CARC_SLICE_QUAD_LOG=1` (`SLQ` lines: wide four-state variables with reader pieces), `CARC_SLICE_WHY=1` (`SLW`: every dirty-read variable with its reader clusters, before any rule decides).
* The v9-xfield instruments (`CARC_XCL_STATS`, `CARC_XCENSUS`, runtime `CARC_RT_STATS=1 CARC_XCL_ALL=1 CARC_XC_FROM=<n>`) and `CARC_PROF_CL` were reused; a stats run takes 11 minutes (the census sampler), the join is `xcause.py` / `roots.py` of the scratch (not committed).

## 2. The X census (13.46 M slow runs of the 318 persistently slow clusters)

Whole run: 183.08 M cluster runs, 19.16 M slow (10.5 %); 937 634 evaluations, **mean 16 855 X-present variables per evaluation and no evaluation with none** (`XCSUM clean_samples=0`). Persistent = X-present in >= 97 % of the samples from the first one (16 626 of 26 887 X-seen variables).

### 2.1 Can the X reach what the cluster reads? (per slow run, joint over the variables that fired; plane mask OR-ed over evaluations 400 000 on, read ranges of the guard)

| class | slow runs | share |
|---|---:|---:|
| X overlaps bits the cluster reads | 7.40 M | 55.0 % |
| ... and some fired variable is an array / unsampled | 2.09 M | 15.5 % |
| ... and some fired variable is read whole | 1.38 M | 10.3 % |
| ... both | 0.64 M | 4.8 % |
| the cluster reads a variable whole (no range known) | 0.61 M | 4.5 % |
| array / unsampled only | 0.35 + 0.25 M | 4.4 % |
| **X only in unread bits** (every fired variable) | 0.73 M (+0.01 M mixed) | **5.5 %** |

So at most 5.5 % of the slow runs of the persistent clusters are "X in bits nobody reads" (v9-xfield measured 58.7 % on the older base; its refinements and v9-xfgate's `xf_pays` took them: BlackParrot has 320 refined pairs left). The remaining 5.5 % are variables whose
bits are all written (the `xf_pays` criterion refuses them on purpose: hiperf -4.3 % cycles). **Extending the guard to unread bits cannot pay on BlackParrot** (<= 5.5 % of 10.5 % of the runs); not built.

### 2.2 Where the X comes from (weight = slow runs x fired variables, 67.5 M; each fired variable traced to the roots of its X in the dependence graph)

| cause | weight | what it is |
|---|---:|---|
| X that toggles with the data (not persistent) | 52.6 % | SRAM read data `mem_1rw_sync.data_o` of the 8-way dcache banks 31.6 % (X while the read word was never written), `dff_bypass` 9.7 %, SRAM `addr_r` 6.5 %, icache data 1.0 %, fp regfile bypass / rs data 2.3 % |
| persistent: **flop / array written under an enable that never fired**, inputs known | 37.0 % | `mem_1rw_sync.synth.nz.mem` arrays 12.0 %, `ptw.miss_reg.data_r` 7.7 % (data flop without reset, enable = a TLB miss that never happens in M mode), `clints` fwd fifo 3.5 %, `l1_lrsc.load_reserved_addr` 3.3 %, `bypass.data_reg` 2.9 %, `data_mem.mem` 2.3 %, `mem_1r1w.mem` 1.2 %, regfile address regs 2.4 % |
| persistent: comb value built from X-valued SRAM data | 10.0 % | `dcache.data_mem_data_lo` 6.6 %, `fma_raw_lo` 2.7 %, `i2f_result` 0.6 % |
| feedback cycle of flops with X in it | 0.4 % | `ptw.walk_reg`, `sbuf.q0.el0_r` |
| never-written variable | 0.0 % | (none among the fired ones) |

All of it is LRM-exact state: uninitialised SRAM words and flops that no reset and no enable has touched stay X, and every cone downstream of them is four-state until the program writes them. None is a bug, none is a constant (the flops *are* written when
their enable fires, so `seqconst`'s F facts of v9-xconst do not apply), and none can be narrowed. The slow sequence (279 instructions per run, v9-xslow) is the price; Verilator zeroes these.

## 3. The no-change runs (64.9 M of 183.1 M cluster runs, 35.5 %)

Concentrated: 200 clusters carry 84 % of them (the 10 worst 9.4 %). **93 % are in clusters that read some wide four-state variable in part** (3 593 variables with reader pieces, 1 410 partial-reader clusters; `SLQ`): the one-hot encoders (`bsg_encode_one_hot`: a 1 024-bit
`v` of which each cluster reads and writes a few bits), the priority encoders, the register-file select trees. The cause is the dirty-mark grain: slice marks (reader intervals from the narrowed read sets, the writer compares only the pieces it can write) existed for wide
**two-state** variables only; a four-state variable (every wide `logic`) was excluded by `quad_w(..).is_some()`, so a writer that changed 3 bits woke every reader of the 1 024-bit variable. A second source: a cluster that reads a variable before a later writer of it (`self_remark`)
marked itself on any change of the whole variable and was excluded from slicing, which is exactly the encoder-tree shape (cluster 956: 650 387 runs, **0** changed).

## 4. The change (`stat.rs`, default on)

1. **Slice marks for wide split two-plane variables** (`CARC_NO_SLICE_QUAD=1` off): logical width > 128; pieces over the value plane (`plane_bytes`), the writer's entry copy and byte-range compares (`ne_range` / `diff_t`) of the value plane `s.qv<v>`,
   one flag per distinct reader set as before. The **unknown plane is compared whole** (`xouts`, unchanged) and its flag marks *every* reader of the variable (the unsliced group is kept for it): an X change anywhere wakes all readers, a value change only the readers of the changed bytes. Exact: a
   superset of the readers whose bits changed is woken, as before for the X plane.
2. **Self marks per piece** (`CARC_NO_SLICE_SELF=1` off): a variable the cluster reads before a later writer is sliced too; the cluster is a reader of the pieces it reads itself, so it marks itself only when one of *those* changed (the whole-variable self mark it used to take on any change is the
   superset).

Run counts (`CARC_PROF_CL`, same program): 183.08 M -> **178.73 M** (rule 1) -> **163.26 M** (rules 1+2, -10.8 %); no-change runs 64.9 M -> 60.7 M -> 45.2 M; changed runs 118.14 M -> 118.05 M (the rest is the same work).
What remains: 200 clusters = 88 % of the 45.2 M, fan-in clusters that read dozens of narrow variables (cluster 1172: 33, 1147: 48, 1159: 10 with 384-bit planes) and mask the result: that is the dirty-walk contract, not a grain.

Tests (`xspec.rs`, `tests/sv/slice_quad.sv`): `wide_four_state_variables_are_sliced_by_reader`: native == interpreter with `CARC_XB_CHECK=1` for 1-step and 8-step clusters (the 8-step run has the self-read chain `rd`/`wv[191:160]`); more piece compares with each rule than with its switch off; same output with
the switches; `CARC_SLICE_QUAD_UNSAFE=noxgroup` (the unknown plane marks nobody) differs from the interpreter on the X-only changes of `sa`. The two widet reducers (`wide_split_nets_written_in_pieces_...`, `an_empty_compare_range_...`) inspect the narrowed whole-plane compare, which a sliced net no longer uses: they pin
`CARC_NO_SLICE_QUAD=1` (the first one also checks the sliced run against the interpreter).

## 5. Per-change table (min / median of 11 interleaved runs on CPU 5; Verilator 5.053 two-state in the same set; stdout md5 identical in every row, also equal to Verilator's)

| workload | base cycles G min / med | final cycles G min / med | final / base | instr G base -> final | final / Verilator (cycles min, instr) | Verilator cycles G |
|---|---|---|---:|---|---|---:|
| BlackParrot cmark 1 | 42.273 / 43.055 | **40.508 / 41.310** | **-4.2 % / -4.1 %** | 71.632 -> 69.393 (-3.1 %) | 2.946x, 1.710x (was 3.074x, 1.765x) | 13.750 |
| EH1 hiperf dhry 1500 | 25.114 / 25.621 | **19.236 / 19.476** | **-23.4 % / -24.0 %** | 57.850 -> 52.058 (-10.0 %) | 1.214x, 1.246x (was 1.585x, 1.385x) | 15.843 |
| EL2 dhry 300 (`EL2_tb_top.sv`) | 3.540 / 3.546 | 3.504 / 3.519 | -1.0 % / -0.8 % | 9.013 -> 9.001 | 0.963x, 0.907x | 3.637 |
| E902 cmark 2 | 10.561 / 10.629 | 10.577 / 10.621 | +0.15 % / -0.07 % | 28.474 -> 28.466 | 0.981x, 0.942x | 10.787 |

E902 is neutral (min +0.15 % is inside the +-0.5 % spread of the set, the median is lower, instructions equal); nothing is slower beyond noise.

### 5.1 `CARC_CLUSTER` calibration (BlackParrot, final binary, same set; default 12)

| `CARC_CLUSTER` | cycles G min / med | instr G | vs 12 (min) |
|---|---|---:|---:|
| 12 (default) | 40.508 / 41.310 | 69.393 | |
| 16 | 46.188 / 46.755 | 73.290 | +14.0 % |
| 20 | 46.809 / 47.221 | 76.556 | +15.6 % |
| 24 | 51.796 / 52.392 | 82.984 | +27.9 % |

(against the base 12: +9.3 / +10.7 / +22.5 %.) Larger clusters lose monotonically on this design (more instructions: bigger blocks to snapshot and compare, more steps re-run per wake); 12 stays.

## 6. Not done / pointers

* The X part has no exact lever left on BlackParrot: 94.5 % of the slow runs read real X. The remaining cost is the slow sequence itself (v9-xslow) or knowing the flops will not fire (not static).
* Slice marks for four-state variables of 65..128 bits (`u128` planes, bit pieces) and for narrow clusters' fan-in are not tried; the fan-in clusters are what is left of the no-change runs.
* The `SLW` log shows 24 232 dirty-read variable entries; the narrow ones (<= 64 bits) are unsliceable by design (a mark per variable).
