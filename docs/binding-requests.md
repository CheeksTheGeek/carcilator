# sv-lang binding requests

Gaps hit while building Carcilator against `sv-lang`. `/root/lab/slang` is not modified
from this repo; each entry is a request plus the workaround in use.

## BR-1: (resolved, not a gap) analysis diagnostics

`Design::analyze(AnalysisFlags, threads)` runs slang's analysis on the frozen design and
`Analysis::diagnostics()` returns its lints (UnusedNet, UndrivenNet, InferredLatch, ...).
`carc_front::compile` now routes them after the semantic diagnostics. Note (bindings guide
T13): `Analysis::diagnostics()` returns an empty list if the C call fails rather than an error.

## BR-2: No safe `Symbol::location()` / source-range accessor

- Needed by: later stages that report symbol-level errors (T11).
- Observed: `Diagnostic` carries resolved file/line/column, which is all the diagnostic
  router needs. Symbols and CST nodes have no safe equivalent.
- Request: `Symbol::location() -> Option<SourceLoc>` and `Node::range()` with
  `SourceLoc { file, line, column }`.
- Workaround: none needed for Task 9.

## BR-3: Verilator-style include lookup order is an argument-level emulation

- slang looks next to the including file first. Verilator looks in the current directory
  first and only uses the including file's directory with `--relative-includes`.
- Workaround: `--disable-local-includes -I .` before the `-I` list (verified by tests
  `include_is_cwd_relative_by_default`, `cwd_copy_wins_over_file_relative`,
  `relative_includes_uses_including_file_directory`). No binding change needed; recorded in
  case slang changes the flag's semantics.
