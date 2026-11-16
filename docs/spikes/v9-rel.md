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
