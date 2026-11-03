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

## BR-4: No safe API for a parameter's default value

- Needed by: Task 10 (module naming). `V3Param` names a specialization after the parameters
  that differ from their declared default, so the builder must know each default.
- Observed: `Symbol::constant_value()` gives the effective (possibly overridden) value, but
  there is no accessor for the declared initializer's value on a port parameter.
- Request: `Symbol::parameter_default_value() -> Option<ConstantValue>`.
- Workaround: parse `parameter_default_syntax(&SyntaxTree).text()` as a plain integer; a
  default that is not a plain integer literal is treated as "differs" (can only add a
  suffix, never merge two specializations).

## BR-5: Symbols and CST nodes carry no source location (extends BR-2)

- Needed by: Task 10. `Var`, `Module`, `Cell` and `Pin` nodes get `FileLineId::NONE`
  because only expressions and statements expose `source_range()`. This does not affect the
  tree diff (locations are ignored) but would for diagnostics anchored at declarations.
- Request: see BR-2 (`Symbol::location()`).

## Resolved 2026-10-24 (slang rev 0252eefe1, pinned)

- **Dataflow return/disable states:** `EvalSession::run_dataflow_including_returns::<L>(procedure)`
  (C `slang_dfa_run_ex` + `SLANG_DFA_RUN_INCLUDE_RETURNS`, C ABI 1.12) joins the fall-through exit
  state with every state parked at a `return` or task-level `disable`. `break` and inner-block
  `disable` were never lost. Contract: `Lattice::bottom()` must be a join identity.
- **Driver bit range:** already available. `Analysis::driver_handles(symbol)` yields `ValueDriver`
  with `bounds() -> (low, high)` and `is_unidirectional_port()`. `DriverInfo` is the flattened
  summary and intentionally has no range.

## BR-elab-1: immediate assertion condition (lane v2-elab)

- Needed by: carc-elab. `Statement::immediate_assertion_if_true/_if_false/_kind` exist but the
  asserted expression (`ImmediateAssertionStatement::cond`) has no accessor (`condition()` and
  `conditions()` return nothing for `ImmediateAssertion`), so `assert (c) ... else ...` cannot be
  lowered and is reported `%Error-UNSUPPORTED`.
- Request: `Statement::immediate_assertion_condition() -> Option<Expression>`.

## BR-elab-2: net type of a Net symbol (lane v2-elab2)

- Needed by: carc-elab. `Symbol::net_kind()` is only meaningful on a NetType symbol; on a `Net`
  it returns `Unknown`, so `tri1`/`wand`/`supply0` could not be told apart from `wire`.
- Request: `Symbol::net_net_type() -> Option<Symbol>` (slang `Net::netType`).
- Workaround: read the keyword token of the enclosing `NetDeclaration` through
  `Symbol::syntax(tree).parent().first_token()` (carc-elab `net_keyword`). Implicit nets and nets
  from port declarations fall back to `wire`.

## BR-elab-3: constant value of a parameter built from an interface-instance typedef (lane v2-elab2)

- Needed by: carc-elab. `localparam int W = $bits(data_t)` where `typedef ifc.tdata_t data_t` names a
  typedef inside an interface *instance* (`t_paramgraph_ascrange_prelim_cfg`,
  `t_paramgraph_iface_dependency2`, `t_iface_typedef_param_bits`): both `Symbol::constant_value()`
  and the use's `Expression::constant_value()` are `None`, so a read of the parameter is reported
  unsupported. Verilator evaluates these. Either slang cannot fold a hierarchical type reference
  in a constant context, or the binding does not surface the folded value.
- Request: confirm which; if it is a binding gap, expose the evaluated `Parameter` value after
  elaboration.
- Same root cause, wider reach: a type named through an interface instance
  (`localparam type T = if0.y_if0.rq2_t;`, `typedef io.types.a_t a_t;`) comes out of slang as the
  error type, so every variable declared with it is reported `type '<error>'`
  (`t_lparam_assign_iface_typedef_nested*`, `t_lparam_dep_iface*`, `t_paramgraph_iface_*`; about
  40 tests). `EvalSession::lookup_name(scope, "if0.y_if0.rq2_t")` can find the typedef symbol, but it
  needs `&mut Design` and so cannot run inside the parallel per-definition workers. Request: an
  elaboration-time option that lets slang resolve hierarchical type names (what Verilator does), or a
  `&Design` lookup that does not allocate.

## BR-elab-4: target of an EventTrigger statement (lane v2-elab2)

