# v9-nvz: a net behind a never-written output variable read z in native, x in the interpreter

Lane v9-nvz (from main 94fc9c46). No NVDLA build was run (budget 0 of 1; see section 4).

## 1. The mechanism (it is not size-gated)

The kept v9-nvx run directory held only the `Vsim` binary, no generated Rust, so the analysis went to the source, and a 25-line
reducer (`crates/carc-codegen-native/tests/sv/xz_unwritten_out.sv`) reproduced it on a small design at once. The earlier cut-downs
missed it because the output they probed was written (a written output goes through `PROC_NETS`, which already starts such a net at x).

* The interpreter runs the hierarchical design: the port connection `pend = m.pend` executes at time 0, the child's `output reg`
  is a variable starting at x (LRM 6.8), so the net reads x (LRM 23.3.3: an output variable port drives the net).
* The native planner first flattens (`crates/carc-schedule/src/flatten.rs`). `merge_copies` folds a copy-only connection
  (`dst = src`, equal types, `dst` written by nothing else) into one shared variable, as V3Inline does. The representative of the
  class is the top slot, which is the parent's *net* `pend` (`VarKind::Net { Wire }`, no initialiser). A net with no
  other driver starts at z in every native storage (`stat.rs` World init `all_z`, `fast.rs` `qf_init(.. z=true ..)`, `hier.rs:1317`).
  The child's variable (the only real driver, never written) is gone, so the merged storage reads z.
* `fast.rs PROC_NETS` ("nets whose only writers are procedural start as the variable does") papered over the case where
  the variable *is* written procedurally and the storage is a two-plane field. It does not cover a never-written variable
  (no writer at all), a variable that stays in a kernel cell, or wide variables; those are the `pend`, `rid[7:0]`, `wide[99:0]` of
  the reducer (printed `z`, interpreter `x`), and in NVDLA `mseq_pending_req`; `axi_memory` `rvalid`/`bvalid` printed z before their
  first write for the same reason (their writes live in a dynamic process with a queue).
* Not a threshold: the rule fires for every merged copy of a never-written variable into a net. The `--hier` (per-Definition)
  emitter keeps the connection and was already right (the second test passes before and after).

## 2. Fix

`flatten.rs`: `merge_copies` records every folded copy whose destination is a `wire` net and whose source is an output port
variable or a variable. After the unions, a merged class that contains such a destination **and that nothing writes** (the folded
connection itself no longer counts) gets a flat variable of kind `Variable { Static }` instead of `Net { Wire }` (LRM 6.8 / 23.3.3:
the storage is the variable, it starts at x). A source that is itself a net keeps net semantics (z start).

First version converted every such class; the full xspec (`CARC_XB_CHECK=1`, 223/224) then failed
`net_written_by_several_processes_through_an_output_reg` (static partition 4/2 -> 2/4): a written class is better left a net, where the
procedural writers keep the static partition and `PROC_NETS` already starts it as the variable. Narrowed to the never-written class,
that test passes again. Written variables inside dynamic processes (`late` in the reducer: `#1 late <= 1`) already read x before
the first write in the small design.

Tests (`crates/carc-codegen-native/tests/xspec.rs`, `CARC_XB_CHECK=1`): `a_net_behind_a_never_written_output_variable_reads_x_not_z`
(red before: native `pend=z rid=zzzzzzzz wide=z..z`, interpreter x; green after) and `..._hierarchical`; plus the neighbouring
`net_*` / `output_*` tests (6/6).

## 3. Residual caveat

The flat variable's kind changes from net to variable, so a VCD of such a net declares `reg` rather than `wire`. If the
integrator's trace regress shows a type-only diff, switch to a `VarAttrs` flag instead of the kind.

## 4. Does it explain NVDLA blocker 2? Not shown, build skipped

* Blocker 1 (the DLA never issues its first AXI read) is independent: z and x are both unknown for `? :` and `<=`, and the proven A/B
  (`+nvx_fix`) initialises the variables to 0.
* Blocker 2 appears *with* `+nvx_fix`, where the tb outputs are 0. A z-valued never-written variable could matter only inside the DLA
  hierarchy (`casez` treats z as a wildcard, `===` distinguishes z from x), and this fix does apply to every merged output
  there, but nothing in the kept logs ties a state the DLA waits on to such a variable. Per the brief (z not shown to be on the path,
  fix not NVDLA-specific) the confirming build was not run. Recommended next step for blocker 2 unchanged from v9-nvx section 4
  (one probe build inside PDP_RDMA/PDP); it should include this commit so the x/z question is closed first.
