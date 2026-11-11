# v8-xpers: EL2 at the LRM default below Verilator two-state

Base d7db918c (= lane/v8-xfwd). VeeR-EL2 `dhry +iterations=100` (the TRST testbench fix for the LRM default: without it the core prints nothing), native-only,
`instructions:u` (perf stat, one run: deterministic; the harness build and a free rebuild of the generated crate of the same generator output agree to 8 digits).
Cycles are `cycles:u`, minimum of interleaved runs on one CPU of the SMT-shared set (**noisy, labelled so**); Verilator is the reference 5.053 two-state
build of the same test, run in the same session. stdout of every run equals the base's (the `$finish` source-path line excluded; md5 identical for the
base default, the final default, x0 base and x0 final).

## Result

@@RESULT@@

## 1. Why the clusters run (run counts explained)

Instruments (generation-time knobs, measurement only; the generated code without them is unchanged):

* `CARC_PROF_CL=<file>`: runs of every cluster (existing). `CARC_XCL_STATS=1`: fast / slow runs of every cluster and which guard bit fired; now also
  `CARC_XCL bail cluster=N bails=M` (a cluster whose fast branch left for its slow sequence).
* **`CARC_XWAKE=<c1,c2,..|all>` (new)**: the clusters named get a wrapper that compares the value and unknown planes of every input (every variable the
  cluster reads, minus its fused locals and arrays) with their planes at the previous run, and the planes of its outputs before and after the run. Per
  cluster: runs with *no input changed* (a wake-up with nothing to do), runs where an input changed and no output did (logic masking), runs where an
  output changed; per input: runs in which its value plane changed, in which only its unknown plane changed, and in which it was the only change.

Cluster numbers differ between a two-state and a four-state build (a cluster is 32 consecutive steps of the schedule, and the schedules differ by the
copy steps and the units the two-state elaboration folds away), so **comparing clusters one to one measures the packing, not the wake-ups**. The
totals are comparable (EL2 dhry 100, base):

| | two-state | LRM default |
|---|---:|---:|
| clusters | 453 | 459 |
| cluster runs | 8.93 M | 9.69 M (+8.5 %) |
| runs whose output changed (marked) | 5.78 M | 5.83 M (+0.9 %) |
| steps run (runs x steps) | 285.6 M | 310.0 M |

`CARC_XWAKE=all` at the default (`+iterations=20`, 4.56 M cluster runs): **151 647 runs (3.3 %) were woken with no input changed** (spurious, about 127 M
instructions at 100 iterations: 2.2 % of the run), **1.86 M (40.7 %) had an input change and no output change** (logic masking: the same fraction as in
two-state, where 35 % of the cluster runs change no output), 2.56 M (56 %) changed an output. X-to-known and known-to-X changes of an input (`unk_only`) are
a handful per input: the persistent-X clusters run because their *known* inputs (addresses, enables, selects) change at every clock, not because X
arrives or leaves. So the extra runs are not X events. The four clusters of the brief, by their current names:

