# 04 - Verilator emission, scheduling, and a Rust emission design

Scope: what Verilator generates (V3EmitC*), the scheduling model (V3Sched*, V3Order*), three annotated
samples, and a Rust-emission design that must beat Verilator on sim speed and total build time.

Sources:
- Reference checkout `/root/verilator-og-reference` (Changes says "Verilator 5.053 devel"). Read-only.
- Installed `/usr/bin/verilator` 5.032, used to generate the samples in
  `/root/carcilator/docs/recon/emitc-samples/{s1,s2,s3}/` (`*.sv` source, `obj/` = `--cc` output).

IMPORTANT VERSION DIVERGENCE. The reference is newer than the installed 5.032, and the emitted
shape of the eval loop differs:

| Aspect | Installed 5.032 (samples) | Reference 5.053 devel (design target) |
|---|---|---|
| Region loops | Generated inline in `_eval`, `_eval_settle` (C++ `while` loops with counters) | NOT generated. Live in runtime `VerilatedEvalLoop::evalImpl<Profiling>()` (`include/verilated.cpp:4166`) |
| Region entry | Direct calls to `_eval_phase__act/nba/stl`, `_eval_triggers__act` | One generated function per `VEval` kind, returning bool "did work", reached by virtual methods `evalStl/evalIco/evalAct/...` on `VerilatedModel` |
| Regions | stl, (ico), act, nba observed in the samples (obs/react/inact support not sampled) | STATIC, INITIAL, STL, SAMPLE, ICO, ACT, INACT, NBA, OBS, REACT, POSTPONED, FINAL |
| Exec graph | Sampled with `--threads 2` (`s4/obj`): static per-thread CODE. `_eval_nba` flips `__Vm_even_cycle__nba`, `addTask`s `____Vthread__nba__0` on worker 0, runs `__Vthread__nba__1` inline, then `waitUntilUpstreamDone`. Each thread function is a fixed sequence of `__nba_mtaskN(vlSelf)` calls interleaved with `__Vm_mtaskstate_K.signalUpstreamDone(even_cycle)` / `waitUntilUpstreamDone(even_cycle)` handshakes. Each mtask re-tests its trigger mask. | Data tables (`VlExecGraph`) interpreted by the runtime |

The carcilator should follow the reference (it is the cleaner model for a runtime/generated split) and
use 5.032 output only as concrete evidence of file layout, naming, and expression lowering, which are
unchanged.

---------------------------------------------------------------------------------------------------

## 1. What Verilator generates

### 1.1 Files and classes (prefix `V<top>`, example `Vcounter`)

| File | Contents |
|---|---|
| `Vcounter.h` / `Vcounter.cpp` | Model class `alignas(VL_CACHE_LINE_BYTES) Vcounter : VerilatedModel`. Holds `Vcounter__Syms* const vlSymsp`, reference members to top ports bound to `vlSymsp->TOP.x` (`VL_IN8(&clk,0,0)`), `rootp`. API: `eval()` = `eval_step()` (+ `eval_end_step()` if tracing), `final()`, `eventsPending()`, `nextTimeSlot()`, `trace()`, `hierName/modelName/threads/prepareClone/atClone`. Reference version also owns `VerilatedEvalLoop m_evalLoop` and overrides the private virtuals `evalBegin/evalEnd/evalStatic/evalInitial/evalSample/evalStl/evalIco/evalAct/evalInact/evalNba/evalObs/evalReact/evalPostponed/evalFinal` and `dumpTriggersStl/Ico/Act/Nba/Obs/React` (V3EmitCModel.cpp:289-302) |
| `Vcounter___024root.h` | The "root" class `final : VerilatedModule`: ALL design state after inlining (ports, flattened internal signals `counter__DOT__nxt`, `__VstlFirstIteration`, `__Vtrigprevexpr___TOP__clk__0` previous-value flops for edge detect, `VlTriggerVec<N> __VstlTriggered/__VactTriggered/__VnbaTriggered`, `__VactContinue`, `__VactIterCount` (5.032 only), timing schedulers, `vlSymsp`) |
| `Vcounter___024root__Slow.cpp` (ls of `s1/obj` shows no non-Slow `___024root.cpp`) | root ctor/dtor, emitted as free functions `<Mod>__ctor(vlSelf,symsp,namep)` / `__dtor` called from the C++ ctor/dtor; `_ctor_var_reset` (`VL_RAND_RESET_*`) |
| `Vcounter___024root__DepSet_<hash>__0.cpp` (HOT) | `_eval_triggers__act`, `_eval_act`, `_eval_nba`, `_nba_sequent__TOP__N`, (ico `_ico_sequent__`), and in 5.032 `_eval_phase__act/__nba`, `_eval` |
| `Vcounter___024root__DepSet_<hash>__0__Slow.cpp` (COLD) | `_eval_static`, `_eval_initial`, `_eval_final`, `_eval_settle`/`_eval_stl`, `_stl_sequent__`, `dump_triggers`, `_ctor_var_reset` |
| `Vcounter__Syms.h/.cpp` | `__Syms : VerilatedSyms`: `__Vm_modelp`, `VlDeleter __Vm_deleter`, `__Vm_didInit`, one member per instance surviving inlining (`Vcounter___024root TOP`), plus (when present) hierarchical sub-instances, scope objects and DPI/VPI export tables (`VerilatedScope`, `varInsert`, `exportInsert`) |
| `Vcounter__Dpi.h/.cpp` | Only if DPI import/export exists (emitted by `V3EmitCSyms` `emitDpiHdr/emitDpiImp`; not sampled, contents unverified) |
| `Vcounter__Trace__N.cpp`, `__Trace__N__Slow.cpp`, `__TraceDecls_N__Slow.cpp` | Only with `--trace*`. Per-signal change/full functions; types file is split separately because it must be written in parallel |
| `Vcounter__ConstPool_0.cpp` | Big constant tables hoisted by V3ConstPool (wide constants, lookup tables). `V3EmitCConstPool` |
| `Vcounter__ExecGraph.cpp` | Only with `--threads > 1` (reference): data-driven mtask graph, see 1.6 |
| `Vcounter__pch.h` | Precompiled header (V3EmitCPch) |
| `Vcounter.mk`, `Vcounter_classes.mk`, `Vcounter__ver.d`, `Vcounter__verFiles.dat` | Makefile fragments + dependency data |
| `Vcounter_main.cpp` | Only `--main` (V3EmitCMain) |

