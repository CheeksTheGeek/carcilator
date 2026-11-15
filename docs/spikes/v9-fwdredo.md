# v9-fwdredo: every consumer of the pre-forwarding read sets (correctness audit)

Base 7672568e (integ/v107). Verdict: **no further divergence. The two consumers v9-fwdwake fixed (slice marks, `xf_ranges`) were the only ones
that need the post-forwarding reads; the redo analysis the brief names is safe, and the reason is structural (below), not a measurement.**
No generator code changed, so the generated sources of EL2, Servant, E902 and C906 are identical by construction (nothing to build or run).

Pre-forwarding means: `Unit::reads`, `Unit::reads_narrow`, `Unit::trigger` of the analysis (`carc_analyze`) are computed from the source text;
copy forwarding (`CopyFwd::map`) and selection forwarding (`CopyFwd::sel`) are decided after the schedule (`carc_schedule::fwd::copy_forwards`) and
applied at emission (`fast.rs::fwd_loc`). Only forwarding sources of `Type::Bits` (not unpacked arrays), at most 64 bits for selects, can differ.

## 1. Consumer table

| # | consumer (file:line, base) | what it needs | gets | verdict |
|---|---|---|---|---|
| 1 | `stat.rs` slice marks, `slice_info` (~7163) | exact bit intervals of the variable per reader cluster | `unit_reads_of` (v9-fwdwake) | fixed, exact |
| 2 | `stat.rs` `xf_ranges`, field-grain X guard (~7769) | exact bits whose unknown plane the guard tests | `unit_reads_of` (v9-fwdwake) | fixed, exact |
| 3 | `stat.rs` `redoable` (`var_set(&unit.reads)`, ~7605) | variable-level: does a unit read, before writing, a variable a later step of the cluster writes | pre-forwarding names (`b`, not source `a`) | **safe, structural**: see 2 |
| 4 | `stat.rs` loop-array element marks (`per_elem`, `unit.reads`/`trigger` hull, ~6948) | element intervals of an unpacked array | pre-forwarding | safe: only `Type::Bits` vectors are forwarded (`fwd.rs` copy rule `bi.ty is Type::Bits`, selection rule `bits_ty`), an unpacked array is never a source or a wire |
| 5 | `dirty_readers`, clocked `cm` bits, `fn_io` reads (`stat.rs` 8040-8059, `fuse.rs:1096`), `hot.rs` `ClInfo` reads (`stat.rs` ~11279), `region`/`mincut`/`modsplit`/`qsplit`/`sshare` | the variables the emitted code reads | built from the emitted text (`fn_io`), so post-forwarding | exact by construction (v9-winl 1) |
| 6 | `carc_schedule::build`, `proof`, `dead::prune_dead` (`stat.rs:2071`) | the program's reads | run before the forwarding is decided (`stat.rs:2296`) | no forwarding exists yet; a unit that reads `b` keeps its writer alive, conservative |
| 7 | `fwd.rs` own reader check (`readers[bc]`, `reach` through `var_succ`) and `bitfwd.rs` (trigger bit copies, `stat.rs:3412`) | readers of the wire do not write what the read ends at | follows chains transitively; bitfwd has its own exactness rule and the `xbitfwd` tests | exact |
| 8 | `carc_schedule::xfree` (`stat.rs:1968` census, `interp_run.rs`) | which variables are never X | pre-forwarding reads as the dependence graph | safe: X-freedom is a property of values; a forwarded read reads the same bit span of the same two planes (v9-winl 1), so a fact about `b` holds for the read of `a[bits]`; the guard tests that need bits come from emission text (5) or from `xf_ranges` (2) |
| 9 | `gate.rs:317` (`reads_set`, `conflict`) and `carc_opt::gate` | reader writes nothing the driver reads | IR-level wire substitution on the un-forwarded design; the rewritten design is re-analysed and re-scheduled before any forwarding | no forwarding at that stage, exact |
| 10 | `seqconst`, `svastatic`, `carc_opt` passes, `guard.rs` | IR bodies (`Body`), not unit read sets; `guard.rs` reads through the copy map itself (`Ctx::fwd`) and is off whenever a selection forward exists | IR | not consumers of `Unit::reads` |
| 11 | measurement only: `CARC_XCDEP` (~7824), `CARC_XCLRD` (~10477), `CARC_SKIP_MASKS` (~9366), `CARC_PROF_WAKE` (~11049), hot log (~1465), `bitlane.rs` own `reads` | statistics | pre-forwarding | not correctness; unchanged |

## 2. Why the redo analysis is safe (consumer 3)

`redoable(lo, hi)` is true when no step of the cluster reads (not written first) a variable that a LATER step writes, and a step that reads what it writes
is redoable by itself. It ignores the forwarding: the reader `R` of `b = a[7:4]` has `exposed = {b}`, the emitted `R` reads `a`. A wrong "true" needs a later
step `W` of the same cluster that writes bits of `a` that `R` reads through the forward. That cannot exist:

* the forward's source bits are exactly the bits the copy unit `U` (`b = a[lo]`) reads (`fwd.rs`: the segments come from `U`'s own body), and `U`
  precedes `R` in the schedule (`R` reads `b`). A writer `W` after `R` would be after `U` and write what `U` read: the scheduler orders every writer of a variable
  before its readers (var-level) and puts the rest in a `CombStep::Loop`, which `redoable` rejects (`let CombStep::Unit(u) = st else { return false }`).
  Measured: with a later writer `a[3:0] = r ^ 9` of the same variable (reducer `xfwdredo_loop.sv`) `CARC_SCHED_DEBUG=1` prints `SCHED-LOOP size 3 ... [a, b, r]` (`SCHED-FALSELOOP ... yes`): the writer of `a[3:0]`, the copy and its reader
  are one loop step, no selection forward is made, and native equals the interpreter;
* a reader that itself writes a source is refused by the forwarding (`fwd.rs`: "rejected: a reader writes a source"), so `exposed ∩ writes[j]` cannot
  need the source either;
* the reverse (a later write to OTHER bits of `a`) only makes the post-forwarding variable-level answer more conservative, never different in the
  bits the reader reads: the same value is re-read on a re-run.

Re-rooting `exposed` through `unit_reads_of` would only add refusals (a conservative `false`) and so could only cost clusters their guarded fast branch; it was
not done. A deliberate re-rooting variant was not built because the structural argument and the reducers agree.

## 3. Reducers (`crates/carc-codegen-native/tests/xspec.rs`: `redo_analysis_of_a_cluster_with_a_forwarded_select_is_exact`)

Native == interpreter (`CARC_XB_CHECK=1`, `CARC_FWD_WIDE=1`, clusters of 4, 12 and 32 steps) and `CARC_NO_SELFWD=1` gives the same output:

| reducer | shape | result |
|---|---|---|
| `xfwdredo.sv` | four-state reg `a` (X injected only into the forwarded bits `a[7:4]`, later `a[27:24]`, `a[23:20]`), two forwarded selects of `a`, comb readers of the wire alone / the wire and the source / a copy of a forwarded wire, three later steps consuming the results, clocked reader; two-state twin | equal (4 forwarded selects, `CARC_FWD_LOG=sel`); `unk` > 0 |
| `xfwdredo_loop.sv` | later writer of other bits of the source (`a[3:0] = r ^ 9`), four-state, X only in forwarded bits | equal; loop step, no forward |

Neither reducer fails on the base: there is no defect to remove (unlike v9-fwdwake, whose two reducers are red with `unit_reads_of` given an empty map).
They are guards for a future change that moves the forwarding earlier or the redo analysis to bit grain.
