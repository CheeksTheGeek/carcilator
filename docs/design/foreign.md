# Foreign modules: a module whose body is a Rust type (C2, requested by carc-models)

A foreign module is declared in SystemVerilog with ports and parameters only, and its behaviour is a Rust type in a `--rust-dep`
crate that Carcilator builds once per instance and evaluates like RTL.

## Declaration

```systemverilog
(* carc_foreign = "pcievhost_carc::PcieVhost", carc_clock = "Clk" *)
module PcieVhost #(parameter int NodeNum = 8, parameter string Name = "a") (
  input Clk, input [9:0] LinkIn0, output [9:0] LinkOut0 /* ... */);
endmodule
```

* `carc_foreign = "<path>"`: the Rust type (`path::to::Type`, in a crate given with `--rust-dep`). The module body must be empty.
* `carc_clock = "<input>"`: a clocked model, evaluated on the rising edge of that input (`carc_edge = "negedge"` for the falling
  edge); its outputs change like nonblocking assignments of the edge. Without it the model is combinational: evaluated whenever any
  input changes, outputs written directly (like `always_comb`).
* The file stays legal SystemVerilog for other tools (attributes are ignored there; the module is an empty black box).

## Semantics

* One Rust value per instance, owned by the model (`Context::foreign`), built at time 0 before any evaluation with the instance's
  hierarchical name (`%m`), its parameter values (integral as `i64`, `string` as text) and the run's plusargs.
* Evaluation (`Foreign::eval`) sees every input as four-state planes (value + unknown, LRM encoding) with a two-state shortcut
  (`input_u64`, unknown bits read as 0, `input_has_x`), and sets outputs as four-state planes or two-state values. An output the model
  never set keeps its previous value (X before the first set).
* A clocked model is evaluated in the active region of the edge; its outputs are applied in the NBA region. A combinational model is
  evaluated whenever an input it reads changes (the scheduler's ordinary dirty rule) and its outputs are applied at once.
* Control: `Io::finish()`, `stop()`, `fatal(msg)` act after the evaluation like `$finish`/`$stop`/`$fatal`; `Io::print` goes through
  Carcilator's output stream, in order with `$display`.
* The type states its form (`const CLOCKED: bool`); a mismatch with the declaration is a compile error of the generated model.
* Types are `Send` (the model's context may move to another thread).
* A clocked model gets `Foreign::reset` once at creation (its time-0 outputs); a combinational one is evaluated at time 0 by its
  `always_comb`.
* Test: `crates/carcilator/tests/foreign.rs` with the toy crate `crates/carcilator/tests/foreign/toy`.

## How it is built

Before elaboration Carcilator gives each foreign module a generated SystemVerilog body (a shadow copy of the source, like the `$c`
rewrite): a handle variable, an `initial` block that creates the instance, and an `always @(posedge <clock>)` (or `always_comb`)
that calls it, with the outputs driven by continuous assignments from internal variables. The calls are DPI imports with reserved names
(`__carc_foreign_new__<hex path>`, `__carc_foreign_eval__{c|m}<hex path>`, `c` clocked / `m` combinational; formal names `p__<param>`,
`i__<input>`, `o__<output>` carry the names into `Init`) that the native generator recognises and emits as direct calls into
the Rust value. Everything else (`%m`, parameter values, NBA, change-driven evaluation, inlining of the outputs into their readers) is the
ordinary pipeline. The interpreter refuses foreign modules (it cannot run user Rust); use `--binary` with the native generator.

## Limits of the first version

* The calls run on the event kernel's path (exact four-state `BitVec` values); a typed static path is the next step.
* Port widths must not differ between parameterisations of one foreign module in a design.
* Ports are scalars or packed vectors (no unpacked arrays, interfaces or structs).
