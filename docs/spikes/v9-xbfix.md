# v9-xbfix: four-state native build failure (OpenPiton 1x1) and the dirty-walk lead

Base 9454911e (integ/v79 + v9-e902 rules).

## Part 1: OpenPiton 1x1 at the LRM default now builds, runs and matches Verilator

* Failure: `error[E0308]` in `c/n_c13/src/lib.rs`, `dc2021`: `let mut fv20: u16 = 0; ... fv20 = q.v;` (`q.v` is `u8`).
* Cause: `system.sw` (an 8-bit input port left unconnected: `.sw()` in `top.v`) is a net, so the elaborator drives it with 'z through a
  Connect unit (`carc-elab` defs.rs, "unconnected input of net kind carries 'z"). Nothing reads it, so the cluster fusion picks it as a
  cluster-local (`fuse_locals`). It is a split two-plane variable (`qv20`/`qx20`), but the slow-sequence declaration (`stat.rs`, the
  `let mut fv<N>: tyd(nat_top[N])` of the cluster function, and the same line in the out-of-line slow function) sized the local like the
  PACKED field (`tyd(nat_top)` = `u16` for 8 logical bits), while the stores into it (after `qsplit.rs`) write the value plane (`u8`).
  The guarded fast branch already used `fast::qplane_local`. A width whose packed and plane types coincide (1..4 bits: `u8`/`u8`) never
  failed, which is why only one net in OpenPiton hit it.
* Fix (0aed6dd9): the two slow-path declarations use `qplane_local` for a split variable (any width: `u8/u16/u32/u64`, and the `[u64; K]`
  planes of wide ones); no other declaration site of an `fv` local exists.
* Reducer: `tests/sv/xbfix_local_qplane.sv` + `an_unconnected_port_local_has_the_type_of_its_value_plane` (`tests/xspec.rs`, native ==
  interpreter with `CARC_XB_CHECK=1`). **Honest caveat: it does not fail on the base.** The small design drives unconnected ports of
  five widths (5, 8, 9, 16, 32 bits) that only an `initial` reads, but the generator keeps the writer unit only when something reads the
  net, and then the net is either blocked (a dynamic reader) or has a static reader, so it is never a cluster-local; OpenPiton keeps the
  writer unit of a net with no reader at all (`system.sw`, `chip_io_slew`...: `rcl=-`) and I did not find which pass keeps it in a
  small design (hierarchy, `--timing`, or the DPI build). The fix itself was confirmed on the real generated crate: with the fix
  `dc2021` declares `let mut fv20: u8 = 0u8;` and the crate builds.
* OpenPiton 1x1, `NATIVE_ONLY=1 RTLMETER_COMPAT=0` (LRM default), one harness build: builds (no second compile error), all four tests
  pass with stdout identical to Verilator (`ver_same_as_ref`, post-hook ok), native not hybrid.

| test | native cpu s | Verilator cpu s | ratio |
|---|---:|---:|---:|
| hello | 0.23 | 0.10 | 2.3x |
| dhry | 239.1 | 34.3 | 7.0x |
| token | 169.1 | 39.0 | 4.3x |
| fib | 170.5 | 35.6 | 4.8x |

Build user time 303 s + 18 s sys (the gen+cargo wall is in `run.jsonl`, scratch `/mnt/ssd/carc-lanes/v9-xbfix`).

## Part 2: find-first-set dirty walk: three negative experiments, nothing lands

EL2 dhry `+iterations=100`, TRST-fixed testbench (`v8-xlive/work2`), LRM default, harness build (real `rustflags_for`), `perf stat` counts on CPU 5
(`instructions:u`, `ex_ret_brn_tkn:u`, `ex_ret_brn_misp:u`, `ex_ret_brn_ind_misp:u`). stdout md5 equal in every build. Cycles on this box were
not usable (other lanes: the same binary read 1.83 G to 3.57 G), so only counts are compared. The base itself moves 0.25 % in instructions
between runs (4.4998 / 4.5112 / 4.5098 G), taken branches 176.4-177.6 M.

The order the walk guarantees (`stat.rs`, `dispatch_seq_dw`): each pass of a word looks at its groups of 8 bits in ascending order, a group when it is
reached (a mark a cluster sets in a LATER bit of the pass is seen in that pass; one into an earlier bit waits for the next pass of the `while dm != 0`),
and a cluster of `hot_clusters` runs without a test. All three variants below preserve exactly that order.

| variant | instr (G) | taken (M) | br-misp (M) | ind-misp (M) |
|---|---:|---:|---:|---:|
| base (bit tests, groups of 8) | 4.499-4.511 | 176.4-177.6 | 4.6-11.7 (layout/noise) | 0.3-0.6 |
| 1. find-first-set over the groups of a word, `match` on the group, tests inside the group (`CARC_FFSWALK`, hot groups ORed into the mask) | 4.540 (+0.6..0.9 %) | 184.8 (+4 %) | 8.8 | 0.9 |
| 2. per-cluster find-first-set with the existing indirect table (`CARC_DISPATCH_TABLE=1`: `hi = !1 << b; DT[b](..)`) | 4.677 (+3.7 %) | 203.3 (+14 %) | 5.9 | 3.4 |
| 3. the tests of the bit walk hinted as clean (`xl(..)`: clean = fall-through, dirty cluster out of line) (`CARC_DWCOLD`) | 4.791 (+6.2 %) | 184.6 (+4.5 %) | 5.6 | 0.4 |

Why they lose: the per-bit test is not the 25 M taken branches' cause alone. A find-first-set loop turns every DIRTY group/cluster into
loop back-edge + jump-table jump + call (+ jump back), and EL2 dhry dirties most words' groups every cycle, so it adds taken branches
instead of removing them (variant 1: the clean groups it saves are fewer than the dirty groups it pays for); variant 2 also brings back
the indirect mispredictions the bit tests were introduced to remove (0.4 -> 3.4 M). The clean-as-fall-through hint (3) moves the
dirty path out of line (two taken branches per dirty cluster) and the `xl` blocks cost instructions. The rule the walk would need is a
data-dependent skip of runs of clean clusters without a per-cluster dispatch, which a direct-call generator cannot express; the other
direction (more `hot_clusters`, i.e. dropping tests whose bit is nearly always set) is `hot.rs`'s job and was not touched.

E902 cmark was not measured: after three negative EL2 experiments the lane rule hands back. The experiment code (a `ffs_walk()` switch and a
`dwc` hint pair in the seq branch of the dirty-walk emission) is NOT committed: the diff is `/mnt/ssd/carc-lanes/v9-xbfix/ffs-experiments.diff`.

## Verification

See the hand-back (fmt, clippy -D warnings, `CARC_XB_CHECK=1 cargo test --release -p carc-codegen-native`).