Naming rule: a file is `<Prefix>_<module>__<Kind>__N[__Slow].cpp`; `__Slow` = cold code (init, settle,
ctor, trace decls). Hot vs cold split is crucial for build time: cold files are compiled `-O0/-Os`-ish
by the .mk (`OPT_SLOW`) and hot ones with `OPT_FAST`.

"DepSet" files: the hash is of the set of variables/classes a function group depends on, so that functions
touching the same state are grouped. In practice for the carcilator: group by (domain, slow/fast) and
by size, nothing deeper.

`VM_CLASSES_FAST` = hot files; `VM_CLASSES_SLOW` = cold files; `VM_SUPPORT_SLOW` = `__Syms`;
`VM_GLOBAL_FAST` = runtime `verilated.cpp`, `verilated_threads.cpp` etc. `Vcounter.mk` includes
`Vcounter_classes.mk` and `$(VERILATOR_ROOT)/include/verilated.mk`, builds `libVcounter.a` +
`libverilated.a` and links the user main.

### 1.2 Eval entry points

Top-level step (`Vcounter::eval_step`, 5.032 Vcounter.cpp):
1. `_eval_debug_assertions` (input width checks, debug builds only).
2. `__Vm_deleter.deleteAll()`.
3. First call only (`!__Vm_didInit`): `_eval_static`, `_eval_initial`, `_eval_settle`.
4. `_eval(&TOP)`.
5. `Verilated::endOfEval`.

Reference: `eval_step()` is just `m_evalLoop.eval()`, whose body (verilated.cpp:4166) is:

```
evalBegin()                       // debug assertions, deleter
if !didInit { evalStatic(); evalInitial();
              do { check("Settle") } while (evalStl(iter==1));  didInit = true }
evalSample()                      // sampled-value capture
do { check("Input combinational") } while (evalIco(iter==1))
do {  // REACT
  do {  // OBS
    do {  // NBA
      do {  // INACT
        do { check("Active") } while (evalAct())
      } while (evalInact())
    } while (evalNba())
  } while (evalObs())
} while (evalReact())
evalPostponed(); evalEnd()        // Verilated::endOfEval
```
Each loop has `checkConvergence(++iter, name, dumpTriggers)` against `--converge-limit` (default 100;
messages "Settle/Input combinational/Active/NBA/... region did not converge", and the trigger dump).
5.032: same nesting but only act-in-nba, hard-coded 100.

Per-region generated function (V3Sched `createEvalRegion`): returns `bool` "did work" and has the shape

```
bool _eval_<tag>(root, [bool firstIteration]) {
    bool __V<tag>Execute = false;
    _eval_triggers__<tag>(...)            // compute trigger vector (act/nba/stl/ico/obs/react)
    __V<tag>Execute = triggered.any();
    if (__V<tag>Execute) { <region-specific prep>; _eval_<tag>_body(); }   // body = ordered statements
    return __V<tag>Execute;
}
```
- ACT: compute base triggers; `timingCommit` for schedulers whose trigger did not fire; `any()`; latch `nba |= act` (this is how act triggers are accumulated for nba), `timingResume` (resume coroutines whose trigger fired), then the act body.
- INACT: condition = `delaySched.awaitingZeroDelay()` (`#0`); work = `resumeZeroDelay`.
- NBA: `any()`; body; then `NbaTriggered.clear()`; also fires NBA-scheduled events.
- ICO and STL take `firstIteration`: the first-iteration pseudo-trigger makes ALL comb logic run once.
- STATIC/INITIAL/FINAL/POSTPONED/SAMPLE: straight-line, called once.

### 1.3 Triggers

