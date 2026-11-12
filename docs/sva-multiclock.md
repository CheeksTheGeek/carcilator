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
* **Hand-off.** A stage is started by a one-bit `h` from the stage before it (a match of its sequence or of an
  implication antecedent). The synchroniser is a one-bit state `pend` per hand-off:
  `##1` / `|=>` (strictly later tick): `start = pend & T_k`, `pend' = T_k ? h : pend | h`;
  `##0` / `|->` / `if` (nearest tick, possibly the same one): `start = (pend | h) & T_k`,
  `pend' = T_k ? 0 : pend | h`.
  Hand-offs that arrive between two ticks of a slow clock coalesce into one attempt (the downstream stage cannot
  tell them apart; a documented approximation of the per-attempt counts).
* **Shapes.** `Prop::Clocked(c, p)` is a property under a new clock (consequent of `|->`/`|=>`, `if` branches, `and`/`or`
  operands). `Prop::McSeq { head, overlap, clock, tail }` is a multiclocked sequence used as a property or
  cover sequence: `head ##d @(c) tail`; attempt fails if the head cannot match or the tail fails, matches when the
  last stage matches. Differently clocked operands of other sequence operators are illegal (16.13.1) and are rejected.
* **Sampled-value functions** (`$past`, `$rose`, ...) inside a stage use the stage's clock (`Lower::clock` is swapped
  while the stage is built), as 16.9.3 / 16.13.3 require.

## Not covered (reported unsupported, never silently wrong)
Local variables flowing across a clock change (16.13.7), an `expect`/sequence event over several clocks, `iff`-guarded
clocks, and `and`/`intersect` between operands of different clocks whose matches fall at different ticks.
