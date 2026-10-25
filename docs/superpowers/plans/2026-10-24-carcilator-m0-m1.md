# Carcilator M0–M1 Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Build the foundation and the first vertical slice:
- **M0:** the workspace, the 4-state number library, the generated AST, the CLI and the runtime skeletons.
- **M1:** a Verilator-style RTL design with clocked and combinational logic goes from SystemVerilog through slang and the ported passes to emitted Rust, builds with cargo, runs, and matches Verilator's output. The first `test_regress` run is recorded.

**Architecture:** Follow `docs/design.md`.
- **Front end:** sv-lang builds a frozen `Design`, and `carc-front` turns it into a post-`V3WidthCommit` AST.
- **Passes:** Verilator's passes (`V3Inst` → `V3Scope` → `V3Active`/`V3ActiveTop` → `V3Delayed` → `V3Sched` → `V3Order` → `V3Clean` → `V3Descope`/`V3CCtors`) are ported faithfully as modules of `carc-passes`/`carc-sched`.
- **Emission:** `carc-emit` writes a cargo crate that links `carcilator-rt`.

**Tech Stack:**
- **Toolchain:** Rust 1.97.1 (`rust-toolchain.toml`).
- **sv-lang:** a git dependency on the local fork, pinned: `git = "file:///root/lab/slang", rev = "286e2458b"`.
- **Python:** `uv` for any Python.
- **Reference Verilator:** the 5.053-devel reference, built from a copy, plus the installed 5.032.

**Spec:** `docs/design.md`; research in `docs/recon/01..06`; bindings reference `/root/lab/sv-lang-bindings-guide/README.md`.

## Global Constraints

- **License:** `LGPL-3.0-only OR Artistic-2.0` in every crate's `license` field. Each ported file's header comment names the Verilator source file it mirrors.
- **Read-only trees:**
  - `/root/lab/slang`, `/root/verilator-og-reference`, `~/.cargo/registry` and `/root/sv-sim` are never modified.
  - Set `PYTHONDONTWRITEBYTECODE=1` in `.cargo/config.toml` `[env]` so slang's generators leave no `__pycache__`.
- **Build output:** `CARGO_TARGET_DIR` is under `/mnt/bulk/carc-target/<tag>` and must always be exported explicitly: there is no default in `.cargo/config.toml`, because cargo gives workspace crates the same metadata hash in every worktree and a shared default lets one lane overwrite another lane's build outputs. Lane target directories are deleted at merge.
- **Temp files:** under `$TMPDIR=/dev/shm/carc-tmp-<tag>`, and every test cleans up after itself.
- **Commits:** `git -c user.name="Chaitanya Sharma" -c user.email="39400946+CheeksTheGeek@users.noreply.github.com" commit`, with no AI attribution. Never push.
- **Fidelity:**
  - A ported pass keeps Verilator's function and variable names in snake_case.
  - It keeps the pass order and the statistics names (`V3Stats` keys).
  - Every `// Verilator:` comment cites `V3X.cpp:line`.
- **Semantics:** slang decides every type, width, signedness and constant (design §1.2). Code generation is two-state by default (design §1.6).
- **Dump format:** the `--dump-tree` text must match Verilator's `AstNode::dump` layout (`V3AstNodes.cpp:488`) for node name, address-free ids, width/`wm` and dtype, so `xtask tree-diff` can compare the two tools structurally.

## Review Focus

1. **Lists inside a pass.** A pass that replaces or deletes the node being iterated, or its next sibling. Iteration must continue at the right node, as Verilator's `m_iterpp` fix-up does. Pinned in Task 5.
2. **Signed and wide arithmetic at 64/65 bits.** Signed compare, division, modulo and arithmetic shift of values exactly 64 and 65 bits wide (sign extension, X propagation in four-state constants). Pinned in Task 3.
3. **Width mismatch across ports.** Connecting an 8-bit signal to a 4-bit port, and the reverse. slang's types must flow through `V3Inst` pin assigns with the right truncation and extension in the emitted Rust. Pinned in Task 11.
4. **Read-before-write between processes.** Within a single time step, a blocking assignment in one process and a non-blocking assignment to the same variable in another. Output must match Verilator (`V3Delayed`/`V3Order`). Pinned in Task 13.
5. **Diagnostics exit status.** A design with a slang error must exit 1 and print `%Error: file:line:col: ...`. A design with only warnings must exit 0, unless `-Wall`/`--Werror-*` says otherwise. Pinned in Task 9.

---

## M0 — Foundation

### Task 1: Workspace and gates