- `VlTriggerVec<N>`: `N` bits in 64-bit words (`WORD_SIZE_LOG2=6`). Methods `set(i,b)`, `word(w)`, `any()`, `clear()`, `andNot()`, `thisOr()`.
- Trigger layout (per region): sense triggers (one per distinct `@(...)` expression, in order of discovery), followed by extra triggers: first-iteration, DPI-export, virtual-interface change, timing (`__VdlySched.awaitingCurrentTime()` is bit 0 in s3, schedulers' ready bits, `event.isFired()`), and in ico the `--fico-change-detect` per-input changed bits.
- Edge detect: the generator allocates a `__Vtrigprevexpr___TOP__<sig>__<n>` previous-value variable for each sensitivity expression; `_eval_triggers__act` computes `posedge = cur & ~prev`, `negedge = ~cur & prev`, `change = cur != prev`, then writes prev. Prev vars are initialised in `_eval_initial` (or static).
- `pre` triggers: copy of act triggers taken before they are merged into the nba set (`__VpreTriggered.andNot(act, nba)`): used by AlwaysPre blocks (blocking-assign-before-NBA semantics for `<=` pre-reads).
- Execution: `if (triggered.word(0) & mask) f()` (mask ORs bits of the domain); bodies for one domain are grouped.

### 1.4 Hierarchy after V3Inline / V3Scope / V3Descope

- V3Inline flattens modules into their instantiators: by default inlines modules whose instance count x size is small (`--inline-mult` default 2000) or that are small / single instantiation. Pragmas `/*verilator inline_module*/` and `no_inline_module`. Interface/array-instance and public modules stay.
- V3Scope creates an `AstScope` per instance: variables become scope-qualified (`counter__DOT__nxt`), functions get one copy per scope (`AstCFunc` per scope).
- V3Descope turns each scope-relative reference into a module-relative one plus a `selfPointer` expression: for a singleton module that is `vlSelf->var`, otherwise `vlSelf->__PVT__child->var`; functions are named `<Mod>__<func>` and take `vlSelf`. Goal (header comment): allow V3Combine to merge identical functions across scopes.
- Net result: in the common case there is ONE class: `$root` (`___024root`), plus one extra class per non-inlined module (e.g. kept by `--hierarchical`, `public`, DPI scopes, SV classes `Vtop_<class>`, packages `Vtop_pkg`). All access is `vlSelf->field` or `vlSymsp->TOP.child.field`. `__Syms` binds instances; Verilated scope tables are only built for public/VPI/DPI.
- `--hierarchical` / `--lib-create`: sub-blocks verilated separately into their own models and a hier makefile (`VM_HIER_*`, V3EmitMk 860-950), compiled in parallel as libs. Not needed for v1.

### 1.5 Function splitting

- `--output-split N` (default 20000 "instruction-count units", `m_outputSplit`): `EmitCImp::visit(AstCFunc)` closes the current `.cpp` and opens `<name>__N.cpp` when `splitNeeded()` (accumulated `nodeCount` of emitted functions `>= limit`). Splitting sets `v3Global.useParallelBuild(true)` => `VM_PARALLEL_BUILDS=1`: each file gets its own `.o`. Without splitting there is one `.cpp` per class and kind.
- `--output-split-cfuncs N` (default = `--output-split`): V3Order splits a large ordered body into several CFuncs (`_nba_sequent__TOP__0`, `...__1`, ...) when accumulated size >= N and at every domain/scope change; also V3Split/V3Combine reduce duplicates. The per-region function becomes a short sequence of calls.
- `--output-split-ctrace N`: same for trace.
- `V3Splitting`: whole-block splitting of large always blocks by variable dependency (`--fno-split`) so independent statement groups become independent ordering vertices.
- Rationale in Verilator: bounds gcc's superlinear optimisation cost per function and allows parallel `make -jN`.

### 1.6 Multithreading

- `--threads N` enables the parallel order of the NBA region ONLY (V3Sched: "running Act or Ico on multiple threads is always a net loss").
- V3Order builds `OrderMTaskGraph` from the move graph, `fixDataHazards` (adds edges for unordered R/W and W/W of the same variable), `contract` (coarsen until the critical path <= `totalCost*3/(5*nThreads)`), `removeEmptyMTasks`, `removeTransitiveEdges`. Output = `V3ExecGraph` of `ExecMTask` (each is a CFunc). Cost model = instruction-count estimate; `--prof-pgo` feeds measured costs.
- `V3EmitCExecGraph.cpp` emits the graph as DATA: `static const VlExecGraph::Vertex <name>__vertices[] = {{&mtask_func, cost, triggerMask}, ...}`, `__edges[] = {{from,to},...}`, then `VlExecGraph name{vertices, n, edges, nEdges, nTriggerWords, triggerCosts, &runfunc, VL_THREADS_SERIAL_COST}`. Runtime (`verilated_threads.cpp`) owns the worker pool, dependency counters, work stealing and a serial fallback when the total cost is below `VL_THREADS_SERIAL_COST`. Profiling forces cost 0 so it never runs serially.
- Model data race freedom comes from the generated edges, not types; all mtask functions take the same `vlSelf`.

### 1.7 Makefile / build

`V3EmitMk` writes `Vcounter.mk`:
- `VM_PREFIX`, `VM_MODPREFIX`, `VM_PARALLEL_BUILDS`, `VM_TIMING`, `VM_TRACE*`, `VM_USER_CFLAGS/LDLIBS/CLASSES/DIR`, `VM_CLASSES_FAST/SLOW`, `VM_SUPPORT_FAST/SLOW`, `VM_GLOBAL_FAST/SLOW`.
- Includes `verilated.mk` which holds the actual rules (`OPT_FAST`, `OPT_SLOW`, `OPT_GLOBAL`, pch, ccache support, `-fno-stack-protector`, `-fno-strict-aliasing`, etc.).
- Targets: `libVcounter.a` (model objects), `libverilated.a` (runtime, rebuilt per project: 20-40 files of C++ incl. `verilated.cpp`, `verilated_threads.cpp`, trace backends), and optionally the executable. Gcc builds the runtime on every fresh obj dir (ccache cuts this). This is a fixed cost the carcilator avoids with a precompiled runtime.
- Verified in `include/verilated.mk.in`: `OPT_FAST = -Os`, `OPT_GLOBAL = -Os`, `OPT_SLOW` empty (compiler default); all three become `-O0` in the debug branch. So Verilator's default hot model code is SIZE-optimized; users get speed by passing `-O3`/`OPT_FAST=-O3` (Verilator's own `-O3` CLI flag is an internal optimization level, unrelated to gcc). Benchmarks must therefore compare against both default `-Os` and user-tuned `-O2/-O3`.

---------------------------------------------------------------------------------------------------

## 2. Scheduling model (V3Sched*, V3Order*), re-implementable spec

All of `V3Sched::schedule(netlist)` (V3Sched.cpp). Terms: LOGIC = an AstActive/ AstAlways*-derived
block (process or continuous assign), each with an AstSenTree. Variables are `AstVarScope`.

### 2.1 Pipeline

1. `makeVirtIfaceTriggers`, `makeCovergroupRefBindings`, `prepareTiming` (V3SchedTiming) builds `TimingKit`.
2. `gatherLogicClasses`: sort each logic into `LogicByScope` buckets by its sensitivity kind:
   - STATIC (`hasStatic`), INITIAL, FINAL
   - COMB (`hasCombo`: sentree is combinational, i.e. `always_comb`, `assign`, `always @*`); `AlwaysPostponed` -> POSTPONED
   - CLOCKED (edge/changed sentree); `AlwaysObserved` -> OBSERVED; `AlwaysReactive` -> REACTIVE
