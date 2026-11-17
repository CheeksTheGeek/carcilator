# v9-cmp: the cluster compare/marks no longer join with the X slow branch (EH1 dhry -4.0 % cycles, -5.0 % instructions; profile-free)

Lane v9-cmp (2026-11-17), branch `lane/v9-cmp` from 3a0a3fa4. CPUs 0-3,16-19: builds on 0-2,16-18, every measurement on CPU 3 (19 idle),
`perf stat` `instructions:u` / `cycles:u` / `branch-misses:u`, interleaved base/new, min of 3 (BlackParrot min of 8). Every build is the harness
build (`tools/bench/rtlmeter_carc.py`, LRM default four-state, TRST-fixed EH1 testbench, self-profile trained on `hello`); harness status
`stdout identical from Verilator` for the EH1 and BlackParrot builds, and the md5 of every measured run's stdout is equal base/new on all six rows.
Scratch `/mnt/ssd/carc-lanes/v9-cmp`.

## 0. Result

One change, default on (`CARC_NO_XTAIL=1` at generation time restores the old form):

| workload (iterations) | base cycles G | new cycles G | change | base instr G | new instr G | change |
|---|---:|---:|---:|---:|---:|---:|
| EH1 dhry (1000) | 8.392 | **8.057** | **-4.0 %** | 24.308 | 23.102 | **-5.0 %** |
| EH1 cmark (2) | 17.929 | **17.292** | **-3.6 %** | 54.521 | 52.151 | -4.3 % |
| EL2 dhry (300) | 2.803 | **2.615** | **-6.7 %** | 8.241 | 7.827 | -5.0 % |
| E902 cmark (2) | 7.793 | **7.406** | **-5.0 %** | 24.432 | 22.680 | -7.2 % |
| Servant qerv dhry (1000) | 24.094 | **23.598** | **-2.1 %** | 90.510 | 89.018 | -1.6 % |
| BlackParrot 1x1 cmark (1), min of 8 | 19.135 | **18.831** | **-1.6 %** | 47.618 | 46.351 | -2.7 % |

Nothing is slower (branch misses within +-5 %; EL2 and EH1 fall). Text size +0.7 % EH1, +0.6 % EL2, +0.8 % E902, +0.1 % Servant, +0.6 % BlackParrot (the
repeated tails sit behind the cold `xl` branch).

## 1. What one cluster run emitted (EH1, objdump of `dw1`, base)

Every cluster is `dc<N>(s,k)` (inlined into the `dw<w>` walk by the profile): snapshot the output block (`movaps xmm, [blk]`), then
`if xl(cx != 0) { fx = dc<N>_x(s,k); f<g> |= (fx >> g) & 1 != 0; ...; xf |= fx != 0 } else { fast body }`, then **after the join** the compare
(`pcmpeqb xmm, [blk]`, `pmovmskb`, `xor 0xffff`, per group `test`/`setne`), the marks (`shl`/`or`, `cmovne` with a `movabs` for high bits, `or [dm], r`).
The call in the slow branch is the cause of most of the excess, not the compare itself:

* the snapshot is live across the call, so it is spilled (`movaps [rsp+0x10], xmm0` at entry, `movdqa xmm0, [rsp+0x10]` before the compare: 2 instructions) and
  every other live value is saved around the call;
* every group flag is a phi of the fast path's compare and the slow path's `(fx >> g) & 1` (`mov`/`and`/`shr` per flag in the slow branch, an `or r8b, al`
  per flag after the join), so the mark arithmetic cannot be specialised for the fast path;
* the whole tail (about 28 instructions for a two-group cluster) is one block behind the join, so the registers of both paths must agree.

All 1083 EH1 clusters have this shape (`xl` guard on 1083, `_x` function on 1076).

## 2. The change

`stat.rs`: for a `late` cluster (block compare) with an `xl`/`xh` guard, the tail that follows the if/else (`end_cmp`, the block compares, the group flags, the
loop-array part, the marks, `any_skip`) is emitted twice: once at the end of the slow branch and once after the fast branch. The slow copy sees the
flags of `fx`, the fast copy sees only its own compare: no join, no phi, no snapshot spill on the fast path (it keeps the snapshot in `xmm0/xmm1`; the
slow branch pays the extra instructions, rarely). Both copies are the same text, so the marks, the flags and the X handling are exactly the old ones (the slow
branch executes what ran after the join before). Not repeated when the tail names a variable declared inside one branch (`o<j>` entry copies of the
non-late compare, `fv<N>` cluster locals): `xtail_ok`; the non-late and the dual-cluster forms are unchanged.

How this differs from v9-chgreg (branch skipped for cheap marks), v9-dwsf (per-variable compare for small blocks) and v9-dense (marks by the writer): those change
*what* is computed; this changes *where the X slow call sits relative to the compare*. Instructions fall (-1.6..-7.2 %) because the spills, phis and moves
disappear; it needs no workload profile.

## 3. Test and gates

`tests/xspec.rs::slow_branch_repeats_the_cluster_tail_and_equals_the_interpreter` (`xspec_region_x.sv`, `CARC_XB_CHECK=1`): native equals the interpreter with the
repeat and with `CARC_NO_XTAIL=1`, and the default source holds more copies of the compare. Gates: `cargo fmt --all --check` clean; `cargo clippy --release -p carc-codegen-native --all-targets -- -D warnings` clean; `CARC_XB_CHECK=1 cargo test --release -p carc-codegen-native --test xspec`: 248 passed, 0 failed, 2 ignored.

## 4. What is left (not done)

* The remaining fast tail is about 3 instructions per group plus one `or [dm]` per word plus the block compare (`pcmpeqb`, `pmovmskb`, `xor`); a table indexed by the
  `pmovmskb` mask would need 2 KB per word and cluster for a byte-split lookup: more cache than it saves, not tried.
* `run_dirty` is entered 4 times per clock (v9-dense); not touched.