| brief (xtwin numbering) | now | runs (100 it) | cause | verdict |
|---|---|---:|---|---|
| `dc215` reset/clock tree, 101 364 runs against 6 | c220: `rvtop_wrapper.clk`, `imem.aclk`, `lmem.aclk`, `bridge.clk`, `core_rst_l`, .. | 152 042 (two-state: the steps do not exist) | the copies read the two-state `bit core_clk` (`s.v12`) and write four-state `logic` clocks; copy forwarding (v8-xfwd) forwards four-state sources only, so the copies stay. `core_clk` changes at every edge (101 358 value changes, the only change in 101 343 runs) and the cluster also holds decode logic that changes once per cycle (`mcyclel` 50 676, `decode.i0` 49 948) | genuine events (LRM 4.4: a net change); avoidable work (copy forwarding from a two-state source) left, 0.9 % of the run (`dc220` 49.9 M) |
| `dc225`/`dc228`, ~50 000 against ~none | c207 -> c208 (`fast_int_meicpct`, `valid_csr`) | 50 677 each | c207's fast branch **bails at every run**: `pmp_pmpaddr[{1'b1, x[3:0]}]` indexes a 16-entry array with 16..31, so the read is X (LRM 7.4.6: genuinely X, the slow sequence is right). After the bail the cluster set *every* group's changed flag: c208's inputs changed in 14 of its 50 677 runs (**50 663 spurious**), and every other reader of c207's outputs woke likewise | **spurious: fixed** (commit 1) |
| `dc380`, 94 224 against 60 033 | c388 (`ic_b_sb_wren`, I-cache write enables) | 94 224 | inputs changed in 43 281 of 43 281 runs (20 it) -- `sel_bypass` 22 684, `ic_b_sram_en` 22 372, `ic_rw_addr` 19 313 -- and an output in 27 171: the I-cache read/bypass logic follows the fetch address and enables of every cycle; the two-state counterpart (c380) has 60 000 runs only because it is a different packing | genuine; measured and left (cost sits in the persistent-X bodies, section 2) |
| (new) c378, c379, c451, c68/c85/c86 | 35 076 of 35 079 runs with no input changed (20 it) | | c378/c379 are woken by `dc377`, which writes the PMP arrays `v856[1..2]`: an output *array* marks its readers at every run without a compare (`fixed` marks), as v8-wake found; c68/85/86 by `dc67`'s unconditional marks | spurious, about 3 % of the clusters' cost; left (needs an element compare for small constant-index array outputs) |

## 2. Where the persistent-X cost is, and what was done about it

Class accounting (`perf record -e instructions:u`, 4 periods around 200 000, scaled to the `perf stat` total, symbols by name; G instructions):

| class | two-state | x0 base | default base | default final | x0 final |
|---|---:|---:|---:|---:|---:|
@@CLASSES@@

The default's excess over x0 (1.47 G at the base) was **all** slow-path code: `dc_x` +0.78 G, `_s` +0.57 G, `_f` +0.11 G. The 88 clusters that take their slow
sequence in more than half of their runs (the I-cache/ICCM/DCCM read paths: the RAM macros return X for the contents never written, and the
core's selects hide it) cost 1 106 M in `dc`+`dc_x` against 618 M for their two-state counterparts (matched by the variables they write), and
their `_s`/`_f` bodies are 1.06 G on top of that. Top ten (base, `dc`+`dc_x` only, instructions per run, slow runs are all runs):

| cluster | runs | default M (/run) | two-state counterpart M (/run) | writes |
|---|---:|---:|---:|---|
| c388 | 94 224 | 118.6 (1 259) | 79.2 (841) | `ic_b_sb_wren`, `wb_dout` |
| c385 | 100 157 | 83.4 (832) | 41.9 (419) | `ic_rd_en` |
| c387 | 60 132 | 60.3 (1 003) | 36.5 (607) | `ic_rw_addr` |
| c389 | 60 228 | 58.0 (963) | 19.5 (324) | `iccm_rw_addr` |
| c390 | 48 243 | 56.1 (1 162) | 24.3 (503) | `iccm_wren` |
| c353 | 75 424 (41 496 slow) | 55.4 (734) | 34.6 (482) | `dccm_rd_data_lo` |
| c398 | 50 623 | 47.7 (943) | 23.7 (468) | `fghr_ns` |
| c345 | 50 435 | 42.5 (842) | 30.4 (603) | `lsu_nonblock_load_valid_m` |
| c391 | 50 578 | 37.6 (744) | 21.3 (422) | `ic_rd_data` |
| c224 | 36 430 | 37.1 (1 018) | 13.5 (366) | `dbg_bus_clk_en` |

The slow sequence of a cluster runs the entry test and the body of **every** unit it holds: `dc388_x` is 2 443 instructions of which about 1 040
execute per run, 32 unit tests (a masked byte load per tested variable, 17 for the register-file mux) and 32 calls. Of the `_s` bodies, the wide ones
dominate: `u0_18449_s` (the `wb_dout_way_pre` mux: 4 x 71-bit pieces stored into a 284-bit variable) is 94 lines and 730 instructions per run, 8
`qput_pl` + 16 `qsel_pl` + 8 `plane_nz` scans of 5 limbs + 9 bitmap updates.

### Changes

1. **Bail flags** (`stat.rs`, `CARC_NO_BAILFLAGS=1` off). After a bail the groups whose outputs all sit in a region block take their flag from the block
   diff against the entry snapshot (which the fast branch's stores do not disturb) and from the flags the out-of-line slow sequence returns for the
   unknown planes; only the other groups are set conservatively. Reducer `xpers_bail.sv` (a 16-entry array read at `{1'b1, sel}` in a cluster with a
   slowly changing output; `CARC_CLUSTER=2`, the cluster run counts of `CARC_PROF_CL` are the event count of a wake-up): the reader cluster runs 6
   times with the fix and 101 times without (`a_bailing_cluster_wakes_only_the_readers_of_what_changed` asserts both). EL2 default 5.8226 -> 5.8046 G.