3. `createStatic/Initial/Final` via `orderSequentially`: source order, one sub-function per scope (`<func>__<scopeDotless>`), suspendable processes become separate `VlCoroutine` sub-functions `__Vtiming__N` (`always` wrapped in `while(1)` / `!gotFinish()`). Packages first, source ordered (LRM 26.3). Then `splitCheck`.
4. `breakCycles` (V3SchedAcyclic) on COMB logic:
   - graph of logic + variables; `removeNonCyclic`; `graph->acyclic()` (feedback arc set); cut vertices = variables driven through back edges; `reportCycles` (UNOPTFLAT warnings); `fixCuts`: logic that READS a cut variable is converted to HYBRID, i.e. it gets explicit `ET_HYBRID` sensitivity items on the cut variables, and ordering ignores the implicit read edge of those variables. Effect: a comb loop becomes an iterated loop (re-triggered each time the cut var changes) until convergence, bounded by `--converge-limit`.
5. `createSettle` (STL): clone COMB+HYBRID logic; extra trigger "first iteration"; `TriggerKit::create("stl", slow=true)`; order (tag "stl", parallel=false, slow=true) with every comb logic triggered by the first-iteration trigger; `createEvalRegion(STL)`.
6. `partition` (V3SchedPartition): graph with SchedSenVertex, SchedVarVertex, SchedLogicVertex; edges sen->logic (clocked/hybrid), var->logic for reads (clocked logic: never triggered by data reads; comb: always; hybrid: except explicit-sens), logic->var for writes.
   - `colorActiveRegion`: DFS backwards from every sensitivity vertex. Any logic that can influence a trigger expression is coloured ACT; vars driven by ACT logic pull in all their writers; a primary IO in a sensitivity gets `setPrimaryClock`.
   - Everything else is NBA. If `usesZeroDelay()`, everything except `AlwaysPost` goes to ACT.
   - `AlwaysPre`: placed in "pre" (an ACT sub-region) if it reads vars written in ACT or writes vars referenced in ACT, else NBA. `AlwaysPost` -> NBA.
7. `replicateLogic` (V3SchedReplicate): graph with driving-region flags INPUT=1, ACTIVE=2, NBA=4, OBSERVED=8, REACTIVE=0x10; propagate the union of driving regions through the acyclic graph; COMB/HYBRID logic is cloned into every extra driving region: ICO (input-driven comb), ACT, NBA, OBS, REACT. Clocked logic is asserted never to be replicated. This is why in s1 `ovf`/`nxt` appear in `_nba_sequent` (driven by `q`, an NBA output) and would appear in `_ico_` if they depended on an input.
8. `createIcoRegion`: extra triggers first-iteration, DPI-export, virtual-interface; with `--fico-change-detect`, per-primary-input `ET_CHANGED` triggers (excluding inputs the design writes, forced, unpacked arrays, SC); tag "ico"; signals without a change detect fall back to first-iteration if they are primary input / public-RW / sampled; `createEvalRegion(ICO)`.
9. Act `TriggerKit` ("act") = pre trees + act/nba/obs/react trees + timing LBS (`useAcc` if timing used); add `timingKit.m_postUpdates`, DPI export and VIF assignments. Order `act` = pre + act + replicated-act with an `ExternalTriggersProvider` (timing external domains, DPI-written vars, VIF).
10. Order `nba` (parallel iff `opt.mtasks()`), then `obs` and `react` if non-empty; each has its own trigger vector.
11. `createPostponed`; `createEval` builds region functions (see 1.2); `timingKit.createReady` in static; if an accumulator exists, copy act vector into it at the end of static init; cleanup + final `splitCheck`.

### 2.2 Region semantics at runtime

- Each time step: run ICO to fixpoint, then the nested loops (REACT > OBS > NBA > INACT > ACT).
- ACT iteration: compute triggers (edges vs previous values, timing readiness), OR them into the NBA trigger accumulator, run ACT logic (comb that feeds clocks, blocking-assign processes, `pre`), repeat while triggers fire (clock generated by comb/NBA logic, zero-delay).
- NBA: when ACT quiesces, run clocked logic whose triggers accumulated: all reads see pre-NBA values because `<=` is lowered by V3Delayed to a `__Vdly` shadow variable committed in an AlwaysPost part of the same NBA body WHEN the old value can still be read after the write. Sample s1 has NO `__Vdly` at all (grep count 0): `q` is written once, and the readers of `q` (comb `nxt`, `ovf`) are ordered after the clocked block, so the NBA collapses to a direct assignment (V3Delayed/V3Order elide the shadow if no earlier-ordered reader of the old value exists). Re-implementation rule: keep NBA semantics by ordering (readers of old value before writer) and introduce a shadow only when the dependency graph needs it; comb logic replicated into NBA then settles the downstream. Then NBA triggers are cleared; if the NBA body changed a clock, ACT triggers fire again and the outer loop continues.
- Converging means: the region function returned false (no trigger fired).
- No statements are ordered "by time"; SV `#delay` uses `VlDelayScheduler`, advanced by the main loop via `nextTimeSlot()`.

### 2.3 V3Order (the ordering algorithm)

Input: a set of logic with domains; output: CFunc body of `if (trig) { f(); }` groups. Steps:

