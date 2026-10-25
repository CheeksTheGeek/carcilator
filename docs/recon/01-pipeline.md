# Carcilator recon 01: Verilator pass pipeline

Reference: /root/verilator-og-reference (master, 2026-10-24), read-only. Line numbers cite `src/Verilator.cpp` (936 lines) unless stated. All `wc -l` counts are for the `.cpp` unless stated; "+h" means header added. `src/V3*.cpp/.h` totals 194,213 lines.

Carcilator front end: slang via the sv-lang Rust bindings replaces preprocess, lex, parse, link-cells, link-dot, param elaboration and width. Back end: Rust emitted instead of C++.

Classification key:
- SUBSUMED = slang provides the semantics; a (usually small) residual must still be written.
- PORT = re-implement the algorithm faithfully in Rust over the Carcilator IR.
- REPLACE = same job, but the output target changes from C++ to Rust (emit-C to emit-Rust).
- DROP = not needed, with reason.

---------------------------------------------------------------------

## 0. Top-level driver (Verilator.cpp)

`main()` parses options, then `verilate()` (L694):
1. skip-identical check (V3File), thread pool setup, `selfTests`.
2. `v3Global.readFiles()` (V3Global.cpp:80): parse std waivers, `.vlt` files, `std` package (`verilated_std.sv`), libmap files, `V3LibMap::map`, top files, `-y` library files, hier param file; then `V3LinkCells::link` (reads further module files on demand, computes module levels; makes NO tree edits).
3. `removeStd()` (drop unused std:: package).
4. `process()` unless `preprocOnly`.
5. Final tree dump, JSON meta, waiver output, hier-graph makefile, makeDepend, protect-ids map, writeTimes, stats.
6. Back in `main()`: optional `execHierVerilation` or `execBuildJob` (runs make).

Every pass ends with `V3Global::dumpCheckGlobalTree(stage)`, which dumps (if `--dump-tree*`), runs `V3Stats::statsStage`, and optionally `checkTree()` + `V3Broken::brokenAll` (with `--debug-check`). Carcilator equivalent: a `verify(&Netlist)` debug-assert between passes.

Opt-level gating (V3Options.cpp:2433 `optimize(level)`): `-O0` clears and `-O1/-O2/-O3` (and the default, `optimize(1)` at L2379) set ALL of: fAcycSimp, fAssemble, fBitScanLoops, fBitblast, fCaseDecoder, fCaseTable, fCaseTree, fCombine, fConst, fConstBitOpTree, fDedupe, fDfg, fDeadAssigns, fDeadCells, fDeadMethods, fDecomposePacked, fDecomposeUnpacked, fExpand, fGate, fInline, fInlineCFuncs, fLife, fLifePost, fLocalize, fMergeCond, fReloop, fReorder, fSplit, fSubst, fSubstConst, fTable. `-O3` additionally sets `inlineMult=-1`. Defaults that are always-on regardless of level: fConstBeforeDfg=true, fConstEager=true, fDfgPeephole=true, fDfgPushDownSels=true, fFuncBalanceCat=true, fFuncSplitCat=true, fInlineFuncs=true, fInlineFuncsEager=true, fMergeCondMotion=true, fSlice=true (fSliceElementLimit=256). Numeric tunables: unrollCount=64, inlineMult=2000, inlineCFuncs=20, inlineCFuncsProduct=200, outputSplit=20000, compLimitMembers=64, compLimitParens=240, compLimitBlocks=0 (depth-block disabled by default), coverageExprMax=32, coverageFsmMaxArcs=4096. `mtasks()` = (`--threads` > 1).

Predicates used below: `serializeOnly` (tree serialization for hier/--lib-create flows), `lintOnly`, `flatten`, `hierarchical`, `hierChild`, `trace`, `vpi`, `timing().isSetTrue()`, `coverageNonFsm()`, `coverageFsm()`, `hasSampled`, `hasTable()` (UDP tables), `useCovergroup`, `useRandSequence`, `useRandomizeMethods`.

---------------------------------------------------------------------

## 1. Pass-by-pass table (process() order)

Format per entry: `#idx  call (Verilator.cpp line)  |  files (LOC)  |  does  |  gates  |  CLASS  |  deps`.

### Phase A: Elaboration (passes 1-18)

**1. `V3LinkLevel::modSortByLevel` (L154)** | V3LinkLevel 389 | Sorts the netlist's module list by the `level()` computed in V3LinkCells so that parents precede (or follow) children consistently. Pure reorder of AstNetlist.modulesp; no node creation. | none | PORT (trivial, 20 lines) | needs LinkCells levels; Carcilator derives levels from slang's instance hierarchy depth (topological order of the elaborated instance tree).

**2. `V3LinkParse::linkParse` (L162)** | V3LinkParse 1674 | Rewrites parser-produced nodes: ParseRef to concrete forms, attribute pragmas applied to vars/tasks (`/*verilator public*/`, `clocker`, `isolate_assignments`, `sc_bv`, etc.), moves port/var attributes, splits wire declarations with initial values into Var + AssignW/Initial, handles `default clocking`, `genvar`, task/function lifetime defaults, `iff` on sensitivities, DPI import normalization. Establishes: no ParseRef-style placeholders remain for LinkDot. | none | SUBSUMED-BY-SLANG with residual. Slang's AST is already typed and bound, so ParseRef conversion is unnecessary. Residual: translate Verilator-specific metacomments / `.vlt` control attributes (public, clock_enable, isolate_assignments, split_var, etc.) into IR flags; split `wire w = expr` into var + continuous assign (slang gives this as a net initializer; lowering is trivial); static/automatic lifetime defaults (slang resolves them). | none

