# v9-rel: `release` of a variable driven through an instance output port

## Symptom

`docs/spikes/v9-tmo.md` section 3: `sub s(clk, w); force w = 1; release w;` left `w == 1` forever
(native and interpreter alike), while `assign w = r;` released correctly. Not a native alias
problem: the interpreter had the same result, and no storage is aliased (an output port of a
`logic` variable is a `PortBinding::Connect`, a separate parent variable written by a
continuous-assign body `w = child.q`).

## Mechanism of the bug

Engines keep a forced variable's cell fixed: a write is discarded (interpreter `store_cell`
shadow, native `store_f`/`force_shadow_put`), and `release` of a non-net variable keeps the value
(correct for procedural drivers). Only one driver kind was redriven, by elaboration:
`Lower::release_redrive` re-emitted, after `release`, the `assign` statements of the *same
definition* as the release statement. So the drivers missed were

- output-port connections (`PortBinding::Connect` bodies of the parent definition), and
- every driver when the release is a hierarchical reference from another module
  (`release top.d.a`), including plain `assign`.

Nets of bit-vector type and ports were never affected: the engines re-resolve them from their
drivers at the release (verified: nets, `inout`, two hierarchy levels all correct before the fix).

## Fix

`crates/carc-elab/src/release_drive.rs`, a pass at the end of `elaborate` (replaces
`release_redrive`, deleted). For every `Write{kind: Release}` it resolves the released root
variable to its instance (`Place::Var`, or `Place::Hier` path; a concatenation names several),
collects that variable's continuous drivers: the `ContAssign` processes of the instance's
definition that write it, and the `Connect` bodies of the instance's children that write it. Each
driver body is cloned once into a `Function` of its definition (`__VredriveN`) and called right
after the release, with `Callee::Func` in the same instance, `Callee::Hier` from another. Result:
the variable takes the driver's *current* value, with X and Z bits, immediately; a bit or part
that stays forced is protected by the engine's force mask as before; nothing changes in the engines.

Skipped on purpose: bit-vector nets and ports (engines re-resolve), drivers that can suspend
(`assign #d`: the reevaluation would need the delay), and a release site whose instances of one
definition disagree on the driver set (shared body; cannot happen for elaborated hierarchies of
identical structure). `always_comb`/`always_ff` drivers are not continuous and are not redriven.

## LRM

- 10.6.2: "Releasing a variable that is driven by a continuous assignment ... shall reestablish
  that assignment and schedule a reevaluation in the continuous assignment's scheduling region."
  Immediate here (a legal choice: the redrive runs before the next statement).
- 10.6.2: a variable not driven by a continuous assignment "shall maintain its current value until
  the next procedural assignment" (always_comb/always_ff drivers: unchanged).
