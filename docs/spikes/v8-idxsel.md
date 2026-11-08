# v8-idxsel: the intermittent `idxsel` SIGABRT (boost_unordered `unchecked_rehash`)

## Symptom
Integ v58 and v60 full `cargo test --release --workspace`: `tests/idxsel.rs` aborted (SIGABRT) with
`boost_unordered.hpp:7170 unchecked_rehash ... flat_set_types<const slang::ast::Type*> ...
Assertion 'num_destroyed==size()||num_destroyed==0' failed`. Reruns pass.

## Cause (in slang, reached through our unlocked use of it)
`slang::ast::Compilation::Compilation` (source/ast/Compilation.cpp:150) does, once per process,
`DiagnosticEngine::setDefaultFormatter<const Type*>(std::make_unique<TypeArgFormatter>())`.
Every `DiagnosticEngine` copies `defaultFormatters` (a map of `shared_ptr`), so ALL engines in the
process, on all threads, share ONE `TypeArgFormatter`. It holds mutable state
(`flat_hash_set<const Type*> seenTypes, typesToDisambiguate`, plus a `TypePrinter`), which
`startMessage()` clears and `format()` refills (source/ast/types/TypePrinter.cpp:600-630) for each
formatted message with `const Type*` arguments. No lock anywhere in slang or sv-lang/capi.

`sv_lang::Design::diagnostics()` (via `collect_diagnostics` -> `slang_diagnostics_message` ->
`DiagnosticEngine::formatMessage`) formats on the calling thread. Two threads formatting
type-carrying diagnostics at once race on those sets. The sets only rehash while they first grow,
so the window is the first type-carrying diagnostic(s) of the process: exactly when 4 `idxsel`
tests (each warns, `-Wno-fatal`) start together, which is why it is rare and load dependent.
Everything else slang does is per-Compilation; `Type::toString` and the C-API printer use local
`TypePrinter`s (checked).

## Evidence
Reproduced with a stand-alone burst (no idxsel): 16 threads each build a Compilation with
mismatched-type assignments, wait on a barrier, then call `design.diagnostics()`; repeated in fresh
processes (the race is first-use). Same assertion text as the CI failures, plus heap corruption
("corrupted size vs. prev_size while consolidating") in some runs.

## Fix (our code)
`carc_front::with_diag_format_lock` (src/lib.rs): a process-wide mutex around every call that makes
slang format diagnostics: the three `diagnostics()` sites in `compile.rs` and the one in
`diag_router.rs`. Narrow: only message formatting is serialised, parsing/elaboration stay parallel.
Nothing else in the workspace calls `diagnostics()` (grep). The driver's `report_compilation`
(also formats) is not used.

## Repro rates (crates/carc-front/tests/diag_threads.rs, `fresh_processes_bursting_type_diagnostics`)
Pinned to 6 CPUs, 16 threads per child process, `CARC_DIAG_RUNS` children:
- lock bypassed (`CARC_DIAG_NOLOCK=1`): 10/1000, then 55/3000 children died (about 1-2 %).
- with the fix: 0/1000, 0/900 (earlier build), 0/5000 children died; also the full `compile()`
  path (`CARC_DIAG_FULL=1`) 0/300 (that path did not reproduce even before the fix, 0/200: its
  formatting is not synchronised across threads, so the raw burst is the red test).
- the default test run does 40 children (`CARC_DIAG_RUNS`), so it is a regression guard, not a
  deterministic red; the `NOLOCK` env documents the unfixed rate.