- `Statement::expr()` is `None` for `StatementKind::EventTrigger` (`-> e;`, `->> e;`), and there is
  no other accessor for the triggered event (only `is_nonblocking_trigger` and the delay's
  `timing_control`). CIR has `Op::Trigger`/`Op::NbTrigger`/`Op::Triggered`, so only the target is
  missing. Blocks about 14 tests (`t_event_*`, `t_timing_*`, `t_wait_*`).
- Request: return the event expression from `Statement::expr()` for `EventTrigger`, or add
  `Statement::event_trigger_target()`.
- Workaround in use: the target is the expression child of `stmt.as_sem_node().children()`, so
  this is no longer blocking; the accessor would only make it explicit.

## BR-elab-5: primitive of a PrimitiveInstance (lane v2-elab4)

- `Symbol::primitive_kind()` and `primitive_table()` work on a `Primitive` symbol, but a
  `PrimitiveInstance` (`and g (y, a, b);`, a UDP instance) offers only its connections, delay and
  strength. Without the instantiated primitive no elaboration can tell `and` from `xor`.
  Blocks `t_force_release`, `t_pull_bitsel`, `t_strength_buf_not`, `t_altera_lpm_counter`.
- Request: `Symbol::primitive_instance_primitive() -> Option<Symbol>` (slang
  `PrimitiveInstanceSymbol::primitiveType`).
- Workaround (lane v2-elab6, `crates/carc-elab/src/prim.rs`): the first token of the syntax node
  enclosing the `HierarchicalInstance` is the gate keyword or the UDP name; UDPs are then looked
  up by name among the compilation-unit members. An attribute before the keyword would defeat it.
  Also: a gate delay expression has no `constant_value()`, so `EK::IntegerLiteral` /
  `RealLiteral` are lowered from `integer_literal_value()` / `real_literal_value()`.

## BR-elab-6: hierarchical type references (lane v2-elab4)

- `typedef if0.rq_t t;` (a type named through an interface instance) is rejected by slang with
  `TypeHierarchical` (source/ast/Lookup.cpp:572) and has no option to allow it, so the type is the
  error type. About 35 tests (`t_typedef_iface_typedef*`, `t_lparam_assign_iface_typedef*`,
  `t_paramgraph_*`, `t_iface_nested_width*`). Request: a compilation option or flag that lets such
  references resolve, as Verilator does.

## BR-elab-7: user system functions on the Driver path (lane v2-elab5)
`Compilation::add_nonconstant_system_function*` exists, but `Driver::compile()` offers no hook, and the registered
function takes a fixed argument list. carc-front works around it by rebuilding from `create_option_bag()` and
`trees()` (library maps are dropped), with `$c`/`$cN` taking exactly one string argument. Wanted: a Driver-level
registration hook and a variadic/any-type argument form, so `$c("x", y, "z")` and `$c` with a context-determined
width bind. Also wanted: a way to downgrade `TaskFromFinal` (Verilator allows a task call in a `final` block,
t_timescale_parse); today slang turns the call into an Invalid statement even when the diagnostic is dropped.

## BR-sva-1: default disable iff (lane v4-sva3)
`default disable iff (rst);` in a module, interface or checker applies to every concurrent assertion in that scope
that has no `disable iff` of its own (IEEE 1800-2023 16.15). slang resolves it with `Compilation::getDefaultDisable(
const Scope&)`, which the Rust bindings do not expose, and the `DefaultDisableDeclaration` member carries no safe
accessor for its expression. Carcilator therefore ignores the default, so assertions in such scopes fire during
reset (see docs/sva-triage.md). Wanted: `Compilation::default_disable(scope) -> Option<Expression>` (or the
expression on the declaration symbol).

## BR-freeze-1: freeze sweep misses bodies of nested class specializations (lane v8-lrm1)

**Resolved in sv-lang rev ef2df4364** (the sweep now reaches nested class specializations to a fixpoint).
`carc_front::compile` runs `Design::analyze` directly; the fork probe is gone. All 104 sv-tests UVM tests
analyse without an abort. The text below is the original report.

- Symptom: `Design::analyze` aborts the process (SIGABRT) on 101 of the 104 sv-tests UVM tests
  (any design that includes `uvm_pkg.sv`). Message: `Assertion 'blocks.empty()' failed` in
  `StatementContext::~StatementContext()`, called from `SubroutineSymbol::getBody()` in
  `AnalysisManager::analyzeSubroutine` (a worker thread).
- Cause (found with `gdb -ex "catch throw"` and a breakpoint on `slang::assert::assertFailed`): the first
  exception is `SLANG_ASSERT(!isFrozen())` thrown by `Compilation::emplace` inside
  `Statement::bindScopeInitializers`, reached from `bindItems` from `getBody()`. The analysis pass asks for the
  body of a method that was never bound before `Compilation::freeze()`; its binding allocates on the frozen
  arena. The exception unwinds through `StatementContext` whose destructor asserts `blocks.empty()` (blocks
  were handed over and not consumed), a second throw during unwinding, `std::terminate`. A debug-assert build of
  slang is not the cause: the assertions are `SLANG_ASSERT`s that are always on in this build, and the second
  throw cannot be caught from Rust. Our call order is not the cause either: `design.analyze` is the first thing
  that touches the design after `compile()`.