1. Graph build (`OrderGraphBuilder`): bipartite graph of `OrderLogicVertex` and `OrderVarVertex`; each variable has four vertex kinds: STD, PRE, PORD (pre-order), POST. Edge weights: WEIGHT_NORMAL, MEDIUM, POST, PRE.
   - Comb logic: STD var -> logic (MEDIUM, reads of vars produced earlier in the same block ignored), logic -> STD var (NORMAL), POST var -> logic (POST).
   - Clocked logic: PORD -> logic -> STD; logic -> PRE var and logic -> POST var (anti-dependencies: all readers of the old value must run first).
   - AlwaysPre: PRE -> logic (soft, cuttable), logic -> PORD. AlwaysPost: logic -> STD (unless `ignorePostWrite`), POST -> logic.
   - HYBRID explicit-sens reads skipped; force-read edges ignored.
   - Each clocked logic's domain = set of trigger indices of its sentree (`OrderDomain`).
2. `orderOrderGraph`: `graph.acyclic()` (only soft edges can be cut) + `graph.order()` (rank via `graph.order()`; V3Graph rank = max inbound rank + 1).
3. `processDomains`: one topological walk; each vertex's domain = union of its hybrid triggers, domains of non-cut in-edge sources (when `domainMatters`), and external triggers of source vars. COMB logic that ends up with an empty trigger set is deleted (never triggered).
4. Move graph (`OrderMoveGraph`): one move vertex per logic vertex; per-(var, domain) intermediaries only if there are downstream dependants; no dependency created between exclusive domains (posedge clk vs negedge clk of the same signal); redundant edges removed.
5. Serial emit (`createSerial`): a serializer yields vertices as they become ready (priority by rank, preferring to stay in the same domain and scope). `OrderCFuncEmitter` starts a new function whenever (domain, scope) changes or size >= `--output-split-cfuncs`; function names `_<tag>_{sequent|comb|hybrid}__<scopeDotless>__<n>`; suspendable processes get their own coroutine function. The region body (`_eval_body__<tag>`) is `if (triggered(vec, idx...)) { call f1(); call f2(); }`, one `If` per domain run.
6. Parallel emit (`V3OrderParallel`): see 1.6.

### 2.4 Comb loops and UNOPTFLAT

A genuine combinational loop (or a false loop at the whole-variable level, e.g. through different bits of one vector) forms a cycle in the comb graph. `breakCycles` cuts it (4. above); the cut variable gets `ET_HYBRID` sensitivity so logic that reads it re-runs after the writer, in a loop bounded by the converge limit ("did not converge"). UNOPTFLAT is the warning that this fallback was needed; it costs speed because logic is re-evaluated. A better implementation can split vectors by bit range (Verilator has `split_var`) to avoid false loops.

### 2.5 `--timing`

- V3Timing (earlier pass) converts every process containing `#`, `@`, `wait`, or calling a task that does, into a coroutine (`VlCoroutine`), inserting `co_await` for each suspension point. Scheduler objects live in the root: `VlDelayScheduler __VdlySched` (one), `VlTriggerScheduler __VtrigSched_<hash>__N` (one per distinct event/expression), `VlDynamicTriggerScheduler`, `VlForkSync` (for fork/join), `VlEvent` for SV `event` (`->ev` => `vlSymsp->fireEvent(ev)`).
- `timingKit`: `m_lbs` (logic that evaluates scheduler readiness), `m_postUpdates`, `createReady/Resume/Commit`. Delay scheduler trigger: `awaitingCurrentTime()`. Event trigger: `isFired()` (cleared with `clearFired()` after trigger eval). Trigger scheduler trigger: the underlying `@` expression's trigger bit; `resume` is called only if the bit fired; `commit` called for those whose trigger did NOT fire (to register waiting coroutines for later).
- Main loop with timing: `while (!gotFinish() && eventsPending()) { contextp->time(nextTimeSlot()); eval(); }`. `eventsPending()` = `!__VdlySched.empty()`.
- Zero-delay `#0` is INACT; `--no-sched-zero-delay` fatals instead.

---------------------------------------------------------------------------------------------------

## 3. Annotated samples (5.032 output, files kept under `emitc-samples/`)

### 3.1 s1: counter (`s1/counter.sv`, `s1/obj/Vcounter___024root__DepSet_*.cpp`)

```
module counter(input clk, rst_n, en, output reg [7:0] q, output ovf);
  wire [7:0] nxt;  always_comb nxt = q + 1;
  always_ff @(posedge clk or negedge rst_n) if(!rst_n) q<=0; else if(en) q<=nxt;
  assign ovf = (q == 8'hff);
endmodule
```
What came out:
- Inputs `VL_IN8(clk,0,0)`, `q` is `CData` (8-bit). No ico function: nothing combinational depends on a primary input.
- Triggers: bit 0 = `clk & ~prev_clk`, bit 1 = `~rst_n & prev_rst_n`. Prev vars in `root.h`.
- `_eval_nba`: `if (3ULL & __VnbaTriggered.word(0)) _nba_sequent__TOP__0(vlSelf);`
- `_nba_sequent__TOP__0` = the `q` update first, then the replicated comb (`ovf`, `nxt`) because `q` is an NBA output; this is the replicate step in action.
- `_stl_sequent__TOP__0` (in `__Slow.cpp`) = comb (`ovf`, `nxt`) once for settling.
- Narrow arithmetic: `(0xffU & ((IData)(1U) + (IData)(vlSelfRef.q)))` (mask to width after op, widen to IData for the add).
- Every function begins with `auto& vlSelfRef = std::ref(*vlSelf).get();` and `Vcounter__Syms* const __restrict vlSymsp = vlSelf->vlSymsp;`.
- `_eval_triggers__act`: sets bits with `__VactTriggered.set(i, expr)` then updates prev (`prev = cur`).
- 5.032 `_eval_phase__act`: `triggers; __VactExecute = act.any(); if (execute) { pre.andNot(act, nba); nba |= act; _eval_act(); }`. Reference moves this to `evalAct()`.

### 3.2 s2: wide + function (`s2/wide.sv`)

