# 03 - Verilator runtime library (include/) map and Rust runtime proposal

Source: `/root/verilator-og-reference/include` (read-only; this is a 2026-dev tree: it already has `VerilatedEvalLoop`, `VlExecGraph`, `VlCovRegistry`/covergroups, `verilated_force.h`, `verilated_std.sv`, `AGENTS.md`). Total 41,550 lines across 83 files. Line counts are `wc -l`. Everything below was read from the tree; claims about generated-code usage are inferred from header API shape plus `grep` of `src/`, not from reading `src/V3Emit*`; the emitter recon (other doc) is authoritative on exact call sites.

## 1. File inventory

### 1.1 Core
| File | Lines | Purpose |
|---|---:|---|
| verilatedos.h | 805 | Portability: compiler attributes (`VL_ATTR_*`, `VL_LIKELY/UNLIKELY`), thread-safety annotations `VL_PURE > VL_MT_SAFE > VL_MT_STABLE > VL_MT_UNSAFE`, `VL_GUARDED_BY`, `VL_CPU_RELAX`, `VL_PREFETCH_RD`, `VL_CACHE_LINE_BYTES`, `VlOs::` (getProcessDefaultParallelism, memory/time helpers) |
| verilatedos_c.h | 225 | `VlOs` implementations (CPU count, wall/cpu time, getenv, memory use) |
| verilated_config.h.in | 30 | Version / product-name config |
| verilated_intrinsics.h | 45 | SIMD intrinsics includes (only used in a few VL_*_W fast paths) |
| verilated.h | 1430 | Public core API. Typedefs `CData=u8 SData=u16 IData=u32 QData=u64 EData=u32`. `VerilatedMutex/LockGuard`, `VerilatedModel` (abstract base, all `eval*` virtuals), `VerilatedEvalLoop` (act/nba/inact/react/obs/ico/stl region loop + convergence check), `VerilatedContext` (time, seed, argv/plusargs, error/finish state, assert-ctl masks, fd table, thread pool, trace/cov/profiler hooks, `serialized1Ptr`), `VerilatedSyms`, `VerilatedScope` (+ `VlVarTableEntry`/`VlScopeTableEntry`/`VlHierTableEntry` constexpr tables), `VerilatedHierarchy`, `Verilated::` static facade (see 2.3) |
| verilated.cpp | 4691 | Implementation: `vl_finish/stop/fatal/warn` (weakly overridable via `VL_USER_*`), `_vl_vsformat` ($display engine), `VL_SFORMAT_NX`, `VL_FWRITEF_NX`, `_vl_vsscanf`, `VL_READMEM_N/WRITEMEM_N`, plusargs, file table, `VL_RANDOM*`, `VL_DIST_*`, context + scope + Imp tables, command-line `+verilator+*` parsing, VPI lib loading, `VerilatedEvalLoop::evalImpl` |
| verilated_funcs.h | 3810 | All `VL_*` operator macros/inlines the generated code calls (section 3) |
| verilated_types.h | 2472 | Data types: `VlWide`, `WDataInP/OutP`, `VlRNG`, `VlProcess`, `VlEvent`, `VlQueue`, `VlAssocArray`, `VlUnpacked`, `VlNBACommitQueue`, `VlClass/VlClassRef/VlDeleter`, `VlRandC`, `VlReadMem/VlWriteMem`, `VlSampleQueue` (section 2) |
| verilated_imp.h | 624 | Internal: `VerilatedMsg` + `VerilatedEvalMsgQueue` / `VerilatedThreadMsgQueue` (cross-thread `$display`/`$finish` marshalled to the eval thread), `VerilatedContextImp` (reinterpret-cast view over the context for private state), `VerilatedImp` (global scope registry, export-func table) |
| verilated_syms.h | 80 | `VerilatedScopeNameMap`, `VerilatedVarNameMap` (std::map keyed by C-string compare), `VerilatedHierarchyMap` |
| verilated_sym_props.h | 356 | `VerilatedRange`, `VerilatedVarProps` (width, dims, type, flags), `VerilatedDpiOpenVar` (open-array handle), `VerilatedVar`, `VerilatedForceControlSignals` |
| verilated.mk.in / verilated.v | 385 / 26 | Makefile glue; empty-ish top for lint. Not runtime. Carcilator replaces with Cargo. |

### 1.2 Scheduling / concurrency / language features
| File | Lines | Purpose |
|---|---:|---|
| verilated_timing.h/.cpp | 497/360 | `--timing` support, C++20 coroutines: `VlPromise`, `VlCoroutine`, `VlCoroutineHandle`, `VlDelayScheduler` (time-wheel `std::map`-like queue + zero-delay list + "forevered"), `VlTriggerScheduler`, `VlDynamicTriggerScheduler`, `VlForkSync/VlForkSyncState` |
| verilated_threads.h/.cpp | 309/325 | `VlWorkerThread` (mutex+condvar queue with optional spin-wait, pthread + NUMA/affinity), `VlThreadPool`, `VlThreadProgress`/`VlScheduleProgress` (cache-line-aligned atomics for dependency signalling), `VlExecGraph` (constexpr static MTask DAG: vertices w/ fn ptr + cost + trigger mask, edges, serial-cost cutoff `VL_THREADS_SERIAL_COST=80000`), `vl_invokeExecGraph` |
| verilated_profiler.h/.cpp | 312/225 | `--prof-exec` (`VlExecutionProfiler`, `VlExecutionRecord`, per-thread record buffers, rdtsc) and `--prof-pgo` (`VlPgoProfiler`) producing profile files read by `verilator_gantt`/PGO |
| verilated_random.h/.cpp | 1047/2010 | `VlRandomizer`: constraint-solving randomize(). Builds SMT-LIB 2.6 text and **spawns an external solver process** (fork/execvp, pipes; default `z3`, configurable `+verilator+solver+program`), parses `(get-value)` replies; `VlRandomVar`, `VlRandomArrayVarTemplate`, `VlStdRandomizer` (for `std::randomize`), dist/inside/array/assoc handling, solver log file |
| verilated_probdist.cpp | 213 | `$dist_*` (chi_square, erlang, exponential, normal, poisson, t, uniform) - port of IEEE 1364 reference algorithms |
| verilated_force.h | 379 | `VlForceVec`/`VlForceTypeInfo`: per-bit force/release masks for `force`/`release` (templates over scalar, VlWide, VlUnpacked) |
| verilated_std.sv | 311 | SV source of `package std` (mailbox, semaphore, process, randomize hooks); compiled *by the Verilator front end*, not C++. Carcilator's front end must ship/parse it. |
| verilated_std_waiver.vlt | 71 | Lint waivers for the above |

