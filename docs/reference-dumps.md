# Reference Verilator dumps

## Build

`cargo xtask ref-verilator` copies `/root/verilator-og-reference` to
`/mnt/bulk/carc-ref/src` (`cp -a`; the original is never built in or touched),
then runs `autoconf && ./configure --prefix=/mnt/bulk/carc-ref/install`,
`make -j24 all_nomsg VL_INST_MAN_FILES=` and `make install VL_INST_MAN_FILES=`
under `nice`. The man-page list is blanked because `help2man` is not
installed and the pages are not needed. The commit built is recorded in
`/mnt/bulk/carc-ref/COMMIT`; the command is a no-op while the install exists
and the commit matches. Binary: `/mnt/bulk/carc-ref/install/bin/verilator`
(`Verilator 5.053 devel rev v5.052-586-g1838b6ed0`).

Set `LC_ALL=C` when running it by hand, otherwise perl prints locale warnings.

## Dumping

`cargo xtask dump-ref <file.sv> [--top t] [-o dir] [-- extra verilator args]`
runs

    verilator --cc --no-skip-identical --dumpi-tree 9 --dump-tree-addrids \
              -Mdir <dir> [--top-module t] <file.sv>

- `--dumpi-tree 9` is the level that dumps *every* pass. The plain
  `--dump-tree` is level 3 and omits stages guarded by level 6 or 9
  (`widthcommit`, `linkresolve`, `wraptop`, `name`, `cells`, ...). File numbers
  shift with the level, so always address a dump by its stage name, never by
  its number.
- `--dump-tree-addrids` replaces raw pointers with short letter ids
  (`(WO)`), making dumps reproducible between runs.
- Files are `<dir>/V<top>_<NN>_<stage>.tree`; `<dir>/PASSES.txt` lists each
  file with the `V3Global::dumpCheckGlobalTree` call site that wrote it. The
  same table is `xtask::refv::STAGES`. The default `<dir>` is
  `$CARGO_TARGET_DIR/carc-dump-ref/<file stem>` (default `target/`).

## Stage to pass

Order is pipeline order (`Verilator.cpp:process()`); some stages repeat
(`const`, `life`, `prelinkdot*`, `deadAll*`, `linkdot`).

| Stage file suffix | Pass / call site |
| --- | --- |
| `cells`, `cellsort` | V3Global.cpp:154; V3LinkLevel.cpp:91 |
| `linkparse` | V3LinkParse |
| `prelinkdot`, `-find`, `-findiface`, `-param`, `linkdot` | V3LinkDot (linkDotPrimary) |
| `linkresolve`, `linklvalue`, `linkjump`, `linkinc` | V3LinkResolve, V3LinkLValue, V3LinkJump, V3LinkInc |
| `param-predel`, `param`, `linkdotparam`, `linkwith` | V3Param, V3LinkDot (linkDotParamed), V3LinkWith |
| `deadModules`, `udp` | V3Dead (deadifyModules), V3Udp |
| `width` | V3Width::width (V3Width.cpp:11399) |
| `widthcommit` | V3WidthCommit::widthCommit (V3WidthCommit.cpp:646). This is the "post-V3WidthCommit" form the front-end builder targets (Task 10). |
| `wraptop` | V3LinkLevel (wrapTop / nonWrapTop) |
| `assertseqevent`, `assertnfa`, `assertpre`, `assert` | V3Assert*, V3AssertNfa, V3AssertPre |
| `begin`, `tristate`, `lift_expr`, `unknown`, `interface` | V3Begin, V3Tristate, V3LiftExpr, V3Unknown, V3Interface |
| `deadDtypes`, `inst`, `scope`, `prelinkdot-scoped`, `linkdot` (2nd) | V3Dead, V3Inst, V3Scope, V3LinkDot (linkDotScope) |
| `inline`, `class`, `deadDtypesScoped`, `case`, `task`, `name`, `unroll`, `slice` | V3Inline, V3Class, V3Dead, V3Case, V3Task, V3Name, V3Unroll, V3Slice |
| `active`, `decompose`, `bitblast`, `life`, `table`, `split` | V3Active ... V3Split |
| `force`, `dfg-optimize`, `gate`, `deadAllScoped`, `reorder`, `timing` | V3Force, V3DfgOptimizer, V3Gate, V3Dead, V3Reorder, V3Timing |
| `delayed`, `activetop`, `sampled`, `sched`, `transform_forks`, `clock` | V3Delayed, V3ActiveTop, V3Sampled, V3Sched, V3SchedTiming, V3Clock |
| `life_post`, `trace`, `localize`, `descope`, `combine`, `funcopt`, `deadAll` | V3LifePost, V3Trace, V3Localize, V3Descope, V3Combine, V3FuncOpt, V3Dead |
| `clean`, `premit`, `expand`, `const_cpp`, `subst`, `merge_cond`, `reloop`, `inlinecfuncs`, `depth`, `branch`, `cast` | V3Clean ... V3Cast |
| `cctors`, `common`, `variableorder`, `cuse`, `final` | V3CCtors, V3Common, V3VariableOrder, V3CUse, Verilator.cpp:758 (`990_final`) |
| `const` | V3Const (constifyAll / Live / Lint), many occurrences |

The full per-stage source-line table is `xtask::refv::STAGES`.

## Tree dump format

`AstNode::dumpTree` (V3Ast.cpp:1465) prints one line per node:

    <4 spaces><operand path> KIND (ID) {loc} [@dt=(ID)@(dtsum)]  name  flags  [<- | => | -> KIND (ID) ...]

- *operand path* is `1:1:2:`, the op slot (1..4) taken at each level; the
  root has none.
- *dtsum* is `AstNodeDType::dumpSmall` (V3AstNodes.cpp:2771):
  `(G/swu32/1)` = generic, signed, unsized-width 32, widthMin 1.
  `@dt=this@` marks a dtype node that is its own dtype.
- TYPETABLE also prints tab-prefixed `detailed ->` lines, ignored by the
  comparator. The header line `Verilator Tree Dump (format 0x3900) ...` is
  also ignored.

## Comparing

`cargo xtask tree-diff a.tree b.tree [--max N] [--strict] [--skip-typetable]`
(or two dump directories, with `--from-pass N` to start at file number N of
the first). Exit 0 when equal, 1 when different, 2 on usage/IO errors.

Compared by default: node kind, operand slot and child count/kinds, dtype
summary (generic, signedness, width, widthMin), kind of the referenced dtype
node, and name. `--strict` also compares flags/attributes (`[RV]`, `INPUT`,
`[VSTATICI]` ...), link targets and the full dtype description.

Ignored: addresses and letter ids, `{loc}`, `<eN>` edit counts, `uN=`
markers; compiler temporaries (`...__V*`) are collapsed to `__V*` and paths
keep their basename.

Fixtures with real dumps are in `xtask/tests/fixtures/` (`*.ids.tree` with
`--dump-tree-addrids`, `*.hex.tree` without).
