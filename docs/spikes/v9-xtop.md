# v9-xtop: top-down stall attribution of EL2 (a measurement lane)

Base 73d30c76 (= integ/v79: v78 + xfoot + vpi2 + cgfix). VeeR-EL2 `dhry +iterations=100`, TRST-fixed testbench `work2` of v8-xlive (read only), native-only. Every build is a free rebuild of the generated
crate of one generator output (`CARC_GEN_ONLY=1`, then `cargo build -p n_top` with `-C relro-level=partial -C llvm-args=-enable-ext-tsp-block-placement=true`), default text mapping (huge pages, `.carc_cold`);
the IBS/PMC-sampling builds add `CARC_NO_HUGE_TEXT=1` and `CARGO_PROFILE_RELEASE_DEBUG=line-tables-only` (same code, perf can name the text). Counts (`instructions:u`, PMC events, IBS samples) are
`perf stat`/`perf record` on CPU 27 (Zen 4, SMT sibling 11 belongs to other lanes); **cycles are `cycles:u`, minimum of 15 interleaved runs, noisy (host load 13-23), Verilator re-measured in the same set**.
Verilator 5.053 two-state: the stock RTLMeter `Vsim` (`ver`) and, new, a build of the same two-state model from the `work2` sources (`verw`, 4.253 G instructions, 1.561 G cycles: the TRST fix does not change
Verilator's work, so `ver` is a fair reference for our `work2` builds). stdout of the builds is the base's; nothing in the repository's generated code or runtime changed (section 6).

## Result

**There is no static cycle lever left in the cluster size, and the brief's premise table is corrected: at this base x0 at 12-step clusters is faster than x0 at 32-step clusters, not slower.** The five builds, same
`work2` testbench, same session (min of 15 interleaved, CPU 27):

| EL2 dhry +iterations=100 | instr:u | min cycles:u | cycles / Verilator | IPC | branch misses (min) |
|---|---:|---:|---:|---:|---:|
| ours LRM default (12-step clusters, the default) | 4.516 G | 1.786 G (other sets 1.773, 1.776) | 1.143 (1.133, 1.132) | 2.53 | 4.27 M |
| ours default at `CARC_CLUSTER=32` | 5.652 G | 2.022 G | 1.292 | 2.80 | 3.41 M |
| ours x0 (`--x-initial 0`) at 32 steps (x0's default) | 4.636 G | 1.602 G (1.605-1.607) | 1.025 | 2.89 | 2.18 M |
| ours x0 at `CARC_CLUSTER=12` | 3.974 G | 1.546 G (1.545-1.548) | **0.990** | 2.57 | 3.13 M |
| ours `--two-state` | 3.626 G | 1.107 G | 0.709 | 3.28 | 1.01 M |
| Verilator two-state, stock testbench (`ver`) / `work2` (`verw`) | 4.248 G / 4.253 G | 1.562 G / 1.561 G | 1.000 / 0.999 | 2.72 / 2.73 | 1.59 / 1.53 M |

* **The x0 rows of the brief were measured on a different testbench.** v8-xlive built its x0 and `--two-state` crates from the stock testbench (`genel2.py` without `WORKD`), whose JTAG TRST is held low; the default
  was built from `work2`. On `work2` x0 at 32 steps is 4.636 G / 1.602 G (1.025x), not 4.329 G / 1.466 G (0.93x). I rebuilt the xlive tip (`ab2b89ed`) and integ/v76 (`88d47087`) with the same scripts:
  4.637 G and 1.594 G / 1.576 G, i.e. the number is the testbench, not a regression of the generator. (Why the TRST pulse costs our x0 7 % more instructions and Verilator 0.1 % was not pursued.)
* **IPC does fall from x0@32 to x0@12 (2.89 -> 2.57, -11 %), but the instructions fall more (-14 %), so cycles fall 3.5 %.** The default's gap to x0@12 is entirely instructions: 4.516 G against 3.974 G (+13.6 %)
  at the same IPC (2.53 against 2.57). The default's gap to Verilator, 1.13x-1.14x, is 1.063x instructions times 1.07x IPC (2.72 / 2.53).
* Bounds (arithmetic on the table, minimum cycles): removing every persistent-X instruction lands on 0.99x (x0@12 is that build: nothing below it without a better IPC); restoring x0@32's IPC on the default's
  instructions gives 4.516 / 2.89 = 1.56 G = 1.00x; both together (3.974 G at IPC 2.89) = 1.375 G = **0.88x**. Below 1.0x needs the IPC lever, and the IPC lever is the 12-step machinery and the front end (sections 2-3).
* **E902 cmark at the LRM default: 1.303x of Verilator two-state cycles** (14.111 G against 10.831 G, `+iterations=2`, min of 15 interleaved, medians 14.272 / 10.926 G = 1.306x); instructions 37.95 G against 30.21 G (1.256x),
  IPC 2.69 against 2.79, branch misses 26.4 M against 13.2 M. E902's gap is the instruction count (1.256x) times a 1.04x IPC ratio.
* **One rule was prototyped and measured negative** (section 4, `CARC_FWD_SAFE`, 8-byte loads for the output compares: +9 % cycles, IPC unchanged); it is reverted, no code is committed except two analysis tools under `tools/bench/`.

## 1. Zen 4 top-down, count-based

Method. `perf stat` of five-event groups (the NMI watchdog takes a counter: `-M PipelineL1` reports `<not counted>`), `:u`, three runs per group per build, medians; slots are `6 x cycles` (`ls_not_halted_cyc` is
not needed: every group carries `cycles:u`, ratios are taken inside one run). The groups are in `perf stat -e` order: `ex_ret_ops`, `de_src_op_disp.all`; `de_no_dispatch_per_slot.{backend_stalls,no_ops_from_frontend,smt_contention}`;
`ex_ret_brn_misp/tkn`, `bp_de_redirect`; `de_src_op_disp.{op_cache,decoder}`; `ex_no_retire.{all,empty,load_not_complete,not_complete}`; `ic_cache_fill_{l2,sys}`, `ic_tag_hit_miss.*`; `ls_any_fills_from_sys.*`;
`de_dis_dispatch_token_stalls{1,2}.*`; `cpu/event=0x1a0,umask=0x1,cmask=6/` (cycles with no op delivered: the frontend-latency part of `no_ops_from_frontend`); `bp_l2_btb_correct`; `op_cache_hit_miss.*`;
`ls_dispatch.*`, `ls_bad_status2.stli_other`, `ls_stlf` (0x35), `ls_misal_loads` (0x47). Retiring = `ex_ret_ops`, bad speculation = `de_src_op_disp.all - ex_ret_ops`, frontend = `no_ops_from_frontend`,
backend = `backend_stalls`; the four sum to 99-101 % of the slots in every build (smt contention 0.0-0.3 %).

### 1.1 Slots lost by cause (% of dispatch slots; G cycles in brackets = slots / 6)

| | default@12 | default@32 | x0@32 | x0@12 | `--two-state` | Verilator |
|---|---:|---:|---:|---:|---:|---:|
| cycles (G, the group-0 run) | 1.849 | 2.053 | 1.643 | 1.562 | 1.114 | 1.612 |
| IPC | 2.44 | 2.75 | 2.82 | 2.54 | 3.25 | 2.63 |
| retiring | 40.7 (0.754) | 46.2 (0.948) | 47.5 (0.780) | 42.3 (0.661) | 55.2 (0.615) | 42.6 (0.686) |
| bad speculation (wrong-path dispatch) | 2.9 (0.054) | 1.9 (0.038) | 2.3 (0.037) | 3.3 (0.052) | 2.0 (0.023) | 0.9 (0.014) |
| **frontend** (no ops from the front end) | 44.0 (0.799) | 44.9 (0.923) | 39.8 (0.657) | 38.3 (0.613) | 32.2 (0.359) | 34.7 (0.546) |
| of which latency (cycles with 0 ops delivered) | 15.6 | 15.9 | 10.4 | 12.6 | 5.1 | 13.4 |
| of which bandwidth (decoder / op cache) | 27.4 | 29.8 | 28.1 | 25.0 | 27.0 | 23.6 |
| **backend** (back-end stalls) | 11.5 (0.215) | 6.9 (0.139) | 10.6 (0.175) | 16.7 (0.263) | 10.6 (0.118) | 20.6 (0.325) |
| smt contention | 0.1 | 0.1 | 0.3 | 0.2 | 0.0 | 0.1 |

Per 1 000 instructions:

| | default@12 | default@32 | x0@32 | x0@12 | `--two-state` | Verilator |
|---|---:|---:|---:|---:|---:|---:|
| taken branches | 39.1 | 35.0 | 28.9 | 35.0 | 27.8 | 79.3 |
| branch mispredicts (`ex_ret_brn_misp`) | 1.16 | 0.69 | 0.54 | 0.84 | 0.30 | 0.50 |
| decoder redirects (`bp_de_redirect`) | 0.77 | 0.74 | 0.44 | 0.41 | 0.14 | 0.38 |
| `bp_l2_btb_correct` (total, M) | 121.5 | 133.5 | 63.8 | 81.3 | 22.5 | 81.4 |
| ops from the op cache (% of ops; the rest from the decoder) | 7.3 | 5.6 | 7.4 | 7.9 | 10.7 | 14.0 |
| L1i misses (`ic_tag_hit_miss.instruction_cache_miss`) | 94 | 88 | 78 | 87 | 69 | 88 |
| `ic_cache_fill_sys` (L1i fills from beyond L2) | 4.78 | 4.06 | 1.77 | 1.74 | 0.04 | 0.02 |
| L1d fills from L2 (`ls_any_fills_from_sys.local_l2`) | 7.96 | 6.23 | 5.14 | 6.07 | 1.63 | 0.37 |
| `ex_no_retire.load_not_complete` (% of cycles) | 31.4 | 26.8 | 25.7 | 32.9 | 25.8 | 24.4 |
| `de_dis_dispatch_token_stalls2.retire_token_stall` | 7.42 | 0.30 | 0.96 | 8.46 | 0.36 | 0.43 |
| `de_dis_dispatch_token_stalls1.int_phy_reg_file_rsrc_stall` | 5.85 | 1.29 | 2.53 | 10.45 | 2.88 | 3.35 |
| `ls_bad_status2.stli_other` (total, M) | 71.1 | 58.5 | 61.3 | 75.3 | 54.5 | 51.9 |
| loads crossing a 64-byte line (`ls_misal_loads.ma64`, total, M) | 27.3 | 29.1 | 30.4 | 26.9 | 17.8 | 0.02 |

What the tables say (all builds decode about 90 % of their ops: the op cache covers 6-14 %, so the 23-30 % "bandwidth" frontend share is the decoder limit, equal in every build including Verilator and our own two-state):

1. **The frontend is the whole gap to Verilator.** Default minus Verilator in dispatch-slot cycles: frontend +0.253 G, retiring +0.068 G, bad speculation +0.040 G, backend -0.110 G. About two thirds of the frontend
   part is latency (cycles in which no op arrives: 282 M cycles against 215 M), the rest bandwidth (the extra instructions decoded). Mispredicts are 1.16 against 0.50 per 1 000 instructions (4.3 M against 1.6 M: about
   50 M cycles at 18 per miss, 3 %), decoder redirects 3.5 M against 1.5 M, `bp_l2_btb_correct` (a predicted taken branch that comes from the second-level BTB and costs bubbles) 121 M against 81 M, and 21.6 M L1i fills
   from beyond L2 against 0.1 M (v9-xfoot).
2. **The default against x0@12 is the same machine running more instructions**: retiring +0.093 G, frontend +0.186 G (latency +0.086, bandwidth +0.100), backend -0.048 G; IPC 2.53 against 2.57.
3. **x0@32 -> x0@12: backend stalls rise, frontend falls.** Retiring -0.119 G (14 % fewer instructions), frontend -0.044 G, **backend +0.088 G**, bad speculation +0.015 G: net -0.075 G. The backend growth is
   retire-queue and integer-register-file full (`retire_token_stall` 0.96 -> 8.46, `int_phy_reg_file_rsrc_stall` 2.5 -> 10.5 per 1 000 instructions, `int_sch3` 5.6 -> 12.4) behind loads that have not completed
   (`load_not_complete` 25.7 % -> 32.9 % of the cycles). The L1d fill count is the same in absolute terms (24 M and 24 M fills from L2), so the loads are not missing more; they wait behind something else in the
   same window (section 2: the dirty-bit words).
4. Per instruction the default is no worse than Verilator at the backend (11.5 % against 20.6 % of the slots: Verilator's code is dependency-bound, ours is front-end-bound).

## 2. IBS attribution by class and construct (x0@32, x0@12, default@12)

Method. `perf record -a -C 27 -e ibs_op// -c 170000` (cycles mode: samples proportional to dispatch time of the tagged op) and `-e ibs_op/cnt_ctl=1/ -c 40000` (ops, no skid), 60-99 k samples per build,
symbolised with `tools/bench/perf_symb.py`; cycle samples scaled to the measured cycles of the build, op samples to the instruction count. The tagged-op retire latency / tag-to-retire cycles of IBS are not
available through `perf record` on this kernel (the raw IBS registers are not delivered: `-R` adds nothing to the sample); the retire-side stalls are attributed with PMC sampling with skid instead
(`ex_no_retire.load_not_complete:u`, `ex_ret_brn_misp:u`, `de_no_dispatch_per_slot.no_ops_from_frontend:u`: the skid is within the function and mostly within the construct).

### 2.1 By symbol class (M cycles | M ops | cycles per op)

| class | x0@32 | x0@12 | default@12 |
|---|---:|---:|---:|
| dirty walk with the clusters inlined (`dw`) | 62 / 124 / 0.50 | 888 / 2 195 / 0.40 | 751 / 1 871 / 0.40 |
| cluster functions not inlined (`dc`) | 1 033 / 3 192 / 0.32 | 207 / 627 / 0.33 | 195 / 627 / 0.31 |
| clocked group runners (`crun`/`ccm`) | 124 / 281 / 0.44 | 129 / 296 / 0.44 | 142 / 308 / 0.46 |
| `dc<N>_x` guarded slow sequences | 80 / 192 / 0.42 | 44 / 73 / 0.60 | 204 / 437 / 0.47 |
| `u<d>_<u>_f` not inlined | 123 / 397 / 0.31 | 104 / 345 / 0.30 | 84 / 294 / 0.29 |
| `u<d>_<u>_s` four-state bodies | 40 / 84 / 0.48 | 41 / 66 / 0.63 | 188 / 449 / 0.42 |
| other, `static_eval`, `xflip`, outside the binary | 164 / 366 | 139 / 372 | 236 / 529 |
| total (cycles, instructions, cycles per instruction) | 1 627 / 4 636 / 0.35 | 1 553 / 3 974 / 0.39 | 1 800 / 4 516 / 0.40 |

* **The cluster functions (`dw` + `dc`) cost the same cycles at 32 and at 12 steps: 1 095 M against 1 095 M, with 494 M fewer instructions at 12.** The whole x0@32 -> x0@12 saving (-74 M cycles) is outside them
  (`dc_x` -36, `_f` -19, outside the binary -42, `other` +15, ...).
* Default against x0@12: the cluster functions are 149 M cycles *cheaper* (the persistent-X clusters leave their fast branch for the slow sequence), `dc_x` +160 M, `_s` +147 M, other +47 M, outside +45 M: net +247 M.
  The slow classes run at 0.42-0.47 cycles per op, the cluster code at 0.31-0.40.

### 2.2 Inside the cluster functions, by construct (`tools/bench/perf_kinds.py`-style split of `dw`/`dc` by inline frame and source column; M cycles | M ops | cycles per op)

| construct | x0@32 | x0@12 | default@12 |
|---|---:|---:|---:|
| fused fast-branch steps, locals, glue | 737 / 2 375 / 0.31 | 653 / 1 820 / 0.36 | 536 / 1 580 / 0.34 |
| epilogue marks (`s.dm[w] \|= f<<b`, any-changed flags) | 141 / 379 / 0.37 | 158 / 416 / 0.38 | 136 / 398 / 0.34 |
| **dirty walk's own bit tests and loop** | **62 / 124 / 0.50** | **140 / 198 / 0.71** | **143 / 196 / 0.73** |
| output block snapshot (`track::snap`) | 41 / 99 / 0.41 | 38 / 95 / 0.40 | 41 / 94 / 0.44 |
| cluster guard (X-bitmap tests) | 33 / 94 / 0.35 | 55 / 134 / 0.41 | 54 / 121 / 0.45 |
| output block diff (`track::diff`) + `ne_all` compare | 38 / 121 / 0.31 | 27 / 80 / 0.33 | 19 / 54 / 0.34 |
| unit fast bodies called from the cluster | 38 / 111 / 0.35 | 21 / 72 / 0.30 | 15 / 51 / 0.30 |

Going from 32 to 12 steps the walk gains +78 M cycles for +74 M ops (**1.05 cycles per added op**, against 0.39 for the run), the guard +22 M, the marks +17 M; the fused steps lose -84 M (and -555 M ops), the diff
and the fast bodies -30 M. The 12-step walk is 9 % of the cycles of x0@12 and of the default (140-143 M) with 5 % of the instructions.

Load-not-complete samples inside `dw`/`dc` (PMC sampling, M events, same builds): epilogue marks 6.0 -> 14.8 -> 24.1, dirty walk 3.3 -> 7.8 -> 18.1, snapshot 7.8 -> 12.2 -> 23.4, diff 19.0 -> 10.5 -> 17.0 (x0@32 -> x0@12 -> default@12);
the constructs that read and write the dirty-mark words (`s.dm[w]`) and the cluster output blocks are where loads wait, and the number of waits grows with the cluster count. Mispredict samples in `dw`/`dc`:
1.3 M (x0@32), 2.4 M (x0@12), 2.4 M (default@12) of 2.5 / 3.7 / 4.3 M in all: the walk's mispredicts are about 20 M cycles of the 78 M the walk gains, the rest is not a mispredict.

### 2.3 What the instructions at the stalls are

`tools/bench/perf_insn_mix.py` classifies the sampled IPs by instruction. Cycles-mode IBS is flat (55 % ALU/mov, 15 % loads, 8 % stores, 10 % register tests, 2 % memory read-modify-write marks, in all builds: the
12-step walk does not concentrate on one instruction). The load-not-complete samples concentrate: **16-19 % of them (12 % in the default) sit on the `pxor`/`pcmpeqb` of the output compares (`ne_all`, `diff`)
that consume a 16-byte `movdqu` of an output the cluster has just written as two 8-byte stores (`w_put` stores `dst[q]` and `dst[q + 1]`)**, 15-18 % of the mispredict samples follow them, and these
instructions are 1 % of the cycle samples. That is the textbook store-forwarding failure (a load spanning two older stores waits until both have written the cache), and it was the first candidate mechanism; section 4
measures it and refutes it as the cause of the IPC drop.

## 3. The mechanism, as far as the measurements name it

* **x0@32 -> x0@12 (IPC 2.89 -> 2.57)**: not a mispredict pattern (20 M of 78 M walk cycles), not X arithmetic (x0 has none), not an L1d miss pattern (equal fill counts), not op-cache misses (the op cache serves
  7-8 % of the ops in both). It is the **per-cluster machinery executed 2.7x as often: the dirty walk (load of `s.dm[w]`, mask test, conditional branch, mark stores `dm[w] |= ...` by the clusters it follows)
  plus the guard and the output snapshot/compare**, whose loads wait behind the mark stores of the previous cluster (`load_not_complete` +7 % of the cycles, retire queue and register file full, 8.8x more
  `retire_token_stall`), and whose conditional branches are the sites that the profile-guided build lays out (v8-xlayout: PGO removes 94 M taken branches, 2.7 M decoder redirects and 2.1 M mispredicts, 1.874 G ->
  1.588 G). The walk costs 1.05 cycles per added instruction; 12-step clusters are still a net win in x0 because they remove 14 % of the instructions.
* **Default against Verilator (IPC 2.53 against 2.72)**: the front end (section 1.1 item 1): decoder-fed code (93 % of the ops), 94 L1i misses per 1 000 instructions with 4.8 reaching beyond L2 (21.6 M fills, against
  0.1 M), 121 M second-level-BTB predictions, 4.3 M mispredicts; the footprint is v9-xfoot's 949 KB of executed lines against 247 KB.
* **Default against x0@12**: instructions only (section Result).

## 4. The rule that was tried: eight-byte loads for the output compares (`CARC_FWD_SAFE`), measured negative

Hypothesis from 2.3: the output compare of a cluster loads 16 bytes that were stored as two 8-byte pieces a few instructions earlier, so the load cannot be forwarded and the compare, the any-changed branch and the
marks behind it wait. Prototype (`crates/carcilator-rt/src/native/track.rs`, compile-time switch `CARC_FWD_SAFE=1` of the generated crate's build; reverted): `ne_bytes`, `diff`, `diff_t` and `snap` load 16-byte
values as two volatile 8-byte loads (`_mm_set_epi64x`), `snap` copies in 8-byte volatile loads; the rt tests (`track::tests`) pass with the switch on. Free rebuilds of the same three generator outputs:

| (min of 15 interleaved, CPU 27) | instr:u | min cycles | IPC | `stli_other` | `ls_stlf` (forwards) | branch misses |
|---|---:|---:|---:|---:|---:|---:|
| default@12 | 4.516 G | 1.776 G | 2.54 | 70.4 M | 97.5 M | 4.24 M |
| default@12 + FWD_SAFE | 4.843 G | 1.945 G | 2.49 | 72.9 M | 175.4 M | 4.63 M |
| x0@12 | 3.974 G | 1.545 G | 2.57 | 75.3 M | 83.4 M | 3.09 M |
| x0@12 + FWD_SAFE | 4.325 G | 1.689 G | 2.56 | 71.2 M | 171.5 M | 3.40 M |
| x0@32 | 4.636 G | 1.605 G | 2.89 | | | 2.25 M |
| x0@32 + FWD_SAFE | 4.967 G | 1.696 G | 2.93 | | | 2.18 M |

The forwards double (88 M more successful `stlf`), the instruction count rises 7-9 % (volatile pieces, the `snap` through the stack) and **the IPC does not move** (2.54 -> 2.49, 2.57 -> 2.56, 2.89 -> 2.93):
the cycles rise by the instructions. So the compare's wait is not the mechanism of the IPC loss (the stalled loads there are an effect of the same window being full, not its cause), and no variant of this rule
can gain: even a free version leaves the IPC where it is. Dropped, not committed.

## 5. Proposed rules and the gain estimates (none built)

| rule | what it removes | back-of-envelope | verdict |
|---|---|---|---|
| walk without the per-cluster reload-test-branch: a two-level dirty summary (one bit per 8-cluster group in a register-resident word, updated by the marks) so that a clean group costs no load | the walk's own 140 M cycles at 12 steps (9 %) shrink toward the 62 M of the 32-step walk | at best -78 M cycles, -5 % (x0@12 1.546 -> 1.47 G = 0.94x; default 1.78 -> 1.70 G = 1.09x) | **not a rule the data supports**: v8-xlayout measured the group test (`CARC_DW_GROUP`), branch-free marks, hints, tail duplication and a tzcnt+table walk (+2.3 G cycles: indirect mispredicts); the walk's cycles are the data-dependent branch layout that only a profile has, so a static summary bit moves the same branches |
| remove the persistent-X instructions (v8-xbody, v9-xdcx bound) | the 0.54 G instructions of the default over x0@12 | 1.786 -> 1.546 G = 1.00x; no more (x0@12 is that build) | each static form measured and dropped (v8-xlive, v9-xram, v9-xdcx) |
| restore x0@32's IPC at 12-step instruction counts | the machinery stalls (+0.088 G backend) | 3.974 G at IPC 2.89 = 1.375 G = 0.88x: the bound for any rule that makes 12-step clusters as cheap per op as 32-step ones | no static rule found; PGO (user's opt-in) reaches 1.0x on the default |
| 8-byte output compares (section 4) | store-forward waits | 0 (measured) | refuted |
| halve the decoder-fed share: align and shrink hot code (v9-xfoot footprint) | frontend bandwidth + latency (frontend is 44 % of the default's slots, 35 % of Verilator's) | the default's frontend excess over Verilator is 0.253 G; if a code diet halves it, -0.12 G (-7 %), 1.07x | v9-xfoot: no static rule removes footprint at that scale |

**Answer to the brief: no static cycle lever exists that this attribution can point to.** The remaining distance to Verilator is a front-end gap (0.253 G of the 0.24 G cycles, i.e. all of it; the backend is
0.110 G better than Verilator's) and the 12-step machinery, both properties of branch layout and code footprint that only a profile resolves; the persistent-X instructions are worth 0.15x and stop at 0.99x.

## 6. Verification

* **No generator, runtime or test change is committed**: the generated code of every configuration is the base's by construction (all builds in this document are free rebuilds of generator outputs of the
  unchanged base 73d30c76; the `CARC_FWD_SAFE` prototype was a one-file runtime change, reverted with `git checkout` before this commit). Committed: this document, `docs/fourstate.md` (one pointer
  paragraph), `tools/bench/perf_insn_mix.py` and `tools/bench/perf_insn_ann.py` (analysis of IP-only samples). The gates of the brief (`CARC_XB_CHECK=1` xspec reducers, scheduling-filter regress native and
  interpreter, clippy, cargo tests of touched crates) were **NOT RUN**: there is no code to gate; the only `cargo test` run was `carcilator-rt --lib track` with the prototype's switch on (3 passed), before it was reverted.
* Builds: 1 carcilator binary build (base), 0 harness builds; free generated-crate builds: EL2 default@12, default@32, x0@32, x0@12, two-state, three line-tables builds, three FWD_SAFE builds, two
  older-tree x0 builds (v8-xlive tip and integ/v76); E902 default (one, plus one FWD_SAFE build that was not used); one Verilator two-state build of the `work2` sources (`verw`).
* Not done: the tag-to-retire cycles of IBS (the kernel does not deliver the raw IBS op registers through `perf record`); a PGO build for the top-down of the profile-laid-out code (the claim in section 3 about the
  profile is v8-xlayout's, not re-measured); the top-down of E902 and BlackParrot (E902 only the cycle ratio, as the brief asked; BlackParrot not touched, v9-bphang owns it); why `work2`'s TRST pulse costs
  our x0 7 % more instructions.
* Tooling kept out of the repository (scratch under /mnt/ssd/carc-lanes/v9-xtop, trees deleted at hand-back): `genb.sh`/`bgen.sh` (gen + free build), `cycn.sh`/`cyce.sh` (interleaved cycles), `td.sh`/`td2.sh`/`td3.sh`
  + `td.py` (the event groups of section 1), `ibs.sh`/`pev.sh` (IBS and PMC sampling), `clsx.py`/`kindsx.py`/`kindsy.py` (class and construct tables of section 2), `old.sh` (older-tree builds).
