# v8-solver: an exact constraint solver for clause 18

## What the LRM requires of the solver

Governing sentences (IEEE 1800-2023):

* 18.3 (requirements): "If a solution exists, the constraint solver shall find it. The solver can fail only when the
  problem is over-constrained and no solution exists." The earlier finite-domain search (`solve.rs`) could return
  "no solution" for satisfiable sets (measured in `v8-frand.md`): not conforming.
* 18.5.9 (variable ordering; numbered 18.5.10 in older editions): "The solver shall assure that the random values are
  selected to give a uniform value distribution over legal value combinations (that is, all combinations of legal
  values have the same probability of being the solution)." This is **required**, not tool-dependent. `solve a before
  b` "does not change the solution space and, therefore, cannot cause the solver to fail"; it only changes the
  probabilities (Table 18-2: `s` is chosen 50/50 first, then `d` given `s`).
* 18.5.3 (dist): "Absent any other constraints, the probability that the left-hand expression matches any item in the
  list shall be proportional to the item's weight." Weights "do not change the solution space ... If there are
  constraints that cause the distribution weights on some expressions to be unsatisfiable, implementations are only
  required to satisfy the constraints." The values a dist does not list are excluded; zero-weight values are excluded.
  So weights are *tool-dependent preferences* once other constraints interact; exactness is only required for the
  membership.
* 18.5.13 (soft): soft constraints are discarded when they conflict with hard ones or higher-priority soft ones; a
  soft constraint never makes a satisfiable hard system fail.

## Design

Two solvers behind one entry (`solve::solve_prob`):

1. **Fast path (unchanged)**: finite-domain propagation + randomised search (`Search`). Any answer it returns is
   verified by evaluating every constraint exactly (`eval`), so a returned solution is always correct. It is not
   complete: on a failure or exhausted budget it only knows "I did not find one".
2. **Exact path (new, `blast.rs` + `sat.rs`)**: used exactly when the fast path returns nothing. The hard constraints
   (plus the soft ones accepted so far) are bit-blasted to CNF and solved by CDCL. UNSAT here is a proof, so the
   system is reported unsatisfiable only when it is. Answers `None` only on a proof or when the conflict budget
   (200k) is exhausted (documented as the only remaining false-failure source; reported in the hand-back).

Because the fast path stays first, the common simple constraints cost what they cost before; the SAT path costs
only on the cases that used to fail.

### Bit-blasting

Each `Node` becomes a bit vector of its width, one circuit per operator reproducing `eval` bit for bit: operands are
extended by their own signedness to the operation width (LRM 11.8), comparisons and `/ %` work on the mathematical
values (width max+1), shifts use a barrel shifter with an overshoot flag (amount >= width, or negative, gives
fill), `**` is square-and-multiply on a 9-bit saturated exponent (exponent >= 256 is clamped, as `eval` does) plus
the negative-exponent cases, reductions, `$countones/$onehot/$onehot0/$clog2`, `inside`, select, concat,
replication, `?:`. Constants fold away at gate construction; `and`/`xor` are structurally hashed. Unit tests
compare the circuits with `eval` on random operands for every operator (`blast::tests`).

### Random solutions (uniformity)

CDCL with random phases is not uniform. The exact path samples as UniGen does: enumerate up to PIVOT=24 projections
of the solution set (blocking clauses); if that exhausts the set the pick is exactly uniform. Otherwise random XOR
constraints (sparse for wide projections) are added until a cell holds 1..=24 solutions, and one is picked
uniformly (near-uniform). This is approximate for large solution spaces; exact uniformity over legal combinations
would need a model counter. Unit test `uniform_over_legal_combinations_and_solve_before` checks the 18.5.9
example (`s -> d == 0`): s has probability 1/17 unordered and 1/2 with `solve s before d`.

`solve before`: variables are grouped by level; the lowest group is sampled (projected on its own bits), fixed, then
the next. That is the LRM semantics (s chosen uniformly among the values of s that have a solution, then d).
`dist`: an item is chosen by weight among items that keep the system satisfiable and is added as `guard -> x in item`.
`randc`: used values are excluded by clauses; soft priority and the randc cycle stay in `attempt` (unchanged).

### Dependency

In-tree CDCL (`sat.rs`, ~400 lines): the runtime stays at libc + smallvec (every generated simulator links
`carcilator-rt`; a SAT crate such as `splr` (MPL-2.0) or `varisat` (MIT/Apache) would be a new dependency of every
model). No C toolchain dependency.

## Routing rule (18.5.9)

The fast path draws variable by variable, which is not uniform over legal combinations when a constraint couples two
random variables (`s -> d == 0`: it gave P(s)=1/2, the LRM says 1/17). `uniform_needs_exact` therefore sends a problem
to the exact sampler first when: some hard constraint couples two active random variables, there is no `solve before`,
no `dist`, no `randc`, and at most 24 random bits (where the XOR-cell sampler can really deliver uniformity). Larger
problems use the fast path first; the exact path answers whatever the fast path could not (one random-phase CDCL solve
when more than 24 bits are free: exact for satisfiability, only approximately uniform). `CARC_SOLVER_NOSAT=1`
disables both uses (measurement knob); `CARC_SAT_TRACE=1` prints blast size and sampling time.

## Measured

Solver-gated Verilator tests (174, `z3` probe faked), interp / native passes: 109 / 111 with the exact solver off
(`CARC_SOLVER_NOSAT`), 109 / 111 with it on (no test depended on completeness: the failures are elaborator gaps, not
solver gaps), then 113 / 114 after the `with`-clause work below. No pass->fail in either engine.
Adversarial cost (`tests/lrm/rand/exact_solver_18_3.sv`, two 64-bit hash-like variables, 94 free bits): about 200 ms per
`randomize()` where the old search returned "unsatisfiable"; small coupled systems (`s -> d == 0`) are sub-millisecond.
Simple constraints never reach SAT unless coupled and under 25 bits.

## Not done

* Operands wider than 120 bits: `Val` is `i128` through the program text, the elaborator and `Outcome`; the blaster is
  width-generic, so the missing part is a wider constant/value representation (a `Vec<u64>` limb value) in the program
  format and the interpreter/native marshalling. Still a build error.
* Associative arrays, foreach/size over dynamic arrays of structs/handles, arrays of rand handles, static rand/
  constraint_mode, `randomize(x)` of a non-rand member, null rand handle, `$urandom(seed)` repeatability audit,
  randsequence return values: untouched (elaborator work in `carc-elab/src/randomize.rs`; 36 solver-gated tests remain
  "unsupported" for these reasons).
* Uniformity is exact only for solution sets of at most 24 projections and near-uniform (XOR cells) up to 24 free
  bits; beyond that it is random-phase CDCL.
* Done in this lane on the elaborator side: `item.index` and fixed-size-array reductions with `with` (also fixed the
  receiver position: `arr.sum() with (...)` lists the `with` expression first and the array last).