### 1.3 Introspection / foreign interfaces
| File | Lines | Purpose |
|---|---:|---|
| verilated_dpi.h/.cpp | 112/816 | DPI-C layer on top of `svdpi.h`: `VL_SET_*_SVBV/SVLV` pack-unpack helpers (generated DPI import wrappers call these), and **implementations of every `sv*` function** (`svGetScope/svSetScope`, open-array `svLeft/svHigh/svSize/svGetArrElemPtr...`, bit/part-select, `svPutUserData`, `svGetTime...`) |
| vltstd/svdpi.h | 544 | IEEE 1800 Annex H header, **verbatim C ABI** (`svBit`, `svLogic`, `svBitVecVal=u32`, `svLogicVecVal{aval,bval}`, `svOpenArrayHandle`, `svScope`) |
| vltstd/vpi_user.h | 1020 | IEEE 1364/1800 VPI C header (`s_vpi_value`, `s_cb_data`, `vpiHandle=uint32_t*`/opaque, 134 `vpi_*` prototypes) |
| vltstd/sv_vpi_user.h | 590 | SV VPI object/property constants |
| vltstd/veriuser.h | 31 | Legacy PLI stub |
| verilated_vpi.h/.cpp | 72/4947 | VPI implementation. ~41 distinct `vpi_*` entry points implemented as `extern "C"`, handle classes `VerilatedVpio*` (Var, Param, Module, Interface, Package, Modport, Range, iterators, IfaceRef...), callback tables (`cbValueChange`, `cbReadWriteSynch`, `cbAfterDelay`, `cbStartOfSimulation`, `cbEndOfSimulation`, ...), `VerilatedVpiError` (vpi_chk_error / vpi_get_vlog_info). User main loop calls `VerilatedVpi::callTimedCbs/callValueCbs/callCbs/cbNextDeadline/evalNeeded/clearEvalNeeded/doInertialPuts`. |

### 1.4 Coverage
| File | Lines | Purpose |
|---|---:|---|
| verilated_cov.h/.cpp | 256/546 | Line/toggle/branch/assert counter registry: `VerilatedCovContext`, `VerilatedCov`. Generated code registers `uint32_t/uint64_t` counters with key/value string tuples; `write()` emits the **coverage.dat** format consumed by `verilator_coverage` (format must stay stable) |
| verilated_cov_key.h | 159 | Key-name encoding for coverage.dat (`\001` / `\002` separators, short-key table) |
| verilated_cov_model.h | 88 | `VlCoverpointIf` interface between covergroup runtime and cov registry |
| verilated_covergroup.h/.cpp | 882/2408 | Functional coverage runtime: `VlCoverpoint(T)`, `VlCoverCross(T/Dyn)`, `VlCovergroupInst/Type`, merged-item accumulation, per-instance vs type coverage, `VlCovRegistry` (per-context), `VlCovNamer` |

### 1.5 Tracing / save / restore
| File | Lines | Purpose |
|---|---:|---|
| verilated_trace.h / _imp.h | 439/624 | Trace framework template `VerilatedTrace<Derived, Buffer>`: change-detect (`chg*` vs `full*`), code-numbering, optional **offload thread** (double-buffered command stream via `VlThreadPool` worker), `VerilatedTraceBuffer`, `VerilatedTraceConfig`, `VerilatedTraceBaseC` |
| verilated_vcd_c.h/.cpp | 358/694 | VCD writer (`VerilatedVcd`, `VerilatedVcdC`, `VerilatedVcdFile` virtual file for user redirection) |
| verilated_fst_c.h/.cpp | 307/430 | FST writer wrapper (`VerilatedFst`, `VerilatedFstC`) |
| fstcpp/ (8 files) | 260+119+83+388+39+901+916+269 = 2975 | In-tree C++ FST writer replacing GTKWave's `fstapi.c`; **depends on zlib + lz4** |
| verilated_saif_c.h/.cpp | 325/684 | SAIF activity writer (toggle/T0/T1/TX accumulation) |
| verilated_save.h/.cpp | 335/270 | `VerilatedSerialize/Deserialize` (`VerilatedSave/Restore`): binary checkpoint, `operator<<` of PODs, magic header + context serialized1 block |
| verilated_sc.h, verilated_sc_trace.h, verilated_{vcd,fst,saif}_sc.{h,cpp} | 52, 247, 57+24, 56+24, 56 | SystemC-only: `VlScBvExposer`, `VerilatedScTraceBase`, `VerilatedVcdSc/FstSc/SaifSc` (see section 8) |

## 2. Runtime API the generated code touches