**Files:**
- Create:
  - `Cargo.toml` (workspace members below);
  - `rust-toolchain.toml` (`channel = "1.97.1"`);
  - `.cargo/config.toml`;
  - `README.md`, `.gitignore`;
  - the empty crates `crates/{carc-number,carc-ast,carc-util,carc-front,carc-passes,carc-sched,carc-emit,carcilator-rt,carcilator}`;
  - `xtask/` with the `ci` subcommand.
- Test: `xtask ci` itself.

**Interfaces:**
- Produces: `cargo xtask ci` runs `fmt --check`, `clippy --workspace -D warnings` and `test --workspace`, then prints `CI_OK`. Its exit status is nonzero on any failure.

- [ ] **Step 1:** Create the workspace and crates (each `lib.rs` has `#![forbid(unsafe_op_in_unsafe_fn)]` and the license header). Add the `[env]` and `[build] target-dir = "/mnt/bulk/carc-target/main"` settings and an `xtask` alias.
- [ ] **Step 2:** Run `cargo xtask ci`. Expected: `CI_OK`.
- [ ] **Step 3:** Commit `"build: workspace skeleton and ci gate"`.

### Task 2: carc-util — FileLine, errors, statistics, options store

**Files:**
- Create: `crates/carc-util/src/{fileline.rs,error.rs,stats.rs,lib.rs}`
- Test: `crates/carc-util/tests/error.rs`

**Interfaces:**
- Produces:
  - `FileLineId(u32)`. `FileLineTable::intern(file: &str, first_line: u32, first_col: u32, last_line: u32, last_col: u32) -> FileLineId`, and `FileLineTable::ascii(id) -> String` gives `file:line:col`.
  - `enum Severity { Error, Warning, Info, Fatal }`. `enum Code` lists every Verilator warning code from `V3Error.h`, plus `Unsupported`. `Code::name()` gives Verilator's spelling.
  - `Diag::emit(sev, code: Option<Code>, fl: FileLineId, msg: &str)` prints Verilator format: `%Error: file:line:col: msg` or `%Warning-CODE: file:line:col: msg`, then the Verilator hint lines.
  - `Diag::error_count() -> u32`; `Diag::exit_if_errors()` exits with 1.
  - `Stats::add(key: &'static str, n: f64)`; `Stats::dump(path)` writes the `--stats` file format.

- [ ] **Step 1:** Write the failing tests:
  - `emit_error_format` asserts `"%Error: t.v:3:5: boom\n"`.
  - `emit_warning_format` asserts `"%Warning-WIDTH: t.v:3:5: msg\n"` followed by Verilator's two hint lines, copied from `V3Error.cpp`.
  - `error_count_and_exit_code` checks the count and the exit code.
- [ ] **Step 2:** Run `cargo test -p carc-util`. Expected: FAIL.
- [ ] **Step 3:** Implement the API above, porting the message composition of `V3Error.cpp`/`V3FileLine.cpp`.
- [ ] **Step 4:** Run the tests. Expected: PASS.
- [ ] **Step 5:** Commit `"util: fileline, diagnostics, stats"`.

### Task 3: carc-number — V3Number port

**Files:**
- Create: `crates/carc-number/src/{lib.rs,parse.rs,ops.rs,ascii.rs}`
- Test: `crates/carc-number/tests/{parse.rs,ops.rs,golden.rs}`, plus `crates/carc-number/tests/golden/v3number.tsv`

**Interfaces:**
- Produces:
  - `pub struct Number`, a 4-state value with:
    - `width: u32`, `signed: bool`, `is_double`, `is_string`;
    - value and X planes as `SmallVec<[u32; 2]>`, matching V3Number's word pairs;
    - `from_verilog(text: &str) -> Result<Number, String>`;
    - `from_u64(width, v)`, `from_f64`, `from_str`.
  - It ports every `op_*` of `V3Number.h` under the same snake_case names: `op_add`, `op_sub`, `op_mul`, `op_mul_s`, `op_div`, `op_div_s`, `op_mod_div`, `op_mod_div_s`, `op_pow`, `op_shift_l`, `op_shift_r`, `op_shift_rs`, `op_and`, `op_or`, `op_xor`, `op_not`, `op_red_and`, `op_red_or`, `op_red_xor`, `op_eq`, `op_neq`, `op_case_eq`, `op_case_neq`, `op_wild_eq`, `op_lt`, `op_lt_s`, `op_lte`, `op_lte_s`, `op_gt`, `op_gt_s`, `op_gte`, `op_gte_s`, `op_concat`, `op_repl`, `op_extend`, `op_extend_s`, `op_sel`, `op_cond`, the real ops, and the string ops.
  - `ascii(&self) -> String` reproduces `V3Number::ascii()` exactly (for example `8'hff`, `32'sh7`, `64'h1_0000_0000`).