- Wide ports `VL_INW(a,127,0,4)`; `VlWide<N>` is `uint32_t[N]`-based. Internal wide temps `__Vtemp_N`.
- Operators are runtime calls, not inlined C++ operators: `VL_MUL_W(7, out, a, b)`, `VL_ADD_W(4,...)`, `VL_SHIFTR_WWI(128,128,32,out,in,3U)`, `VL_ZERO_W`. XOR is emitted per 32-bit word; rotates via QData shift/or concatenation.
- SV `function mix` is inlined at its call site (V3Task): temps `__Vfunc_wide__DOT__mix__0__x/__y/__Vfuncout`, plus the temps for each sub-expression. 200-bit result is masked on the top word: `0xffU & __Vtemp_7[6]`.
- Assignment is word-by-word (`VL_ASSIGN_W`/ explicit loop); no struct copy.
- Observation: these are many tiny calls into an inline-heavy runtime; gcc needs to inline and unroll them for speed => a significant share of gcc's compile time for wide-heavy designs (the carcilator can instead emit fixed-size inline code, see 4.4).

### 3.3 s3: `--timing` (`s3/tim.sv`)

```
initial forever #5 clk = ~clk;
always @(posedge clk) cnt <= cnt+1;
event ev;  initial begin ... -> ev; end
initial begin @(ev) #2 $display(...); end
initial begin #100 $finish; end
```
- Root gains `VlEvent tim__DOT__ev`, `VlDelayScheduler __VdlySched`, `VlTriggerScheduler __VtrigSched_<hash>__0`.
- Each timing-controlled process is a C++20 coroutine `VlCoroutine ..._eval_initial__TOP__Vtiming__N(vlSelf)` that `co_await`s `__VdlySched.delay(5ULL, nullptr, file, line)` or `__VtrigSched.trigger(0U, nullptr, "@(posedge tim.clk)", file, line)`. `forever`/`always` wrap in `while(1)` with `!gotFinish()`.
- `_eval_initial` calls each coroutine once to start it up to its first suspension.
- Triggers (act): bit 0 = `__VdlySched.awaitingCurrentTime()`, bit 1 = clk posedge, bit 2 = `ev.isFired()`; `ev.clearFired()` after trigger eval.
- Order inside `_eval_phase__act`: eval_triggers -> `_timing_commit` (non-fired schedulers: `.commit(desc)`) -> `any()` -> pre/nba merge -> `_timing_resume` (if trigger bit then `sched.resume(desc)`) -> act body.
- `eventsPending()` = `!__VdlySched.empty()`; `nextTimeSlot()` forwards. Without timing `nextTimeSlot()` is `VL_FATAL "No delays in the design"`.
- Coroutines may land in a `__Slow.cpp` when they are in initial blocks.

---------------------------------------------------------------------------------------------------

## 4. Rust emission design for Carcilator

Objective: faster simulation AND lower total build (generate + compile + link) time than Verilator + g++.

### 4.1 Crate structure

- `carcilator-rt` (prebuilt once, shipped as rlib + optional dylib/`.so` for dev): `Wide` ops, `TriggerVec<const W: usize>`, `DelayScheduler`, `TriggerScheduler`, `EvalLoop`, exec graph runner with worker pool, DPI/VPI shims, vcd/fst writers, `$display` formatting. Verilator rebuilds its runtime per project; we do not. In release, link the rlib normally (inlines through `#[inline]`/cross-crate-inline). In dev, link a dylib with `-C prefer-dynamic`.
- ONE generated crate per design (`vmodel`), not a crate per module. Reasons: crates are the unit of parallel rustc front end (until the parallel front end matures), cross-crate generics/inlining need `#[inline]` and are blocked by monomorphization and metadata costs, and Verilator-style flattening already yields one big `Root` struct. Exception: `--hierarchical` blocks and huge IP blocks map to separate crates (compiled in parallel, linked via rlib) - a later phase.
- Modules within the crate map to Verilator's files: `root` (struct + ctor), `hot_<domain>_<n>` (nba/act/ico functions, split at the `--output-split-cfuncs` analogue), `cold_<n>` (static/initial/settle/final/ctor/reset/trace decl), `execgraph` (data tables), `consts` (const pool as `static` arrays), `dpi`, `trace_<n>`. File granularity = codegen granularity: rustc partitions a crate into CGUs by module, so each generated module is a natural CGU. With `-C codegen-units=N` (N = ncores, up to 256) and `-Z share-generics` not needed (no generics), LLVM backend work parallelises as gcc does with split files.
- Do NOT generate generics or trait objects in the hot path (the single `trait Model` linking rt to the generated crate, 4.5, is the one deliberate exception, monomorphized once), closures with captures, `impl Trait`, macros_rules-heavy code, or `#[derive]`: all increase rustc front end time. Emit flat `fn name(s: &mut Root)` with integer ops and calls to concrete `#[inline(always)]` leaf helpers from the rt (non-generic or const-generic only for widths, see 4.4 - width-specific helper instantiations should be bounded: emit local specialised fns if the count exceeds ~64 widths).

### 4.2 Keeping rustc compile time under gcc on huge designs