### 2.1 Data types (verilated_types.h, verilated.h)
- **Scalars**: `CData/SData/IData/QData/EData`. Generated model fields are plain C scalars sized by next-power-of-two (<=8, <=16, <=32, <=64). **Invariant: bits above the declared width are kept zero** ("clean") - almost every VL_* op assumes it (`VL_CLEAN_*`, `VL_MASK_*`, `VL_ASSIGNCLEAN_W`). Floats are `double`/`float`, strings are `std::string` (`N`), 4-state is not natively supported (2-state; x randomized per `--x-initial`/`+verilator+rand+reset+`).
- **`VlWide<N>`**: `struct { EData m_storage[N]; }`, `==`, `<`, `&= |= ^= += *=`, `.at/.data/.size`. Passed to functions as `WDataInP` (const) / `WDataOutP` (mutable) - thin pointer wrappers (`WDataOutP::external()`) added for stricter typing. Every `_W` op takes `(words, out, a, b)`.
- **`VlUnpacked<T,N>`**: fixed `T m_storage[N]` with `operator[]`, `fill`, `sort/rsort/reverse/shuffle/unique/find*/min/max/sum/and/or/xor/product`, `operator==`, `<<` for display; N-dim = nested. `VlApplyIndices` for multi-dim index application; `VlNBACommitQueue` (full/partial) buffers delayed NBA writes to arrays and commits at NBA time.
- **`VlQueue<T, MaxSize>`**: `std::deque<T>` + SV queue API (`push_front/back`, `pop_*`, `insert`, `erase`, `atWrite`, `atWriteAppend`, `slice`, `sort/rsort(fn)`, `reverse`, `shuffle`, `unique`, `find*`, `min/max`, `sum`, `and_/or_/xor_/product`, `at`/`atDefault` returning default for OOB (+warning), `m_maxSize` bounded queues, `operator+` concat). Also `VL_GET/SET_QUEUE_BIT`.
- **`VlAssocArray<K,V>`**: `std::map<K,V>` (ordered) + `m_defaultValue`; `exists/first/last/next/prev` (returning int status and out-param, exactly SV semantics), `atWrite`, `at`, `erase`, `delete`, iteration, same reductions.
- **`VlClass` / `VlClassRef<T>` / `VlDeletable` / `VlDeleter` / `VlNull`**: intrusive, **atomic**-refcounted class objects (`m_counter` std::atomic<size_t>, starts at 1); `VlClassRef` is the smart pointer (copy = inc, dtor = dec; at 0 it posts to the `VlDeleter` which is drained at a safe point so destructor cascades don't recurse arbitrarily); `dynamic_cast<>`-based `VlClassRef::dynamicCast`; null-deref -> `Verilated::nullPointerError`. `VlClass` also holds `VlRNG` for per-object `srandom`, `shallowCopy`, virtual `clone`.
- **`VlProcess` / `VlProcessRef`**: SV `process` object: parent/children set, state (RUNNING/WAITING/SUSPENDED/KILLED/FINISHED), `kill/await/suspend/resume`, per-process `VlRNG`, thread-local `t_currentp`, `forkSyncOnKill`.
- **`VlEvent` / `VlAssignableEvent`**: `VlEventBase` has `fire()`, `clearFired`, `isFired`, `isTriggered()` (edge-visible for one timestep); `VlAssignableEvent` is a `shared_ptr<VlEvent>` for event handles that can alias.
- **Triggers**: There is **no `VlTriggerVec` in include/**. Trigger vectors are emitted into the generated model as plain `VlUnpacked<QData,N>` (or `std::array`) plus `dump*Triggers` functions; the runtime only offers `VlTriggerScheduler`, `VlDynamicTriggerScheduler` (see 2.5) and `VlExecGraph`'s trigger-mask mapping. Recon-02 (emitter) should confirm exact shapes.
- **`VlRNG`/`VlURNG`/`VlRNGReseeds`/`VlRandC`**: xoroshiro128+ state, `$urandom`, `VL_RANDOM_*`, `$urandom_range` `VL_URANDOM_RANGE_I`; `VlRandC` implements `randc` via a permutation table.
- **`VlReadMem` / `VlWriteMem`**: file-driven `$readmem*`/`$writemem*` helper classes (hex/bin, `@addr` handling, `_`, comments, width masking).
- **`VlSampleQueue`**: covergroup sampling deferral.
- **`VlFileLineDebug`**: filename+line carried through coroutine handles.

### 2.2 `VerilatedContext` / `VerilatedModel`
- A model is constructed `new Vtop{contextp, name}`; `VerilatedModel` base keeps `contextp()`. Eval is `eval()` -> `VerilatedEvalLoop::eval()` -> virtual `evalBegin, evalStatic, evalInitial, evalSample, {evalStl, evalIco, evalAct, evalInact, evalNba, evalObs, evalReact} (loop with converge limit, `dumpTriggers*` on failure), evalPostponed, evalEnd`, and `evalFinal` at `final()`. This replaces the older per-model-generated `_eval()` loop and is a significant cleanup for Carcilator: **the region loop can live in the Rust runtime generically over a `trait Model`**.
- Context state: `time(), timeInc(), timeunit/precision`, `randReset/randSeed`, `gotFinish/gotError/errorCount/errorLimit/fatalOnError`, `assertOn` + assert-ctl atomic masks (`$assertcontrol`), `quiet`, `threads()`, `commandArgs/commandArgsAdd/commandArgsPlusMatch`, `coveragep()`, `covergroupRegistryp()`, `trace()`, `dumpfile`, `profExec*`, `solver*`, `warnUnsatConstr`, `scopeFind/scopeNameMap/ifaceRefFind`, file descriptor table (`m_fdps` under `m_fdMutex`, MCD bits), `finishPending*` (atomic counter so multi-thread $finish takes effect at end of time step), `stopRequestReserve/Release`, `addModel`, `threadPoolp`, `prepareClone`/clone semantics (`threadPoolpOnClone`), `selfTestClearMagic` and `checkMagic` (0x... magic to detect use-after-free).
- `Verilated::` statics are thin forwarders to `threadContextp()` (thread-local current context, default global context created lazily) plus `flush/exit callbacks`, `mkdir`, DPI context (`dpiScope/dpiContext`, thread-local), mtask id, end-of-eval counters, error reporters (`nullPointerError`, `overWidthError`, `scTimePrecisionError`, `scTraceBeforeElaborationError`), `loadVpiLib`, `stackCheck`, `productName/Version`.

### 2.3 Global functions called by generated code (verilated.h / verilated_funcs.h)
Reporting: `vl_finish/vl_stop/vl_fatal/vl_warn` (all `VL_MT_UNSAFE`, weakly overridable), `VL_FINISH_MT/VL_STOP_MT/VL_FATAL_MT/VL_WARN_MT/VL_PRINTF_MT` (thread-safe variants that marshal to the eval thread via `VerilatedThreadMsgQueue`). `vl_time_stamp64()` is a weak user-supplied symbol (also legacy `sc_time_stamp()`); `VL_TIME_Q/VL_TIME_D/VL_TIME_ROUND/VL_TIME_UNITED_*`, `VL_PRINTTIMESCALE`, `VL_TIMEFORMAT_IINI`.

### 2.4 $display / strings / files
- Formatting engine is `_vl_vsformat` (verilated.cpp), reached via `VL_SFORMAT_NX(obits, destp, ...)`, `VL_SFORMATF_N_NX(format, argc, ...)`, `VL_WRITEF_NX(format, argc, ...)`, `VL_FWRITEF_NX(fd, format, argc, ...)`. They are **C varargs** (`int argc, ...`) taking per-arg type determined by the format conversions (`%d %x %b %o %h %s %c %t %m %l %e %f %g %p %u %z` etc.; width/zero-pad/left-justify rules; `%0d`; `%t` with `$timeformat`; `%m` hierarchical name via the scope). Rust cannot do C varargs from safe code; see section 7.
- `VL_FOPEN_NN/_MCD_N`, `VL_FCLOSE_I`, `VL_FFLUSH_I/_MT`, `VL_FGETS_*`, `VL_FREAD_I`, `VL_FSEEK_I/VL_FTELL_I`, `VL_FERROR_*`, `VL_GETC_N/VL_PUTC_N`, `VL_FSCANF_INX`, `VL_SSCANF_I{I,Q,W,N}NX`, `VL_READMEM_N/VL_WRITEMEM_N`, `VL_SYSTEM_I*`, `VL_TESTPLUSARGS_I`, `VL_VALUEPLUSARGS_IN{I,Q,W,D,N}`.
- Strings: `VL_CVT_PACK_STR_N*`, `VL_CVT_N_CSTR`, `VL_LEN_IN`, `VL_SUBSTR_N`, `VL_CMP_NN`, `VL_TOUPPER/LOWER_NN`, `VL_ATOI_N/VL_ATOREAL_N`, `VL_STRCASECMP`, `VL_REPLICATEN_*`, `VL_CONCATN_NNN`, `VL_NTOI_*` (string -> number), `VL_STACKTRACE`.

### 2.5 Timing runtime (only when `--timing`)
- C++20 coroutines. Generated process functions return `VlCoroutine`; `co_await` targets: `VlDelayScheduler::delay(ticks, process, file, line)` (also `waitForever`), `VlTriggerScheduler::trigger(ready, process, description, file, line)` (wait on trigger), `VlDynamicTriggerScheduler::{evaluation,...}` (wait(expr) loops), `VlForkSync::join(process,...)`, or another `VlCoroutine` (chained await via `m_continuation`).
- Lifetime rules baked in: `initial_suspend = suspend_never` (runs eagerly to first await), `final_suspend = suspend_never` (frame self-destructs), `unhandled_exception = abort`. `m_forever` propagates "suspended forever" up the await chain for cleanup. `VlCoroutineHandle` is move-only, destroys the frame if never resumed (model destruction) and marks its `VlProcess` FINISHED/KILLED.
- Driver protocol (done by generated `_eval` / `evalAct`): `delay.resume()` at each new time; `trigger.ready()/resume()` in act region; `resumeZeroDelay()` in inactive; `nextTimeSlot()`/`awaitingCurrentTime()`/`awaitingZeroDelay()` for the user's main loop and for `$finish`.
- Event semantics: `VlEvent` triggered flag visible only in the current time step; `VlAssignableEvent` aliasing.

### 2.6 Multithreading model
- Single logical simulation thread: model state is touched by the "eval thread"; `--threads N` splits the *single eval* into MTasks (static DAG, `VlExecGraph`) executed by `VlThreadPool` workers. The caller thread is also a worker (index 0 style). Dependencies between MTasks use `VlThreadProgress`/`VlScheduleProgress` (atomic counters, cache-line aligned, spin-then-yield wait). `VlWorkerThread::dequeWork<SpinWait>` spins `VL_LOCK_SPINS` then blocks on a condvar.
- Generated code is entitled to **unsynchronized race-free sharing**: two MTasks never touch the same model variable except via explicit dependency edges (acquire/release on the progress atomics provide the happens-before). So the Rust model must be a raw-pointer/`UnsafeCell` struct shared as `*mut Self` (`VlSelfP`), not `&mut`.
- Anything user-visible from a worker (`$display`, `$finish`, `$fatal`) must be queued: `VerilatedThreadMsgQueue` (thread-local) -> `VerilatedEvalMsgQueue` -> flushed in `Verilated::endOfEval()`. `Verilated::t_s` thread-locals: context, mtask id, DPI scope, `t_endOfEvalReqd`.
- Trace offload uses a *separate* worker thread from the pool (`VerilatedTrace` double-buffers with `m_offloadBuffers`).
- Memory model: `std::atomic` only for refcounts, progress counters, finish/stop flags, assert masks; everything else plain loads/stores with the MTask graph providing ordering. Context accessors are `VL_MT_SAFE` reads of plain fields guarded by mutex or atomic.

## 3. Operator library (verilated_funcs.h, 3810 lines)
Naming: `VL_<OP>_<outW-inW-inW>` with letters I=u32 (IData; also CData/SData after promotion), Q=u64, W=wide, N=string, D=double, E=generic (template over width class), plus S for signed. Families (non-exhaustive, all appear in the grep of the file):
- Bit-manip & reductions: `VL_REDAND/REDOR/REDXOR_{2..64,W}`, `VL_COUNTONES/COUNTBITS_{E,I,Q,W}`, `VL_ONEHOT/ONEHOT0`, `VL_CLOG2`, `VL_MOSTSETBITP1`, `VL_BITSEL_*`, `VL_SEL_*`, `VL_ASSIGNBIT_*`, `VL_ASSIGNSEL_*`, `VL_SELASSIGN_*`, `VL_SIGN_*/VL_EXTEND(S)_*`, `VL_MASK_{E,I,Q}`, `VL_BITWORD_E/VL_BITBIT_*`.
- Wide arithmetic: `VL_ADD_W, VL_SUB_W, VL_MUL_W, VL_MULS_WWW, VL_DIV(S)_{III,QQQ,WWW}, VL_MODDIV(S)_*, VL_POW(SS)_{III..WWW}, VL_NEGATE_W, VL_NOT_W, VL_AND/OR/XOR_W, VL_EQ/NEQ_W, VL_LT/GT/LTE/GTE_W (+S variants for I/Q/W), VL_SHIFTL/SHIFTR/SHIFTRS_{III..WWW}, VL_CHANGEXOR_W`.
- Concatenation/replication/streaming: `VL_CONCAT_{III..WWW}`, `VL_REPLICATE_*`, `VL_STREAML/STREAMR_*`, `VL_STREAML_FAST_*`, `VL_PACK_*/VL_UNPACK_*` (pack unpacked arrays into packed ints; `VL_PACK_REVERSED`, `VL_UNPACK_REVERSED`, `VL_CVT_UNPACK_TO_Q/..UNPACK`), `VL_MATCHMASKED_*` (casex/casez/inside).
- Constants: `VL_CONST_W_{1..8}X`, `VL_CONSTHI/LO_W_*`, `VL_ALLONES_W`, `VL_ZERO_W`, `VL_ASSIGN_W`, `VL_MEMSET_ZERO/ONES_W`, `VL_MEMCPY_W`, `VL_SET_{WI,WQ,QW,QII}`, `VL_ASSIGNCLEAN_W`, `VL_CLEAN_*`, `VL_COND_WIWW`.
- Real/int conversion: `VL_ITOR_D_*, VL_ISTOR_D_*, VL_RTOI_*, VL_RTOIROUND_*, VL_CVT_D_Q/Q_D, VL_CVT_I_FP`, `VL_ROUND/TRUNC/EUL`.
- Randomization/init: `VL_RAND_RESET_{I,Q,W}`, `VL_SCOPED_RAND_RESET_*`, `VL_RANDOM_{I,Q,W,SEEDED_II}`, `VL_URANDOM_*`, `VL_DIST_*`, `VL_ZERO_RESET_W`.
- Misc: `VL_PRINTF_MT`, `VL_INPLACE_CONSTRUCT/DESTRUCT`, `VL_MURMUR64_HASH`, `VL_PREFETCH_RD`, `VL_UNPACKED_FILL`, `VL_ZERO_INIT_QUEUE_ELEM`.
All are `static inline` header functions: they are *the* performance-critical surface (sections 5, 6).

## 4. C ABI surfaces that MUST be preserved

1. **DPI-C (svdpi.h)**. User C/C++ code `#include "svdpi.h"` and exports/imports plain C functions. Must keep: `svBit/svLogic/svBitVecVal/svLogicVecVal{aval,bval}/svOpenArrayHandle/svScope/svBitVecVal` layout; every `sv*` entry point listed in svdpi.h (about 45: svGetScope, svSetScope, svGetNameFromScope, svGetScopeFromName, svPutUserData, svGetUserData, svGetCallerInfo, svIsDisabledState, svAckDisabledState, svGetTime/TimeUnit/TimePrecision, open-array queries/accessors, bit/part selects, packed-array helpers). Generated DPI import wrappers marshal Rust values to the C types: `int`->i32, `longint`->i64, `bit[N]`->`svBitVecVal*` (u32 words, ceil(N/32), top word masked), `logic`->`svLogicVecVal*` (bval = 0 in Verilator, 2-state), `string`->`const char*`, `chandle`->`void*`, arrays->`svOpenArrayHandle`, `real`->`double`. DPI exports (SV functions callable from C) are emitted as `extern "C"` symbols with the C-name mangling mandated by the LRM; the DPI "scope" is thread-local state (`Verilated::dpiScope`) set before each import call. Verilator compiles *user DPI .c/.cpp with the same C++ toolchain*; with Carcilator they link into the Rust binary/cdylib via `cc` crate or pre-built objects, so `#[no_mangle] extern "C"` is mandatory for every `sv*` and every export.
2. **VPI (vpi_user.h / sv_vpi_user.h)**. Same: user code compiled separately against `vpi_user.h` calls `vpi_register_cb, vpi_get_value, vpi_put_value, vpi_handle_by_name, vpi_iterate, vpi_scan, vpi_get, vpi_get_str, vpi_handle, vpi_release_handle, vpi_free_object, vpi_control, vpi_get_time, vpi_remove_cb, vpi_chk_error, vpi_get_vlog_info, vpi_register_systf` (stub), etc. Keep struct layouts (`s_vpi_value`, `s_vpi_time`, `s_cb_data`, `s_vpi_vlog_info`, `s_vpi_error_info`, `t_vpi_delay`...) as `#[repr(C)]`. `vpiHandle` is an opaque pointer to a `VerilatedVpio` subclass object (virtual dispatch + `castp<T>()` with `type()` tag check), so Rust uses a tagged `Box<VpiObject>` enum whose pointer is cast to `vpiHandle`. Verilator loads VPI libs at run time through `+verilator+vpi+lib` (`Verilated::loadVpiLib` using `dlopen`) and the registered startup routines table `vlog_startup_routines`.
3. **Runtime hooks consumed by user C++ main** (the "testbench ABI" for the wrapper): `VerilatedContext` API, `Vtop::eval()`, `Verilated::commandArgs`, `vl_time_stamp64()` / `sc_time_stamp()` weak symbols, `VerilatedVpi::*`, `VerilatedVcdC/FstC` `open/dump/close`. Carcilator will have a Rust API first; a **thin C shim crate** (`carcilator-capi`, `cbindgen`-generated header with `extern "C"` mirrors: `vl_ctx_new`, `vl_model_eval`, `vl_ctx_time`, ..., plus a C++ header-only wrapper presenting `VerilatedContext`/`Vtop` look-alikes) is the only practical way to let existing C++ harnesses (cocotb's VPI path, Verilator-style `sim_main.cpp`) link. C++ vtables/ABI cannot be matched, so source-compat (header shim) rather than binary-compat is the realistic target.
4. **On-disk formats**: `coverage.dat` (verilated_cov*), VCD/FST/SAIF, save/restore binary (our own is OK but must self-version), `+verilator+*` plusargs, profile files `prof_exec`/`prof.vlt` (for `verilator_gantt`/PGO - optional).

## 5. Proposed Rust runtime crate layout

Workspace: `carcilator-rt` (core, `no_std`-friendly where practical, `#![forbid(unsafe_op_in_unsafe_fn)]`), with optional crates split by dependency weight. Generated code depends only on `carcilator-rt` (re-exports everything under `vl::`).

```
carcilator-rt/
  src/
    lib.rs            // pub use of all; feature flags: timing, threads, trace-vcd, trace-fst, trace-saif, cov, dpi, vpi, random, save, profile, systemc(off)
    types/
      scalar.rs       // type CData=u8,SData=u16,IData=u32,QData=u64,EData=u32; mask fns (const fn mask_i(bits))
      wide.rs         // #[repr(transparent)] struct VlWide<const N: usize>([u32; N]); WDataIn=&[u32], WDataOut=&mut [u32]
      unpacked.rs     // VlUnpacked<T, const N: usize>([T;N]); multi-dim via nested
      queue.rs        // VlQueue<T, const MAX: usize=0> over VecDeque<T>
      assoc.rs        // VlAssocArray<K: Ord, V> over BTreeMap (ordering semantics required)
      string.rs       // VlStr = String-like newtype (byte string; SV strings are not UTF-8-guaranteed => Vec<u8>)
      class.rs        // VlClass trait + VlClassRef<T: ?Sized> (see 5.3), VlDeleter, VlNull
      event.rs        // VlEvent, VlAssignableEvent
      process.rs      // VlProcess, VlProcessRef (Rc-like, !Send)
      nba.rs          // VlNBACommitQueue
      rng.rs          // VlRNG (xoroshiro128+, bit-identical to Verilator), VlURNG, VlRandC
    ops/              // the VL_*_W family
      narrow.rs       // I/Q ops: all #[inline(always)] const-friendly
      wide.rs         // add/sub/mul/div/shift/cmp... on &[u32]; #[inline] (with const-generic N specialisation)
      cmp_signed.rs, reduce.rs, select.rs, concat.rs, stream.rs, pack.rs, real.rs, cvt.rs
    scheduler/
      model.rs        // trait VerilatedModel { fn eval_static/initial/sample/stl/ico/act/inact/nba/obs/react/postponed/final/dump_triggers_* }
      eval_loop.rs    // VerilatedEvalLoop::eval, converge-limit check
      context.rs      // VerilatedContext (Arc-free, Box'd; raw ptr handles for models)
      verilated.rs    // `Verilated` statics => free functions + thread_local! CURRENT_CTX
      scope.rs, syms.rs, sym_props.rs  // VerilatedScope/Var tables built from const arrays (VlVarTableEntry equivalents)
      imp.rs          // message queues, export-func table
    timing/ (feature=timing)  // see 5.4
    threads/ (feature=threads)  // see 5.5
    fmt/              // $display engine: vl_vsformat, scanf, readmem/writemem, file table, plusargs
    random/ (feature=random)  // VlRandomizer + SMT solver subprocess
    dist.rs           // $dist_* (port verilated_probdist.cpp literally; bit-exact required)
    force.rs          // VlForceVec
    cov/ (feature=cov)        // cov registry, coverage.dat writer, covergroup
    trace/ (feature=...)      // trait TraceBackend, VerilatedTrace<B>, vcd.rs, fst.rs, saif.rs, offload
    save.rs           // VerilatedSave/Restore
    profile.rs        // exec + pgo
    std_pkg/verilated_std.sv  // shipped to the front end, include_str!
carcilator-dpi/     // extern "C" svdpi implementation + VL_SET_*_SVBV helpers; cdylib-safe
carcilator-vpi/     // extern "C" vpi_* implementation, #[repr(C)] structs from bindgen of vpi_user.h/sv_vpi_user.h
carcilator-capi/    // cbindgen C header + C++ shim headers for legacy harnesses
carcilator-fst/     // pure-Rust FST writer (port of fstcpp); zlib via flate2, lz4 via lz4_flex
```

### 5.1 What MUST be `#[inline]`/`#[inline(always)]`
Everything called from generated eval code per cycle: all of `ops/` narrow + const-N wide ops (use `#[inline(always)]` for I/Q, `#[inline]` for W since LLVM should choose unroll based on const N), `mask_*`, `VlWide` index/ops, `VlUnpacked`/`VlQueue` `at`/`push`/`size`/`atWrite` fast paths, `VlClassRef` clone/drop, `VlEvent` fire/triggered, `VlNBACommitQueue::{enqueue,commit}`, `VlProcess::currentp`, context `time()`, trigger-set helpers, `VlRNG::next`, the `Verilated::mtaskId` accessor. Slow paths (formatting, file I/O, VPI, trace flush, randomize, error reporting) are `#[cold]`/`#[inline(never)]`; error paths (`overWidthError`, `nullPointerError`) `#[cold] -> !`. Cross-crate inlining: since generated crate is a separate crate, `#[inline]` is mandatory for generic-less functions or they will not inline without LTO. Set `codegen-units=1`/`lto="thin"` in the generated project's profile; also `#[repr(C, align)]` on hot model structs is up to the emitter.
Bounds checks: use `get_unchecked` in wide ops under `debug_assert!` (words count is a const); expose a `unsafe fn` set with safe wrappers only where the emitter cannot prove bounds. Emit `N` as a const generic wherever possible so LLVM fully unrolls.

### 5.2 Wide arithmetic mapping
- C: `VL_ADD_W(words, owp, lwp, rwp)` loops with a 64-bit carry; Rust: `pub fn add_w<const N: usize>(out: &mut [u32;N], a: &[u32;N], b: &[u32;N])` using `u32::carrying_add` (stable as `overflowing_add` chain; `carrying_add` is nightly) - process as `u64` accumulate. Prefer fixed arrays `&[u32; N]`; the C version's runtime `words` int maps to `N`. Provide a `&[u32]` slice version for DPI/dynamic cases.
- `VlWide<N>` is `#[repr(transparent)] [u32; N]`, aliasing ok because the C code allows `out` aliasing `in` (e.g. `VL_AND_W(N,*this,*this,rhs)`); in Rust, use `*mut`/`&Cell` or specialised `*_assign` forms (`add_w_inplace`) to avoid `&mut`+`&` aliasing UB. Emitter should pass `*mut u32` pointers for ops where outputs may alias inputs (VL_SHIFTL_WWW, VL_NEGATE_INPLACE_W...). Safest: internal impls on raw pointers, safe wrappers for the non-aliasing case.
- Multiplication/division/modulus: schoolbook (Knuth D for div) on u32 limbs, bit-exact vs. Verilator including divide-by-zero => all-ones/X behaviour (C code returns 0 / sets to 'x' via warning; check `VL_DIV_WWW` zero case: returns 0 with `VL_DIV_BY_ZERO` ignoring - port literally). `VL_POW_*` port square-and-multiply; `VL_POWSS_*` signed variants have specific negative-exponent rules (port exactly, including `VL_POW_III` overflow wrap).
- Do **not** use `num-bigint`/`ruint` in the hot path: need fixed-width wrap semantics with bit masking and aliasing; `ruint` (`Uint<BITS,LIMBS>`) is OK as reference oracle in tests.
- 128-bit: Rust has native `u128`; may specialise N<=4 ops through `u128`/`u64` (not what Verilator does but allowed since results are identical).
- Shifts by wide amounts, signed shifts (`SHIFTRS`), `VL_SEL_*`, `VL_ASSIGNSEL_*` with arbitrary bit offsets: port word-by-word, never bit-by-bit (AGENTS.md rule).

### 5.3 Class model
`VlClassRef<T>` as an `Rc`-like intrusive pointer: Verilated uses **atomic** counts because MTasks may share classes; to be faithful, use `Arc`-style `AtomicUsize` (cost on single-thread builds). Proposal: a cargo feature `threads` selects atomic vs plain `Cell<usize>` counts. Deleter queue (`VlDeleter`) must be preserved: delayed destruction at a safe point. Polymorphism: `dyn VlClass` + `Any` for `$cast` (Verilator uses `dynamic_cast`). Null: `Option`-like with explicit panic path producing Verilator's message. Classes are heap objects accessed through raw pointer from `&self` - use interior mutability (`UnsafeCell`) or `unsafe` `as_mut()` helpers because SV class fields are freely mutated through shared refs.

### 5.4 Coroutines -> Rust
Options:
1. **Native `async fn` + `Future`** (recommended). Each SV process `initial/always/fork-branch` becomes `async fn proc(self: *mut Self, p: VlProcessRef)`; awaitables `Delay`, `TriggerWait`, `ForkJoin`, `DynTrigger` implement `Future`. We do **not** use tokio; a minimal single-threaded executor stores each top-level task as `Pin<Box<dyn Future<Output=()>>>` and `poll`s it with a no-op waker. Resumption is driven by the schedulers (they hold `TaskId`s and re-poll, not wakers). Semantic mapping: `initial_suspend=suspend_never` == eager first poll when spawned; `final_suspend=suspend_never` == drop the Box on `Ready`; `m_continuation` chains == `.await` of a child future is free in Rust (parent is polled again only when scheduler re-polls the *root task*, so schedulers must key on the root task; the child just returns Pending up). This is the key simplification: the VlPromise/continuation/m_forever machinery largely disappears, but "suspended forever" cleanup (`waitForever`) needs a `forevered` list of root tasks to drop at end.
   - Cost: allocation per spawned fork branch (same as C++ coroutine frames).
   - Caveat: async fn frames hold `*mut Self` raw pointers across await - `unsafe` but identical to C++.
   - `fork ... join_none` needs `spawn()` returning a `VlProcessRef` with kill support: `VlProcess::kill` sets KILLED; scheduler drops the root task (dropping future == `coro.destroy()`), and runs `forkSyncOnKill` callbacks.
2. Hand-written state machines emitted by Carcilator (switch on `pc` field in a generated struct). Zero allocation, fully inlinable, but needs a CPS transform in the compiler (V3 has none; Verilator relies on C++20). Defer: rustc already generates exactly this from `async`, so (1) gives 95% with 5% of the effort. Reconsider only if profiling shows frame allocation dominates.
Stable-Rust requirement: `async fn` + manual `Context` with `Waker::noop()` (stable since 1.85). Scheduler data structures: `VlDelayScheduler` => `BTreeMap<u64, Vec<TaskRef>>` + `Vec` zero-delay; `VlTriggerScheduler` => three `Vec<TaskRef>` (awaiting, fired, toResume) exactly as the C++ `m_awaiting/m_fired/m_toResume` phases.

### 5.5 Threads
- Default: **hand-written pool** mirroring `VlThreadPool`/`VlWorkerThread`: persistent OS threads (`std::thread`), per-worker `Mutex<Vec<(fn,*mut Self)>>`+`Condvar`/atomic `ready_size` with bounded spin, `core_affinity`-style pinning via `libc::pthread_setaffinity_np` (NUMA assign optional), `VlThreadProgress` as `#[repr(align(64))] AtomicU32` spin/park. Static `VlExecGraph` emitted as `static` array in generated code. Reason: the schedule is a *static, pre-computed DAG* with sub-microsecond granularity; rayon's work stealing and dynamic join overhead (~µs, plus non-determinism of which worker runs which task) are a bad fit, and MTask->thread pinning is planned at compile time (thread affinity of MTasks matters for cache locality).
- **`crossbeam-utils`** for `CachePadded` and `Backoff` (spin->yield) and `crossbeam`'s `Parker` can replace hand-rolled spin loops; allowed reuse. `parking_lot` for `Mutex/Condvar` optional (smaller/faster than std).
- Trace offload thread: same pool (worker index reserved) or a plain `std::thread` + `std::sync::mpsc`/crossbeam channel of `Vec<u32>` command buffers; not latency-critical.
- Thread-local current context via `thread_local!` with `Cell<*mut VerilatedContext>` (`const` init to avoid lazy-init check on the hot path: `thread_local!{ static T: Cell<..> = const { Cell::new(null_mut()) } }`).

### 5.6 `$display` formatting
Keep the semantic core `vsformat(fmt: &[u8], args: &[VlFmtArg], ctx) -> Vec<u8>`; `VlFmtArg` = enum {I(u32,bits) | Q(u64,bits) | W(&[u32],bits) | S(&[u8]) | D(f64) | Scope(&VerilatedScope)}. Rather than C varargs, the Rust emitter should emit `vl_writef(fmt, &[arg, ...])` with a static format string pre-parsed at compile time into a `&'static [FmtPiece]` (satisfying the "no string parsing during simulation" rule of AGENTS.md and beating Verilator on speed), keeping the runtime parse path only for `$sformat`-with-dynamic-format. All width-padding rules (e.g. `%0d` min width, `%5d` space-pad, `%h` zero-pad to nibble count, `%s` leading-zero stripping of packed strings, `%t` using `$timeformat` and timeunit, `%e/%f/%g` mapped through C `snprintf` semantic - implement with `libc::snprintf` or port exactly; Rust's `{:e}` differs from C `%e`, so either call libc or use `ryu`+custom shaping) must be bit-exact with `_vl_vsformat` since golden output comparison is the project's test oracle.

### 5.7 Reuse vs write
| Piece | Reuse crate | Write |
|---|---|---|
| Atomics, cache padding, backoff | `crossbeam-utils` | pool/progress logic |
| Mutex/Condvar | `std` or `parking_lot` | |
| FST write | `flate2` (zlib), `lz4_flex` | port fstcpp writer (2.9k lines C++) - or reuse `fst-writer`/`wellen`-ecosystem if an acceptable writer crate exists (reader `fst-reader` exists; writer coverage is weaker, verify) |
| VCD write | none needed (simple) | port |
| SAIF | none | port |
| C-struct layouts | `libc` for POSIX types, `bindgen` once at build for vpi_user.h/svdpi.h (or hand `#[repr(C)]`; keep checked-in) | the function bodies |
| dlopen (VPI libs, DPI shared libs) | `libloading` | |
| Random solver subprocess | `std::process::Command` | SMT-LIB generation + response parser (2k lines port); keep the "solver is external z3/cvc5" contract (or optional embedded `z3` crate under feature) |
| xoroshiro RNG | none (must be bit-exact with Verilator's) | port VlRNG |
| $dist_* | none | literal port |
| Big ints | `ruint` only as test oracle | VL_*_W |
| Float formatting for `%e/%g` | `libc::snprintf` or `ryu` | glue |
| CLI plusargs | none | parsing of `+verilator+*` |
| Coverage file | none | writer for coverage.dat (format frozen) |
| Executor for coroutines | `futures-task::noop_waker` / std `Waker::noop` | schedulers |
| Save/restore | `std::io` | port |
| Profiler timestamps | `core::arch::x86_64::_rdtsc`/`quanta` | |
| Memory/CPU info (`VlOs`) | `num_cpus` / `std::thread::available_parallelism`, `libc` | |
| Hash (`VL_MURMUR64_HASH`) | none | port |
| Stack trace | `backtrace` | |
| Intrusive/ordered maps | `std::BTreeMap`/`VecDeque` | |

## 6. Performance-critical ranking
1. `ops/` narrow + const-size wide ops, mask/extend/select (every cycle, millions of calls).
2. `VlUnpacked`/`VlQueue`/`VlAssoc` element access, `VlNBACommitQueue`.
3. `VerilatedEvalLoop` trigger loop and `VlExecGraph` dispatch (thread handoff latency is the MT-scaling limiter).
4. Trigger/ coroutine scheduler (`--timing` designs).
5. Trace change-detect `chgBit/chgCData/... chgWData` (tight loops; inline the compare, outline the write).
6. Display formatting (only on print), file I/O (colder), randomize (solver latency dominated).

## 7. Divergences/risks for Rust
- **C varargs APIs** (`VL_WRITEF_NX`, `VL_SFORMAT*`, `VL_SSCANF*`, `VL_FSCANF`): replace with slice-of-enum; no ABI constraints since internal.
- **Aliasing**: C ops freely alias `out` with `in`; Rust needs raw pointers/`UnsafeCell` in the model struct (state shared across MTask threads as `*mut`), treat the model like C++, not like safe Rust.
- **Clean-bits invariant** is relied upon rather than checked; keep as a documented invariant, test with debug assertions (`VL_DEBUG`-equivalent feature) in CI.
- **Weak symbols** (`vl_time_stamp64`, `sc_time_stamp`, `VL_USER_FINISH/STOP/FATAL/WARN` overrides): stable Rust has no weak linkage. Provide a runtime registration API (`Verilated::set_time_stamp_fn`) and a C shim exporting the weak symbols with `#[linkage = "weak"]` (nightly) or a tiny C object file in `carcilator-capi` built by `cc`.
- **Global statics with multi-construct** ("Globals may multi-construct" in verilated.cpp for static-init order): use `static OnceLock`/const-initialised thread-locals.
- **`std::map` with C-string comparator** (`VerilatedCStrCmp`) for scope/var lookup: use `BTreeMap<&'static str,...>` or `HashMap` (VPI iteration order via `vpi_scan` should stay name-sorted to match, so keep BTreeMap).
- **Object lifetime magic** (`checkMagic`): unnecessary in Rust, drop.

## 8. SystemC parts
Files: `verilated_sc.h` (VlScBvExposer for `sc_bv` access), `verilated_sc_trace.h` (`VerilatedScTraceBase` as an `sc_object` hooked into SystemC elaboration `before_end_of_elaboration`/`start_of_simulation`), `verilated_{vcd,fst,saif}_sc.{h,cpp}`; plus `sc_time_stamp` in funcs.h; `Verilated::scTimePrecisionError/scTraceBeforeElaborationError`. They are compiled only with `--sc`/`SYSTEMC` and require the Accellera SystemC C++ library; the generated model with `--sc` *derives from `sc_module`* with `sc_in/sc_out/sc_signal` ports and an `SC_METHOD` evaluation.
Proposal: **do not support `--sc` in v1** (document as unsupported; it needs C++ template types `sc_dt::sc_bv<N>`, `sc_core::sc_module`, and static C++ constructors that cannot be expressed from Rust). If needed later: (a) a C++ glue module in `carcilator-capi` (`CarcilatorScModule : sc_module`) that wraps the C API of the Rust model and exposes `sc_in/sc_out` ports (header-only, user compiles it with SystemC; Rust never sees SystemC types); the SC trace classes would be reimplemented as thin forwarding objects over the Rust trace backends via the C ABI. Provide `sc_time_stamp`-style time injection through the Rust `set_time_stamp_fn`. (b) keep a feature gate `systemc` that fails at verilation time with a clear message otherwise. Note `--trace` in the *non-SC* build only uses the `*_c.*` classes, so VCD/FST/SAIF do not need SystemC.

## 9. Implementation order recommendation
1. types + ops + context + eval loop + $display/file basics (enough for no-timing designs, cocotb-less testbenches).
2. VCD trace; FST (needs fstcpp port); coverage.dat; save/restore.
3. DPI (svdpi) -> VPI (largest: 4.9k lines C++, ~41 vpi_* functions) since both are ABI contracts.
4. Timing (async executor + schedulers), classes, queues/assoc, randomize (SMT).
5. Threads (VlExecGraph pool), profiler, covergroups, SAIF.
6. C API/cbindgen shim; SystemC glue (optional).
