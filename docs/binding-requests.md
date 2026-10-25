# sv-lang binding requests

Gaps hit while building Carcilator against `sv-lang`. `/root/lab/slang` is not modified
from this repo; each entry is a request plus the workaround in use.

## BR-1: Analysis diagnostics are unreachable from a compiled `Design`

- Needed by: carc-front (`compile`), for UNUSEDSIGNAL / UNUSEDPARAM / UNUSEDGENVAR /
  UNDRIVEN / LATCH / NOLATCH / MULTIDRIVEN-style lints (slang `UnusedNet`,
  `UndrivenNet`, `InferredLatch`, ... are produced by slang's analysis pass).
- Observed: `Driver::compile()` returns a `Design` whose `diagnostics()` holds parse and
  semantic diagnostics only. A module with an unused net compiled with `-Wunused`
  produces zero diagnostics.
- `Driver::run_analysis(&mut Compilation)` exists but takes a separately built
  `Compilation`, not the one `compile()` freezes into the `Design`.
- Request: either run analysis inside `Driver::compile()` (merging its diagnostics into
  `Design::diagnostics()`), or expose `Design`-level `run_analysis()`.
- Workaround: none yet. Rebuilding a second `Compilation` from the file texts would lose
  the driver's `-I`/`-D`/`-y`/`--top`/`-G` handling. Routing rows for these lints exist in
  `crates/carc-front/src/routing_table.rs` and will fire once the diagnostics arrive.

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