- Function size cap: rustc/LLVM are superlinear in function size (register allocation, SROA, GVN). Emit functions of ~1-4k MIR statements (analogue of `--output-split-cfuncs`), larger bodies split by domain/scope in V3Order exactly as Verilator does; the region function is a flat list of `if trig { f_n(s); }` calls with `#[inline(never)]` on bodies and `#[inline(always)]` only for width ops.
- Hot/cold opt-level split: put cold modules in a separate CGU group with `#[cold]` and `#[optimize(size)]` (nightly) or, on stable, compile cold code in a second small crate with `opt-level=1`. Hot crate `opt-level=3` or `2`; measure, since 3 vs 2 often changes little for straight-line integer code and costs compile time. Prefer `opt-level=2` default, `-C llvm-args=-inline-threshold=...` tuned.
- `panic=abort`, `debug=0`, `overflow-checks=off`, `debug-assertions=off`, no `bounds-check` where proven (see 4.3), `-C target-cpu=native` optional, `-Zshare-generics` irrelevant, `-C relocation-model=static`, `-C link-arg=-fuse-ld=mold` (or lld). Linking a big statically-linked rlib set is mold-fast.
- `codegen-units`: 64-256 for full builds; incremental off for release (it disables some optimisation and adds dependency-graph overhead) but ON for the dev iteration profile (`incremental=true`, `codegen-units=256`, opt-level 1) where only changed modules recompile. Stable per-module ids (hash by module path + function index, not by global counter) keep incremental caches valid when one module of the RTL changes: this requires deterministic naming in the emitter, e.g. `nba_<scope>_<k>` where k is local to the scope, not global.
- Fast dev backend: Cranelift (`-Zcodegen-backend=cranelift`) for the edit/debug loop; expected (measure) ~2-5x faster codegen, slower runtime; use for tests/regressions; final perf runs use LLVM.
- sccache: key = emitted module text, so identical module output across regenerations is a cache hit. The emitter must be deterministic and produce stable text per module (including stable ordering and names). Content-hash file names (as DepSet does) so unchanged files keep their mtime (don't rewrite identical files).
- Avoid a `build.rs`/proc-macros/serde/regex in the generated crate: `no_std` + `core` only where possible.
- Wide-arith: don't call generic bigint crates; no `num-bigint`.
- Pipeline concurrency: start `rustc` on completed modules while the emitter is still producing the remaining ones? rustc needs the entire crate, so instead split the design into K independent crates (hier blocks or equal-size partitions of the NBA function set) when the design is huge - each compiles in parallel with full rustc front-end parallelism, and K small rlibs link instantly. Cross-crate calls cost an indirect call unless `#[inline]` - fine, the partition boundaries are at function granularity anyway (calls between mtask-sized functions).
- Our own frontend/ordering must be fast; Verilator's own front end is single-threaded C++, so the budget is rustc vs gcc: ESTIMATES TO MEASURE: gcc `-Os` on 20k-unit files perhaps 1-3 s/file; rustc at similar sizes is slower per line but the CGU parallelism is the same. Expect to win by (a) no per-project runtime build (estimated 30-60 s of gcc time saved without ccache; measure), (b) smaller IR through const-size inline wide ops, (c) sccache/incremental reuse, (d) fewer, bigger-but-simpler functions.

### 4.3 State layout and safety

- One `#[repr(C)] struct Root { ... }` with all state, fields ordered to place trigger/prev bits and hot narrow ints together and wide arrays aligned (`#[repr(align(64))]` on the struct; cold/rare fields (vars only used in init/trace) at the end). Same role as `___024root` and `alignas(VL_CACHE_LINE_BYTES)`.
- Generated functions take `&mut Root` (`s: &mut Root`). Because `&mut` is `noalias`, LLVM can keep fields in registers across statements and reorder loads/stores, which C++ gets only via `__restrict` on `vlSymsp` (and not on `vlSelf` fields). The `std::ref(*vlSelf).get()` trick in C++ output is to defeat aliasing analysis problems; we do not need it.
- Arrays (unpacked arrays, memories): `Box<[T; N]>` or inline `[T; N]` with indices masked or proven in range; use `get_unchecked` only where the emitter proves (constant index, or index width <= log2 N) and `unsafe` otherwise guarded by an explicit `if idx < N` that returns X/0 per SV semantic. The out-of-range-read-yields-X rule means checks are required anyway; let LLVM hoist them.
- Narrow integers: map width w to u8/u16/u32/u64 with masking after ops that can overflow the width (same as Verilator); signed ops use `as i32` casts and arithmetic shifts. Use `wrapping_*` explicitly, with overflow-checks off anyway.
- 4-state? Verilator is 2-state; keep 2-state (with `--x-initial` randomisation optional) to match Verilator speed. A 4-state mode is a separate design.
- Threads: mtask functions run concurrently on the same `Root`. Safe Rust cannot express this; use a `SendPtr(*mut Root)` newtype and `unsafe { &mut *p }` inside each mtask. Soundness comes from the hazard-free exec graph (V3OrderParallel's `fixDataHazards` ensures any pair of unordered mtasks access disjoint variables, or at most read-read). Danger: two live `&mut Root` to the same object is technically UB and breaks `noalias` assumptions. Better: mtask functions take `*mut Root` and access fields through raw-pointer projections (`addr_of_mut!((*p).field)`), or the Root is split into `UnsafeCell`-based disjoint "state partitions" per mtask group produced by the emitter. Recommendation: serial path uses `&mut Root` (the fast common case); the parallel path uses a separate emission of the same function bodies taking `*mut Root` with field accesses through a macro-free `unsafe` raw projection helper. Only emit the dual forms for functions inside mtasks.
- Exec graph as data (copy Verilator's reference design): `static VERTICES: [Vertex; N]`, `static EDGES: [(u32,u32); M]`; runtime builds dependency counters; serial fallback below a cost threshold.

### 4.4 Wide arithmetic (where Rust beats C++)

- Widths <= 128: use `u128`/`i128` natively (LLVM emits add/adc, mul via 3 mul, shifts via shld/shrd). Verilator uses `VlWide<4>` + `VL_*_W` loops for >64 bits; our version is branch-free inline code.
- Widths > 128: fixed-size `[u64; N]` with `const N` unrolled loops, using `carrying_add`/`borrowing_sub`/`widening_mul` if stabilized in the targeted toolchain (check), else `overflowing_add` pairs; LLVM maps either to adc chains and 64-bit limbs (half as many limbs as Verilator's 32-bit words). Make helpers `#[inline(always)] fn add_n<const N: usize>`: const generics monomorphize per N; limit distinct N by rounding widths up to limb counts (distinct values are few).
- Bitwise ops (and/or/xor/not) on `[u64; N]` auto-vectorise; Verilator's 32-bit words vectorise less often.
- Slices/concats at compile-time constant offsets lower to direct limb shifts: emit shift-by-const as straight-line code (no loop).
- Multiplies/divides >128 bits are rare: call the rt's `mul_n`/`divmod_n` (schoolbook, `#[inline(never)]`).
- Mask the top limb only after ops that can set bits above the width.

### 4.5 Eval loop, triggers, timing

- Follow the reference split: regions are plain functions `fn eval_act(s:&mut Root)->bool`, etc.; the loop lives in the precompiled `carcilator-rt::EvalLoop` and calls the model through a `trait Model` (static dispatch, `eval<M: Model>` monomorphised once per design: one generic instance only). With LTO the calls inline; without it the call overhead is ~1 call per region iteration - negligible, but make the hot ACT/NBA wrappers `#[inline]` in the generated crate when the design is small (the specialisation case: tiny designs where overhead matters).
- Triggers: `[u64; W]` in `Root` (W known at generation time), with per-trigger `prev` fields. Edge detect `(cur & !prev) != 0` on narrow ints: emit as `(cur as u64 & !prev) & 1`. Compute all triggers with branch-free code, then `any` via OR-reduce.
- Fast path: designs with a single clock and no comb loops, no timing, no ico: `eval` collapses to `loop { if trig_clk { nba(s); } else break }` - do this specialization in the generator (Verilator cannot as the loops are runtime/generic).
- Timing/coroutines: stable Rust has no generator/coroutine syntax (`async` is available but drags in `Future`/`Pin`/executors and is heavy to compile). Lower each suspendable process to an explicit state machine in the emitter: `struct Proc_N { pc: u32, ... saved locals }` stored in `Root`, function `fn proc_N(s:&mut Root)->Wait` with a `match s.proc_N.pc` jump table; each suspension returns a `Wait::{Delay(t), Event(trigger_idx), Zero}` and sets next `pc`. Locals live across suspensions are spilled into the process struct. The rt's `DelayScheduler` stores `(time, proc_id)` in a binary heap/timing wheel; `TriggerScheduler` stores waiting proc ids per trigger bit. This is cheaper than C++20 coroutines (no heap frames; Verilator's `VlCoroutine` allocates frames).
- `fork/join`, `wait`, tasks with timing controls: tasks that can suspend become additional state machines with a call stack encoded as nested `pc`s; `fork` spawns child proc ids and a join counter.
- Main loop provided by the rt: `while !finished && (eventsPending) { time = next; eval }`, plus a `Runner` API analogous to the generated `Vtop_main.cpp`.

### 4.6 Performance levers beyond C++

- `noalias` from `&mut Root` (above).
- No `std::ref`/`__restrict` workarounds; each fn can load a field once and keep in a register.
- Whole-program LTO between model crate and the runtime (`lto="fat"` for final perf, `thin` or off for dev), so `EvalLoop`, wide ops, and scheduler fast paths inline. Verilator never LTOs the runtime in the default build.
- PGO: Verilator has `--prof-pgo` for mtask costs but gcc PGO is user-driven. We can ship a `carcilator pgo` command: build instrumented, run a testbench for N cycles, rebuild with `-Cprofile-use` (the mtask cost model can also use the measured profile).
- `-C target-cpu=native` + AVX2/AVX-512 auto-vectorisation of wide bitwise ops and array loops (V3Reloop-style loops).
- Compact trigger/NBA storage: keep `__Vdly` shadow variables adjacent to their sources.
- Branch hints: `#[cold]` on unlikely paths (assert failures, $finish checks), `core::hint::likely` unstable; use `#[cold] fn` calls.
- Dead-simple code is easier for LLVM than the macro-heavy C++ with `VL_*` inline calls and `std::ref` indirection.

### 4.7 Risks and open points

- rustc compile time is the main risk; mitigations in 4.2. Benchmark early with a synthetic 1M-statement design in three shapes: one huge fn, 10k fns/one crate, 10k fns/50 crates.
- Parallel `&mut Root` aliasing (4.3).
- Wide-width helper monomorphization explosion (bound by limb-count rounding).
- Coroutine lowering complexity (tasks with nested timing, fork/join, disable).
- Version drift: follow the reference's `VEval` list; the region-function ABI is the contract between generated code and `carcilator-rt`.
- Determinism (stable names/ordering) is both a correctness (reproducible regressions) and a build-time (cache hits) requirement.

---------------------------------------------------------------------------------------------------

## 5. Quick map: Verilator source -> carcilator component

| Verilator | Carcilator |
|---|---|
| V3Sched.cpp (`schedule`, `createEvalRegion`, `createEval`) | `sched::schedule` + region function emitters |
| V3SchedPartition / Replicate / Acyclic / Trigger / Timing | `sched::{partition, replicate, break_cycles, triggers, timing}` |
| V3Order.cpp, OrderGraphBuilder, MoveGraph, CFuncEmitter | `order::{graph, process_domains, move_graph, serialize, emit_funcs}` |
| V3OrderParallel / V3ExecGraph | `order::parallel` (+ contraction + fix hazards) |
| V3EmitCModel / Syms / Headers / Imp / Func | `emit::{model, syms, root_struct, fn_bodies, expr}` |
| V3EmitCExecGraph | `emit::exec_graph` (data tables) |
| V3EmitCConstPool | `emit::consts` |
| V3EmitMk / V3EmitCPch | `emit::cargo` (Cargo.toml, `.cargo/config.toml`, profiles) |
| `VerilatedEvalLoop`, `VlTriggerVec`, `VlDelayScheduler`, `VlTriggerScheduler`, `VlExecGraph` | `carcilator-rt` |
