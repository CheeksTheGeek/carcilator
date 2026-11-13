# Multiclocked sequences and properties (IEEE 1800-2023 16.13)

The single-clock engine (`sva.rs`, `sva_prop.rs`) keeps one age vector per graph node and advances it once per
tick of the assertion's clock. A multiclocked assertion is not one more age dimension: by 16.13.1-16.13.2 it is a
chain of *singly clocked stages*, joined by synchronisation points. So the representation stays per stage, and
only the hand-off between stages and the per-clock tick gating are new.

## Model

* **Clocks.** The parser collects the distinct clocking events of an assertion (`Root::clocks`, clock 0 is the
  leading clock, equal clocks share an id). Clock flow (16.13.3) is the parser carrying "the current clock" down
  the tree and replacing it at `@(c)`; a clocking event equal to the current one is dropped.
* **One process, per-clock ticks.** The assertion stays one process. It is sensitive to every change of every
  clock signal (`mc_sensitivity`). Per activation it computes a tick bit `T_k` for each clock by comparing the
  clock's current value with its value at the previous activation (the preponed shadow at the first one), so
  `posedge`/`negedge`/`edge` and the same-time-step activation of two clocks need no ordering assumption. Only
  plain signal clocks are supported (no `iff` guard, no named events).
* **Stage gating.** `Eng::gated(T_k, f)` builds a stage and then (a) ANDs its outcome (`matched`, `bads`,
  `vacuous`, vectors, counts) with `T_k` and (b) turns every state write the stage queued into
  `T_k ? new : old`. A stage's age vectors therefore advance only on its own clock's ticks, which is the age
  model of 16.13: ages count ticks of the stage's own clock since the stage started.
* **Hand-off.** A stage is started by a match count `hn` from the stage before it (a match of its sequence or of
  an implication antecedent; `h` is `hn != 0`). The synchroniser is a `CNT_W`-bit count `pend` per hand-off:
  `##1` / `|=>` (strictly later tick): `n = pend`, `pend' = T_k ? hn : pend + hn`;
  `##0` / `|->` / `if` (nearest tick, possibly the same one): `n = pend + hn`, `pend' = T_k ? 0 : pend + hn`;
  `start = (n != 0) & T_k`.
* **Attempt multiplicity (16.14).** The `n` attempts that start a stage at one tick behave identically, so the stage
  is evaluated once and its reports are multiplied: for a stage that is a bounded sequence (<= 16 ticks) a shift
  register of counts follows the age vectors (`Eng::scale_mult`), `Extra::bad_mult` holds one count per entry of
  `bads` and `Extra::pass_n` the number of passing attempts; the action emission repeats the fail / pass action
  that many times. A longer or unbounded sequence, or a stage that is not a plain sequence, still reports once for
  the attempts of one window (the count is carried but not applied).
* **Local variables (16.13.7).** The values of the locals assigned so far are captured when the hand-off happens
  (`carry_locals`) into one register per variable and bound at age 0 of the next stage (`bind_carried`); the stage's
  own tick-gated chain serves reads at later ages. Attempts with different values reaching one window of a slow
  clock share the latest value; a run-time warning is printed when that happens.
* **Shapes.** `Prop::Clocked(c, p)` is a property under a new clock (consequent of `|->`/`|=>`, `if` branches, `and`/`or`
  operands). `Prop::McSeq { head, overlap, clock, tail }` is a multiclocked sequence used as a property or
  cover sequence: `head ##d @(c) tail`; attempt fails if the head cannot match or the tail fails, matches when the
  last stage matches. Differently clocked operands of other sequence operators are illegal (16.13.1) and are rejected.
* **Sampled-value functions** (`$past`, `$rose`, ...) inside a stage use the stage's clock (`Lower::clock` is swapped
  while the stage is built), as 16.9.3 / 16.13.3 require.

## Not covered (reported unsupported, never silently wrong)
An `expect`/sequence event over several clocks, `iff`-guarded clocks, `and`/`or`/`not`/`until` between operands of
different clocks, `.triggered`/`.matched` of a multiclocked source sequence, and per-attempt local values when several
attempts merge at one hand-off.
