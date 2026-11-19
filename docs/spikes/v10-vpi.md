# v10-vpi: LRM clauses 37 and 38 (VPI object model and routines), lane v10-vpi, 2026-11-19

Base 87fe0cd6. Step 0 re-ran every `tests/lrm/ch37`, `ch38` and `ch39` probe (native, `--vpi`): all rows green, so the open
rows were the `partial`/`fail` rows of the map (the "Not done" lists), not red probes. All the work is in generated-code
metadata and the VPI runtime; a design without `--vpi` elaborates exactly as before (the one exception is the generic
interconnect net below, which used to be rejected).

## What landed

| row | change | probe |
|---|---|---|
| 38.22 `vpi_handle_multi` | `vpiInterModPath` from an output/inout port and an input/inout port of equal size (either argument order); `vpi_iterate(vpiPort, path)` gives the driver first. The C shim keeps the variadic signature and forwards two references (the standard defines no other form) | `ch38/vpi_multi` |
| 37.59, 37.58, 37.47 expressions | `carc-elab/src/defs/vpiexpr.rs` builds objects from slang's expression tree: `vpiOperation` (`vpiOpType`, `vpiOperand`), constants (decimal, real, string), references to variables/nets/parameters (resolved to the variable's own handle), bit and part selects (`vpiParent`, `vpiIndex`, `vpiLeftRange`), system and user function calls. Reached from `vpiRhs` of a continuous assignment | `ch37/vpi_expr` |
| 37.50-37.54, 37.56 property and sequence trees | `carc-elab/src/vpiassert.rs` converts the engine's own `Prop`/`Seq` tree (`sva_ast.rs`) of each concurrent assertion, at lowering time, into objects merged into the assertion's static object (`Cx::vpi_trees` -> `DefOut::vpi_trees` -> `Frag::merge`): `vpiProperty` -> property spec -> `vpiPropertyExpr`; clocking event, `disable iff`, `vpiIsClockInferred`; operators per 37.52/37.54 details, `vpiOpStrong`, case property items, match items | `ch37/vpi_prop` |
| 37.55 immediate assertions | `vpiImmediateAssert/Assume/Cover` (module-level, incl. deferred and `final`) with `vpiExpr`, `vpiIsDeferred`, `vpiIsFinal`. The earlier code never created them: `assertion_kind()` is None for immediates, `immediate_assertion_kind()` is the right accessor | `ch37/vpi_imm` |
| 37.49 | `vpiEndLine`, `vpiEndColumn` | `ch37/vpi_prop` |
| 37.51, 37.53 | `vpiPropFormalDecl` / `vpiSeqFormalDecl` iteration (name, direction, typespec NULL when untyped) | `ch37/vpi_imm` |
| 37.24 generic interconnect | a scalar `interconnect n;` elaborates as a one-bit four-state wire in both engines (`types.rs`: `untyped` -> `bits(1)`), and is `vpiInterconnectNet` to VPI (class override in `core::var_type`, `vpi_iterate(vpiInterconnectNet, module)`) | `ch37/vpi_icn`, `ch06/interconnect` (interp and native) |
| 37.23 nettype | the map was stale: nettype declarations elaborate (with and without a resolution function) and are `vpiNettypeDecl` items; added `vpiTypespec` | `ch37/vpi_icn` |
| 38.4 | `vpi_control(vpiSetInteractiveScope, scope)` accepts a scope handle (stored; there is no interactive mode to consume it) | `ch38/vpi_vprintf` |
| 38.29, 38.41 | `vpi_mcd_vprintf` / `vpi_vprintf` probed (they were untested) | `ch38/vpi_vprintf` |

Runtime side (`crates/carcilator-vpi/src/meta.rs`): `obj_handle` resolves a `K_VARREF` object to the variable's handle by name;
for expression and assertion-tree objects the object's own relations take precedence over the generic `vpiParent`/`vpiScope`
scope relations and over the range relations (`is_tree`).

## Not done (and why)

* **Interconnect vectors and arrays**: slang itself rejects `u(.i(ic))` when `ic` is `interconnect [3:0]` ("value of type
  `untyped$[3:0]` cannot be assigned to type `logic[3:0]`"), so only scalar interconnect compiles; `vpiInterconnectArray` follows.
* **Property/sequence instances** (`vpiPropertyInst`, `vpiSequenceInst`, `vpiArgument`) and the declaration bodies (`vpiPropertySpec`
  of a `vpiPropertyDecl`): the engine expands named properties and sequences before the tree exists, so the call structure is gone.
  The nested clocking event of `@(c) p` / `@(c) s` is an IR event expression, not a source expression, so `vpiClockedProp`/`vpiClockedSeq`
  carry no `vpiClockingEvent` (37.56 stays partial and is not probed).
* **vpiStmt / vpiElseStmt**, immediate assertions in procedural code (statements are not objects).
* **`vpiReset`** ($reset is not supported), cbStmt/cbForce/cbRelease/cbSignal (need hooks in generated force/release code),
  `vpi_get_delays`/`vpi_put_delays`, `vpiDecompile`, `vpiLoad`.
* Constants with X/Z digits have no `vpi_get_value`.