- [ ] **Step 1:** Generate the golden table. `xtask number-golden` compiles a small C++ driver against the reference `V3Number.cpp`/`V3Number.h` (built in Task 9's copy; until then, against the reference sources with g++). It evaluates about 2,000 cases into the TSV `op<TAB>a<TAB>b<TAB>result_ascii`, covering:
  - widths 1, 7, 8, 31, 32, 33, 63, 64, 65, 127, 128 and 300;
  - signed and unsigned;
  - X and Z operands.
- [ ] **Step 2:** Write failing tests:
  - `golden_matches_v3number` replays every TSV row.
  - `parse_based_literals` covers `4'b10x1`, `'hff`, `-8'sd3` and `12'o777`.
  - `div_by_zero_is_x` checks that a 4-state `op_div` by 0 gives all X, as V3Number does.
- [ ] **Step 3:** Run `cargo test -p carc-number`. Expected: FAIL.
- [ ] **Step 4:** Port `V3Number.cpp` function by function (2884 lines). Keep the X/Z rules exactly as written.
- [ ] **Step 5:** Run the tests. Expected: PASS, with 0 golden mismatches.
- [ ] **Step 6:** Commit `"number: port V3Number with golden equivalence"`.

### Task 4: Node spec and generator

**Files:**
- Create:
  - `tools/spec_extract.py`, derived from `tools/recon/ext.py`, run with `uv run`;
  - `crates/carc-ast/nodes.spec`, generated and then checked in;
  - `crates/carc-ast/build.rs`;
  - `crates/carc-ast/src/{lib.rs,kind.rs}`.
- Test: `crates/carc-ast/tests/spec.rs`

**Spec format, one node per block:**
```
node Add : NodeBiComAsv { }                    # concrete
abstract NodeBiop : NodeExpr { op1 lhsp: NodeExpr ; op2 rhsp: NodeExpr }
node Var : Node { op1? childDTypep: NodeDType ; op3? valuep: Node ; op4* attrsp: Node ; ptr sensIfacep: Iface ; field name: String ; field varType: VVarType }
```
`op1` means required, `op1?` optional and `op4*` a list. `ptr` is a non-owning link and `field` a payload field. Field types are mapped from C++ by a table in `spec_extract.py`.

**Interfaces:**
- Produces:
  - `#[repr(u16)] pub enum NodeKind`: the 496 concrete kinds in Verilator `VNType` order, plus `Deleted`.
  - Group predicates as `const fn`: `NodeKind::is_node_expr`, `is_node_stmt`, `is_node_dtype` and one `is_<group>` per abstract class, implemented as range checks.
  - `NODE_INFO: [NodeInfo; N]` with `name`, `op_arity: [Arity; 4]` and `op_names`.
  - Per-kind payload structs `<Kind>Data`.
  - `trait Visitor`: one `fn visit_<kind>(&mut self, ast: &mut Ast, id: NodeId)` per concrete and abstract kind. The default chain is leaf → parent group → `visit_node`, which calls `iterate_children`.

- [ ] **Step 1:** Write failing tests:
  - `spec_counts` asserts 496 concrete and 38 abstract kinds.
  - `group_ranges` checks that `is_node_expr(NodeKind::Add)` is true and `is_node_expr(NodeKind::Var)` is false.
  - `arity_var` checks Var's op slots.
  - `visitor_default_chain` checks that a visitor overriding only `visit_node_biop` sees `Add`.
- [ ] **Step 2:** Run `cargo test -p carc-ast`. Expected: FAIL.
- [ ] **Step 3:** Run the extractor, review the 165 inferred-meaning comments as spec comments, and write `build.rs`. The generator uses plain string templates, no proc macros, and writes to `OUT_DIR`.
- [ ] **Step 4:** Run the tests. Expected: PASS.
- [ ] **Step 5:** Commit `"ast: node spec and generator"`.

### Task 5: Arena, editing, user data, clone, broken checks, dump

**Files:**
- Create: `crates/carc-ast/src/{arena.rs,edit.rs,user.rs,clone.rs,broken.rs,dtype.rs,dump.rs}`
- Test: `crates/carc-ast/tests/{edit.rs,user.rs,clone.rs,dump.rs}`

**Interfaces:**
- Consumes: Task 4 (`NodeKind`, payloads, `Visitor`); Task 2 (`FileLineId`); Task 3 (`Number` in `Const` payloads).
- Produces:
  - `Ast::new_node(kind, fl) -> NodeId`.
  - The op accessors `op1p..op4p`/`set_op1p..`.
  - Navigation: `next`, `back`, `above`.
  - Editing, with Verilator's names: `add_next(head, new) -> NodeId`, `add_next_here`, `unlink_fr_back(id) -> (NodeId, Relinker)`, `relink`, `replace_with(old, new)`, `delete_tree`, `push_deletep`, `do_deletes`.
  - Iteration: `iterate_children(&mut v, id)`, `iterate_and_next(&mut v, id)`, with cursor fix-up.
  - `clone_tree(id, clone_next) -> NodeId`.
  - User data: `user_in_use::<const N: usize, T>() -> UserGuard<N, T>`, with `UserGuard::get(id)`/`get_mut(id)` and O(1) clear on drop.
  - `broken_check(&Ast) -> Result<(), String>`.
  - The dtype table `DTypeTable::find_logic(width, signed, four_state) -> NodeId` and `find_basic(kwd)`.
  - `dump_tree(&Ast, root, path)` in Verilator's `.tree` format.

- [ ] **Step 1:** Write failing tests:
  - `replace_current_during_iteration` and `delete_next_during_iteration` cover the Review Focus #1 items.
  - `unlink_relink_roundtrip`.
  - `clone_remaps_ptrs`: a cloned Var/VarRef pair, where the clone's VarRef points to the cloned Var.
  - `user_inuse_collision_panics`.
  - `user_clear_is_generation_bump`.
  - `broken_detects_dangling_ptr`.
  - `dump_matches_verilator_layout`: a hand-built Module/Var/Assign/Add tree is dumped and compared to the expected text, which follows the layout of `V3AstNodes.cpp:488` with addresses replaced by ids.
- [ ] **Step 2:** Run `cargo test -p carc-ast`. Expected: FAIL.
- [ ] **Step 3:** Implement following recon/02 §3.3–3.6. Fat payloads (Netlist, Module, Var, Cell, CFunc, Class) are boxed.
- [ ] **Step 4:** Run the tests. Expected: PASS.
- [ ] **Step 5:** Commit `"ast: arena editing, user data, clone, broken, dump"`.

### Task 6: CLI option parser (Verilator-compatible)

**Files:**
- Create: `crates/carcilator/src/{main.rs,options.rs}`
- Test: `crates/carcilator/tests/options.rs`

**Interfaces:**
- Produces: `Options::parse(args: &[String]) -> Result<Options, String>`. It ports the `V3Options::parseOptsList` grammar for every MUST option in recon/06 Part 1:
  - single- or double-dash long options;
  - `-f`/`-F` files, `+incdir+`, `+define+` and `+libext+`;
  - `-Wno-X` and `-Wwarn-X`.
- Fields include `top_module`, `prefix`, `mdir`, `cc`, `exe`, `binary`, `build`, `main`, `timing: Option<bool>`, `trace`, `threads`, `opt_level`, `x_assign`, `x_initial`, `lint_only`, `relative_includes`, `defines`, `incdirs`, `params` (`-G`), `files`, `warn_off: Vec<Code>` and `cflags_passthrough`.
- Unknown options give Verilator's message: `%Error: Invalid option: --foo`.
- `carcilator --version` prints `Carcilator 0.1.0 (Verilator-compatible 5.053)`.

- [ ] **Step 1:** Write failing tests:
  - `parses_binary_flow`: `--binary -j 0 --top-module t t.v -Mdir obj`.
  - `dash_forms_equivalent`: `-Mdir` and `--Mdir` behave the same.
  - `f_file_expansion`: a nested `-f` file with comments.
  - `wno_codes`.
  - `invalid_option_message`.
- [ ] **Step 2:** Run `cargo test -p carcilator`. Expected: FAIL.
- [ ] **Step 3:** Implement, porting `V3OptionParser.cpp` (298 lines) and the relevant `V3Options.cpp` handlers.
- [ ] **Step 4:** Run the tests. Expected: PASS.
- [ ] **Step 5:** Commit `"cli: verilator-compatible option parser"`.

### Task 7: Runtime skeleton

**Files:**
- Create: `crates/carcilator-rt/src/{lib.rs,context.rs,eval_loop.rs,trigger.rs,fmt.rs,rand.rs}`
- Test: `crates/carcilator-rt/tests/{eval_loop.rs,fmt.rs,rand.rs}`

**Interfaces:**
- Produces:
  - `pub trait Model` with region hooks matching recon/04 §1.2. Each is a `fn eval_<region>(&mut self, ctx: &mut Context) -> bool` for `stl`/`ico`/`act`/`inact`/`nba`/`obs`/`react`. There are also `eval_static`, `eval_initial`, `eval_postponed`, `eval_final` and `dump_triggers(region) -> String`.
  - `pub fn eval_step<M: Model>(m: &mut M, ctx: &mut Context)`. It ports `VerilatedEvalLoop::eval` (`verilated.cpp:4166`), including `--converge-limit` (default 100) and its exact "region did not converge" messages.
  - `Context` holds `time: u64`, `time_unit`/`time_precision`, `got_finish`, `got_error`, the `+verilator+seed`/`rand+reset` args and `command_args`.
  - `TriggerVec<const W: usize>`.
  - `fmt::display(ctx, fmt: &FmtSpec, args: &[Arg])` implements `%d %h %x %o %b %s %t %m %c %e %f %g` and `%%`, with widths and `%0d`, bit-exact with `_vl_vsformat`.
  - `rand::VlRng`, bit-exact with Verilator's `VlRNG`.
  - `finish(ctx, fl)` and `stop(ctx, fl)` print Verilator's `- file:line: Verilog $finish` line.

- [ ] **Step 1:** Write failing tests:
  - `converge_limit_message`: a model that always returns true from `eval_act` makes `eval_step` panic, or set `got_error`, with the exact message.
  - `display_formats`: 30 cases compared against outputs captured from Verilator 5.032 for the same `$display` statements; capture them in Step 2.
  - `rng_bit_exact`: the first 16 values for seed 1 equal Verilator's.
- [ ] **Step 2:** Capture the expected strings by running the installed `verilator --binary` on `crates/carcilator-rt/tests/fixtures/fmt.sv`, and commit the `.out`.
- [ ] **Step 3:** Run `cargo test -p carcilator-rt`. Expected: FAIL.
- [ ] **Step 4:** Implement, porting from `verilated.cpp`/`verilated_funcs.h`/`verilated_random.cpp`.
- [ ] **Step 5:** Run the tests. Expected: PASS.
- [ ] **Step 6:** Commit `"rt: model trait, eval loop, display, rng"`.

---

## M1 — Vertical slice

### Task 8: Reference Verilator build and tree-diff tool

**Files:**
- Create: `xtask/src/refv.rs`, `xtask/src/treediff.rs`
- Test: `xtask/tests/treediff.rs`

**Interfaces:**
- Produces:
  - `cargo xtask ref-verilator` copies `/root/verilator-og-reference` to `/mnt/bulk/carc-ref/src` with `git worktree`-free `cp -a`. It builds there with `autoconf && ./configure --prefix=/mnt/bulk/carc-ref/install && make -j24 && make install` and prints the binary path.
  - `cargo xtask tree-diff <verilator.tree> <carc.tree> [--from-pass N]` compares node kind, child structure, `w`/`wm` and dtype, ignoring addresses and names of compiler temporaries. It exits 0 when the trees are equal.

- [ ] **Step 1:** Write the failing test `treediff_ignores_addresses`, comparing two tree texts that differ only in addresses.
- [ ] **Step 2:** Run it. Expected: FAIL.
- [ ] **Step 3:** Implement both commands. Run `cargo xtask ref-verilator`. Expected: `/mnt/bulk/carc-ref/install/bin/verilator --version` prints `Verilator 5.053 devel`.
- [ ] **Step 4:** Run the test. Expected: PASS.
- [ ] **Step 5:** Commit `"xtask: reference verilator build and tree-diff"`.

### Task 9: carc-front — compile and diagnostics

**Files:**
- Create: `crates/carc-front/src/{lib.rs,compile.rs,diag_router.rs}`
- Test: `crates/carc-front/tests/compile.rs`

**Interfaces:**
- Consumes: Task 6 `Options`; Task 2 `Diag`.
- Produces:
  - `compile(opts: &Options, diag: &mut Diag) -> Option<sv_lang::Design>`. It builds `sv_lang::Driver::from_args` from `defines`, `incdirs`, `top_module`, `params`, `files` and the language version, with Verilator include semantics: CWD-relative unless `relative_includes` is set (recon/06).
  - `DiagRouter::route(design, &mut Diag)` maps each slang diagnostic to `(Severity, Option<Code>, FileLineId, message)` using the routing table in recon/06 Part 2. Messages that aren't in the table keep slang's text with no code.

- [ ] **Step 1:** Write failing tests:
  - `syntax_error_exits_1`: `module t; wire x = ; endmodule` yields `error_count() == 1` and a message starting `%Error: t.v:1:`. This is Review Focus #5.
  - `width_warning_routed`: an assign truncating 8→4 gives a `%Warning-WIDTHTRUNC` line.
  - `define_and_incdir`: `` `include "inc.vh" `` resolved from `-Iinc`.
- [ ] **Step 2:** Run `cargo test -p carc-front`. Expected: FAIL.
- [ ] **Step 3:** Implement it.
- [ ] **Step 4:** Run the tests. Expected: PASS.
- [ ] **Step 5:** Commit `"front: compile driver and diagnostic routing"`.

### Task 10: carc-front — AST builder for structural RTL

**Files:**
- Create: `crates/carc-front/src/build/{mod.rs,module.rs,dtype.rs,expr.rs,stmt.rs,widthmin.rs}`
- Test:
  - `crates/carc-front/tests/build.rs`;
  - fixtures `crates/carc-front/tests/fixtures/{counter.sv,alu.sv,hier.sv,widths.sv}`, plus the matching `.tree` goldens produced by `xtask tree-diff` against the reference Verilator's `--dump-tree` at `V3WidthCommit`.

**Interfaces:**
- Consumes: Task 9 `Design`; Task 5 `Ast`.
- Produces: `build_netlist(design: &Design, ast: &mut Ast, diag: &mut Diag) -> NodeId` (the Netlist). It produces post-`V3WidthCommit` forms for:
  - **Hierarchy:** Netlist/TypeTable, Module (one per unique instance-body type, using `instance_body_has_same_type` to dedupe parameterisations as `V3Param` would), Cell/Pin, Var with `VVarType`/`VDirection`.
  - **Data types:** BasicDType, PackedArray, UnpackedArray ≤ 2 levels, Struct (packed).
  - **Logic:** AssignW, Always with SenTree/SenItem (posedge/negedge/changed/combo), Initial.
  - **Statements:** If, Case/CaseItem, Assign, AssignDly, Begin, Display/Finish/Stop.
  - **Expressions:**
    - Const;
    - VarRef with `VAccess`;
    - Sel, ArraySel, Concat, Replicate, Extend/ExtendS, Cond;
    - every unary, binary and reduction operator in its signed (`S`) variant where slang's type is signed.

  `widthmin.rs` computes `width_min` by the LRM 11.6 bottom-up rule, stripping `Conversion(Propagated)` leaves (design §1.3).

  Any slang construct not handled yet emits `%Error-UNSUPPORTED: <file:line>: Unsupported in carcilator M1: <SymbolKind/ExpressionKind name>` and continues.

- [ ] **Step 1:** Write failing tests: for each fixture, `build_<name>_matches_reference_tree` runs `build_netlist`, dumps the tree, and runs `tree_diff` against the golden. The test reports equality or lists the differing nodes.
- [ ] **Step 2:** Generate the goldens with `/mnt/bulk/carc-ref/install/bin/verilator --cc --dump-tree-addrids --dumpi-tree 3 <fixture>`, taking the `*_widthcommit.tree`. Commit them.
- [ ] **Step 3:** Run `cargo test -p carc-front build_`. Expected: FAIL.
- [ ] **Step 4:** Implement `module.rs` → `dtype.rs` → `expr.rs` → `stmt.rs` → `widthmin.rs`, running the fixture tests after each.
- [ ] **Step 5:** Run the tests. Expected: PASS for all four fixtures. Any remaining difference must come from slang-faithful typing and be recorded in `docs/divergences.md` with the fixture line.
- [ ] **Step 6:** Commit `"front: build post-width AST for structural RTL"`.

### Task 11: Ported elaboration passes — LinkLevel, Inst, Scope

**Files:**
- Create: `crates/carc-passes/src/{v3_link_level.rs,v3_inst.rs,v3_scope.rs,lib.rs}`
- Test: `crates/carc-passes/tests/{inst.rs,scope.rs}`

**Interfaces:**
- Consumes: Task 10 netlist.
- Produces, mirroring `V3LinkLevel.cpp` (`wrapTop`), `V3Inst.cpp` and `V3Scope.cpp` function by function:
  - `v3_link_level::wrap_top(ast)`;
  - `v3_inst::inst_all(ast)`;
  - `v3_scope::scope_all(ast)`.

- [ ] **Step 1:** Write failing tests, each comparing to the reference tree dumped after that pass:
  - `inst_pin_width_mismatch` covers both an 8→4 and a 4→8 port connection (Review Focus #3).
  - `scope_creates_varscopes`.
- [ ] **Step 2:** Run them. Expected: FAIL.
- [ ] **Step 3:** Port the three passes.
- [ ] **Step 4:** Run them. Expected: PASS.
- [ ] **Step 5:** Commit `"passes: port V3LinkLevel wrapTop, V3Inst, V3Scope"`.

### Task 12: Ported activity and delayed-assignment passes

**Files:**
- Create: `crates/carc-passes/src/{v3_active.rs,v3_active_top.rs,v3_delayed.rs}`
- Test: `crates/carc-passes/tests/{active.rs,delayed.rs}`

**Interfaces:**
- Produces, mirroring `V3Active.cpp`, `V3ActiveTop.cpp` and `V3Delayed.cpp` (1478 lines, including the shadow-variable elision rule from recon/04 §3.1):
  - `v3_active::active_all(ast)`;
  - `v3_active_top::active_top_all(ast)`;
  - `v3_delayed::delayed_all(ast)`.

- [ ] **Step 1:** Write failing tree-diff tests:
  - `active_groups_by_sentree`;
  - `delayed_shadow_for_array_nba`;
  - `delayed_elides_simple_nba`.
- [ ] **Step 2:** Run them. Expected: FAIL.
- [ ] **Step 3:** Port the passes.
- [ ] **Step 4:** Run them. Expected: PASS.
- [ ] **Step 5:** Commit `"passes: port V3Active, V3ActiveTop, V3Delayed"`.

### Task 13: Ported scheduling and ordering (serial)

**Files:**
- Create: `crates/carc-sched/src/{v3_sched.rs,v3_sched_acyclic.rs,v3_sched_partition.rs,v3_sched_replicate.rs,v3_sched_trigger.rs,v3_sched_util.rs,v3_order.rs,v3_order_graph_builder.rs,v3_order_move_graph.rs,v3_order_serial.rs,v3_order_process_domains.rs}`, plus `crates/carc-util/src/graph.rs` (a V3Graph port: vertices, edges, colouring, `acyclic`, `rank`, `order`).
- Test: `crates/carc-sched/tests/{sched.rs,order.rs}`

**Interfaces:**
- Produces:
  - `v3_sched::schedule(ast)`, mirroring `V3Sched::schedule` steps 1–15 from recon/04 §2.1, excluding timing, virtual-interface and covergroup handling, which are M4/M6;
  - `v3_order::order_sequential(...)`, mirroring `V3Order.cpp` and its serial path.

  The output trees contain the `_eval_*` CFuncs and trigger vectors described in recon/04 §1.2–1.3.

- [ ] **Step 1:** Write failing tests:
  - `graph_acyclic_matches_v3graph` uses a fixed graph's expected cut edges from `V3GraphAcyc`.
  - `sched_counter_tree` is a tree-diff against the reference after `V3Sched`.
  - `blocking_vs_nba_same_var` covers Review Focus #4.
  - `comb_loop_unoptflat` checks the `%Warning-UNOPTFLAT` text and the hybrid-logic tree.
- [ ] **Step 2:** Run them. Expected: FAIL.
- [ ] **Step 3:** Port the files. `graph.rs` first, then Order, then Sched.
- [ ] **Step 4:** Run them. Expected: PASS.
- [ ] **Step 5:** Commit `"sched: port V3Sched and serial V3Order"`.

### Task 14: Pre-emit passes (Clean, CCtors, Descope)

**Files:**
- Create: `crates/carc-passes/src/{v3_clean.rs,v3_cctors.rs,v3_descope.rs}`
- Test: `crates/carc-passes/tests/preemit.rs`

**Interfaces:**
- Produces: `v3_clean::clean_all`, `v3_cctors::cctors_all` and `v3_descope::descope_all`.
- These are REPLACE-class passes (recon/01). They keep Verilator's tree transformations but leave out the C++-only artefacts:
  - no `vlSelf`/`vlSymsp` pointer expressions;
  - Descope rewrites references to `Root` field paths.

- [ ] **Step 1:** Write failing tests:
  - `clean_masks_narrow_results`: the result of `a+b` on 4-bit values stored in u8 gets a mask, as Verilator does.
  - `descope_flattens_to_root_fields`.
- [ ] **Step 2:** Run them. Expected: FAIL.
- [ ] **Step 3:** Implement.
- [ ] **Step 4:** Run them. Expected: PASS.
- [ ] **Step 5:** Commit `"passes: clean, cctors, descope (rust-oriented)"`.

### Task 15: carc-emit — Rust model crate

**Files:**
- Create: `crates/carc-emit/src/{lib.rs,crate_layout.rs,root.rs,func.rs,expr.rs,stmt.rs,main_rs.rs,cargo_toml.rs}`
- Test: `crates/carc-emit/tests/emit.rs`, plus goldens `crates/carc-emit/tests/golden/counter/`.

**Interfaces:**
- Consumes: the Task 14 output tree; Task 7 `Model` and runtime functions.
- Produces: `emit_crate(ast, opts, out_dir) -> io::Result<()>`, which writes `<Mdir>/` containing:
  - `Cargo.toml`: package `v<prefix>`, depending on `carcilator-rt` through a path dependency on `$CARCILATOR_ROOT/crates/carcilator-rt`;
  - `[profile.release] opt-level = 3, codegen-units = 16, panic = "abort"`;
  - `src/lib.rs` with `#[repr(C)] pub struct Root` (all VarScopes as fields, using `u8/u16/u32/u64/u128/[u64;N]` by width) and `impl carcilator_rt::Model for Root`;
  - `src/hot_N.rs` and `src/cold_N.rs`, holding functions grouped by Verilator's `__Slow` classification, split at `--output-split` instruction-count units (default 20000);
  - `src/main.rs` when `--binary`/`--main`.

  Generated names keep Verilator's (`_eval_act`, `_nba_sequent__TOP__0`) in snake case.

- [ ] **Step 1:** Write failing tests:
  - `counter_emits_golden` compares the exact generated text for `counter.sv`.
  - `emitted_crate_builds` runs `cargo build --release` in a temp copy and expects exit 0.
- [ ] **Step 2:** Run them. Expected: FAIL.
- [ ] **Step 3:** Implement following recon/04 §4.
- [ ] **Step 4:** Run them. Expected: PASS.
- [ ] **Step 5:** Commit `"emit: rust model crate"`.

### Task 16: End-to-end driver and differential check

**Files:**
- Modify: `crates/carcilator/src/main.rs`, which runs the pipeline in the order: compile → build_netlist → wrap_top → inst → scope → active → active_top → delayed → schedule → clean → cctors → descope → emit → cargo build.
- Create: `xtask/src/diff.rs`; `tests/e2e/{counter,alu,hier,blocking_nba,display}.sv` with testbenches.
- Test: `xtask/tests/e2e.rs`

**Interfaces:**
- Produces:
  - `carcilator --binary [opts] files…` builds `<Mdir>/V<prefix>` (cargo output copied there).
  - `cargo xtask diff <file.sv>` runs both the reference Verilator and `carcilator` with `--binary`, then compares stdout and the exit status.
  - `--dump-tree` after each pass writes `<Mdir>/<prefix>_<NNN>_<pass>.tree`.

- [ ] **Step 1:** Write the failing test `e2e_all_match_verilator`, which runs `xtask diff` on each e2e design.
- [ ] **Step 2:** Run it. Expected: FAIL.
- [ ] **Step 3:** Wire the pipeline.
- [ ] **Step 4:** Run it. Expected: PASS on all five designs.
- [ ] **Step 5:** Commit `"cli: end-to-end binary flow"`.

### Task 17: test_regress harness and first recorded run

**Files:**
- Create: `xtask/src/regress.rs`; `docs/regress-status.tsv` (generated).
- Test: `xtask/tests/regress_smoke.rs`

**Interfaces:**
- Produces: `cargo xtask regress [--filter RE] [-j N]`. It:
  - copies `test_regress` to `/mnt/bulk/carc-regress/<tag>`;
  - applies the 3-line driver patch from recon/05 §3, pointing `VERILATOR_ROOT`'s `bin/verilator` at a shim that execs `carcilator`;
  - runs the `vlt` scenario;
  - writes `docs/regress-status.tsv` with columns `test<TAB>class<TAB>status<TAB>tier`, where class comes from `docs/recon/tests.tsv` and status is `pass|fail|unsupported|skip`;
  - prints the counts per class.

  `--check` fails if any test that passed in the committed TSV now fails, so the status may never regress.

- [ ] **Step 1:** Write the failing test `regress_smoke`: running with the filter `t_EXAMPLE` produces one TSV row with status `pass`.
- [ ] **Step 2:** Run it. Expected: FAIL.
- [ ] **Step 3:** Implement it, then run the full suite once.
- [ ] **Step 4:** Run the smoke test. Expected: PASS. Then commit the full `docs/regress-status.tsv` with the first pass counts in the commit message.
- [ ] **Step 5:** Commit `"xtask: test_regress harness, first recorded run"`.

---

## Execution notes

- Tasks 2, 3, 4 and 6 are independent once Task 1 lands, so they run as parallel lanes. Task 5 needs 2, 3 and 4. Task 7 is independent of 2–6.
- Task 8 (the reference build) can start immediately, in parallel with everything.
- Tasks 10 and 11–14 depend on the AST (Task 5) and on the reference trees (Task 8).
- Every lane works in its own worktree with `CARGO_TARGET_DIR=/mnt/bulk/carc-target/<lane>`. A lane hands back:
  - the commit list;
  - the test output;
  - for ported files, the C++ line ranges covered.
