# Rules for pass-port lanes

You port Verilator passes into Carcilator faithfully. Read `docs/design.md`, the Global Constraints in
`docs/superpowers/plans/2026-10-24-carcilator-m0-m1.md`, `docs/reference-dumps.md` (dump stages) and
`docs/recon/01-pipeline.md` (your passes' entries).

## Method (per pass)
1. Read the whole C++ file(s) in `/root/verilator-og-reference/src` (read-only). Port function by function
   into `crates/<crate>/src/v3_<name>.rs`, keeping Verilator's names in snake_case, the same visitor
   structure, statistics names (`ctx.diag.stats`), warnings (`ctx.diag.emit`) and option gating
   (`ctx.opts`). Header comment: `//! Port of V3X.cpp (Verilator 5.053 rev 1838b6ed0)`. Cite `V3X.cpp:line`
   on non-obvious logic.
2. Entry point: `pub fn <name>_all(ast: &mut Ast, netlist: NodeId, ctx: &mut Ctx)` (or the C++ static
   names in snake_case when the pass has several entry points).
3. Test with `carc_passtest::check_pass(before, after, &DiffOptions::default(), &mut ctx, |ast, root, ctx| ...)`:
   `before` = the reference dump immediately before your pass, `after` = the one your pass writes
   (`carc_passtest::stage` / `next_stage`). Generate dumps with `cargo xtask dump-ref <file.sv> -o <dir>`
   (reference Verilator at `/mnt/bulk/carc-ref/install/bin/verilator`, `LC_ALL=C`). Use several small
   designs that exercise the pass (write them under `crates/<crate>/tests/fixtures/<pass>/`), commit the
   two dumps per test (keep fixtures small). Also run the default `-O` level and `-O0` if the pass is
   option-gated. Try `strict: true` diffs too and report how many still differ.
4. TDD: write the failing equivalence test first, run it red, then port.
5. If a reference difference stems only from an embedded `V3Const::constify*` call (the placeholder in
   `carc_passes::v3_const` is the identity until lane p4 lands), mark that test
   `#[ignore = "needs V3Const"]` and say so in your hand-back. Never fake equivalence.
6. If the AST crate lacks something (an enum value table, a payload field the spec missed, a helper that
   mirrors an `AstNode` method), add it to `crates/carc-ast` in a separate small commit. Mirror C++
   method names. Keep such commits minimal; other lanes edit carc-ast in parallel.
7. **Search before adding any helper.** Parallel lanes once wrote ~90 duplicate helpers between them, and
   merging them cost hours. Before writing `fn <name>` in carc-ast or a shared carc-passes module, run
   `git -C /root/carcilator grep -n "fn <name>" main -- crates/`. Canonical homes on main:
   - `props.rs`: width/width_min/is_signed/width_words/is_quad/is_wide/basicp/is_fourstate_dtype/width_align_bytes/skip_refp_opt
   - `expr_methods.rs`: sub_dtypep/skip_refp
   - `attr.rs`: VAccess predicates
   - `value_methods.rs`: VDirection/VVarType predicates
   - `node_methods.rs`: name/node_data/constructors
   - `same_tree.rs`
   If the helper exists, use it. If it is missing, add it in the canonical file, never under the same name in
   a new file. Private helpers inside your own pass module are fine but must not duplicate a public one.

## Workspace (strict)
- Work only in your worktree (`/root/carcilator/.claude/worktrees/<lane>`). Use absolute paths, never `cd` elsewhere.
- `export CARGO_TARGET_DIR=/mnt/bulk/carc-target/<lane> TMPDIR=/dev/shm/carc-tmp-<lane>`; `mkdir -p` the latter.
  Never delete or modify any other `/mnt/bulk` directory.
- Never modify `/root/verilator-og-reference`, `/root/lab/slang`, `~/.cargo/registry` or `/root/sv-sim`.
- Commit after each pass: `git -c user.name="Chaitanya Sharma" -c user.email="39400946+CheeksTheGeek@users.noreply.github.com" commit`.
  No AI attribution, never push, no `git stash`.
- Before finishing: `cargo fmt --all`, `cargo clippy --workspace --all-targets -- -D warnings`, and `cargo test`
  for the crates you touched. Clean your TMPDIR.

## Hand back
Commits; per pass: test list with pass/ignored and strict-diff counts; C++ line ranges ported; anything
not ported and why; carc-ast additions.
