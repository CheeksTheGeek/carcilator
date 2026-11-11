# v8-xdiag: why four-state clusters still cost more than two-state

Code: lane/v8-xdiag from 14a79100. All numbers are `instructions:u` unless said (perf stat / perf record, CPU 30/31, shared host:
cycles are noisy, instructions are not). EL2 = `--x-initial 0`; E902 and Vortex mini = LRM default.
Builds used: EL2 x0 1 (stats) plus a second whose result was discarded (see 1.4), E902 4 (plain, `_s` opt 3, stats, plain with the
division fix; one over the brief's 3, the fix needed its own), Vortex mini 1 (stats), EL2 two-state 2 (cheap, for the region A/B).
Builds marked "stats" carry `CARC_XCL_STATS` counters (hash-map bumps, 2-3 % of instructions, shown as their own class).

## 1. Fused fast branch vs the two-state body (EL2 x0, `CARC_GEN_ONLY=1`)

Method: gen-only EL2 in both modes (5 s each), clusters matched by their unit-label sequence (`'u<step>:`), 409 of 459 matched, 9
four-state clusters have no fast branch. Fast-branch text of `dc<N>` (x0) against the whole `dc<N>` (two-state), statements normalised
(field names, casts, literal suffixes).

**The fast branch is the same unit text as two-state with these additions** (409 matched clusters, x0 fast branches 6.22 MB, two-state 3.64 MB):

| difference | count in x0 fast branches | two-state |
|---|---:|---:|
| `if xl(xb bit) { qx &= !mask; xb_put }` after a PARTIAL store (narrow 2027, wide `w_put` 1858) | 3 885 sites | 0 |
| epilogue blocks (`xb_clr`+`qx=0`+flag, `xld` compare of non-epilogue outputs) | 822 blocks, 0.94 MB; `xb_clr` 6229, `xld` 4735, `xbw` 1180, `plane_nz` 1866 | 0 |
| bail slow sequence repeated in the fast branch (`u0_N(s)` calls) | 5 120 calls, 141 `bail` | 0 |
| `as uN` casts of `qv` reads (no code) | 60 649 | 23 013 |
| **change detection**: per-variable `let o = s.qvN; ... f |= s.qvN != o` | 8 791 | 240 (plus 2 201 `(rm & mask)` tests of 363 block snapshots) |

* 208 of the 409 clusters have no partial-store check at all; their only differences are the epilogue and the change detection.
* **Contiguous-block change tracking is lost in four-state** (`region.rs`): the EL2 gen log shows `region blocks 499` and the reorder then
  fails and drops them silently (it looks up fields named `v<N>`; split two-plane variables are `qv<N>`). x0 has 0 `track::snap`,
  two-state 765. Two-state EL2 with `CARC_NO_REGION=1`: 3 528 M -> 3 886 M (+10 %), so this is about 0.36 G of the 8.2 G four-state
  run if it behaves the same. The reorder failure is now logged under `CARC_NATIVE_LOG`.
* No other structural difference: same field expressions, same `fv` cluster-local promotion (`fv<N>` locals present in both), no
  extra copies. The branch is not the two-state emitter's output (it is the unit `_f` text), but the generated diff cannot become empty:
  the partial-store checks are semantically required (a partial store must clear only its bits of a variable whose other bits may hold X).

**Value-plane layout** (field bytes of the state structs, tool `structbytes.py`):

| | two-state | four-state x0 |
|---|---:|---:|
| total | 30 571 B | 69 831 B |
| value fields (`v` / `qv`) | 12 891 f, 27 955 B | `qv` 12 787 f, 26 290 B (+ `v` 36 f, 3 003 B) |
| unknown plane `qx` | - | 12 787 f, 26 290 B |
| NBA shadows | `n` 8 f, 17 B | `nv` 2 284 f 4 729 B, `nx` 4 729 B, `n` 484 B |
| bitmaps | - | `xb` 1 936 B, `nb` 1 936 B |
| groups | 11 | 22 |

The `qv` size histogram equals the two-state `v` one (10 070 one-byte, 2 089 four-byte, ...), so the plane widths are the same, but
the layout is NOT the two-state layout: 22 groups against 11, shadow planes interleaved in the groups, the unknown planes last. Hot
bytes (qv + nv + v + n + xb + nb + ...) are about 38.6 KB against 30.6 KB two-state (> 32 KB L1d); the two-state `rs/re` block markers
(contiguous outputs) are absent.

### 1.4 Attempted mechanical fix: restore the contiguous blocks for `qv`
Written (`plane_bytes` for the value plane, `snap(&s.qvN)`, `reorder` accepting `qv<N>`, the unknown-plane compare kept for block
variables): gen shows 417 blocks and 771 snaps (two-state 765), xspec 44 pass with `CARC_XB_CHECK=1`, **but the EL2 x0 binary does not
finish dhry +iterations=100 (more than 4 min against 20 s)**. Reverted; patch kept in the lane scratch (`region_fix_hangs_el2.patch`).
Not diagnosed (candidates: the entry snapshot against the cluster's bail redo, or the block compare against fast-branch epilogue flags).
Needs a reducer on an EL2 cluster with partial stores and a bail.

### 1.5 Measurement, EL2 x0 dhry +iterations=100 (stats build of 14a79100)
instructions 8 223 M, cycles 2 930 M, taken branches 367 M, L1d misses 56 M, L1i 8 M. Two-state 3 528 M / 1.79 G cycles (noisy) / 53 M L1d.
Per class at 20 iterations (perf record, 4 015 M incl. start-up and stats): dc 2 600 M (64.8 %), libc 260 (6.5), `_s` 250 (6.2),
static_eval+copy-in 195 (4.9), dirty walk 120 (3.0), stats counters 100 (2.5), BitVec 95 (2.4), `_f` 90 (2.2), run/ccm 85, rt 50.
Top: dc57 210 M (a cluster without a fast branch: RAM-like units), static_eval 195, dc197 115 (feedback loop, no fast branch), dc384 95
(no fast branch), dc343 95, libc memmove 55+40 (wide copies), `u0_17439_s` 55 (DCCM slow body), dc379/334/388/350 40-50.
Slow share of cluster runs: 264 128 of 9 293 905 = 2.8 %.

## 2. Opt level of the `_s` crates (E902, LRM default)
`CARC_XCRATE_OPT=3` against the default 1 (`n_c1` = 6.1 MB of `_s` bodies; `n_c0`, `n_top` stay at 2), cmark +iterations=20:

| | instructions | cycles (A: o1 on CPU30, o3 on 31) | cycles (B: swapped) | build user CPU |
|---|---:|---:|---:|---:|
| opt 1 | 1 013.7 G | 538.7 G | 465.3 G | 221.7 s |
| opt 3 | 1 005.2 G | 526.2 G | 439.3 G | 228.4 s |

-0.8 % instructions, -2.3 % / -5.6 % cycles, +3 % build CPU. **Not worth a rule.** The reason is in item 3: in E902 the `_s` functions
themselves are 2.7 % of instructions; the cost is in the runtime `BitVec` and in a dynamic testbench process, both outside the crates
whose opt level was changed. `CARC_NO_XCRATE=1` was not built (opt 3 shows no difference, so a single crate cannot either).

## 3. Per-symbol-class tables (instructions, perf record)

| class | E902 plain (5 it) | E902 + division fix | Vortex mini sgemm 1 it (stats) | EL2 x0 20 it (stats) |
|---|---:|---:|---:|---:|
| total | 257.6 G | 189.2 G | 426.0 G | 4.02 G |
| dc cluster fns | 77.0 G 29.9 % | 75.4 G 39.8 % | 101.6 G 23.9 % | 2.60 G 64.8 % |
| slow bodies `_s` | 6.9 G 2.7 % | 6.8 G 3.6 % | 53.5 G 12.6 % | 0.25 G 6.2 % |
| BitVec (rt) | 91.5 G 35.5 % | 27.2 G 14.4 % | 48.7 G 11.4 % | 0.10 G 2.4 % |
| libc (memmove) | 5.1 G 2.0 % | 2.0 G 1.0 % | 100.7 G 23.6 % | 0.26 G 6.5 % |
| static_eval (+copy-in) | 30.8 G 12.0 % | 31.4 G 16.6 % | 13.2 G 3.1 % | 0.20 G 4.9 % |
| dirty walk dw | 6.3 G 2.4 % | 6.2 G 3.3 % | 1.6 G 0.4 % | 0.12 G 3.0 % |
| run/ccm/p dynamic | 10.1 G 3.9 % | 9.7 G 5.1 % | 14.3 G 3.4 % | 0.09 G 2.1 % |
| kernel/collections | 7.7 G 3.0 % | 9.1 G 4.8 % | 5.9 G 1.4 % | 0.02 G |
| unit fns / `_f` | 6.1 G | 6.2 G | 0.7 G | 0.09 G |
| other | 13.5 G | 13.3 G | 62.6 G 14.7 % (`crun0` 27 G) | 0.16 G |
| stats counters (artifact) | - | - | 14.2 G 3.3 % | 0.10 G |

Slow share of cluster runs (`CARC_XCL_STATS`): EL2 x0 2.8 % (0.26 M of 9.3 M); **E902 11.4 %** (15.7 M of 138 M, 5 it): 90 % of the slow
runs are in clusters with `fast = 0` (no fast branch or guard always true: dc368/339/369/333/314/173), all keyed by `x_cr_had_top` debug
registers that are never reset (`regs_bkpta/b/c/d/e_base`, `had_iu_pc`, `had_idu_wbbr_data`, `x_cr_had_jtag2.shifter`, `sm2_*`): genuine
X (LRM 6.8) that stays for the whole run, no JTAG activity; **Vortex 37.8 %** (20.4 M of 54.0 M).

**E902 top symbols** (plain, 5 it): `BitVec::resize` 46.3 G (18.0 %), `static_eval` 30.8 G (12.0), `BitVec::ucmp` 9.1 G, `from_planes` 6.3 G,
`from_u64` 4.9 G, `dw5` 4.3 G, `BitVec::mask` 4.0 G, `BitVec::clone` 4.0 G, `crun1` 3.6 G, `u0_1355_s` 3.3 G. Call graph (dwarf, 1 it):
**resize is 12.5 points under `ucmp` under `BitVec::divmod` under `ops::bin`, called from the dynamic process `p7` (31.9 % inclusive, via
`dw5`)**. `p7` is a testbench `always` block doing `counter % K == 0` on 32 bits: it is a dynamic process (not a cluster, so no fast body),
emitted through `ops::bin(Bop::Mod, ..)`, and `BitVec::divmod` was a bit-serial long division (a `resize` + `ucmp` per bit). It is not an
X-live data-path cost at all. `static_eval` is 12 % self: 2.5 activations per static evaluation and 12 kernel threads.

**Fix (committed, `carcilator-rt` `bitvec.rs`)**: `divmod` of known operands of <= 128 bits is one machine division (signed: i128 wrapping,
same truncation and remainder sign), and `ucmp` of equal widths compares limbs without copies. Test `machine_division_matches_the_long_division`
(15 widths x unequal widths x signed x div/rem, 24 000 cases against the retained long division; proved load-bearing by a deliberate sign bug).
E902 cmark +iterations=20: **1 013.7 G -> 737.6 G instructions (-27 %), 341.8 G -> 257.2 G cycles (-25 %)**, stdout identical (3 iterations).
Remaining BitVec 14.4 %: `from_planes` 7.7 G, `resize` 6.4 G, `clone` 3.4 G (slow bodies and `ops::un/bin` of the other dynamic processes).

**Vortex top symbols** (stats build): `crun0` 27.1 G (6.4 %, a dynamic run function), libc memmove (avx512 `vmovdqu64` copy, offsets 0x17bacf,
0x17bb34, 0x17250d, 0x17bb4b: 23.6 % in total; callers not resolvable, the dwarf unwinder stops in libc), `static_eval` 13.2 G, `BitVec::resize`
9.4 G, `from_planes` 9.3 G, `crun1` 8.5 G, `copy_from_slice` 5.5 G, `BitVec::set_slice` 5.3 G, `ccm0` 4.6 G; under the call graph `BitVec::pow`
-> `mul` -> `resize` is visible (`**` on BitVec). Why they run: 37.8 % of cluster runs go through the slow path (data payloads never reset, per
v8-xmeas), the slow bodies are 12.6 % self plus BitVec 11.4 % plus most of the memmove (wide values copied by value), and there are 69 kernel
threads (2.06 activations per static evaluation).

## Ranked proposals (measured share they address)
1. **Done: BitVec division fast path** - E902 -27 %. Check the other generic `ops::bin/un` BitVec paths used by dynamic processes the same way
   (`pow`/`mul` on <= 128-bit known operands in Vortex; `from_planes`/`resize` are 14 % of E902 after the fix): each is a mechanical rt fast
   path, and a dynamic testbench process need not be X-aware at all when its operands are known (`ops::bin` could test `!has_unknown` and use u128).
2. Vortex libc memmove 23.6 % + `crun0`: find the copying callers (a frame-pointer build of the rt, or `perf trace`), probably wide values
   cloned by value in dynamic processes and slow bodies. Largest single measured item left (about 100 G of 426 G).
3. Restore the contiguous-block change tracking for `qv` planes (the hang in 1.4 must be reduced first): about 10 % of the two-state
   instruction count, ~4 % of the EL2 four-state run; also removes 8 791 per-variable compares.
4. Partial-store X-clear checks (3 885 sites; only needed when the variable's other bits may be X): treat a variable whose pieces together
   cover all its bits on every path as stored whole (epilogue clear), or fold the written variables' bits into the guard.
5. E902 permanent X in the debug unit: 11.4 % of cluster runs, all in clusters with no fast branch; "check at use" (stage D) or giving such
   clusters a fast branch guarded on the bits actually read. EL2's `dc57/dc197/dc384` (no fast branch) are the same shape.
6. `static_eval` (12-17 % on E902): reduce activations per evaluation (2.5 vs 1.05 two-state), a kernel-thread matter, not a four-state one.