2. **Unit entry tests merged by bitmap word** (`dual_unit`, `CARC_NO_UXWORD=1` off): the tests of the X-present bit of whole variables are one masked `u64`
   load per 8-byte word (`xb_any`) instead of a masked byte per variable. 5.8046 -> 5.7328 G (-1.2 %), x0 -0.4 %. Reducer `xpers_uword.sv`
   (`unit_entry_tests_merge_the_bitmap_bits_by_word`: fewer `s.xb[` accesses, native equals the interpreter with X/Z in single inputs and in parts).
3. **Cluster size 10 for designs with two-plane variables** (`cluster_steps`, `XCLUSTER_STEPS`; 32 stays for two-state; `CARC_CLUSTER` overrides). See the sweep.
   Reducer `xpers_clusters.sv` (`four_state_designs_are_scheduled_in_small_clusters`: no four-state cluster holds more than 10 steps, `CARC_CLUSTER=32`
   gives the old size and a two-state design keeps 32).
4. Instruments: `CARC_XWAKE`, `CARC_XCL_STATS` bail counter.

### Cluster size sweep (the finding of this lane)

A cluster that takes its slow sequence runs every unit of it. At the LRM default 80 % of the cluster runs in the I-cache cone are slow runs, so the
fewer units a cluster holds, the less the slow sequence repeats for units whose inputs did not change; the cost of small clusters is the per-cluster guard,
epilogue and marks, which the dirty walk (159 -> 223 M) and `static_eval` carry. Instructions (G), free rebuilds of the generated crate of one
generator output, run from the same directory:

| steps per cluster | EL2 default | EL2 x0 | E902 cmark `+iterations=2` default (e10) |
|---:|---:|---:|---:|
| 2 | 5.698 | | |
| 4 | 5.018 | | |
| 5 | 4.775 | | |
| 6 | 4.709 | 4.278 | 3.882 |
| 7 | 4.691 | 4.202 | 3.826 |
| 8 | 4.834 | 4.153 | 3.787 |
| **10** | **4.681** | **4.103** | 3.859 |
| 12 | 4.738 | 4.031 | 3.843 |
| 16 | 5.170 | 4.156 | |
| 32 (base) | 5.733 | 4.336 | 4.667 |

The curve is not smooth (the boundaries fall differently on the module structure); 10 is the best of the default and within 2 % of the best of x0 and E902.

### Tried and dropped

* Counters of set bits for the per-unit entry tests (one `s.cx[k]` load per unit, like the cluster guards): EL2 default 5.80 -> 7.11 G. A bit that flips
  updates every counter of every unit set that holds it (`xflip` fan-out), and the X bits of the data paths flip often.
* `CARC_DOMAIN=1` (clusters by wake domain) at the old size: 6.27 G against 5.73 G.
* Dirty-walk dispatch variants at 8 steps (`CARC_DW_GROUP=16`: 4.840 G, `CARC_DISPATCH_TABLE=dw`: 4.852 G, against 4.834 G): no gain.

## 3. What is left, ranked

@@LEFT@@

## 4. Verification

@@VERIFY@@
