# v10-sva: LRM clause 16 (assertions) and 17 (checkers), open rows

Lane v10-sva, base 87fe0cd6. Probes: `tests/lrm/ch16/v10_a.sv` .. `v10_e.sv` (run with `tests/lrm/lrmB/run.sh`, both engines),
`tests/lrm/ch16/diag/d16_auto_in_clocking_event.sv`. The maps `docs/lrm/ch16.tsv`, `ch17.tsv` were updated by hand.

Step 0 (true list): the 31 open rows of the brief were re-run; the README counts for 16/17 had been stale for several lanes
and were recounted from the TSVs (ch16: 214 pass / 15 partial / 0 fail / 3 untested / 3 n/a, ch17: 68 / 2 / 0 / 0 / 2; interpreter
and native agree on every row).

## What was fixed (each with a probe that is the reducer)

| rule | defect | fix | probe |
|---|---|---|---|
| 16.14.6.2 | an `always @(a or b)` / `@(a)` on plain variables was taken as the inferred clock of the assertions in its body (every change of `a` evaluated them at once) | `defs.rs` `event_control_infers_clock`: a clock is inferred only when an event expression has an edge identifier or is an event / clocking block (the 16.14.6 rule c.1); otherwise the default clocking applies | `v10_a::disable_one`, `disable_block` |
| 16.14.6.2 | a procedural assertion reached in a clockless process (hoisted, `__Vassert_arm`) kept its queued instance when the process resumed in the same time step | the process counts its resumptions (`start_epoch`, also for concurrent assertions now); the arm remembers time and run, the clocked process drops an instance queued by an earlier run of the same time step | `v10_a::flush_comb` |
| 16.14.6.4 | `disable <label>` / `disable <outermost block>` did not clear the pending instance | the arm is registered under the label and the outermost named block (`deferred_labels`) | `v10_a::disable_one`, `disable_block` |
| 16.14.6.1 | `const'(x)` of a module variable read the sampled value | `conversion`: a const cast reads live | `v10_a::const_cap` |
| 16.11 | match items `v++`, `v--`, `v op= e` ("only `local = expression`") | `MatchKind::{Inc,Dec,Compound}`, `bind_local_op` | `v10_b::match_item_incr` |
| 16.11 | `(b, n++)[*3]`: the repetitions did not carry their entry age, a local read in the next repetition was "across a variable-length delay" | the unrolled `[*n]` of a body that assigns locals passes `entry_age` on (`has_local_assign`) | `v10_b::match_item_incr` |
| 16.8.2 | `local inout` / `local output` formal arguments of a sequence | `instance_frame` returns pre (inout init) and post (copy back to the caller's local) items; `Seq::Match` runs the pre items before building the body | `v10_b::local_inout`, `local_output` |
| 17.9 | the LRM complex checker example overflowed the stack: `logic reset = $inferred_disable` with `default disable iff reset` in the checker recursed forever | `dis_depth`: inside a default actual the condition is the one of the instantiating scope (climb one instance per level) | `ch17/c17_checker2.sv::complex_example1` (red at the base commit too) |
| 17.7.2 | assumptions did not constrain free variables | `free_var_process`: `v == constant` fixes the variable, any other plain boolean assumption is met by rejection sampling (64 draws) | `ch17/c17_checker2.sv::assume_free`, `v10_c::free_assume` |
| 16.12.21 | `s_until`, `s_nexttime[n]`, `s_always [m:n]` did not run the fail action at the end of the simulation | `eos_action` for them, `dly_pending` for `s_nexttime` | `v10_c::finite_end` |
| 17.6 | covergroup `sample()` from a sequence | passes now (the call match item path) | `v10_b::cg_sample_seq`, `c17_checker2::covergroup_sample_from_sequence` |

Probes added that already passed (rows moved from untested/partial to pass): operator precedence (16.9.1), 16.14.8
nonvacuous cases a d e f g h l, 16.4 deferred assertions with a program (a1/a2 example), 16.3 severity messages, 16.6 sampled
dynamic array / queue elements, 16.9.3 clock of a sampled value function in an action block, 16.14 places (interface, program,
generate), `a7`/`a9`/`a10` of 16.14.6.1, the automatic-in-clocking-event diagnostic.

## Not done (rows left partial; smallest failing probe in brackets)

- 16.9.4 `$future_gclk`, `$rising_gclk`, `$steady_gclk`, `$changing_gclk` when the global clock is not the assertion clock
  [`v10_b::gclk_future`]. The engine (after Verilator) evaluates the expression one assertion tick late and reads the value one
  global tick ago; the LRM evaluates at the next global tick after the assertion tick. Needs the attempt evaluation moved to a
  derived event ("first global tick after each assertion tick").
- 16.14.6.1 a static variable declared inside the procedure is read live in a procedural assertion, the LRM samples it in the
  Preponed region [`v10_a::static_local`]. Needs a shadow for process-local statics.
- 16.12.17 mutually recursive properties and recursion with changed (local) arguments [`v10_d::recursion_mutual`,
  `recursion_fib`]. Unsupported with a message; would need the recursion expanded into obligation states.
- 16.8.2 an `inout`/`output` local formal whose sequence has a variable-length part (the LRM example `sub_seq2`).
- 16.13.x multiclocked `and`/`or`/`not`/`until` over operands on different clocks, `.matched`/`.triggered` of a multiclocked
  sequence, leading-clock rules (untouched; the Unsupported messages stand).
- 16.12.20 (property examples), 16.14.3 coverage counters and 16.3 cover counts (assertion API, clause 39), 16.12.22
  nondegeneracy of cover/implication: not probed.
- 17.7.2 temporal assumptions (`a |-> b`) do not constrain free variables.

## Notes

- The pending-instance flush uses `$time` (the module's time unit): two time steps that differ by less than a time unit would
  look like one; a process that resumes twice in such a pair flushes an instance that should have matured. Not seen in practice.
- Designs without a clockless procedural assertion generate the same code as before; the epoch counter is allocated only for
  a clockless process that contains a concurrent assertion.
