# v9-fwdwake: a missed wake with forwarded selects (confirmed, fixed)

Verdict: **the v9-winl2 section 4 suspicion is real, in two places**, and both are fixed exactly. It needs `CARC_SLICE_WIDE_MIN` low (or a
variable with at least 8 reader clusters; the default threshold) for the two-state slice marks, and is default-on for the four-state X guard.
No measured design is affected: the generated sources of Servant serv and EL2 are byte-identical before and after (see 5).

## 1. The static condition

Forwarding (`carc_schedule::fwd`: copy forward `CopyFwd::map`, selection forward `CopyFwd::sel`) is applied at **emission time**
(`fast.rs::fwd_loc`): the generated code of a reader of `b = a[7:4]` reads `a[7:4]`. The reader step's emitted read set (`fn_io`, from the
text) therefore names `a`, so `dirty_readers[a]` and the clocked `cm` bits (`clk_readers`) are right: the reader is a reader of `a`.

Two consumers do not use that text but the analysis' per-slot bit ranges (`Unit::reads`, `Unit::reads_narrow`), which are computed before
forwarding and still say "reads slot `b`, bits [0,4)":

1. `stat.rs` slice marks (`slice_info`): a reader cluster's byte/bit intervals of `a` come from the `a` slots of its units only.
2. `stat.rs` `xf_ranges` (the field-grain X guard, `CARC_NO_XFIELD=1` off, default on): the bits of `a` whose unknown plane the cluster's
   guard tests.

The condition: **a unit reads some bits of `a` through a slot of `a` (non-empty, so the "whole variable" fallback does not fire) AND reads
forwarded bits of `a` through a wire `b`**. Then the intervals are the slot-`a` bits alone and the forwarded bits are missing:

* slice marks (two-state, comb readers, `a` written by a comb step, reader in a cluster of its own): a change of only `a[7:4]` sets the
  marks of the pieces that cover `a[7:4]` and the reader is not among their readers. It reads a stale `a`. Needs `a` sliced: more than 16
  bits, and (for at most 128 bits) at least `CARC_SLICE_WIDE_MIN` (default 8) reader clusters. Selection forwarding exists only for sources of
  at most 64 bits, so the sliced shapes are the 17..64-bit two-state variables;
* X guard (four-state; any width the guard narrows, no slice marks involved): a bit that nobody writes keeps X for ever (`xf_pays`), so the
  guard narrows to the read ranges; with X injected only into the forwarded bits the guard says "known", the cluster takes the two-state
  fast branch and computes a known result where the interpreter computes X.

What is **not** affected: clocked readers (their `cm` wake is whole-variable; the reducer's clocked reader `s` is right in every run), the
clusters of readers that read only the forwarded wire (`full.is_empty()` takes the whole-variable fallback), copy-forwarded wide variables (the
emitted code of a wide copy is not forwarded at all, `Root` is not a `Field`; the wide reducers pass with and without the fix and are kept as
guards), four-state slice marks of wide quad variables (selection forwarding never reaches them: sources are at most 64 bits).

## 2. Reducers and results (old = main d053ab80; native vs interpreter, `CARC_CLUSTER=1`)

| reducer | shape | old native | fixed |
| --- | --- | --- | --- |
| `xfwdwake_s` | `bit [31:0] a = x ^ k` comb; `r = b ^ a[23:20]`, `b = a[7:4]`; stimulus toggles only `a[7:4]`, `a[23:20]` or `a[31:28]`; `CARC_SLICE_WIDE_MIN=1` | **r=0 vs interpreter r=f, chk differs** | equal |
| `xfwdwake_x` | `logic [31:0] a` reg, bits never written; X injected into `a[7:4]` only (and later `a[23:20]`) | **unk=1 vs interpreter unk=2** (default settings, no env) | equal |
| `xfwdwake_w`, `_w2` | 256-bit source, byte slices, copy forward `c2 = a`, selection forward, X in forwarded bits, `CARC_FWD_WIDE=1` | equal (no forwarding is emitted for the wide source) | equal |
| four-state 32-bit with a comb writer | same as `_s` with `logic` | equal (four-state values up to 128 bits are not sliced) | equal |

`CARC_NO_SELFWD=1` gives the interpreter's output in all of them, which is how the cause was pinned to the forwarded read.

## 3. The fix

`unit_reads_of` (`stat.rs`, next to `cluster_steps`) replaces the two ad-hoc `of_var` closures. For each access of a unit it re-roots the read
through `CopyFwd::map` and `CopyFwd::sel` (segment intersections shifted by `src_lo - lo`, recursively up to eight levels like `fwd_loc`), keeps
the access itself too, and returns the ranges of the requested variable: `None` (does not read it), `Whole` (some slot that reads it, directly or
through a forward, has no narrowed range), or `Ranges`. The re-rooted set is a superset of what the emitted code reads (a read that spans
segments or reaches a gate bit stays a read of `b` as well), so it is exact for the forwarded reads and never narrower. A reader that reads only
the forwarded wire now gets its exact source bits instead of the whole variable (a small precision gain for the slice pieces).

The pure-measurement consumers of `reads_narrow` (`CARC_XCDEP`, `CARC_XCL_STATS`, `CARC_SKIP_MASKS`, `CARC_PROF_WAKE`) are left as they are.

## 4. Guards

`crates/carc-codegen-native/tests/xspec.rs`: `forwarded_select_wakes_the_slice_marked_comb_reader`,
`forwarded_select_x_reaches_the_field_grain_guard`, `forwarded_selects_of_a_wide_source_keep_the_slice_marks_exact` (reducers in `tests/sv/xfwdwake_*.sv`).
Each compares native with the interpreter (`CARC_XB_CHECK=1`, one step per cluster, slice threshold 1, `CARC_FWD_WIDE=1`) and with `CARC_NO_SELFWD=1`.
Demonstrated: with `unit_reads_of` called with an empty `CopyFwd` (drop forwarded reads) the first two fail ("native differs from the
interpreter"), with the fix all three pass. The wide test is a guard for a future wide forwarding (it passes either way today).

## 5. Measured designs

`CARC_GEN_ONLY=1` with the harness command of v9-winl (`gen.py`) for Servant serv and VeeR EL2 (`tools/bench/v9/EL2_tb_top.sv`), generated Rust
before (fix edited out) and after: **every file byte-identical** (only the crate-name hash in `Cargo.toml` differs, it comes from the output
path). The binaries, stdout (dhry `+iterations=20`, EL2 dhry 300) and instruction counts are therefore identical by construction; no run was
needed. (E902, qerv, C906 and the other designs were not generated.)

## 6. Not done / notes

* The analysis' reads also feed `exposed` (the redo analysis, `var_set(&unit.reads)`) at the variable level, which still names `b`, not `a`.
  It was not part of this brief and no reducer was built for it; forwarding already requires that the reader write none of the cells the reads
  end at (`fwd.rs`), which is the condition that analysis needs.
* Verification scope (speed override): fmt, clippy `-D warnings` on carc-codegen-native, and the 12 xspec tests about forwarding, slices, field-grain
  guards and guard reducers with `CARC_XB_CHECK=1` (all pass, with the 3 new ones). The full 210-test xspec run was started and cut at 55 passed / 0 failed
  because it needs over an hour on 8 CPUs.