**3. `V3LinkDot::linkDotPrimary` (L165)** (+ `checkTree`, `opt.checkParameters`) | V3LinkDot 6845 (+V3SymTable.h 413, V3LinkDotIfaceCapture 550) | Builds the symbol-table graph (`VSymGraph`/`VSymEnt`), cell hierarchy, imports/exports, packages, class scopes, modports, interface ports (steps #1-#10 in its header). Replaces every ParseRef/VarXRef/Dot/FuncRef/TaskRef/CellRef/ClassOrPackageRef by resolved links (`varp`, `taskp`, `classOrPackagep`, `dotted()` names for cross-module refs). Reports undeclared/duplicate/ambiguous names, implicit nets. | `--bbox-*`, `--language`, `-Wno-IMPLICIT`, `--pins-*` | SUBSUMED-BY-SLANG. Slang binds every name. Residual: (a) representing hierarchical references (`a.b.c` up-down XMRs) as IR VarXRef with a resolved target path (slang gives the symbol and path); (b) Verilator-specific diagnostics we choose to keep (IMPLICIT, DECLFILENAME, PINMISSING etc.) as slang diagnostics mapping; (c) interface/modport port lowering (see pass 8/9); (d) WIDTH/PINCONNECTEMPTY warnings are in other passes. This is the single largest SUBSUMED item (6.8k+0.55k lines), expected residual ~600 Rust lines. | deps: parse tree complete.

**4. `V3LinkResolve::linkResolve` (L170)** | V3LinkResolve 513 | Repairs SELs (select on select), converts SelBit on arrays to ArraySel and on packed to Sel, resolves file-operation task args ($fopen etc. AstFOpen...), converts SenItems with non-simple signals into temp-var form, fixes `$display` formatting forms, finds `always @*` sensitivity inputs. | none | SUBSUMED partially; residual PORT: slang gives typed element/range selects, so Carcilator IR lowering directly emits ArraySel/Sel/Extract per type. Residual ~250 lines (file-op lowering, SenItem normalization, `always_comb` inferred sensitivity - slang computes implicit sensitivity? No: Carcilator must compute `@*` read-set itself or take it from slang's `ProceduralBlockSymbol` analysis; plan to compute via V3Active-style visitor). | after 3.

**5. `V3LinkLValue::linkLValue` (L172; again at L188 = #11)** | V3LinkLValue 399 | Walks the tree and marks `VarRef.access` as WR/RD/RW on assignment targets, `ref`/`output` actual arguments, `inout` ports, `$fscanf`/`$sscanf` outputs, `++`, etc.; errors on assignment to inputs/params, and propagates lvalue-ness through Sel/ArraySel/Concat/StructSel/Member selects. | none | SUBSUMED-BY-SLANG with residual PORT (~300 lines). Slang binds assignments and reports illegal LHS, but does not annotate each VarRef node with an access mode in the form our IR needs. Carcilator IR lowering must set `AccessType` while building expressions (LHS lowering is a distinct entry point so no separate pass is needed). The second run at #11 exists only because V3Param clones new code; with slang elaboration it is not needed. | after 3; needs IR.

**6. `V3LinkJump::linkJump` (L174)** | V3LinkJump 666 | Lowers `return`, `break`, `continue`, `disable` (block and task), `wait fork`/`disable fork` markers, and `do..while` / `foreach` / `repeat` / `forever` / `for` into AstWhile/AstLoop plus AstJumpBlock / AstJumpGo / AstJumpLabel pairs; converts FOR to WHILE; creates the implicit return-value variable `__Vfunc_*`. Establishes: no Return/Break/Continue/Disable nodes remain in procedural code. | none | SUBSUMED partially. Slang gives the statement kinds with resolved targets; residual PORT ~500 lines: loop/jump structural lowering to the IR's JumpBlock/JumpGo/JumpLabel (or, in Rust, structured `loop`/`'label: {}` / `break 'label` directly, which is simpler and an IMPROVEMENT; but later passes (V3Unroll, V3Life, V3Timing, V3Task) were written against the lowered form, so keep the lowered form until those are ported). | after 3,4.

**7. `V3LinkInc::linkIncrements` (L176)** | V3LinkInc 318 | Expands `i++`, `--i`, `a += b` style compound assignments and inc/dec inside expressions into temp `__Vincrement<N>` / `__VtempIndex<N>` variables and explicit AssignW/Assign statements, preserving single evaluation of index expressions. | none | SUBSUMED partially; residual PORT ~250 lines (slang has typed inc/dec/compound-assign expressions; lowering into statements-with-temps is ours). | after 6.

**8. `V3Param::param` (L184)** | V3Param 3997 | Clones each module once per unique parameter-value set (names like `mod__pi1__pj2`), clones classes and interface-typed ports, expands arrayed instances (`cell[3:0]`) into separate cells, expands generate `if`/`for`/`case` into flat code (no GenIf/GenFor/GenCase remain afterward), resolves `defparam`, type parameters, `$bits` etc., and detects recursion. | `--top-module`, `--pins-*`, `-G` overrides, `--hierarchical` | SUBSUMED-BY-SLANG, big win. Slang performs parameter propagation, generate unrolling, defparam, type params, and creates one `InstanceBodySymbol` per unique param set (instance bodies are canonicalized; instances with identical parameters share a body in slang's `InstanceCacheKey`/`getCanonicalBody`). Residual (PORT, ~700 lines): (a) module-body sharing policy: choose whether to emit one Rust module per slang canonical body (preferred; matches Verilator naming and dedupe); (b) arrayed instances into flat cells with index-specific port connections; (c) `-G`/top parameter overrides via slang compilation options; (d) naming scheme matching Verilator (`__pi`) for debuggability. | after 3-7. Deferred params (#10) are slang-internal.

**9. `V3LinkDot::linkDotParamed` (L186)** | (V3LinkDot) | Re-resolves names in cloned modules after V3Param; fixes REFDTYPEs and cross-module refs to point at the clones. | none | SUBSUMED (slang resolves in the elaborated instance bodies). Residual 0. | after 8.

**10. `V3Param::finalizeDeferredParams` (L187)** | (V3Param) | Applies parameter values that depend on elaborated hierarchy (e.g. type parameters involving interface-captured typedefs). | none | SUBSUMED, residual 0. | after 9.

**11. `V3LinkLValue::linkLValue` (L188, second run)** | see #5 | Re-run for newly cloned nodes. | none | DROP (folded into #5; the IR builder marks access mode once). | after 10.

**12. `V3LinkWith::linkWith` (L192)** | V3LinkWith 149 | Resolves `with (...)` clauses (array-method iterators: `item`, `item.index`), connecting LambdaArgRef nodes to their iterator declarations. | none | SUBSUMED with residual PORT (~100 lines): slang resolves the iterator symbol; we lower array-manipulation methods (`find`, `sort`, `map`, `sum`) with lambdas into the IR. | after 10.

**13. `V3LinkDotIfaceCapture::finalizeIfaceCapture` (L198)** | V3LinkDotIfaceCapture 550 | After V3Param, retargets REFDTYPE nodes captured from interface-parameterized types to the cloned interface type. | none | SUBSUMED, residual 0. | after 8.

**14. `V3Dead::deadifyModules` (L201)** | V3Dead 897 (shared by variants #14, #37, #44, #56, #63, #73, #80) | Removes modules not instantiated from the top (and unused packages/classes). DeadVisitor ctor flags: `(elimUserVars, elimDTypes, elimScopes, elimCells, elimTasks)`; deadifyModules = (F,F,F,F,F). Counts uses via user1/user2, deletes at the end. | none (always) | PORT (shared DeadVisitor, ~450 Rust lines for all variants). Slang already omits uninstantiated modules from the elaborated root; residual is for package/class usage and later variants. | after 8.

**15. `V3Udp::udpResolve` (L204)** | V3Udp 265 | Converts `primitive ... table` UDP definitions into combinational (or edge-sensitive sequential) `always` blocks with case-like matching on input vectors. | `hasTable()` | SUBSUMED partially: slang parses UDP tables into `PrimitiveSymbol` with table rows; residual PORT ~250 lines to lower to IR (always blocks). | after 8. Low priority (UDPs rare).

**16. `V3Hierarchical::createGraph` (L209; code in V3HierBlock.cpp 512)** | V3HierBlock 512 | Builds the graph of `hier_block`-pragma modules to produce a hierarchical Verilation plan (child modules verilated into separate libs, wrapper `--lib-create` modules). If a plan is created, `process()` returns early (the outer driver re-invokes verilator per hier block via makefile). | `!lintOnly && !serializeOnly && hierarchical && !hierChild` | DROP for v1 (multi-process hier verilation and `_hier.mk` generation; Carcilator's cargo workspace handles module splits itself). Revisit when per-module incremental compile is a goal. | after 14.

**17. `V3Width::width` (L216)** | V3Width 11460 + V3WidthSel 645 (+ `V3Width.h`) | Bottom-up/top-down IEEE 1800 sizing: assigns `dtypep` to every node, computes self-determined vs context-determined widths (`vup` struct: `m_stage`, `m_dtypep`, `m_final`), picks signedness, propagates real/string/class/struct/enum/array/queue types, inserts EXTEND/EXTENDS, REDOR/NE-0 for condition conversions, resizes assignment RHS (WIDTH warnings), expands `foreach`, `$bits/$size/$dimensions` constant fns, enum methods (`.next`, `.name`), array/queue methods, struct/union/pattern assignment (`'{...}`) into Concat/Replicate, selects (SELPLUS/SELMINUS/SELEXTRACT/SELBIT into SEL/ARRAYSEL via V3WidthSel with base offset adjusting for non-zero-based ranges), `inside`, streaming ops, class `new`/casts, randomize `with`, assertion property types, `$test$plusargs`, string/format arguments, and `$random`. Establishes: every expression node has a dtype; widths are LRM-correct (but widthMin may differ from width). Most complicated single file in the codebase. | `-Wno-WIDTH*`, `--x-assign`, `--language` | SUBSUMED-BY-SLANG, with the MOST CRITICAL RESIDUAL in the project. Slang gives: every expression's `type`, bit width, signedness, 4-state-ness, constant values, `conversion` nodes (`ConversionExpression` with implicit/explicit/propagated kinds, including the integer-extension implied by context-determined sizing: slang inserts `ConversionExpression{propagated}` nodes when the LRM propagates a wider context type to operands), lvalue-ness, select ranges (`RangeSelectExpression` with already-resolved bounds, `ElementSelectExpression`), `AssignmentPattern*Expression`, `StreamingConcatenation`, struct/union member offsets, enum values, queue/dynamic array/assoc array types, system function calls with typed args, `ValueRangeExpression`. Residual (PORT, ~1,800-2,500 lines): 1. Walk slang's propagated expression tree and emit IR with EXPLICIT Extend/ExtendS/Extract/RedOr nodes wherever the operand width differs from the operator's context width (Verilator's later passes, esp. V3Const, V3Expand, V3Clean, V3Cast, assume `widthMin`/`width` consistency and explicit extend nodes). 2. widthMin tracking (MATCHES_WIDTH vs VERILOG_WIDTH: `widthMinUsage`), the "min width" of an expression (e.g. `a + b` where width 32 but only needs 9 bits) that V3Width computes with `widthMin` for later narrowing. 3. SelPlus/SelMinus/SelExtract/SelBit to canonical Sel with 0-based LSB offset (`lsb - msb_decl_offset`) and bounds-checking `ArraySel` (V3WidthSel logic; slang reports `index` as relative to declared range, so subtract the range's lower bound). 4. Condition-to-bool conversions (REDOR for non-1-bit if/?:/while conditions). 5. Real-number rounding rules ($rtoi, integer-to-real). 6. Lint: WIDTH warnings (WIDTHTRUNC/WIDTHEXPAND/WIDTHXZEXPAND), CASEINCOMPLETE are slang-diagnostics-driven or dropped. 7. Verilator-specific system-function lowering ($bits, $clog2 evaluated by slang). 8. Pattern/streaming/struct assignments lowered to Concat/Replicate. | after 8-13; produces widths that V3WidthCommit asserts.

**18. `V3WidthCommit::widthCommit` (L221)** | V3WidthCommit 647 | Final width pass: removes `$signed/$unsigned` casts (AstSigned/AstUnsigned), sets `widthMin == width` on every node (committing), converts `AstNodeDType` refs to concrete dtypes, flattens typedef chains/REFDTYPE to the underlying dtype. After it: `assertDTypesResolved`, `widthMinUsage = MATCHES_WIDTH`. | `debugExitElab` | PORT (~350 lines; or built into IR construction: Carcilator IR can construct types already committed). | after 17.

### Phase B: Netlist transforms (passes 19-37)

**19. `V3LinkLevel::wrapTop` (L239)** (or `nonWrapTop` when `serializeOnly && !flatten`) | V3LinkLevel 389 | Creates a synthetic top module `$root` (AstModule named `TOP`) holding an instance of the real top and moves all packages/`$unit` under it, so all later passes can treat the design as one instance tree; handles top-level ports as inputs/outputs of the model. | none | PORT (~200 lines). | after 18.

**20. `V3Coverage::coverage` (L249)** | V3Coverage 1169 | Inserts COVERDECL / COVERINC for line, branch, toggle, expression, user (`cover property`) and FSM coverage points, with per-instance hierarchy names and `// verilator coverage_off` handling. | `coverageNonFsm()`; `--coverage-line/-toggle/-user/-expr(-max)/-max-width/-underscore/-per-instance/-merge-instances` | PORT (~700 lines), defer unless coverage is a stated goal (phase 3). | after 18.

**21. `V3Covergroup::covergroup` (L254)** | V3Covergroup 4642 (+ V3SchedCovergroup 191) | Lowers SV `covergroup` into class members, constructor, `sample()` method, coverpoint bins (value/range/transition/wildcard/cross/ignore/illegal), `option.*`, `get_coverage()`, plus scheduling hooks. | `useCovergroup`; `--coverage-max-bins`, `--coverage-max-real-bins` | PORT (~2,500 lines). Defer; rarely needed for RTL simulation. Slang parses covergroups (CovergroupType) so only lowering is needed. | after 18; classes.

**22. `V3RandSequence::randSequenceNetlist` (L257)** | V3RandSequence 653 | Converts `randsequence` productions into tasks with `__VrsBreak` flags, RandCase and JumpBlocks. | `useRandSequence` | PORT (~400), defer. | after 18.

**23. `V3Randomize::randomizeNetlist` (L260)** | V3Randomize 7290 | Implements `randomize()` / `std::randomize` / `rand_mode` / `constraint_mode`: generates `__Vrandwith` functions, constraint expression encodings for the runtime `VlRandomizer` solver (SMT-based, via external solver), `$urandom_range`, `srandom`, class member `rand`/`randc` handling, `with` inline constraints, `solve before`, dist. | `useRandomizeMethods` | PORT of the lowering (~3,000 lines) + a Rust runtime solver (separate recon). Defer (constrained random is verification, not RTL). | after 18, 21,22.

**24. `V3Const::constifyAllLive` (L264)** | V3Const 4879 | ConstVisitor with mode `PROC_LIVE`: only pushes constants upward (folds), but does NOT prune dead statements, so that usability checks (undriven, unused) can still run. | `fConstBeforeDfg` | PORT; the V3Const visitor is shared by all 11 invocations - see top-20. | after 18.

**25. `V3Undriven::undrivenAll` (L268)** | V3Undriven 925 (+ V3UndrivenCapture 198) | Per-variable, per-bit tracking of drivers and readers; warns UNDRIVEN, UNUSED, UNUSEDSIGNAL, UNUSEDPARAM, MULTIDRIVEN, ALWCOMBORDER; marks vars `isUsedClock`/`isUsedLoopIdx`; sets `Var.isSigUserRWPublic` etc. | warning flags | PORT (~500; lint only, DROP initially, but the "used clock"/"read" flags it sets must be recomputed by whichever pass needs them). | after 24.

**26. `V3AssertCommon::collectDefaultDisable`, `lowerSequenceEvents` (both in V3Assert.cpp/.h), `V3AssertNfa::assertNfaAll` (L272-274)** | V3Assert 1505 (hosting first two), V3AssertNfa 3626 | Collects `default disable iff`, lowers named-sequence events (`.triggered`, `.matched`), compiles multi-cycle SVA (sequences, repetition `[*]`, `##`, `throughout`, `intersect`, `first_match`, `within`, `until`, local variables) into NFA with explicit state registers and clocked always logic. | `--assert` (m_assert default true; `--no-assert` skips) | PORT (~2,500) for SVA subset, defer; simple immediate asserts first. Note: V3AssertProp has been removed upstream. | after 24; before AssertPre.

**27. `V3AssertPre::assertPreAll` (L277)** | V3AssertPre 1921 | Attaches clocks to assertions (explicit, default clocking, or inferred from context), substitutes property/sequence arguments, expands clocking blocks, resolves `$past`, `$rose`, `$fell`, `$stable`, `$changed`, `$sampled` into SAMPLED / delayed vars. | `--assert` | PORT (~1,200). | after 26.

**28. `V3Assert::assertAll` (L279)** | V3Assert 1505 | Final assertion lowering: immediate and simple concurrent assertions into `if (!cond) $error/$fatal` with message formatting, `$assertoff/$asserton`, `assume`, `cover`, `unique/priority` case/if violations, assertion control. | `--assert`, `--assert-case`, `--x-assign` | PORT (~900). | after 27.

**29. `V3Const::constifyAllLint` (L282)** | V3Const | Mode `PROC_V_WARN`: constant folding with lint warnings (UNOPTFLAT etc. no; mostly CMPCONST, WIDTH). | `fConstBeforeDfg` | PORT (same visitor; warn mode: DROP warnings). | after 28.

**30. `V3Fork::makeDynamicScopes`, `makeTasks` (L288-289)** | V3Fork 790 | Converts `fork ... join*` blocks to dynamic-scope classes (`__VDynScope`) capturing automatics and separate tasks per fork branch so they can run as coroutines. | `timing().isSetTrue()` | PORT (~500). Needed only with `--timing`. | after 29.

**31. `V3Begin::debeginAll` (L295)** | V3Begin 746 | Flattens named/unnamed BEGIN blocks: hoists block-local variables into the enclosing module/function with unique prefixed names (`blockname__DOT__var`), lifts `static` locals of functions to module-level vars (`staticsLifted`), lowers `for` initializers, dissolves AstBegin. Result: no AstBegin nodes. | none | PORT (~400). | after 30.

**32. `V3Tristate::tristateAll` (L300)** | V3Tristate 2591 | Resolves `inout`, `tri`, `wand/wor`, `z` assignments and pullups: creates `__en` (enable) and `__out` companion signals per tristate net, propagates from child to parent modules (inout ports split into in/out/oe), converts bidirectional pass gates. | none | PORT (~1,500). Important for correctness of pad-ring style designs; do after core. Slang provides net types and drivers (`NetSymbol::netType`, resolution functions) so net-type resolution info is free; the en/out lowering is ours. | after 31.

**33. `V3LiftExpr::liftExprAll` (L305)** | V3LiftExpr 542 | Lifts impure/call-containing sub-expressions out of conditionals, short-circuit operands, and `@(...)` into temporaries (`__VleImpure_N`, `__VleCall_N`) to retain evaluation order and enable timing/coroutine transforms. | none | PORT (~300). | after 31.

**34. `V3Unknown::unknownAll` (L310)** | V3Unknown 565 | Eliminates X/Z constants from non-tristate logic: replaces `x` with random-or-zero constants (per `--x-assign`, `--x-initial`), turns `casex/casez` wildcards into mask compares, handles `===`/`!==` against X, and guards division-by-zero and out-of-range selects with `$random`-style module globals (`__Vxrand`). Sets `constRemoveXs`. | `--x-assign {fast,0,1,unique}`, `--x-initial` | PORT (~300). | after 32.

**35. `V3Interface::interfaceAll` (L316)** | V3Interface 97 | Creates interface-reference variables needed by tracing and VPI. | `trace || vpi` | PORT (~60) or DROP (no VPI in Carcilator v1). | after 34.

**36. `V3Const::constifyAll` (L322)** | V3Const | Mode `PROC_V_EXPENSIVE` (full). | `fConstBeforeDfg` | PORT. | after 34.

**37. `V3Dead::deadifyDTypes` (L325)** | V3Dead | flags (F,T,F,F,T): prune unused dtypes and tasks. | none | PORT. | after 36.

### Phase C: Flattening and the heart of optimization (passes 38-74)

**38. `V3Inst::instAll` (L337)** | V3Inst 402 | Converts cell pin connections to explicit continuous assignments (`AssignW`) between port vars and parent expressions (with pin width adaptation, unpacked-array pins to elementwise, interface pins), and expands arrayed cell ports. | none | PORT (~250). | after 37.

**39. `V3Const::constifyAll` (L340)** | | | `fConstBeforeDfg` | PORT. | 

**40. `V3Scope::scopeAll`, then `V3LinkDot::linkDotScope` (L344-345)** | V3Scope 434 | Creates AstScope (one per instance of a module in the hierarchy, named e.g. `TOP.top.sub`) and AstVarScope for each var in each scope, copies/relinks functions per-scope, relinks VarRef to VarScope; `linkDotScope` re-resolves cross-module refs against scopes. After this, the IR is scope-based: VarRef point at VarScopes. | none | PORT (~400). | after 38. Scope creation uses cell hierarchy; Carcilator can walk slang's instance tree directly.

**41. `V3FsmDetect::detect` (L350)** | V3FsmDetect 2534 | Extracts FSM coverage structures (state var, transitions, arcs) with a V3Graph per block. | `coverageFsm()`; `--coverage-fsm-max-arcs` | PORT, defer (coverage only). | after 40.

**42. `V3Inline::inlineAll` (L353)** | V3Inline 755 | Inlines small modules (or those marked `/*verilator inline_module*/`) into parents based on cell count x instance count against `inlineMult` (default 2000; `-O3` unlimited); renames variables with hierarchy prefix `inst__DOT__var`; pin assigns become plain assigns; modules with public/hier-block/dpi/etc. aren't inlined. Result: far fewer scopes. | `fInline`, `--inline-mult`, pragmas `no_inline_module`/`inline_module` | PORT (~500). High value. | after 40.

**43. `V3Class::classAll` (L356)** | V3Class 292 | Moves AstClass into `AstClassPackage` modules and class methods to top-level functions in package scope; assigns class ids. | none | PORT (~250). | after 42.

**44. `V3Const::constifyAll`, `V3Dead::deadifyDTypesScoped` (L363-364)** | | flags (F,T,T,F,F) | none | PORT. |

**45. `V3Case::caseAll` (L371)** | V3Case 1298 | Converts CASE statements: wide-switch `case` into IF trees (by bit-testing, `fCaseTree`), parallel/small cases into C `switch` tables or lookup tables (`fCaseTable`, `fCaseDecoder`); handles casez/casex masks, unique/priority checks, full_case/parallel_case pragmas, and creates `_Vcase_*` temps. | `fCaseTree`, `fCaseTable`, `fCaseDecoder` | PORT (~800). | after 44.

**46. `V3Task::taskAll` (L376)** | V3Task 2581 | Inlines SV tasks/functions at call sites (or keeps them as CFunc), converts inputs/outputs/refs to variables, handles DPI import/export wrappers, recursion, automatic variables, and class methods (virtual dispatch left to C++/Rust). Creates AstCFunc for each kept function, AstCCall at call sites. Establishes: no FuncRef/TaskRef/Func/Task nodes remain; all callable code is CFunc. | `fInlineFuncs`, `fInlineFuncsEager` | PORT (~1,600). Rust emission of DPI = REPLACE (extern "C" / Rust fn). | after 45.

**47. `V3Name::nameAll` (L382)** | V3Name 180 | Adds `__PVT__` prefix to variable names that clash with C++ keywords/macros so generated identifiers are legal. | none | DROP (replaced by Rust identifier sanitization at emit, `r#` or `_` prefix; but one deterministic renamer is still needed). | after 46.

**48. `V3Unroll::unrollAll` (L385)** | V3Unroll 642 (+V3UnrollGen 317) | Unrolls constant-bound loops (AstLoop/AstWhile/for/foreach) up to `--unroll-count` (64) iterations or `--unroll-stmts` by simulating the loop with V3Simulate; handles LoopStmt+JumpBlock forms generated by LinkJump. | `--unroll-count`, `--unroll-stmts` | PORT (~600; depends on V3Simulate.h 1595 which is also reused by V3Const and V3Table). | after 46.

**49. `V3Slice::sliceAll` (L388)** | V3Slice 323 | Replaces whole-array / unpacked-array slice assignments (`a = b;` for unpacked arrays) with per-element AssignW/Assign; limit `fSliceElementLimit` (256). | `fSlice`, `--fslice-element-limit` | PORT (~200). | after 48.

**50. `V3Const::constifyAll` (L391)** | | | `fConstBeforeDfg` | PORT |

**51. `V3Active::activeAll` (L395)** | V3Active 834 | Wraps every always/assign/initial/final in an AstActive node under an AstSenTree (IACTIVE, SACTIVE, combo, clocked); converts `always_comb` / `@*` / continuous assigns to combinational senses; converts clocked-looking logic with no edge to combinational where legal; creates the `__VactTriggered`-independent logic (pre-Sched) classification. | none | PORT (~550). | after 50.

**52. `V3Decompose::decomposeAll` (L398)** | V3Decompose 1407 | Three phases (Record, Decision, Rewrite) over "places": splits unpacked arrays (`fDecomposeUnpacked`) and packed structs/vectors (`fDecomposePacked`) into per-element/per-field variables when accessed only with constant indices. | `fDecompose` (aka `fDecomposePacked`/`fDecomposeUnpacked`) | PORT (~900). | after 51.

**53. `V3BitBlast::bitBlastAll` (L401)** | V3BitBlast 499 | Splits packed variables into bit-range fragments when different bits are driven by different always blocks (so ordering/graph sees the true dependencies). | `fBitblast` | PORT (~350). | after 52.

**54. `V3Life::lifeAll` (L403)** | V3Life 527 (+V3Cfg 322+571, V3CfgBuilder 247, V3CfgLiveVariables 206) | Dead-assignment removal and copy/constant propagation in straight-line code using a lifetime map; replaces V3Cfg-based liveness for locals. | `fLife` | PORT (~500 + CFG ~600). | after 53.

**55. `V3Table::tableAll` (L408)** | V3Table 426 | Converts combinational logic with <=~10 input bits and few outputs into lookup tables (const arrays) evaluated at build time via V3Simulate. | `!lintOnly && fTable` | PORT (~350). | after 54.

**56. `V3Const::constifyAll`, `V3Dead::deadifyDTypesScoped` (L412-413)** | | | `fConstBeforeDfg` | PORT |

**57. `V3Split::splitAll` (L417)** | V3Split 467 | Splits large always blocks into independent smaller blocks based on a per-block statement dependency graph (reorder graph) so scheduling is finer-grained; also splits over-large procedures (`SplitVar` pragmas separate: V3SplitVar, not in the process() list but invoked via LinkDot). | `fSplit` | PORT (~400). | after 56.

**58. `V3TraceDecl::traceDeclAll` (L420)** | V3TraceDecl 1037 | Creates trace-declaration functions (`traceInitSub`) with VCD/FST hierarchy for every traced signal (`AstTraceDecl`). | `trace` | PORT (~700) or REPLACE with Rust VCD/FST writer decl. Defer. | after 57.

**59. `V3Force::forceAndAssignAll` (L428)** | V3Force 1630 | Implements `force/release/deassign/assign` with shadow vars `__VforceEn`, `__VforceVal`, `__VforceRHS` and re-evaluation logic; handles forced nets vs variables. | none | PORT (~1,100). | after 58.

**60. `V3DfgOptimizer::optimize` (L431)** | V3DfgOptimizer 216, V3Dfg 1016, V3Dfg.h 927, V3DfgPeephole 3508, V3DfgSynthesize 2104, V3DfgBreakCycles 1762, V3DfgPasses 518, V3DfgAstToDfg 328, V3DfgDfgToAst 343, V3DfgCse 385, V3DfgDecomposition 377, V3DfgRegularize 242, V3DfgColorSCCs 172, V3DfgPushDownSels 398, V3DfgVertices.h 668, V3DfgContext.h 437, V3DfgCache.h 322, V3DfgDataType.h 235, V3DfgPeepholePatterns.h 219 (total approx 13.3k) | Builds a DfgGraph (dataflow graph of word-level vertices, Pearce-based SCC) from combinational logic, optimizes it, converts back to AST. Sequence: markExternallyReferencedVariables (user1 bit-field) -> astToDfg -> removeUnobservable -> synthesize (DfgLogic to primitive vertices; handles if/case/for in always_comb) -> extractCyclicComponents + breakCycles + merge -> splitIntoComponents -> per component: removeSelects, inlineVars, cse0, binToOneHot, peephole (rule set, `-fno-dfg-peephole-<name>`), pushDownSels (Pearce-Kelly dynamic topological sort), cse1 -> mergeGraphs -> regularize -> dfgToAst -> removeNeverActives -> `DfgDataType::reset`. | `fDfg`, `fDfgPeephole`, `fDfgPushDownSels`, `-fdfg-synthesize-all`, `-fdfg-peephole-<n>` | PORT (13.3k C++ => ~8,000 Rust lines). Largest single family; DfgGraph is its own arena graph with typed vertices, NOT V3Graph. Defer to phase 3; the pipeline is correct without it (Gate+Order still work), at lower speed. | after 59.

**61. `V3Gate::gateAll` (L436)** | V3Gate 1345 | Builds a whole-netlist V3Graph of logic and var vertices; substitutes single-use wires into their consumers (`fGate`), removes redundant buffers/assigns, dedupes equivalent logic (`fDedupe` via V3DupFinder), applies `fAssemble`; otherwise prints a v3info message. | `fGate`, `fDedupe`, `fAssemble`, `fAcycSimp` | PORT (~900). | after 60.

**62. `V3CoverageJoin::coverageJoin` (L445)** | V3CoverageJoin 121 | Merges identical coverage points (same hash). | `coverageNonFsm()` | PORT (~100). | after 61.

**63. `V3Const::constifyAll`, `V3Dead::deadifyAllScoped` (L448-449)** | | flags (T,T,T,T,T) | none | PORT |

**64. `V3Reorder::reorderAll` (L452)** | V3Reorder 552 | Within a block, reorders NBA/blocking assignments using a dependency graph so that shadow variables for delayed assignment are not needed. | `fReorder` | PORT (~400). | after 63.

**65. `V3Timing::timingAll` (L459)** | V3Timing 1578 (+V3SchedTiming 582) | Two visitors: TimingSuspendableVisitor (marks suspendable/needs-process functions, propagating through calls) and TimingControlVisitor (delay becomes CAwait on a `VlDelayScheduler`, event control becomes a trigger scheduler, `wait` becomes a loop). Converts procs to coroutines (C++20 `co_await`). | `timing().isSetTrue()` (`--timing`) | PORT analysis (~700) + REPLACE coroutine emission: Rust `async`/generators are not stable for this use; plan a state-machine lowering or hand-rolled `Future`/stackful design (separate decision). Defer. | after 64.

**66. `V3Delayed::delayedAll` (L464)** | V3Delayed 1478 | Converts non-blocking assignments into one of several schemes (shadow variable `__Vdly`, VlDelayedArray queue for unpacked arrays, `__Vdlyvset` set flags for partial updates, commit in the NBA region), in 3 steps: gather, chooseScheme, convert. | none | PORT (~900). | after 65.

**67. `V3ActiveTop::activeTopAll` (L469)** | V3ActiveTop 154 | Moves SenTrees from scopes to the single global TopScope's set so triggers are shared. | none | PORT (~100). | after 66.

**68. `V3Sampled::sampledAll` (L472)** | V3Sampled 141 | Removes AstSampled by creating `__Vsampled` shadow copies of sampled values at the Preponed region. | `hasSampled` | PORT (~100). | after 67.

**69. `V3Sched::schedule`, `V3Sched::transformForks` (L477-478)** | V3Sched 1051 (+Sched.h 554), V3SchedTrigger 1068, V3SchedTiming 582, V3SchedAcyclic 527, V3SchedPartition 434, V3SchedReplicate 313, V3SchedCovergroup 191, V3SchedVirtIface 182, V3SchedUtil 227 = 5,129 + V3Order family below | See section 2. Builds the `_eval` structure: static/initial/final functions, settle (`stl`), input-combo (`ico`), `act`, `nba`, `obs`, `react` regions with trigger vectors, postponed, and the `_eval` function that the runtime VerilatedEvalLoop (evalIco/evalAct/evalNba in verilated.cpp) drives. The loops themselves are NOT generated; they live in the runtime. | none (always) | PORT (~3,500) | after 68.

**70. `V3Clock::clockAll` (L481)** | V3Clock 113 | Historic post-schedule rewrites (clock-gate related cleanup). | none | PORT (~80). | after 69.

**71. `V3Const::constifyAll`, `V3Life::lifeAll` (L487-488)** | | `fLife` | PORT |

**72. `V3LifePost::lifepostAll` (L491)** | V3LifePost 364 | Removes the NBA shadow variable `d` where a `q = d` copy follows (post-delayed-assignment elimination). | `fLifePost` | PORT (~250). | after 71.

**73. `V3Const::constifyAll`, `V3Dead::deadifyAllScoped` (L494-495)** | | | PORT |

**74. `V3Trace::traceAll` (L501)** | V3Trace 1345 | Builds graph of CFunc/CCall/VarRef/TraceDecl, computes activity flags, partitions trace into full/change functions with code numbering. | `trace` | PORT/REPLACE (~900), defer. | after 73.

### Phase D: Module-level optimizations (passes 75-78); `assertScoped(false)` precedes

**75. `V3DepthBlock::depthBlockAll` (L511)** | V3DepthBlock 121 | Splits deeply nested blocks into sub-functions to avoid compiler nesting limits. | `!lintOnly && compLimitBlocks>0` (default 0 = off) | DROP (rustc has no such nesting limit in practice; keep stub). 

**76. `V3Localize::localizeAll` (L518)** | V3Localize 245 | Converts module-level temp variables used by only one function into function-local variables. | `fLocalize` | PORT (~200). Matters for Rust codegen (locals live in registers).

**77. `V3Descope::descopeAll` (L521)** | V3Descope 318 | Removes AstScope: scope-qualified references become `vlSelf->__PVT__x` or `vlSelf->inst->x` pointer-paths; converts CFuncs in scopes to module-level functions, with `this` params. REPLACE for Rust: ownership structure (struct fields vs `Rc/Box`/index handles) is a design decision. | none | REPLACE/PORT (~300).

**78. `V3Combine::combineAll` (L524)** | V3Combine 240 | Deduplicates identical CFuncs (hash with V3Hasher+V3DupFinder, replacing calls) and merges identical statements. | `fCombine` | PORT (~250).

### Phase E: Generation (passes 79-99)

**79. `V3FuncOpt::funcOptAll` (L533)** | V3FuncOpt 397 | Splits concatenations at word boundaries and balances concatenation trees. | `fFunc*` (`fFuncSplitCat`, `fFuncBalanceCat`) | PORT (~250).

**80. `V3Const::constifyAll`, `V3Dead::deadifyAll` (L536-537)** | | | PORT |

**81. `V3AstPatterns::dumpAll` (L539)** | | | `dumpAstPatterns` | DROP (debug).

**82.** `widthMinUsage = VERILOG_WIDTH` (L543): a mode switch for the width-invariant checker in V3Broken. PORT as an assertion mode (or DROP).

**83. `V3Clean::cleanAll` (L547)** | V3Clean 361 | Inserts AstCCast/"clean" so every expression of non-native width is masked to its declared bits (i.e., results are 32, 64, or N*32-bit clean). | none | REPLACE: Rust integer widths u8/u16/u32/u64/u128 + wide arrays; the masking rule set must be re-derived, but the pass's `isClean`/`cleanOut` analysis is a ~250-line port.

**84. `V3Premit::premitAll` (L550)** | V3Premit 543 | Creates temporaries for wide operators' operands and deep expressions (C++ expression-depth limit) and display autoflush. | none | PORT (~300).

**85. `V3Expand::expandAll` (L555)** | V3Expand 1306 | Expands wide (>64-bit) operators (assign, concat, replicate, shifts, extract, bitwise) into per-word WORDSEL operations; also expands narrow concat/extract. | `!lintOnly && fExpand` | PORT (~900), depends on Rust word model (u32 words as in VlWide<N>, or u64 words).

**86. `V3Const::constifyCpp`, `V3Subst::substituteAll` (L561-562)** | V3Subst 468 | Substitutes WORDSEL temp assignments (expression forwarding) within blocks, removes dead temps. constifyCpp = mode `PROC_CPP`, the C++-specific folding. | `fSubst` | PORT (~350).

**87. `constifyCpp`, `deadifyAll` (L567-568)** | | `fSubstConst` | PORT |

**88. `V3MergeCond::mergeAll` (L574)** | V3MergeCond 959 | Merges consecutive conditionals `if(c) A; if(c) B;` into `if(c){A;B;}` with code motion past independent statements, and ternaries into ifs. | `fMergeCond`, `fMergeCondMotion` | PORT (~700).

**89. `V3Reloop::reloopAll` (L580)** | V3Reloop 266 | Converts series of similar assignments with consecutive constant indexes into loops (`__Vilp` index var). | `fReloop` | PORT (~200).

**90. `V3InlineCFuncs::inlineAll` (L587)** | V3InlineCFuncs 502 | Inlines small CFuncs into call sites. Product threshold `inlineCFuncsProduct`=200, size `inlineCFuncs`=20. | `fInlineCFuncs` | PORT (~350); partially redundant with rustc/LLVM inlining (can DROP initially).

**91. `V3Depth::depthAll` (L592)** | V3Depth 153 | Moves deep expressions out into temporaries to limit expression nesting. | none | DROP for Rust (compLimitParens is a C++ compiler limit) or keep minimal.

**92. `V3Branch::branchAll` (L595)** | V3Branch 80 | Adds branch-likelihood hints (`VL_LIKELY/UNLIKELY`) and moves unlikely branches to separate functions. | none | REPLACE (`#[cold]`, `std::hint` / `likely()` shims).

**93. `V3Cast::castAll` (L599)** | V3Cast 280 | Decides where explicit C casts are needed (CCast insertion). | none | REPLACE (Rust requires explicit `as`; this pass becomes mandatory and must be exhaustive).

**94. `V3CCtors::cctorsAll` (L604)** | V3CCtors 291 | Creates `_ctor_var_reset`, `_configure_coverage`, ... CFuncs, from AstCReset/var init. | none | REPLACE (Rust `new()`/`Default`).

**95. `V3ExecGraph::implement` (L611)** | V3ExecGraph 1314 (+V3OrderMTask* below) | Generates thread-pool code for MTask graph: dependency counts, scheduling per-thread execution, `ExecMTask` CFuncs, profiling, `--threads`. | `mtasks()` (`--threads` > 1) | PORT/REPLACE (~900) in phase 4 (multithreading). Default single-thread.

**96. `V3Common::commonAll` (L617)** | V3Common 349 | Creates common functions: `toString`, `debug dump`, `_vl_debug_print_title`, `VlClass` helper methods, and `final` closing. | none | REPLACE (Rust `Debug`/`Display`/`Clone` derives).

**97. `V3VariableOrder::orderAll` (L620)** | V3VariableOrder 268 | Orders members in model class by writer MTask set and size (cache-line aligned) to reduce false sharing. | none | PORT/REPLACE (~200); trivial single-thread (size ordering for padding).

**98. `V3CUse::cUseAll` (L623)** | V3CUse 125 | Computes `#include` / forward declarations for classes used by modules. | none | DROP (Rust `use`s are generated by the emitter / module system).

**99. `currentHierBlockCost` (L627)** | | `libCreate` | DROP.

### Phase F: Emit (gated by `!lintOnly && !serializeOnly && !dpiHdrOnly`)

| step | call | files (LOC) | class |
|---|---|---|---|
| E1 | `V3EmitC::emitcInlines` (L639) | V3EmitCInlines 66 | REPLACE |
| E2 | `emitcSyms` | V3EmitCSyms 2034 (symbol table, scope name maps for VPI/DPI, `_Syms` class) | REPLACE (~800: simplified; no VPI initially; DPI scopes) |
| E3 | `emitcConstPool` | V3EmitCConstPool 120 + V3ConstPool 149 | REPLACE (Rust `static` arrays) |
| E4 | `emitcExecGraph` | V3EmitCExecGraph 132 | REPLACE (with #95) |
| E5 | `emitcModel` | V3EmitCModel 797 (top-level `Vtop` API: eval, trace, final, etc.) | REPLACE (~500) |
| E6 | `emitcPch` | V3EmitCPch 78 | DROP |
| E7 | `emitcHeaders` | V3EmitCHeaders 802 | REPLACE (struct defs) |
| E8 | `emitcImp` (L655) | V3EmitCImp 995 + V3EmitCFunc.cpp 664 + V3EmitCFunc.h 1939 + V3EmitCBase 417 | REPLACE (core expression/statement emitter; ~2,500 Rust lines) |
| E9 | `emitSerialized` / `emitJson` | V3Ast serialize | DROP (or keep JSON dump for tests) |
| E10 | `V3ProtectLib::protect` | V3ProtectLib 633 | DROP (`--protect-lib` encrypted libs) |
| E11 | `V3EmitV::emitvFiles` | V3EmitV 1469 | DROP (Verilog re-emit; debug `--debug-emitv`; keep only a small AST printer) |
| E12 | `V3EmitCMain::emit` | V3EmitCMain 186 | REPLACE (generated `main.rs` when `--main`) |
| E13 | `V3EmitMkJson::emit`, `V3EmitMk::emitmk` | V3EmitMkJson 186, V3EmitMk 990 | DROP (replace with Cargo manifest/build.rs emission, ~150) |
| E14 | `V3Stats` calls | V3Stats 160 | PORT (~120) |

### Support infrastructure (not "passes" but called by process())
- `V3Stats::statsStageAll` at "Link", "PreOrder", "Scoped", "WroteAll".
- `v3Global.checkTree()` and `V3Broken::brokenAll` (469 lines) between passes: invariant verifiers; PORT as debug assertions.
- `V3Error::abortIfErrors()`.

---------------------------------------------------------------------

## 2. Scheduling subsystem detail (pass 69)

`V3Sched::schedule()` (V3Sched.cpp L787-1049) sub-steps, in order:
1. `makeVirtIfaceTriggers` / `makeCovergroupRefBindings` / `prepareTiming` (V3SchedVirtIface 182, V3SchedCovergroup 191, V3SchedTiming 582).
2. `gatherLogicClasses`: classify AstActive content into static, initial, final, comb, clocked(hybrid), settle, NBA-driven.
3. `createStatic` / `createInitial` / `createFinal` functions.
4. `breakCycles` (V3SchedAcyclic 527): break combinational loops via Tarjan SCC / feedback arc selection; creates "hybrid" logic with explicit clock-less triggers. Option `fAcycSimp`.
5. `createSettle` (the `stl` region: initial combinational settling with its own trigger set).
6. `partition` (V3SchedPartition 434): split logic into pre / act / nba (plus obs / react for program/Reactive regions) using a dependency graph.
7. `replicateLogic` (V3SchedReplicate 313): copy combinational logic that feeds clocked logic into ico / act / nba / obs / react regions.
8. `createIcoRegion` (input-combinational).
9. `TriggerKit::create` (V3SchedTrigger 1068): build `__VactTriggered`/`__VnbaTriggered` vectors, `__Vtrigprevexpr*` previous-value shadows (V3SenExprBuilder.h 388), trigger-computation functions, extra triggers (DPI export, virtual interface).
10. `V3Order::order` for each of act, nba, obs, react (Section 3). Only nba uses mtasks.
11. `createPostponed`.
12. `createEval` (`_eval`, `_eval_nba`, `_eval_act`, `_eval_triggers__act`, ...).
13. timing ready / beforeTrigVisitor.
14. trigger accumulator copy loop (`__VactTriggered |=`).
15. cleanup.
Regions: ico, act (with inact), nba, obs, react, postponed, plus stl. The convergence loops live in the runtime (`VerilatedEvalLoop`), so the Carcilator runtime must provide an equivalent (separate recon).

## 3. V3Order subsystem (called by Sched)

| File | LOC | Role |
|---|---|---|
| V3Order.cpp | 165 | Driver: `orderSequentially`/`orderParallel`, `V3Order::order(netlist, ...)` |
| V3OrderGraphBuilder.cpp | 463 | Builds OrderGraph: logic vertices (OrderLogicVertex), var vertices (OrderVarVertex: stable, pre, post, pordered), edges with weights, cutable flags. Handles clocked logic pre/post edges, `isolate_assignments`, and `inputs/outputs` of each logic. |
| V3OrderGraph.h | 359 | Vertex/edge class defs (V3GraphVertex subclasses). |
| V3OrderProcessDomains.cpp | 127 | Assigns each logic vertex its SenTree "domain" and hybrid-sensitivity. |
| V3OrderMoveGraph.cpp | 198 (+ h) | MoveGraph: per-logic-vertex nodes, with pending-dependency counts; `V3GraphStream`-style ordering with domain/scope-aware priority. |
| V3OrderSerial.cpp | 70 | Serial ordering: emit logic in move-graph order into CFuncs, per-domain-scope grouping (`OrderSerial`). |
| V3OrderParallel.cpp | 328 | Parallel entry: MTask graph creation. |
| V3OrderMTaskGraph.cpp | 520 | MTaskGraph, critical-path computation, cost model (V3InstrCount 348). |
| V3OrderMTaskContraction.cpp | 668 | Edge-contraction coarsening of MTasks using Sarkar-style merge heuristics, bounded by `--threads-max-mtasks`. |
| V3OrderMTaskFixHazards.cpp | 359 | Resolves data hazards between MTasks. |
Total about 3,500 lines; serial path ~1,100 C++ -> ~900 Rust; parallel path ~1,900 C++ is phase 4.

Dependencies: V3Graph (cycle breaking `V3GraphAcyc`, `V3GraphAlg` SCC/topo), V3SenTree, the Active/Sched invariants (every logic lives in an AstActive with SenTree), and V3Hasher for MTask dedupe.

---------------------------------------------------------------------

## 4. Phase / dependency diagram

```
 [files]--readFiles-->[PREPROC V3PreProc 1816]-->[LEX/PARSE verilog.l 1255 + verilog.y 8666 + V3ParseImp 970]
                                     |   (ALL REPLACED BY slang: SourceManager+Parser+Compilation)
                                     v
 [V3LinkCells 991: modules, levels]  ---------------------------+
                                     v                           |
 ELAB (all SUBSUMED-BY-SLANG, with residual lowering):
  LinkLevel.sort -> LinkParse -> LinkDot.primary -> LinkResolve -> LinkLValue -> LinkJump -> LinkInc
        -> Param (+LinkDot.paramed, finalizeDeferred, LinkWith, IfaceCapture) -> Dead.modules
        -> Udp -> [Hierarchical: DROP] -> Width(+WidthSel) -> WidthCommit
                                     |
                                     v    "IR construction boundary: Carcilator IR built from slang here"
 NETLIST LOWERING:
  wrapTop -> Coverage -> Covergroup -> RandSequence -> Randomize -> Const(Live) -> Undriven
        -> Assert{Common,Nfa,Pre,Assert} -> Const(Lint) -> Fork -> Begin -> Tristate -> LiftExpr
        -> Unknown -> Interface -> Const -> Dead.dtypes
                                     |
 FLATTEN:
  Inst -> Const -> Scope(+LinkDot.scope) -> FsmDetect -> Inline -> Class -> Const/Dead
        -> Case -> Task -> Name -> Unroll -> Slice -> Const
                                     |
 SCOPED OPT:
  Active -> Decompose -> BitBlast -> Life -> Table -> Const/Dead -> Split -> TraceDecl -> Force
        -> DfgOptimizer -> Gate -> CoverageJoin -> Const/Dead -> Reorder
                                     |
 SCHEDULE:
  Timing -> Delayed -> ActiveTop -> Sampled -> Sched.schedule{ breakCycles, partition, replicate,
        TriggerKit, Order{GraphBuilder,ProcessDomains,MoveGraph,Serial|Parallel(MTask)},
        createEval } -> Sched.transformForks -> Clock -> Const/Life -> LifePost -> Const/Dead -> Trace
                                     |
 MODULE OPT:  DepthBlock -> Localize -> Descope -> Combine
                                     |
 GENERATION:  FuncOpt -> Const/Dead -> Clean -> Premit -> Expand -> Const/Subst -> Const/Dead
        -> MergeCond -> Reloop -> InlineCFuncs -> Depth -> Branch -> Cast -> CCtors
        -> ExecGraph.implement -> Common -> VariableOrder -> CUse
                                     |
 EMIT:  EmitC{Inlines,Syms,ConstPool,ExecGraph,Model,Pch,Headers,Imp} + EmitCMain + EmitMk*  ==> REPLACE (emit Rust + Cargo)
```

Key hard dependencies:
- Width -> WidthCommit -> everything (every later pass assumes `dtypep` set, `width==widthMin`).
- LinkJump -> Unroll/Life/Task/Timing (they pattern-match JumpBlock/Loop forms).
- Begin -> Task -> Scope: Begin flattens names/vars that Scope and Task need as members.
- Scope -> {Inline (reverse: Inline requires Scope-less modules? No: Inline runs after Scope, working on scopes)} -> Active -> Sched. Active must precede Delayed/Sched (all logic in AstActive).
- Delayed precedes Sched (NBAs are converted before ordering); LifePost follows Sched (needs ordering to know `q=d` copy sits right after).
- Timing precedes Delayed (coroutine suspension affects NBA conversion) and Sched.
- Descope after Combine/Localize? No: Localize -> Descope -> Combine; Combine after Descope so identical code from different scopes has identical (scope-free) form.
- Expand -> Subst -> MergeCond -> Reloop: operate on WORDSEL form; Clean before Expand.
- Cast last among expression transforms because it depends on final widths.
- Common/VariableOrder/CUse last before emit.

---------------------------------------------------------------------

## 5. Top 20 passes by size and complexity, with Rust effort estimates

Estimates are Rust lines (not including tests); ratio about 0.6-0.8x C++ for pure logic since Rust visitors/patterns are terser, 1.0-1.2x where the C++ relies on mutate-in-place pointer graphs and we must fight the borrow checker (arena + index IR). Slang-subsumed passes are costed by RESIDUAL only.

| rank | pass | C++ LOC | est. Rust LOC | notes |
|---|---|---|---|---|
| 1 | V3Width (+Sel, Commit) | 12,752 | 2,200 (residual) | slang does typing; residual is explicit extend/extract/redor insertion, widthMin, select normalization |
| 2 | V3LinkDot (+IfaceCapture) | 7,395 | 600 (residual) | XMR repr, port/modport lowering |
| 3 | V3Randomize | 7,290 | 3,000 | + solver runtime; defer |
| 4 | V3Covergroup | 4,642 | 2,500 | defer |
| 5 | V3Const (11 invocations) | 4,879 | 3,500 | The workhorse: ~600 tree-rewrite rules via macro-defined patterns (`TREEOP`), bit-op-tree optimizer, and V3Simulate-based folding. Needs a Rust rewrite-rule DSL (declarative macro or small generated matcher). Plus V3Number 2,884+876 -> ~1,800 for 4-state arbitrary-width arithmetic (or use slang's `SVInt`). |
| 6 | V3Param | 3,997 | 700 (residual) | slang does the real work |
| 7 | V3AssertNfa | 3,626 | 2,500 | defer subset |
| 8 | V3DFG family (13.3k) | 13,300 | 8,000 | phase 3; arena graph with typed vertices |
| 9 | V3Tristate | 2,591 | 1,500 | |
| 10 | V3Task | 2,581 | 1,600 | |
| 11 | V3FsmDetect | 2,534 | 1,400 | coverage only; defer |
| 12 | V3AssertPre + V3Assert | 3,426 | 2,100 | |
| 13 | V3Sched family | 5,129 | 3,500 | core |
| 14 | V3Order family | 3,500 | 2,500 (serial 900 + parallel 1,600) | core |
| 15 | V3Timing | 1,578 (+582) | 1,500 incl. Rust async decision | |
| 16 | V3Delayed | 1,478 | 900 | core |
| 17 | V3Decompose | 1,407 | 900 | |
| 18 | V3Gate | 1,345 | 900 | |
| 19 | V3Expand | 1,306 | 900 | |
| 20 | V3Force | 1,630 | 1,100 | |
Honourable mentions: V3Case 1,298 (800), V3Trace 1,345 + TraceDecl 1,037 (1,500), V3ExecGraph 1,314 (900), V3MergeCond 959 (700), V3LinkParse 1,674 (400 residual), V3Coverage 1,169 (700).

Aggregate estimates (Rust lines):
- Core single-thread RTL (no timing, no coverage, no assertions beyond immediate, no DFG, no trace): LinkJump/LinkInc residual ~800, Width residual ~2,200, Begin/Inst/Scope/Inline/Class/Case/Task/Unroll/Slice/Active/Decompose/BitBlast/Life+Cfg/Table/Split/Gate/Reorder/Delayed/ActiveTop/Sampled/Sched/Order/LifePost/Localize/Descope/Combine/FuncOpt/Clean/Premit/Expand/Subst/MergeCond/Reloop/Cast ~ 17,000, V3Const+Number ~5,300, infrastructure (Graph, Hasher, DupFinder, Simulate, ConstPool, Stats, Broken) ~4,500, emit-Rust ~4,500. Total about 35k Rust lines for core.
- Full feature parity (timing, DFG, assertions, coverage, trace, randomize, covergroup, tristate, force, MTasks): roughly +30k.

---------------------------------------------------------------------

## 6. SUBSUMED-BY-SLANG detail: what slang gives, what residual remains

| Verilator component | slang provides | Residual for Carcilator |
|---|---|---|
| V3PreProc (1816), verilog.l/.y (9921), V3ParseImp (970), V3ParseGrammar/Lex | Preprocessor (macros, `include, `ifdef, `define, `line, `pragma, protect/encryption), full SV-2023 lexer+parser, syntax tree, source manager with locations | Map Verilator-only syntax: `/*verilator ... */` metacomments and `// verilator` comments (slang preserves trivia/comments; parse them), `.vlt` control file (V3Control 1140: waiver, lint_off, public, inline, hier_block, tracing_off, coverage_off, profile_data, `-y` libraries) -> implement in Rust as an overlay keyed by symbol path; `` `verilator_config``; options `-D`, `-I`, `-y`, `+libext`, `-v` mapped to slang driver options. |
| V3LinkCells (991) | Compilation: instance tree, top-module selection, library resolution (`--top-module`), unknown module detection | Module level order, `--bbox-unsup`/`--bbox-sys` black-boxing, `--lib-create` n/a |
| V3LinkParse / V3LinkResolve | Resolved & typed AST | Metacomment attrs; SelBit/Sel normalization; `@*` sensitivity; file-op argument lowering |
| V3LinkDot | Name binding, scopes, packages, imports, classes, modports, XMRs, interface ports, generate scopes | XMR representation; interface-port flattening (Verilator turns interface instances into modules/cells with pins; Carcilator must decide: flatten interface instance into parent signals, matching V3Inline/V3Scope behavior); IMPLICIT net diagnostics |
| V3LinkLValue | Lvalue checking diagnostics; each `AssignmentExpression` has left/right | Set access mode (WR/RD/RW) on emitted var refs: done at IR construction |
| V3LinkJump | Typed statements incl. `return`, `break`, `continue`, `disable` w/ resolved target | Lowering into IR loop/jump nodes; implicit return var; FOR to WHILE |
| V3LinkInc | Typed `UnaryExpression{Preincrement...}`/compound assign | Lowered into temps + statements |
| V3Param | Parameter evaluation, defparam, generate if/for/case unrolling, type params, instance array expansion (`InstanceArraySymbol`), canonical bodies | Module-per-body mapping, array-instance flattening, `-G` overrides |
| V3Width / WidthSel | Types, widths, signedness, 4-state, conversions (including propagated-width ConversionExpressions), constant folding of params, element/range select typing | Explicit Extend/Extract/RedOr insertion; widthMin; select offset normalization; pattern/streaming/struct/array method lowering; real/int rounding; condition coercion; Verilator warnings optionally |
| V3Dead (modules part) | Uninstantiated modules don't appear in the elaborated tree | package/class/function pruning variants remain PORT |
| V3Udp | `PrimitiveSymbol` table rows | Lowering to always blocks |
| V3Undriven (lint) | `AnalysisManager`/driver tracking (slang's `DriverTracker`/`ValueDriver`: multi-driver, always_comb/always_ff violation diagnostics) | UNUSED/UNDRIVEN lint (optional), flag recomputation |
| V3Number | slang `SVInt` (4-state arbitrary width, signed, arithmetic, ops, reductions), `ConstantValue` | Wrapper for: string/real forms, width-limited ops used by V3Const, and Verilator-specific op semantics (`opPow`, shifts with X, `$clog2`) ; ~600 lines |

---------------------------------------------------------------------

## 7. Key global data structures and Rust-idiom mapping

| Structure | What it is (C++) | Used by | Rust mapping |
|---|---|---|---|
| AstNode / VNVisitor (V3Ast.h 1765 + V3AstNode*.h ~17k, astgen-generated) | Intrusive tree: op1p..op4p child owners, nextp/backp sibling lists, `dtypep`, `fileline`, `m_user1..4` + counts; ~700 node classes generated by `astgen` from the `@astgen` annotations; VNVisitor with `visit(AstFoo*)` overloads dispatching by RTTI/enum; `VL_RESTORER`; `pushDeletep` deferred delete via VNDeleter. | all passes | Arena-backed IR: `struct Netlist { nodes: Vec<Node> }`, `NodeId(u32)`; node kinds as `enum NodeKind` + per-kind payload struct, children as `SmallVec<[NodeId;4]>` or named fields; sibling lists as `Vec<NodeId>` (statement lists) with `ListId`. Use macro/codegen (build.rs reading a `ast.def` or a `macro_rules!` table) to mimic astgen. Visitor: `trait Visitor { fn visit_<kind>(&mut self, ...) }` with a default `iterate_children`, generated by macro. Mutating visitors take `&mut Netlist` plus ids (index-based edits sidestep the borrow checker); deferred deletion = `pending_delete: Vec<NodeId>` + `gc()` at pass end (free-list reuse). |
| AstUser1..4InUse (V3Ast.h:150-300; V3AstUserAllocator.h 119) | Per-node scratch slots with generation counters: `VNUserNInUse` RAII guard bumps `s_userCntGbl` so all nodes' stale values read as nullptr (O(1) clear). There are 4 slots (user1..user4; the "5" in the task statement is nonexistent in this master - verify: user1..4 only; `AstUserAllocatorBase` static_assert N in [1,4]). Nested use of the same slot asserts. `AstUser1Allocator<NodeT, DataT>` wraps with a deque<DataT> so userp points to lazily-allocated per-node data. | most passes (documented in NODE STATE header) | `SideTable<T>`: `Vec<(u32 gen, T)>` or `Vec<Option<T>>` indexed by NodeId, owned by the pass (a local variable, NOT global). Generation-counter trick unnecessary; allocate per pass (`vec![T::default(); n]`) or use a reusable `NodeMap<T>` with epoch for O(1) clear in hot passes (V3Const, V3Hasher). Borrow rule: side tables are separate from the arena so `&mut` to both coexist. Replace "user4 = hash" in V3Hasher with its own `Vec<Hash>`. |
| V3Graph / V3GraphVertex / V3GraphEdge / V3GraphAlg / V3GraphAcyc / V3GraphStream / V3GraphPathChecker (V3Graph.cpp 375 + .h 492; Alg 614; Acyc 564; Stream.h 290; PathChecker 152) | Intrusive doubly-linked lists of vertices and edges with weight/cutable; algorithms: strongly connected components (Tarjan), acyclic feedback-edge selection (`acyclic()` with weight-based cutting, `m_fAcycSimp`), topological ranking (`rank`, `rankMinimize`), dominators-ish `subtreeLoops`, `removeRedundantEdges`, stream iteration (`GraphStream` with ordering predicate), dump to dot, reachability (`GraphPathChecker` with per-vertex generation). Subclassed: OrderGraph, MTaskGraph, ReorderGraph, SplitGraph, GateGraph, TraceGraph, FSM graph, HierGraph, V3SchedAcyclic. | Order, Gate, Reorder, Split, Trace, Sched, Hier, FsmDetect | Use `petgraph::StableGraph` or own `Graph<V, E>` with `Vec<Vertex>`, `Vec<Edge>` and `u32` ids (ordering determinism matters: Verilator uses insertion order and sort-by-user-comparators; avoid HashMap iteration order; petgraph's StableGraph is deterministic by index). Port `V3GraphAlg` family by hand (acyclic, rank, SCC) because the cut-selection heuristics affect output order; subclasses become generic `Graph<N,E>` with enum payloads. |
| V3Hasher (599) | Computes structural hash of AstNode subtrees (node type, dtype, selected fields, children), caching in user4; `uncachedHash`, `rehash`. | DupFinder, Combine, Gate, Const(bit-op-tree), CoverageJoin, Dfg cse | `trait HashNode`, derive structural `Hash` on IR kinds + a `StructuralHasher` visitor using `rustc_hash::FxHasher`/`ahash` seeded with a FIXED seed for determinism. Cache in `SideTable<u64>`. Must exclude fileline and cosmetic fields exactly as C++ does to keep dedupe equivalence classes the same. |
| V3DupFinder (94+89) | `multimap<V3Hash, AstNode*>`; `findDuplicate(nodep, checkp)` iterates hash bucket and calls `isSame` (structural compare via `sameTree`) | Combine, Gate (logic dedupe), Table, Dfg-less passes | `HashMap<u64, SmallVec<[NodeId;2]>>` + `fn same_tree(a,b)->bool`; keep BTreeMap if ordering of duplicate discovery matters (it does for deterministic choice of survivor: keep first-inserted). |
| V3SymTable / VSymEnt / VSymGraph (V3SymTable.h 413) | Hierarchical symbol tables (name to VSymEnt multimap, fallback, parent, imports/exports) used by LinkDot (and V3Param deferral) | LinkDot, LinkDotIfaceCapture, LinkCells | DROP: slang `Scope`/`LookupLocation` replace it. If needed post-elaboration (e.g. for VPI or XMR by name), keep a simple `HashMap<String, SymId>` per scope. |
| V3MemberMap (115) | Cache `class/module -> member by name` lookup | Task, Class, Randomize, Covergroup | `HashMap<(NodeId, Symbol), NodeId>`, populated lazily; invalidate on edit (version counter). |
| V3UniqueNames (82) | Generates unique `prefix__N` names in a scope | Begin, Task, Assert, Tristate... | `struct UniqueNames { counters: HashMap<String,u32> }` |
| V3SharedTmps (145) | Allocate/reuse temp variables (`__Vtemp_N`) shared across a module/CFunc, after V3Scope uses `AstTopScope::createTemp` | Premit, Expand, Delayed, MergeCond | `struct TempPool { free: Vec<NodeId> }` keyed by dtype; scope-aware. |
| V3ConstPool (149) + EmitCConstPool (120) | Deduplicated constant tables/words emitted once as static data (hash/DupFinder keyed) | Expand, Table, Const | `ConstPool { map: HashMap<Vec<u32>, ConstId> }` emitting `static` arrays. |
| V3Number (2884 + 876) | 4-state, arbitrary width, signed/real/string number with full operator set (`opAdd`, `opShiftL`, `opCond`, ...), `isEqZero`, `toUInt`, `displayed()` formatting | Const, Width, Unknown, Simulate, Param | Base on slang `SVInt` via bindings, plus `enum Num { Int(SVInt), Real(f64), Str(String) }`; reuse Verilator's op semantics tests. If slang binding lacks an op, own `BigUint` with `(val,xz)` planes (`Vec<u64>` x2). |
| FileLine (560 + 491) | Source location + per-line warning-enable bitset, comment-directive state, shared contexts (interned via `FileLineSingleton`) | everywhere | `#[derive(Copy)] struct FileLineId(u32)` into an interner `Vec<FileLineData>`; warning state as `BitSet<Code>`; bridge slang `SourceLocation`. |
| V3Error (392 + 868) | Global warning/error reporter: warning code table (`V3ErrorCode`), per-code enable, `v3error`, `v3warn(CODE, ...)`, `UASSERT`/`UINFO`, error counting, `abortIfErrors`, `-Wno-fatal`, waivers | everywhere | `Diagnostics` struct (not a global; passed in a `Ctx`), `enum WarnCode`, macros `v3warn!` / `uassert!`, `miette`/`codespan` rendering; collect and sort deterministically. |
| V3Global (261) + V3Options (2471) | Singleton `v3Global`: options, rootp (AstNetlist), flags (`dpi`, `assignsEvents`, `hasClasses`, `useRandomizeMethods`, `widthMinUsage`, `constRemoveXs`, `usesTiming`...), debug file numbering, `readFiles`, `dumpCheckGlobalTree` | all | `struct Ctx<'a> { opts: Opts, netlist: Netlist, flags: GlobalFlags, diag: Diagnostics }`; no global static; `&mut Ctx` passed to each pass `fn run(ctx: &mut Ctx)`. Options via `clap` derive. |
| DfgGraph / DfgVertex (V3Dfg.h 927, V3DfgVertices.h 668) | Separate typed dataflow graph: vertex kinds (Const, Var, Add, Sel, Concat, Mux, ...) with fixed arity, `DfgDataType` (packed width / array / struct), user-pointers on vertices, SCC coloring (Pearce), Pearce-Kelly dynamic topological order (PushDownSels), Cache for peephole | DFG only | Arena graph `DfgGraph { verts: Vec<DfgVertex>, ... }`, `enum DfgOp` + inputs `SmallVec<[VId;3]>`, user fields as `Vec<u32>` tables; peephole as `match` on op + operand ops; rule enable bitset for `-fno-dfg-peephole-<name>`. |
| V3Order graphs (V3OrderGraph.h 359, MoveGraph 198) | OrderGraph (logic/var vertices; cutable edges) and OrderMoveGraph (ready-queue with domain/scope sorting); MTaskGraph | Sched/Order | `Graph<OrderNode, OrderEdge>`; move graph = indexed `BinaryHeap` or `BTreeSet` keyed by (rank, domain, scope, id) for determinism; port `V3PairingHeap.h` (302) -> `BinaryHeap` / own pairing heap if decrease-key required. |
| V3Cfg (322 + 571 h), V3CfgBuilder 247, V3CfgLiveVariables 206 | Basic-block CFG over a function's statements with dominators, liveness | V3Life, Dfg synth, Assert | `struct Cfg { blocks: Vec<BasicBlock>, ... }` with RPO/dominator helpers; liveness as bitsets (`fixedbitset`). |
| V3Stats (160) | Global stats table `addStat`, `statsStage` (node counts per stage) | all | `Stats` field on `Ctx`; BTreeMap<String,f64> for deterministic output. |
| V3Broken (469) | Between-pass invariant check: link consistency (backp/nextp), user-pointer leaks (`brokenAll`), node-validity via address marks, width consistency (`widthMinUsage`) | debug | `fn verify(ctx:&Ctx)` with `debug_assert!` and a `--debug-check` flag; most pointer checks vanish with arena IDs (check: orphan nodes, parent/child consistency, dtype set). |
| V3Simulate.h (1595) | Interpreter used by Const (function evaluation for constant calls), Unroll, Table, LifePost/Life | Const, Unroll, Table | Rust `Simulator` evaluating IR nodes over `Num`; must share semantics with the Number library. ~1,000 Rust lines. |
| V3File (1161), V3String, V3Os, V3PairingHeap.h (302), V3List.h (344), V3Rtti.h (99), V3PoolAllocator.h (85), V3Mutex/V3ThreadPool, V3HashTable (1174+485) | I/O w/ skip-identical, line-filtered emission buffer, string utils; intrusive list, RTTI, pool alloc; `V3HashTable` is the custom hash used by V3Hash/DupFinder | | Std library / `indexmap` / `bumpalo`; V3File's `V3OutFile` (skip-identical write) -> `write_if_changed()`; V3ThreadPool -> `rayon`/`std::thread::scope` (phase 4). |
| V3ClassGraph (215) | Class inheritance graph for virtual-method/cast resolution | Class, Task, Cast | `HashMap<NodeId, Vec<NodeId>>` or slang `ClassType` base info. |
| V3InstrCount (348), V3StackCount (194) | Cost model per statement (for MTask scheduling and CFunc splitting); stack-usage estimates | Order MTask, EmitC splitting | Port when MTasks arrive; `StackCount` DROP (C++ stack frames). |
| V3Ast.cpp / V3AstNodes.cpp (2023 + 4928) | Node utility functions: `dump`, `clone`, `sameTree`, `isPure`, `iterate*`, `type name`, `dtype helpers (`AstBasicDType`, `widthMin`)` | all | `impl Node {...}`; `Ir::clone_tree`, `Ir::same_tree`, `Ir::is_pure` etc. ~2,500 Rust lines. |

Convention carry-overs (src/AGENTS.md): deterministic output means never let unordered (hash) iteration order reach output: use `BTreeMap`/`IndexMap` or sort; `__V` prefix for compiler temporaries; use `VL_RESTORER`-style save/restore guards -> RAII `struct Restore<'a,T>`; each pass documents its "NODE STATE" in a header comment, mirrored by a `struct PassState` doc in Rust.

---------------------------------------------------------------------

## 8. Open items and risks flagged for later recon

1. The task statement says "AstUser1..5"; this master has user1..4 only (VNUser1..4InUse). Verify with `grep VNUser5` before finalizing; if absent, doc the discrepancy (done above).
2. Interface lowering: Verilator turns interfaces into modules with pin-connected cells and later inlines them. Decide whether Carcilator flattens interface instances at IR construction (recommended) or retains Verilator's approach, since V3Inline/V3Scope behaviour and tracing names depend on it.
3. The `@*`/`always_comb` read-set and `always_ff` clock classification feed V3Active; slang exposes drivers but not Verilator's AstSenTree shape. Needs explicit port of SenItem normalization.
4. Rust coroutine strategy for `--timing` (V3Timing output).
5. Exact output-equivalence: Verilator's ordering heuristics (Order/Gate/Dfg) must be ported with identical tie-breaking if bit-for-bit comparison of generated structure is a goal; simulation results should match regardless (except race-dependent ordering and X randomization).
6. V3Const's TREEOP rule set (~600 rules in V3Const.cpp, 4,879 lines) is the single biggest source of subtle width/sign bugs; port it with a per-rule differential test against Verilator's `--debug` tree dumps.
7. Things not in the `process()` list but in the pipeline: V3SplitVar (invoked from LinkDot for `split_var`), V3Hierarchical wrapper generation, V3PreShell, V3Os, V3Waiver, V3DiagSarif (DROP), V3PatternStats (DROP), V3EmitXml removed.
