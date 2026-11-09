# v8-widechg: cheaper change detection for wide values

Lane v8-widechg, branch `lane/v8-widechg` from integ/v64 f160f93a (silent skip on by default). CPUs 16-27, everything under
`/mnt/ssd/carc-lanes/v8-widechg`. Instructions and L1d fills (`ls_dmnd_fills_from_sys.all:u`) repeat to well under 1 %; cycles moved by
10-40 % with the other lanes' load (the same BlackParrot binary measured 15.3 G to 24 G cycles for `+iterations=1000` within an hour), so
the verdicts below are on instructions, and cycles are quoted only as the min of 3 runs interleaved on one pinned CPU.

## 0. Result in one paragraph

The cutoff is worth far more than it costs and no variant that drops it works: waking the readers of every forward-edge wide output without
the compare doubles BlackParrot's instructions (36.5 G -> 69.0 G per 1000 iterations). What costs is the *compare itself*, not the
snapshot copy and not libc: libc `bcmp` was 16 % of BlackParrot's instructions and an inline vector compare of the same bytes costs the same
number of instructions (v8-bp3 saw the same: -1.4 %, and so do I: +0.2 %). The compare is expensive per *compare*, not per byte: about
50-80 instructions for every wide output of every cluster run, and a variable with seven reader pieces paid seven of them. The fix is to
compare each wide value once and test the pieces on the result: **one 16-byte-vector compare gives a byte mask (`track::diff_t`), each reader piece
tests its bits of the mask; the compare of a value without pieces is inline (`track::ne_all`); only the bytes a cluster can write are compared;
ranges above 64 bytes stay with libc.** BlackParrot 1x1 dhry **-4.8 % instructions** (311.9 G -> 296.8 G at 15 000 iterations), Vortex mini sgemm
-2.6 %, VeeR-EL2 -1.9 %, the rest unchanged (section 4). The detect-at-write-time idea (the brief's first candidate) was built and measured:
it loses once a variable has more than two stores in a cluster, because BlackParrot assembles its structs field by field, so it is
off by default (`CARC_WRITE_CHG=1`). Exactness is kept: the compare is the same compare on fewer bytes, in another form.

## 1. Diagnosis

### 1.1 Where the compares are and who copies the old value

`stat.rs`, the cluster emission (`cluster_outs`, then the `outs` loop): a comb cluster's *outputs* are the variables it writes that something
reads elsewhere (a reader cluster, a clocked unit, an event) or that it reads before its last writer (`self_remark`, a backward edge). Per output:

| output | old value | compare | marks |
|---|---|---|---|
| scalar or `u128` | `let o = s.v` at the first writer step ("late snapshot"), at cluster entry for a `self_remark` output | `s.v != o` after the last writer, into a changed flag `f<g>` of the output's mark group | `s.dm[w] \|= c<g> & mask` at the end, branch-free |
| variables of at most 128 bit, packed into 64-byte blocks (`region.rs`) | `let rb = snap(&s.v<first>)`, one copy of the block | `diff(&rb, &snap(..))`: byte mask, one `(rm & bits) != 0` per group | as above |
| wide (> 128 bit), no pieces | `let o = s.v` (an array copy) | `s.v != o`: a libc `bcmp` call | as above |
| wide with readers of different byte ranges ("slice marks", `slice_info`) | `let o = s.v` | `track::ne_range(&s.v, &o, b0, b1)` per piece (a `[u8]` slice compare, `bcmp` above 16-32 bytes) | one flag per distinct mark set |
| wide, `self_remark` | at entry | `s.v != o` at the end | its own dirty bit too, so the cluster runs again |

The writers are fused unit bodies: `w_put(&mut s.v, rw, off, w, x)` field inserts (10 400 in the generated BlackParrot source), whole assignments
`s.v = x;` (527), `w_ins` (274), a few indexed stores.

### 1.2 How often, how wide, how many readers (`CARC_PROF_WIDECHG`, new; counters per site, 1000 iterations)

BlackParrot 1x1 dhry (before). "bits" of a block is the block size.

| kind | sites | runs | changed | runs x compared bytes | readers woken per change |
|---|---:|---:|---:|---:|---:|
| block, 16-64 byte blocks of <= 128-bit variables | 1 365 | 84.8 M | 47.8 M (56 %) | 2.83 G | - |
| slice pieces of wide variables (byte ranges) | 4 066 | 253 M | 32 M (12.6 %) | 1.58 G | 1.7 |
| wide, no pieces, compared at the end (`self_remark`) | 82 | 23.3 M | 10.3 M (44 %) | 1.41 G | 4.0 |
| wide, no pieces | 139 | 9.9 M | 2.2 M (22 %) | 0.47 G | 1.1 |
| <= 128-bit, scalar compare | 1 116 + 57 | 38.9 M | 14.5 M (37 %) | 0.20 G | 1.4-2.0 |
| bit pieces of 65-128-bit variables | 399 | 47.3 M | 5.9 M (12.5 %) | 0.09 G | 2.9 |

Per evaluation (370 k evaluations): about 170 wide-value compares of more than 8 bytes (62 M runs) and 230 block compares. Distribution of the wide
compares by the bytes compared: 3 393 of the 4 066 piece sites are one byte (inline, cheap), 516 are 9 bytes or more and carry 29 M runs; the
whole-value compares average 47-60 bytes. The change rate is low where the readers are many: 21 % of the compared bytes belong to sites that
**never changed** in the whole run (3 839 of 5 859 sites) and 30 % to sites that changed under 2 % of their runs; the biggest single one
are two 4 097-bit vectors that two clusters rewrite with a dynamic index every run and that never change (513 bytes compared 870 k times in all).
Vortex mini and XiangShan mini-chisel6 (same counters, default plusargs):

| kind | Vortex sites | runs | runs x bytes | XiangShan sites | runs | runs x bytes |
|---|---:|---:|---:|---:|---:|---:|
| block | 342 | 351 M | 12.3 G | 3 732 | 313 M | 13.2 G |
| wide, no pieces (+ `self_remark`) | 217 | 232 M | 13.5 G | 441 | 23 M | 1.3 G |
| slice pieces (byte) | 484 | 519 M | 9.1 G | 275 | 18 M | 0.3 G |
| <= 128-bit scalar, bit pieces | 661 | 596 M | 2.0 G | 268 | 11 M | 0.02 G |

XiangShan is nearly all blocks (already vectorised by v8-xs*); Vortex has the most wide whole-value compares.

### 1.3 What costs: the compare, the snapshot copy, or the wake

Experiments on BlackParrot dhry (`+iterations=1000`, instructions, one generator binary, only the switch differs):

| build | instructions | |
|---|---:|---|
| base (f160f93a) | 36.534 G | libc under the cluster functions 14 % of all instructions (perf, 3000 iterations, call stacks; 16 % with the clocked arms, `static_eval`, `subscribe`) |
| wide forward-edge outputs always marked changed (`CARC_WC_ALWAYS`, the self-remark and backward-edge outputs keep the compare) | 69.020 G (+89 %) | converges and the output is identical; the wake is what the compare protects |
| libc `bcmp` replaced by an inline SSE2 compare in `ne_range` only | 36.617 G (+0.2 %) | libc 16 % -> 2 % of the samples, the instructions reappear inline (the generated cluster functions grow 30-60 %) |

Disassembly of `dc1377` (a cluster with about 20 wide outputs, most of them copies): per 46-byte output the base spends 6 instructions on the snapshot copy, 3 on the
call, 25-30 in libc and 2 on the result - 40-45 in all, as much as the copy it protects does. The *copy* is cheap; the call-per-output is not;
and the inline replacement is not cheaper because LLVM hoists the xors above the unit calls and spills them to the stack (the intermediate
vectors of 16 outputs do not fit the registers). That is why every per-piece form (inline `ne_range` per piece, 10 pieces of one 228-bit
variable) is as slow as `bcmp`: it is a compare *per piece*.

## 2. The changes

| commit | change | switch | test |
|---|---|---|---|
| "widechg: byte-mask compare ..." | (a) a sliced wide output of 17..64 bytes with two or more compared pieces is compared once, `diff_t(&s.v, &o)` (SSE2 `pcmpeqb`/`pmovmskb` per 16 bytes, the last load overlapping), and each piece tests `(dm & mask) != 0`; (b) a wide output without pieces uses `track::ne_all` (`ne_range` over the whole value); (c) `track::ne_range` is branch-free inline code for up to 64 bytes (16-byte loads xor-ed and or-ed, 8/4/2/1-byte loads below 16) and libc above; (d) only the bytes the cluster can write are compared (`write_ranges`: the union of the analysis' write sets of the steps, at most four ranges, the compare is taken over their intersection with each piece; used when they cover at most half of a whole value); (e) `CARC_PROF_WIDECHG=<file>` counters; (f) opt-in `widechg.rs` (section 3) | `CARC_NO_NARROW_CMP=1` restores the old compare (a, b, d); (c) is the run-time helper | `static_path.rs::wide_outputs_are_compared_by_byte_mask` (native == interpreter, `diff_t` in the source by default and not with the switch; seen red before the cluster size was set: first run counted no `diff_t`), `track.rs` unit tests (`ne_range` against the slice compare for every `lo..hi` of 80 bytes and every differing byte, `diff_t` for seven sizes) |

`widechg.sv` has a 200-bit combinational loop through a wide variable: its output is a `self_remark` output and keeps the entry snapshot and
the compare at the end; native equals the interpreter in every mode (the scheduler's convergence rule is untouched).

## 3. Tried and left out

| experiment | BlackParrot (+iterations=1000) | verdict |
|---|---:|---|
| inline `ne_range` only (no narrowing, no mask) | 36.617 G (+0.2 %) | neutral |
| + narrowing (d) and `ne_all` (b) | 35.976 G (-1.5 %) | kept |
| + byte mask for pieces (a) | 34.796 G (-4.8 %) | kept |
| + ranges above 64 bytes through libc | 34.822 G | kept (same count, smaller code for the 513-byte vector) |
| detect at write time, every store (`w_put_c`, `w_ins_c`, compare before a whole assignment; flags set where the variable is stored, no entry copy, `widechg.rs`), old compare elsewhere | 37.590 G (+2.9 %) | loses |
| ... only variables with at most 6 / 2 / 0 inserts per cluster | 37.104 / 36.104 / 36.098 G (+1.6 % / -1.2 % / -1.2 %) | the gain of the last two is the narrowing, not the detection |
| ... on top of the final compare, at most 2 inserts / assignments only | 36.259 / 36.191 G vs 35.976 G without it | loses against the final form |
| every forward-edge wide output always marked | 69.020 G (+89 %) | the cutoff pays for itself ten times |

Why write-time detection loses: BlackParrot builds a 400-bit struct with 10-20 `w_put`s of one field each. A `w_put_c` adds a 128-bit compare,
a `setne` and an `or` into one of the cluster's 10-20 live flags (kept in memory when the registers run out) - 6-8 instructions per store
against 35-45 for the whole-value compare, break-even at about five stores. A whole assignment (`s.A = s.B;`, 11 % of the compare weight)
gains nothing either once the compare is the inline one. The code stays (`CARC_WRITE_CHG=1`, `widechg.rs`, test
`wide_outputs_detect_changes_where_they_are_written`: native == interpreter with it on and off) because a design with few stores per wide
variable may want it; `CARC_WCHG_MAX` (default 2) is the store limit.

## 4. Measurements

`perf stat -e instructions:u,cycles:u,ls_dmnd_fills_from_sys.all:u`, one pinned CPU (22), min of 3 interleaved with Verilator `Vsim`, base =
f160f93a (od/B, od/BB), after = this branch (od/Q, od/QB). Stdout of every run is equal between base and after (hash); against Verilator it
is equal except BlackParrot's known banner order.

| design / test | | instructions G | cycles G | L1d fills M |
|---|---|---:|---:|---:|
| **BlackParrot 1x1 dhry** (`+iterations=15000`) | base | 311.889 | 138.475 | 1 866.1 |
| | **after** | **296.828 (-4.8 %)** | 133.019 (-3.9 %, noisy) | 1 858.3 (-0.4 %) |
| | Verilator | 246.280 | 90.714 | 473.2 |
| **Vortex mini sgemm** (`+iterations=3`) | base | 217.533 | 98.987 | 1 891.5 |
| | **after** | **211.895 (-2.6 %)** | 96.759 (-2.2 %, noisy) | 1 922.8 (+1.7 %) |
| | Verilator | 250.402 | 99.716 | 473.5 |
| VeeR-EL2 dhry | base | 388.742 | 129.639 | 600.0 |
| | after | **381.544 (-1.9 %)** | 128.301 | 529.2 (-11.8 %) |
| | Verilator | 498.058 | 180.976 | 77.8 |
| XuanTie-E902 cmark | base | 1 209.122 | 419.857 | 176.5 |
| | after | 1 209.122 (equal to the digit) | 421.129 | 382.8 (load noise: the same binary pair read 330 M / 1 980 M in another run) |
| | Verilator | 1 713.260 | 630.285 | 691.9 |
| OpenTitan hello | base | 15.733 | 6.483 | 134.6 |
| | after | 15.684 (-0.3 %) | 6.484 | 134.1 |
| | Verilator | 78.234 | 42.920 | 289.4 |
| XiangShan mini-chisel6 dhry (`+iterations=100`) | base | 33.939 | 36.973 | 381.0 |
| | after | 33.885 (-0.2 %) | 37.308 (noise) | 378.6 |
| | Verilator | 54.235 | 86.722 | 1 328.4 |

BlackParrot against Verilator: instructions 1.266x -> 1.205x, cycles 1.53x -> 1.47x. E902's generated source differs from the base in 32
cluster functions (the compare ranges of two wide variables are narrowed) and in the prelude (`w_put_c`, `w_ins_c`, unused); none of them runs often enough
to move the instruction count. Instructions per 1000 iterations on BlackParrot (the diagnosis size): 36.534 G -> 34.822 G. Perf, 3000
iterations: libc 16.0 % of the samples -> 2.5 %.

## 5. Checks

* Scheduling-filter regress (401 tests, `-j 4`, xtask comparator): interpreter 268 pass, **0 pass->fail** against `docs/regress-status-v2.tsv`
  and against the v8-bp3 run of the same filter (1 fail->pass against the main baseline, which is the same one v8-bp3 saw); native 284 pass,
  **0 pass->fail** against `docs/regress-status-native.tsv` and the v8-bp3 run. (This change touches the native generator and runtime only; the
  interpreter run confirms nothing else moved.)
* `cargo test --release -p carc-codegen-native -p carc-analyze -p carcilator-rt`: all pass (new: `wide_outputs_are_compared_by_byte_mask`,
  `wide_outputs_detect_changes_where_they_are_written`, `widechg::tests` x4, `track::tests` x2). `cargo fmt --all`,
  `cargo clippy --workspace --exclude carc-passes --exclude carc-ast --exclude carc-emit --exclude carc-sched --all-targets --release -- -D warnings` clean.
* A self-remark loop through a wide variable is in `widechg.sv` (a 200-bit loop `lp` that holds by the value cutoff); native equals the interpreter
  with the new compare, with `CARC_NO_NARROW_CMP=1` and with `CARC_WRITE_CHG=1`. BlackParrot has several self-remark clusters and converges.

## 6. Not done

* The never-changing 4 097-bit vector (21 % of the compared bytes belong to sites that never change) needs the dynamic-index write to compare
  only the element it writes; the analysis gives the whole prefix, so `write_ranges` cannot narrow it. A dynamic-offset `w_ins` that knew its
  element at run time could (a run-time range into the compare), which is the write-time detection restricted to dynamic stores.
* Sliced variables above 64 bytes with several pieces (11-29 cluster-variables, 3 M runs on BlackParrot) still compare piece by piece; two
  64-byte masks would do.
* Copy chains (`v20393 = v20398; v19138 = v20393; v22011 = v19138 ...`, 62 variables, 11 % of the compare weight) compare every link although only
  the first can differ from its source; the gate pass leaves them (module ports kept for the hierarchy).