- 10.6.2: a released net "shall immediately be assigned the value determined by the drivers".
  Force of a bit/part select is legal only for nets ("a constant bit-select of a vector net, a
  constant part-select of a vector net"); the engines also accept it on variables and the redrive
  rewrites the whole driven range, the force mask keeps the still-forced bits.
- 23.3.3 (and 6.5): an output port connection is a continuous assignment, so the connected parent
  variable counts as continuously driven; 23.3.3.1 net collapsing does not apply to variables.
- `inout`, `ref` and interface ports (`PortBinding::Alias`) share storage with the parent; their
  drivers are the continuous assigns/processes inside, covered by the same pass (interface test).

## Tests

`crates/carc-codegen-native/tests/forcerel.rs` (red before: 6/6): reducer; child changing while
forced with X/Z (four-state elaboration); nets/variables/`inout`/`assign` through two levels;
release by hierarchical reference from a third module (variable via port, variable via `assign`,
net bit-selects); one of several instances; interface variable driven by an `assign`. Each checks
the interpreter against hand-written LRM values, then native (event kernel and static partition)
against the interpreter. Ad hoc (not committed): output ports connected to a part-select
(`w[3:0]`), a concatenation (`{hi, lo}`) and a whole variable, released by select/concatenation:
interpreter == native == LRM. iverilog agrees on the reducer but returns the pre-force value for a
changed child (`w` before the force, not the child's current value), and rejects `logic` targets
of port connections in some forms: used only as a secondary witness.
Regress (interp / native, filter `t_(force|assign|deassign|release|tri_|inout|wire|net_)`, 183
tests): no pass->fail in either engine against `docs/regress-status-{v2,native}.tsv`.

## Found, not fixed

In the native static partition an `always_comb` whose variable was forced and released is
evaluated again at the next clock edge of a design with a child flop (value goes back to its
computed value), while the interpreter and the event-kernel layout keep the forced value until
the comb's inputs change (10.6.2). Independent of this change (no port driver involved). A
two-line reducer is in the git history of this lane's scratch only; reproduce with
`always_comb k = m + 1; force k = 8'hAA; ... release k;` plus any child flop and a clock tick.

## v9-acrel: released always_comb recomputed at the next clock edge (fixed)

LRM 10.6.2: a variable written by a procedure keeps its released value until the procedure next
runs, i.e. until one of its inputs changes. Native static partition returned to `m + 1` at the next
clock edge although `m` never changed.

Mechanism (generated code of the reducer, `always_comb k = m + 1` plus a child `c <= c + 1; assign q = c`):
the child's flop (`crun0`, arm 0) sets `s.dm[0]` because `qv8` (c) changed; `dw0` runs the whole comb
cluster `dc0`, which calls `u0_3(s); u0_0(s);`, i.e. the unit of `q = c` and the unit of
`k = m + 1` together. The cluster is the dirty-propagation granule, so `u0_0` ran with none of its own
inputs changed. In `u0_0` the store `s.qv2 = ...` is followed by `if s.fa2 { ...forced bits back... }`;
after `release`, `fa2` is false, so the recomputed value stuck. (No unconditional settle, no dirty marking
by the release, nothing in `dw`: only the cluster rerun.)

Fix (`stat.rs` unit emission, `body.rs` release): for a Comb unit that writes a force-target native
variable (`is_forced_native`) and reads only plain variables of its own definition, the unit is wrapped:

```rust
fn u0_0_b(s: &mut D0) { /* original body, force tail included */ }
#[inline]
pub fn u0_0(s: &mut D0) {
    if s.rl2 {                                   // released, procedure has not run since
        let c0 = (s.qv1 as u16) | ((s.qx1 as u16) << 8);
        if !(s.fa2) && !(c0 != s.rq0_0) { return; }   // inputs unchanged: keep the released value
        s.rl2 = false;
    }
    u0_0_b(s);
    s.rq0_0 = (s.qv1 as u16) | ((s.qx1 as u16) << 8);  // input snapshot after every run
}
```

`s.rl<v>` is a new field next to `fa<v>`; the `release` statement sets it
(`w.sd.fa2 = !en.is_zero(); w.sd.rl2 = true;`). Designs without force/release get no wrapper, no field,
no cost; a force target's unit pays one flag test per run plus the snapshot store. Units that read
children/arrays/other definitions, or whose reads `trigger_read` cannot sample, keep the old behaviour.

Tests (`forcerel.rs`, interpreter against LRM values, then native event kernel and static partition):
`released_always_comb_holds_across_clock_with_child_flop` and `..._recomputes_when_input_changes`
(red before: native `k=04` instead of `aa`), `..._without_child`, `..._with_flop_in_same_module` (green
before), `..._two_state` (two-state `_f` form). The interpreter was already right.

## v9-acrel2: gaps of the released-always_comb hold (LRM 10.6.2)

1. **Dual-form path** (`stat.rs`, the re-emission with direct in-place targets): not reachable for a
   Comb unit. The direct-target pass is built from `clocked_count` (units in clocked groups only) and the
   `_f`/`_s` dual form is additionally guarded by `class != Comb`. A comb unit that writes a forced and
   an unforced variable (`always_comb begin k = ..; j = ..; end`, four-state and two-state) keeps its
   wrapper; tests `..._two_targets_holds{,_four_state}` were green from the start. Nothing to wrap.
2. **VPI release**: `--vpi` plans `all_dynamic` (docs/vpi.md), so there is no static partition and no
   `fa/rl` field; `vpi_put_value(vpiForceFlag/vpiReleaseFlag)` goes through the kernel's
   `force_mark/force_release`, and the event kernel never reruns the `always_comb` without an input
   change. Probed (force `t.k` at 5, release at 12 through a PLI library, child flop clocked after):
   `k` holds `aa` across the clock and recomputes when `m` changes, as in the interpreter. Not committed
   as a test (needs a PLI build); no code change.
3. **Units that read arrays, children, wide vectors, real, structs, signed, other definitions, or
   through a function**: the static partition inlines the hierarchy into one definition, so every
   read is `s.<var>` of the unit's own definition. The only real defect found was a *compile error*
   of the v9-acrel wrapper for a unit reading a whole unpacked array (the sample is a `Vec`, the
   snapshot was `.clone()` of an inline array: `[u16; 4]` vs `Vec<u16>`); fixed in `stat.rs` (`.to_vec()`
   for `TRIG_ARR` samples). All other shapes were green; no snapshot extension was needed. A queue
   `size()` read is not tracked as an input by either engine (the interpreter holds too), so it is not
   asserted.
4. **Event kernel / two-state**: every test runs the interpreter, the hierarchical event kernel and the
   static partition; `..._two_state` and `..._two_targets_holds` use a two-state elaboration.

Tests (`forcerel.rs`): two targets (two/four-state), array read (red before: compile error), wide, real,
packed and unpacked struct, signed, four-state array element, in a child instance, one of two instances,
child port output, hierarchical child read, input read inside a function.
Gen-only EL2 (default) and BlackParrot 1x1 against main c761ee93: every generated `.rs` identical
(only the hash in the crate name of `Cargo.toml` differs).
