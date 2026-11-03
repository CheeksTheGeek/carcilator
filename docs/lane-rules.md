# Rules for Carcilator lanes (design v2)

You build Carcilator's own architecture (`docs/design-v2.md`), not a port of Verilator. Read
`docs/design-v2.md` first, then the parts of `docs/recon/` that cover your area.

## Method
1. **Verilator is a reference, not a template.** Read the relevant Verilator C++
   (`/root/verilator-og-reference`, read-only) to learn the semantics, the edge cases it handles, and the
   algorithm. Then design the Carcilator version for CIR, slang input and Rust output. Do not mirror its
   node kinds, pass structure, C++-emission workarounds (masking, temporaries, word splitting, casts) or
   g++-driven heuristics. Cite what you read (`V3X.cpp:lines`) where it informed a decision, and record
   deliberate departures in the module doc.
2. **slang is authoritative** for elaboration, types, widths, signedness and constants. Never re-derive them.
3. **Tests**:
   - unit tests;
   - `opt(N) ≡ interp`: the output of the optimised CIR, or of generated code, must equal the CIR
     interpreter's output (`carc-interp`) on the fixtures and the regression corpus;
   - differential end-to-end tests against the reference Verilator (`/mnt/bulk/carc-ref/install/bin/verilator`,
     `LC_ALL=C`) and, for four-state/LRM questions, vj (`/root/sv-sim`, read-only) and the LRM
     (`~/systemverilog-std-1800-2023.pdf`).
   Write the failing test first, run it red, then implement.
4. **Performance is a requirement.** Hot-path data layout, no needless allocation, parallel where it is
   safe. Report numbers for anything performance-relevant.
5. If a reference difference is a deliberate LRM-over-Verilator choice, add it to `docs/divergences.md`.
6. Keep shared-crate edits minimal and in separate commits (other lanes work in parallel).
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
   a new file. Private helpers inside your own module are fine but must not duplicate a public one.
   (The canonical-homes list above is for the frozen v1 crates; for v2 crates, grep the same way.)

## Workspace (strict)
- Work only in your worktree (`/root/carcilator/.claude/worktrees/<lane>`). Use absolute paths, never `cd` elsewhere.
- `export CARGO_TARGET_DIR=/mnt/bulk/carc-target/<lane> TMPDIR=/dev/shm/carc-tmp-<lane>`; `mkdir -p` the latter.
  Never delete or modify any other `/mnt/bulk` directory.
- Build slang once, not per target dir: `export SLANG_C_LIB_DIR=/mnt/bulk/carc-slang/<sv-lang rev>/lib` (a
  directory holding `libslang-c.a` and `slang-c.stamp`, built from exactly the pinned `sv-lang` rev; the build
  panics on a mismatched stamp). With it no C++ is compiled (`cargo build -p carc-front` from scratch: about 10 s);
  without it `sv-lang-sys` compiles slang from source (about 3 minutes with 4 jobs). Current rev `b7f0424fe` (`/mnt/bulk/carc-slang/b7f0424fe/lib`).
- Never modify `/root/verilator-og-reference`, `/root/lab/slang`, `~/.cargo/registry` or `/root/sv-sim`.
- Commit after each coherent step: `git -c user.name="Chaitanya Sharma" -c user.email="39400946+CheeksTheGeek@users.noreply.github.com" commit`.
  No AI attribution, never push, no `git stash`.
- Before finishing: `cargo fmt --all`, `cargo clippy --workspace --all-targets -- -D warnings`, and `cargo test`
  for the crates you touched. Clean your TMPDIR.

## Hand back
Commits; tests (pass/ignored) with what each proves; measured numbers where performance matters; the
Verilator code you read and where you deliberately departed from it; what is not done and why; any
shared-crate additions.