- So the freeze sweep (`FreezeVisitor` in CApiAst.cpp) does not reach the method bodies of a class
  specialization that is created for the first time inside the body of another specialization
  (a fixpoint is missing: elaborating `A#(T)::f` creates `B#(T,3)`, whose methods are not swept).
- Minimal reproducer (`carcilator --lint-only t.sv` aborts; deleting `lbl:` or making the inner parameter list
  not depend on the outer type parameter removes the abort):

  ```systemverilog
  class B #(type T=int, int K=1);
    function void h(); lbl: if (1) ; endfunction
  endclass
  class A #(type T=int);
    function void f(); B#(T,3) b; endfunction
  endclass
  module top; A#(shortint) a; endmodule
  ```
- Request (slang or sv-lang): make the sweep iterate to a fixpoint over class specializations created while
  sweeping (or have `getBody()` on a frozen compilation return an `InvalidStatement` instead of binding).
- Workaround in use (`carc_front::compile`, tested by `analysis_abort_on_nested_specialization_is_survived`):
  for designs that declare a class, run `Design::analyze` once in a forked child; if the child dies, skip the
  analysis (it only feeds lints). Costs: the analysis runs twice on designs with classes; the wait for the child is bounded (120 s, then SIGKILL and skip) because a child forked while another thread holds a slang lock could hang.

## BR-randseq-1: no accessor for the body of a `randsequence` code block (lane v8-lrm1)

**Resolved in sv-lang rev ef2df4364** (`Symbol::statement_block_body()`; `Symbol::body()` answers for
StatementBlock). `carc-elab/src/randseq.rs` lowers `randsequence`; sv-tests 18.17: 4 of 16 -> 16 of 16 in both
modes. The text below is the original report.

- Needed by: lowering `randsequence` (18.17) to CIR; 12 sv-tests (18.17 x11, plus one more that uses it) that
  Verilator passes. Productions, rules, weights, `if`/`case`/`repeat` productions, `rand join`, arguments and
  return types are all readable (`Symbol::randseq_*`, `RandSeqProd::*`), but the statements inside a
  `{ ... }` code block are not.
- Observed: `RandSeqProd::code_block_block()` returns the rule's `StatementBlockSymbol`. Its statement is
  `StatementBlockSymbol::tryGetStatement()` in C++ (the only way slang's own serializer reads it,
  `MemberSymbols.cpp` `writeCodeBlock`). `slang_symbol_body` handles only `ProceduralBlock` and `Subroutine`
  (`CApiAst.cpp:4373`), and `RandSequenceStatement` has no generic children, so the generic `children()` walk
  does not reach it either. I checked all three.
- Request: `Symbol::statement_block_body() -> Option<Statement>` (C API: extend `slang_symbol_body` with
  `SymbolKind::StatementBlock` -> `tryGetStatement()`), forced by the freeze sweep like the other memos.
- Workaround: none that is sound (re-parsing the syntax would bypass binding). `randsequence` stays
  `Unsupported in carcilator: RandSequence statement`; `randcase` (same lane) is implemented.

## BR-randseq-2: `randsequence` case production pairs items with the wrong production (lane v8-svlang)

**Resolved in sv-lang rev b7f0424fe** (`createCaseProd` pushes one `ProdItem` per case item). The workaround in
`case_prod` is removed; sv-tests and `t_randsequence` use the direct mapping. Original report:

- Needed by: `case` productions (18.17.3) whose items list several expressions (`0, 1 : one;`).
- Cause, `RandSeqProductionSymbol::createCaseProd` (`MemberSymbols.cpp`): the first loop pushes one `ProdItem`
  per *expression* (`for (auto es : sci.expressions) { expressions.push_back(es); prods.push_back(pi); }`), the
  second loop builds one `CaseItem` per *item* and takes `*prodIt++` once per item. With
  `case (s) 0,1 : a; 3 : b; 2 : c;` item 1 (`3`) gets `a` and item 2 (`2`) gets `b`. Single-expression items are
  unaffected.
- Fix: push `pi` once per item (move `prods.push_back(pi)` out of the inner loop). `CaseItem.item` is then right
  and no binding change is needed.
- Workaround (removed at b7f0424fe): read item `k`'s production at the sum of the expression counts before it,
  else report `%Error-UNSUPPORTED`.
