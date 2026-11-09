# v8-frand: constrained randomization (IEEE 1800-2023 clause 18), gap closing

Baseline: lane v8-rand's finite-domain solver (`carcilator-rt/src/solve.rs`, see `v8-rand.md`). Measured with
Verilator's 174 solver-gated tests (`z3 --help` probe faked with a script on PATH so the driver does not skip them).

## Failures by missing feature (interp baseline: 95 pass / 79 not)

| feature (clause) | tests | state after this lane |
|---|---|---|
| global constraints through rand handles (18.5.8), `with` through handles | ~12 | scalar handles done; handle arrays / dynamic arrays of handles not |
| rand unpacked struct (18.4), packed-struct member constraints | ~7 | done except arrays/queues/assoc inside structs and dynamic arrays of structs |
| function calls with random args (18.5.12) | 3 | done (two-pass solve) |
| `std::randomize` of arrays / expression targets (18.12), `inside {array}` (18.5.4) | ~9 | fixed arrays, `obj.x`, `a[i]` targets, state arrays in `inside` done; assoc not |
| associative arrays (18.4) | 7 | not done |
| operands wider than 120 bits | 3+ | not done; now a **build error** instead of a dropped constraint |
| foreach/size over dyn arrays of structs/handles, nested queues | ~8 | not done |
| static rand/constraint members (18.5.10, 18.8) | 4 | not done |
| solver completeness (false UNSAT from the search) | 5 | fixed for pinned bit patterns, reductions, defined variables |
| tool/Verilator specific (solver pipe/log, `-~c`, protect-ids) | ~7 | n/a |

## Solver architecture decision

Options: (a) keep the finite-domain propagate+search solver and close its incompleteness hole by hole;
(b) bit-blast to CNF and run an embedded CDCL SAT solver (exact for every legal constraint set, wide operands
and all arithmetic, ~2-3 kLOC: blaster for +,-,*,/,%,shifts,compare,inside,select,concat plus foreach/size
expansion, randomisation via random phases, and re-implementing dist/soft/randc/solve-before on top).

Measured on the failing cases: the search failed (false UNSAT) on `e[63:32]==c1 && e[15:0]==c2` (145 of 200 calls),
`(b & 0xFFF)==0` combined with other pinned fields (172 of 200), `(x << k)==0` (nondeterministic), `o == |v`
on 64 bits, `r == data.or()`. Chosen for this lane: (a), because it kept every existing feature and gave
exact results on all of the measured cases at ~200 lines: reduction narrowing, part-select range narrowing,
known-bit guidance (select / mask / power-of-two modulus / shift equalities force the pinned bits into every
draw), definitional variables drawn last, corner values after six misses. It is **not** exact for all legal
constraint sets (e.g. non-power-of-two modulus combined with a mask, hash-like arithmetic, >120-bit operands);
(b) remains the only design that is, and is the recommended next step for the wide-operand gap.

## Semantics decisions

* A member of an unpacked struct is random when declared `rand`/`randc`; a struct type with no such member at all is
  random as a whole when its variable is `rand` (18.4 is ambiguous: the earlier triage golden assumed all-random).
* Enum members of a packed struct are not restricted to the enum values (18.4 bullet on packed structs). Verilator's
  `t_randomize_method` expects the restriction; we follow the LRM (listed divergence).
* A `rand` handle is solved with its owner only when no class derived from its static class declares anything to
  randomize (the dynamic class then has the static class's constraints); otherwise it is randomized afterwards by its own
  virtual method as before (global constraints through it are then not honoured).
* Function calls in constraints (18.5.12): arguments are solved first, the call value constrains the second pass.
* A constraint form the solver cannot take is a build error (the former run-time warning let `randomize()` return 1
  with the constraint ignored).
