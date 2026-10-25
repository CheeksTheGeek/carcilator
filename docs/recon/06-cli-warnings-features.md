# 06 - CLI surface, warnings, control files, language-support matrix

Recon of `/root/verilator-og-reference` (Verilator newer than 5.052; docs mention 5.054; has `--json-only`, `--coverage-fsm`, `--fourstate`, SARIF).
Sources: `src/V3Options.cpp` (DECL_OPTION list), `src/V3Error.h`, `src/V3Control.cpp`, `src/verilog.l`, `docs/guide/{exe_verilator,exe_sim,exe_verilator_coverage,exe_verilator_gantt,exe_verilator_profcfunc,warnings,control,extensions,languages}.rst`.
Slang side: `/root/lab/slang/scripts/diagnostics.txt` (1400 lines), `/root/lab/slang/rust/sv-lang-kinds` (generated `DiagCode`, `TriviaKind`), `/root/lab/slang/rust/sv-lang{,-syntax}`.

Carcilator classes used throughout:

* **MUST** - affects accepted language, semantics, or the emitted model/API; needed for drop-in.
* **PORT-LATER** - behaviour-preserving or ancillary (trace, coverage reports, stats, protect, hierarchical); port after MUST set.
* **N/A-RUST** - C++/make/compiler plumbing; Rust equivalent named.
* **SLANG** - fully delegated to slang (Carcilator only forwards to `Driver`/`Preprocessor`/`CompilationOptions`).
* **ACCEPT-IGNORE** - Verilator itself ignores/deprecates; accept and discard silently (or with `DEPRECATED`).

---------------------------------------------------------------------------

## PART 1 - CLI surface

### 1.0 Invocation model

`verilator [options] top.v [other files]`. Positional files: `.v/.sv` = sources; `.vlt`-named control files (contain `` `verilator_config``) are read *before* sources; `.c/.cpp/.cc` (with `--exe`) = C++ wrapper (N/A-RUST: Carcilator takes a Rust `main`/harness crate instead, or `--binary`/`--main` generated driver); `.a/.o/.so` = link inputs (N/A-RUST: `--rustflags`/cargo `build.rs` link lines).
Option grammar (V3OptionParser): `-opt` and `--opt` interchangeable; `-Wno-X`, `--no-X` negation for boolean options (`--no-assert` etc.); `+define+`, `+incdir+`, `+libext+`, `+1800-2017ext+` plus-style; `-O3`, `-fno-<opt>`, `-Oletter`. `-f/-F` file expansion happens in V3Options before parsing; environment `VERILATOR_ROOT`, `VERILATOR_BIN`, `SYSTEMC*`, `MAKE`, `CXX`, `OBJCACHE`, `VERILATOR_*` read by `bin/verilator` wrapper (Perl) - Carcilator needs its own wrapper binary (Rust) so it can drop `VERILATOR_ROOT` search but should honour `VERILATOR_ROOT`-relative `include/` only for `--getenv` compat.

Output of a successful run: `--Mdir` (default `obj_dir`) with `V<prefix>.h/.cpp/__Syms/__Slow/__Dpi/__Trace*`, `.mk`, `__ver.d`, `__stats.txt`. Carcilator equivalent: `--Mdir` holds a cargo crate (`Cargo.toml`, `src/lib.rs`, `src/<prefix>_*.rs`) plus a `V<prefix>.rs` facade mirroring the Vtop API (`eval()`, `final_()`, ports as pub fields, `VerilatedContext`).

### 1.1 Source, language, preprocessor (all SLANG unless noted)

| Option | Meaning / default | Class | Note |
|---|---|---|---|
| positional `.v/.sv` | sources | SLANG | slang `SourceManager`; `.vlt` control files handled by Carcilator (Part 3) |
| `-f <file>` / `-F <file>` | command-file; `-F` paths relative to file | SLANG-ish | slang `--command-file`/`-f` exists (`-F` = relative-to-file variant, slang `Driver` supports both); Carcilator expands options *itself* because the file also holds Verilator-only options; reuse slang's tokenizer rules for quoting/`//` comments |
| `+incdir+dir`, `-I<dir>` | include dir | SLANG | `--relative-includes` (Verilator: search relative to *current* file first) = slang default behaviour for `` `include "x"`` is file-relative then include dirs; keep flag as ACCEPT |
| `-y <dir>`, `+libext+.v+.sv` (default `.v`,`.sv`), `-v <file>`, `-libmap`, `-work <lib>` (default `work`), `+librescan` (no-op) | library search | SLANG | slang `--libdir`/`-y`, `--libext`, `-v`, library maps (`--libmap`); `-work` map to default library name |
| `-D<name>[=v]`, `+define+name=v`, `-U<name>` | macros | SLANG | `-U` = slang `-U`/`--undefine` |
| `+1364-1995ext+<e>`, `+1364-2001ext+`, `+1364-2005ext+`, `+1800-2005ext+`, `+1800-2009ext+`, `+1800-2012ext+`, `+1800-2017ext+`, `+1800-2023ext+`, `+verilog1995ext+`, `+verilog2001ext+`, `+systemverilogext+` | file-extension -> language version map | MUST (small) | slang has no per-extension version; Carcilator maps ext->`` `begin_keywords`` version at file load (slang `--std` is global; per-file needs `KeywordVersion` option on the `SyntaxTree::fromFile`) |
| `--default-language`/`--language <1364-1995|1364-2001|1364-2001-noconfig|1364-2005|1800-2005|1800-2009|1800-2012|1800-2017|1800-2023|VAMS|1800+VAMS>` (default 1800-2023), `-sv` (= 1800-2023) | language | SLANG | slang `--std 1800-2017/2023`; Verilog-2001-era keyword sets via `begin_keywords`; VAMS NOT in slang (PORT-LATER, tiny subset ceil/exp/floor/ln/log/pow/sqrt/wreal) |
| `--top`, `--top-module <m>` | top | SLANG | slang `--top`; unlike Verilator slang errors when ambiguous roots unless `--top`; MULTITOP semantics are Carcilator's |
| `-G<name>=v`, `-pvalue+<name>=v` | top-level param override | SLANG | slang `-G`; value syntax Verilog literal / C literal / double / string - slang parses via `parseParamOverride` (verify C-literal `0x..`, `1.5`, `"str"` forms: gap list) |
| `--timescale <u/p>` (default `1ps/1ps`), `--timescale-override <u/p>` | default and forced timescale | SLANG | slang `--timescale` (default-timescale) exists; `-override` semantic (ignore `` `timescale`` directives) needs Carcilator post-pass over `` `timescale`` trivia/`TimeScale` or slang `TimeScaleOptions` - verify; MUST for `$time`/delay scaling |
| `-E` | preprocess only, to stdout | SLANG | slang `-E` / `--preprocess`; Verilator also prints `` `line`` markers; format differs (PORT-LATER) |
| `-P` | with `-E`, no line markers | SLANG | slang has an option to omit line directives in `-E` output [unconfirmed name] |
| `--dump-defines` | print defines at end | SLANG | slang `--macros-only`/`-E` ; PORT-LATER |
| `--preproc-comments`/`--pp-comments`, `--preproc-defines`, `--preproc-resolve`, `--preproc-token-limit` (40000), `-aslr`, `-gdb*`, `-rr`, `-valgrind` | misc | ACCEPT-IGNORE / PORT-LATER | `--preproc-token-limit`: map to slang `--max-include-depth`/macro-expansion-depth |
| `--relative-includes` | Verilator default: include names resolve relative to the CURRENT DIRECTORY; with the flag, relative to the referencing file (exe_verilator.rst L1864). slang's default is referencing-file-relative | MUST | Carcilator must disable slang's file-relative lookup unless the flag is given (put cwd first in the include search path), otherwise include resolution silently differs |
| `--pipe-filter <cmd>` | filter source through program | PORT-LATER | spawn process on each file before slang; slang has no hook |
| `--no-std`, `--no-std-package`, `--no-std-waiver` | skip builtin `std` package + its waivers | MUST | Verilator injects `std::` (process/semaphore/mailbox/randomize) as SV source; slang provides a built-in `std` package natively, so Carcilator only gates whether it is visible. The slang-side switch name is [unconfirmed]; if none exists, Carcilator rejects `std::` references itself |
| `--MMD`/`--MP`/`--skip-identical`/`--build-dep-bin` | deps | PORT-LATER | emit `.d` using slang `SourceManager` file list |
| `-CFLAGS` etc. | see 1.3 | N/A-RUST | |

Slang-only leniency switches that Verilator has no counterpart for must stay off by default (`--allow-*`, `--compat`, `--lint-only`, `-W...` slang syntax conflicts with Verilator `-Wno-X`): Carcilator parses `-W*` itself and never forwards raw `-W` to slang `Driver`; it sets slang diagnostics programmatically via `DiagnosticEngine::setSeverity`.

### 1.2 Output mode, naming, top-level artefacts

| Option | Meaning / default | Class | Rust mapping |
|---|---|---|---|
| `--cc` (default) | C++ output | MUST | `--rs` is the natural name; accept `--cc` as "Rust model" so scripts work |
| `--sc` | SystemC output | N/A-RUST | error "SystemC unsupported"; pins options below ignored |
| `--exe` | link executable with user .cpp | MUST | build bin crate; user wrapper = Rust file given positionally |
| `--build` | invoke make | N/A-RUST | invoke `cargo build` (profile from `-O`/`--rust-opt-level`) |
| `--binary` | `--main --exe --build --timing` | MUST | cargo bin crate with generated main |
| `--main` | generate `main()` driver | MUST | generate `main.rs` (clock/timing loop, `+verilator+` argv handling) |
| `--main-top-name <n>` | name of top instance in generated main | PORT-LATER | |
| `--make gmake|json` | which build files (cmake removed 5.046) | N/A-RUST | cargo is the only builder; `--make json` -> emit `Vprefix_input.json`-like metadata (PORT-LATER) |
| `-MAKEFLAGS`, `--build-jobs`/`-j`, `--verilate-jobs`, `--quiet-build`, `--output-groups[-size]`, `--output-split[-cfuncs|-ctrace]`, `--inline-cfuncs[-product]`, `--compiler gcc|clang|msvc`, `--compiler-include`, `-FI`, `-CFLAGS`, `-LDFLAGS`, `-LDLIBS`, `--runtime-debug`, `--pch`, `--prof-c`, `-O` of the C++ compiler (`-CFLAGS -O2`) | C++ build plumbing | N/A-RUST | cargo `-j`; `--rustflags`/`--cargo-arg`/`RUSTFLAGS`; codegen unit split via `--output-split` -> Rust modules size threshold (PORT-LATER, affects compile time only); `--runtime-debug` -> cargo `debug-assertions` |
| `--Mdir <dir>` (obj_dir), `--prefix <p>` (V<top>), `--mod-prefix <p>` | naming | MUST | crate dir, facade struct name `V<top>` |
| `-o <name>` | executable name | MUST | cargo bin name |
| `--l2-name <n>` (default `v`) / `--no-l2name` | name of top scope | MUST (affects hierarchical names `TOP.v.x` in VPI/trace) | |
| `--decorations none|medium|node`, `--no-decoration` | comments in output | PORT-LATER | |
| `--savable` | emit save/restore | PORT-LATER | `serde`-style `save()/restore()` on model |
| `--emit-accessors` | accessor methods for ports | PORT-LATER | Rust ports are pub fields; accessors trivial |
| `--lib-create <n>`, `--protect-lib`, `--protect-ids`, `--protect-key`, `--generate-key` | encrypted/isolated library | PORT-LATER | `.rlib` crate + obfuscated ids |
| `--hierarchical`, `--hierarchical-block`, `--hierarchical-child`, `--hierarchical-params-file`, `--hierarchical-threads` | per-`hier_block` sub-Verilations | PORT-LATER | one crate per hier block, cargo workspace |
| `--pins-bv <n>` (65), `--pins64`, `--pins-sc-uint`, `--pins-sc-biguint`, `--pins-sc-uint-bool`, `--pins-uint8`, `--pins-inout-enables` | port types | MUST for `--pins-uint8`/`--pins64`/`--pins-inout-enables` partially (Rust port types: `u8/u16/u32/u64/WData[]` already width-mapped; `-inout-enables` adds `__en`/`__out` ports) | `--pins-sc-*` N/A-RUST |
| `--dpi-hdr-only` | emit only `__Dpi.h` | MUST | emit `<prefix>__Dpi.rs` with `extern "C"` / `#[no_mangle]` signatures + a `.h` for C users |
| `--json-only`, `--json-only-output <f>`, `--json-only-meta-output <f>`, `--json-edit-nums`, `--json-ids` | dump netlist as JSON (replaces XML, which was removed 5.046) | PORT-LATER (but high value: tooling hook) | emit from Carcilator IR; schema differs unless AST is mirrored; document divergence |
| `--lint-only` | parse + all lints, no output (implies `--timing` unless `--no-timing` given) | MUST | the cheapest mode - proves the warning layer |
| `--flatten` | inline everything | PORT-LATER | `-fno-inline` / inline pass |
| `--help`, `-V`, `--version`, `--getenv <v>`, `--get-supported {COROUTINES,DEV_ASAN,DEV_GCOV,SYSTEMC,TSAN}` | introspection | MUST (`--version`, `-V`, `--getenv` are used by build systems/cocotb) | `--get-supported COROUTINES` -> 1 (Rust async/generators); SYSTEMC -> 0 |

### 1.3 Semantics-affecting options

| Option | Default | Meaning | Class | Notes for slang/Rust |
|---|---|---|---|---|
| `--assert` / `--no-assert` | ON (since 5.038) | enable immediate/concurrent assertions, `$stop` on fail | MUST | slang semantic: assertions are always in AST; Carcilator emits or elides |
| `--assert-case` / `--no-assert-case` | on | runtime checks for `unique/priority/full_case/parallel_case` | MUST | |
| `--assert-unroll-limit` | | deprecated | ACCEPT-IGNORE | |
| `--x-assign 0|1|fast|unique` | `fast` | value substituted for explicit `x` literals | MUST | slang evaluates constants 4-state; Carcilator lowering picks replacement. `fast` = whatever is cheapest (Verilator picks 0 or 1 per context) - define a deterministic choice (document: always 0 unless context makes 1 cheaper, e.g. `x` in all-ones compare) |
| `--x-initial 0|fast|unique` | `unique` | initial value of variables | MUST | `unique` = `+verilator+rand+reset+{0,1,2}`/`+seed` runtime-driven |
| `--x-initial-edge` | off | trigger edge on X->0/1 at time 0 | MUST | |
| `--no-stop-fail`, `--stop-fail` | stop | `$stop` on assertion failure | MUST (tiny) | |
| `--converge-limit <n>` | 10000 | max comb iterations before `DIDNOTCONVERGE` | MUST | |
| `--fourstate` / `--no-fourstate` | off | experimental 4-state | PORT-LATER (see Part 4: slang-faithful differs) | |
| `--timing` / `--no-timing` | neither (-> NEEDTIMINGOPT error on first timing construct) | | MUST | |
| `--sched-zero-delay` | auto (ZERODLY) | how `#0` is scheduled | MUST | |
| `--threads <n>` (1), `--threads-dpi all|none|pure`, `--threads-max-mtasks`, `--no-threads`, `--instr-count-dpi`, `--prof-exec`, `--prof-pgo`, `--prof-cfuncs`, `--trace-threads` | multi-thread model | PORT-LATER | rayon/`std::thread::scope` mtasks; initially accept and run single threaded with a note (UNOPTTHREADS never issued) |
| `--unroll-count` 64, `--unroll-limit` 16K, `--unroll-stmts` 30000, `--replication-limit` 8k, `--max-num-width` 64K, `--func-recursion-depth` 1000, `--constraint-array-limit` 64, `--if-depth`, `--unused-regexp` (`*unused*`), `--expand-limit`, `--gate-stmts`, `--inline-mult` 2000, `--localize-max-size` 1024, `--reloop-limit` 40, `--fslice-element-limit` | limits/heuristics | `--replication-limit`, `--max-num-width`, `--func-recursion-depth`, `--unused-regexp`, `--if-depth`: MUST (affect errors/warnings); remainder PORT-LATER/ACCEPT-IGNORE (only if Carcilator has the matching pass) |
| `--bbox-sys`, `--bbox-unsup` | black-box unsupported `$system` / UNSUPPORTED constructs | MUST (lint users rely on) | |
| `--public`, `--public-flat-rw`, `--public-depth <n>`, `--public-ignore`, `--public-params`, `--private` | mark all signals public | MUST | affects emitted pub API and `UNOPTPUBLIC` |
| `--vpi` | emit VPI tables | PORT-LATER but spec'd in Part 4 | |
| `--trace[-vcd]`, `--trace-fst`, `--trace-saif`, `--trace-depth`, `--trace-max-array` 32, `--trace-max-width` 4096, `--trace-params`, `--trace-structs`, `--trace-underscore`, `--no-trace-top`, `--trace-coverage` | waveform | PORT-LATER | emit `VerilatedVcdC`-like Rust `trace` module; FST via `fst-writer` crate |
| `--coverage`, `--coverage-line`, `--coverage-branch`, `--coverage-toggle`, `--coverage-expr`, `--coverage-expr-max` 32, `--coverage-fsm`, `--coverage-fsm-expand auto|auto-expand|full`, `--coverage-fsm-max-arcs` 4096, `--coverage-user`, `--coverage-max-bins` 1024, `--coverage-max-real-bins` 1024, `--coverage-max-width` 256, `--coverage-merge-instances`, `--coverage-per-instance`, `--coverage-underscore` | coverage | PORT-LATER; `.dat` format must match for `verilator_coverage` compat | |
| `--stats`, `--stats-vars`, `--quiet-stats`, `--report-unoptflat` | | PORT-LATER | |

### 1.4 Diagnostics options

| Option | Meaning | Class |
|---|---|---|
| `-Wall` | enables lint + style warnings | MUST |
| `-Wno-<CODE>`, `-Wwarn-<CODE>`, `-Werror-<CODE>`, `-Wfuture-<CODE>` | per-code disable/warn/error/accept-unknown | MUST (see Part 2 severity model) |
| `-Wno-fatal` | warnings don't fail | MUST |
| `-Wno-lint`, `-Wno-style`, `-Wwarn-lint`, `-Wwarn-style` | groups: lint = `lintError` set, style = `styleError` set (Part 2) | MUST |
| `-Wno-context` | omit source-line snippet | MUST (affects stderr; tests diff it) |
| `-Wpedantic` | enable pedantic (non-IEEE-conforming) checks | PORT-LATER |
| `-future0`/`-future1 <name>` | accept unknown warnings/options | MUST (tiny) |
| `--quiet-exit` | do not print final exit message / suppress info | MUST |
| `--error-limit <n>` | default 50 | MUST |
| `--diagnostics-sarif`, `--diagnostics-sarif-output <f>` | SARIF 2.1 diagnostics | PORT-LATER (recommended machine format) |
| `--waiver-output <f>`, `--waiver-multiline` | emit `.vlt` lint_off lines for every warning, `-match` multiline | PORT-LATER |
| `--debug`, `--debugi*`, `--dump*`, `--dump-tree*`, `--dump-graph`, `--dump-dfg`, `--dump-inputs`, `--dump-ast-patterns`, `--debug-check`, `--no-debug-leak`, `--debug-*`, `-ignc`, `-underline-zero` | developer tracing | N/A-RUST: `RUST_LOG`/`CARCILATOR_DEBUG=pass=n`, `--dump-ir`; accept & ignore |

Message format that tools parse: `%(Error|Warning)(-[A-Z0-9_]+)?: ((\S+):(\d+):((\d+):)? )?.*` followed by context line + caret, then `... For warning description see https://verilator.org/warn/CODE?v=...` and `... Use "/* verilator lint_off CODE */" ...` footer lines (once). Carcilator must reproduce this exactly for log-scrapers; slang diagnostic text is different, so every mapped warning needs a *Verilator-text* formatter (Part 2). Exit code 1 on errors or (unless `-Wno-fatal`) warnings.

### 1.5 Optimizer flags (`-O0..3`, `-O<letter>`, `-f[no-]<x>`)

All N/A-RUST or PORT-LATER. List for accept-and-ignore: acyc-simp, assemble, bit-scan-loops, bitblast, case, case-decoder, case-table, case-tree, combine, const, const-before-dfg, const-bit-op-tree, const-eager, dead-assigns, dead-cells, dead-methods, decompose, decompose-packed, decompose-unpacked, dedup, dfg, dfg-peephole[-pat], dfg-push-down-sels, dfg-synthesize-all, expand, func-opt, func-opt-balance-cat, func-opt-split-cat, gate, ico-change-detect, inline, inline-cfuncs, inline-funcs, inline-funcs-eager, life, life-post, localize, merge-cond, merge-cond-motion, reloop, reorder, slice, split, subst, subst-const, table. Deprecated/ignored by Verilator itself: dfg-break-cycles, dfg-pre/post-inline, dfg-scoped, lift-expr, merge-const-pool, var-split, `--clk`, `--no-clk`, `--order-clock-delay`, `--no-threads`. `-O0` maps to Carcilator "no opt" (useful for debugging, MUST exist); `-O3` default tier. Semantics must not depend on any of them (Verilator's own contract) except `-fno-inline`/`public` naming.

### 1.6 Removed / compat options to reject or ignore

`--xml-only`, `--xml-output` (removed 5.046 - error), `--structs-packed` (removed 5.054), `--prof-threads` (5.020), `--no-clk`, `--cdc` (long gone), `--inhibit-sim`. Policy: removed options -> same "unknown option" error text.

### 1.7 Runtime arguments (`+verilator+...`, `exe_sim.rst`) - handled by generated `main`/`VerilatedContext::commandArgs`

| Arg | Default | Class |
|---|---|---|
| `+verilator+assert+lock` | off | PORT-LATER (only with `$assertcontrol` support) |
| `+verilator+coverage+file+<f>` | `coverage.dat` | PORT-LATER (with coverage) |
| `+verilator+debug`, `+verilator+debugi+<n>` | off | N/A-RUST (accept) |
| `+verilator+error+limit+<n>` | 1 | MUST |
| `+verilator+help`, `+verilator+V`, `+verilator+version` | | MUST (trivial) |
| `+verilator+log+file+<f>` | stdout | PORT-LATER |
| `+verilator+noassert` | | MUST |
| `+verilator+prof+exec+{file,start,window}+<..>`, `+verilator+prof+vlt+file+` | profile_exec.dat/1/2/profile.vlt | PORT-LATER |
| `+verilator+quiet` | | MUST (suppresses end-of-sim summary: `- V e r i l a t i o n   R e p o r t`) |
| `+verilator+rand+reset+<0|1|2>` | 0 | MUST (with `--x-initial unique`) |
| `+verilator+seed+<n>` | 1 (0 = random, exposed by `$get_initial_random_seed`) | MUST |
| `+verilator+solver+file+<f>` | | PORT-LATER (constraint solver log) |
| `+verilator+vpi+<lib>[:<boot>]` | | PORT-LATER (`libloading`; needs `--vpi --main`) |
| `+verilator+wno+unsatconstr+<0|1>` | 0 | MUST with randomize |
| removed 5.020: `+verilator+prof+threads+*` | | reject |

### 1.8 Companion tools

* `verilator_coverage` (PORT-LATER; format-compatible): `<files>` (default `coverage.dat`), `--annotate <dir>`, `--annotate-all`, `--annotate-min <n>` (10), `--annotate-points`, `--filter-type <regex>` (toggle line branch expr covergroup user fsm_state fsm_arc), `--include-reset-arcs`, `--levels <n>`, `--rank`, `--report summary|hier|hierarchy[,..]`, `--unlink`, `--write <f>`, `--write-info <f.info>` (lcov), `--debug`, `--debugi`, `--help`, `--version`. Annotation markers: ` ` ok, `%` below min, `~` mixed, `+`/`-` per-point. Carcilator should emit the same `.dat` record format (`C '\x01file\x02..' count`) so the upstream tool works unmodified - only the runtime writer is Carcilator's.
* `verilator_gantt` (`<file>`, `--no-vcd`, `--vcd <f>`) and `verilator_profcfunc` (`<file>`): PORT-LATER / N/A-RUST (`profcfunc` reads `perf` output of C++ symbols; Rust equivalent = `perf` + `rustc-demangle`). Only meaningful once threading/`--prof-exec` exist.

---------------------------------------------------------------------------

## PART 2 - Lint / warning codes

### 2.1 Model (V3Error.h)

* Severity classes per code: **error-only** (`E_*`: E_CONTASSINIT, E_CONSTWRITTEN, E_LIFETIME (shown as `LIFETIME`), E_NEEDTIMINGOPT, E_NOTIMING, E_PORTSHORT, E_TASKNSVAR, E_UNSUPPORTED) cannot be turned into warnings; `lint_off` still can waive `UNSUPPORTED`, `PORTSHORT`, `TASKNSVAR`, `LIFETIME`, etc. by name (the `E_` prefix is internal).
* `pretendError` (printed as `%Error-`, waivable): ASSIGNIN, BADSTDPRAGMA, BADVLTPRAGMA, BLKANDNBLK, BLKLOOPINIT, CONTASSREG, ENCAPSULATED, ENDLABEL, ENUMITEMWIDTH, ENUMVALUE, FINALDLY, FUNCTIMECTL, HIERPARAM, IMPURE, MODMISSING, NOTREDOP, PARAMNODEFAULT, PINNOTFOUND, PKGNODECL, PROCASSWIRE, PROTOTYPEMIS, SUPERNFIRST, ZEROREPL. `dangerous`: COMBDLY (always-on with message "Unsupported: ... delayed assignment").
* `lintError` (on by default, part of `-Wno-lint` group): ALWCOMBORDER, ASCRANGE, ASSIGNEQEXPR, BSSPACE, CASEINCOMPLETE, CASEOVERLAP, CASEWITHX, CASEX, CASTCONST, CMPCONST, COLONPLUS, IMPLICIT, IMPLICITSTATIC, LATCH, MISINDENT, NEWERSTD, PREPROCZERO, PINMISSING, REALCVT, STATICVAR, UNSIGNED, WIDTH, WIDTHDIGITS, WIDTHEXPAND, WIDTHTRUNC, WIDTHXZEXPAND.
* `styleError` (default **off**; on with `-Wall`; `-Wno-style` group): ASSIGNDLY, BLKSEQ, DECLFILENAME, DEFPARAM, EOFNEWLINE, GENUNNAMED, IMPORTSTAR, INCABSPATH, MULTIDRIVENPROC, PINCONNECTEMPTY, PINNOCONNECT, PROCASSINIT, SIMILARNAME, SYNCASYNCNET, UNDRIVEN, UNUSEDGENVAR, UNUSEDLOOP, UNUSEDPARAM, UNUSEDSIGNAL, VARHIDDEN (IMPERFECTSCH legacy). Also off by default but not "style": IFDEPTH.
* Groups: **WIDTH** = WIDTHDIGITS+WIDTHEXPAND+WIDTHTRUNC+WIDTHXZEXPAND; **UNUSED** = UNUSEDGENVAR+UNUSEDLOOP+UNUSEDPARAM+UNUSEDSIGNAL; **LITENDIAN -> ASCRANGE** alias.
* Pseudo-codes (not user-facing): I_LINT, I_STYLE, I_COVERAGE, I_TIMING, I_TRACING, I_CELLDEFINE, I_ERRORING, I_DEF_NETTYPE_WIRE. Filename/line waiver machinery keys on these through `V3ErrorCode`.
* Historical (never issued; accept in `-Wno-`/`lint_off` for compat, no behaviour): CDCRSTLOGIC, CLKDATA, DETECTARRAY, GENCLK, IMPERFECTSCH, INITIALDLY (5.050), LITENDIAN, PKGNODECL (5.038), RANDC (5.018), STATICVAR (5.046), UNOPT, UNPACKED (5.004), UNUSED (5.000, group only). Runtime-only: DIDNOTCONVERGE (fatal `%Error: ... Verilated model didn't converge`), UNSATCONSTR.

Waiver model: command-line `-Wno-X`, `.vlt` `lint_off` and source `/*verilator lint_off X*/` are independent sets; a warning prints only if it is enabled in every set (logical AND, no precedence chain). `lint_off` in an included file propagates into later includes of that file but not upward to the includer.

### 2.2 Full table

Columns: code | default | meaning (short) | Verilator emit pass | slang equivalent (diagnostics.txt option name) | Carcilator plan.
Plan: **MAP** = derive from slang diagnostic (with Verilator message text re-rendered); **OWN-A** = implement on slang AST (semantic, post-elaboration); **OWN-S** = implement on syntax tree/trivia/tokens; **OWN-IR** = needs Carcilator's own flow info (post-lowering); **N/I** = not issued/historical; **SLANGERR** = slang already errors (hard) so the condition never reaches us.

| Code | Def | Meaning | Pass | slang | Plan |
|---|---|---|---|---|---|
| ALWCOMBORDER | on (lint) | `always_comb` reads var it later writes (order) | V3Undriven | none (`inferred-comb`/`multi-write` unrelated) | OWN-A (dataflow over always_comb body; slang `AnalysisManager` drivers exist but not read-before-write) |
| ALWNEVER | on | `always` w/o sensitivity, never runs | V3WidthCommit | `always-without-timing-control` (error, Analysis) is for *zero-delay deadlock*; not same | OWN-A |
| ASCRANGE (LITENDIAN) | on | `[low:high]` ascending range | V3Width | none [unconfirmed: slang may warn on reversed ranges] | OWN-S/A on `DeclaredType` dimensions (range left<right) |
| ASSIGNDLY | off(style) | `#` intra-assign delay with --no-timing | V3Width | none | OWN-A (`TimingControl` on assignment) |
| ASSIGNEQEXPR | on | `=` inside expression (in cond) | verilog.y | none [unconfirmed]; slang accepts `(a = b)` as expr | OWN-S |
| ASSIGNIN | pretend-err | assign to input port | V3Width | `InputPortAssign` error (always error) | MAP (SLANGERR; render as ASSIGNIN) |
| BADSTDPRAGMA | pretend-err | unknown `` `pragma``, std | V3PreProc | `unknown-pragma`/`extra-pragma-args` | MAP |
| BADVLTPRAGMA | pretend-err | bad `verilator_config` pragma | V3Control/V3ParseImp | none (our control parser) | OWN |
| BLKANDNBLK | pretend-err | var driven by both `=` and `<=` | V3Delayed | `mixed-var-assigns`? that is cont vs proc; none | OWN-A |
| BLKLOOPINIT | pretend-err | `<=` array init in loop of large array | V3Delayed | none | OWN-A (rare; PORT-LATER) |
| BLKSEQ | off | `=` in sequential block | V3WidthCommit | none | OWN-A (`ProceduralBlock`/`always_ff` + blocking assign) |
| BSSPACE | on | backslash-space in string | verilog.l | none | OWN-S (string literal lexer: raw text) |
| CASEINCOMPLETE | on | case without default not full | V3Case | `case-incomplete` (extra) | MAP (need `--assert-case`/synopsys `full_case` interplay) |
| CASEOVERLAP | on | overlapping case items | V3Case | `case-overlap`, `case-dup` | MAP |
| CASEWITHX | on | case item has x/z | V3Case | `case-not-wildcard`, `casez-with-x` | MAP |
| CASEX | on | `casex` use | V3Case | none (slang has no casex warning) | OWN-S/A |
| CASTCONST | on | cast of constant: pointless | V3Width | `useless-cast` | MAP (check semantic overlap) |
| CDCRSTLOGIC CLKDATA DETECTARRAY GENCLK IMPERFECTSCH UNOPT UNPACKED STATICVAR INITIALDLY RANDC PKGNODECL LITENDIAN(alias) UNUSED(group) | - | historical | - | - | N/I (accept names) |
| CMPCONST | on | comparison always true/false (constant out-of-range) | V3Const | `tautological-range-compare`, `-limit-compare`, `-self-compare`, `-bitwise-compare` | MAP (all group `tautological-compare`) |
| COLONPLUS | on | `:+` / `:-` in range select | verilog.l | `colon-plus` (extra) | MAP |
| COMBDLY | dangerous | `<=` in combinational block | V3Active | none | OWN-A |
| CONSTRAINTIGN | on | constraint feature ignored | V3Randomize | none | OWN (only if randomize impl ignores) |
| CONTASSREG | pretend-err | `assign` to reg | V3Undriven | slang: `AssignToNet`/continuous-assign-to-var legal for variables (SV) | OWN-A (Verilog-2001 mode only; with `--language 1364-*`) |
| COVERIGN | on | coverage construct ignored | V3Covergroup/V3Coverage/V3FsmDetect | none | OWN |
| DECLFILENAME | off | module name != file name | V3LinkCells | none | OWN-A (`SourceManager` file name vs `DefinitionSymbol`) |
| DEFOVERRIDE | on | `` `define`` of reserved/predefined macro | V3PreProc | `InvalidMacroName` (error), `redef-macro` | MAP |
| DEFPARAM | off | `defparam` used | V3LinkDot | `DefParamTarget` etc. (errors only); none for "used" | OWN-A/S (`DefParamSymbol` / `DefParamSyntax`) |
| DEPRECATED | on | deprecated option/feature | V3Options | none | OWN |
| ENCAPSULATED | pretend-err | access to class `local`/`protected` | V3WidthCommit | slang errors `LocalMemberAccess`/`ProtectedMemberAccess` (hard) | SLANGERR (render as ENCAPSULATED) |
| ENDLABEL | pretend-err | `endmodule : x` label mismatch | verilog.y (emit site not found in .cpp grep; V3ParseGrammar) | `EndNameMismatch` (error) | SLANGERR (render) |
| ENUMITEMWIDTH | pretend-err | enum item width != enum | V3Width | `enum-range`? partially | OWN-A |
| ENUMVALUE | pretend-err | enum value has wrong type / dup | V3Width | slang errors (`EnumValueDuplicate`, `EnumValueOutOfRange`) | SLANGERR |
| EOFNEWLINE | off | file doesn't end in newline | V3PreProc | none | OWN-S (last trivia of EOF token / raw bytes) |
| FINALDLY | pretend-err | `<=` in `final` | V3Active | `nonblocking-final` (default) | MAP |
| FSMMULTI | on | FSM coverage multi-driven state | V3FsmDetect | none | PORT-LATER |
| FUNCTIMECTL | pretend-err | timing control in function | V3WidthCommit | `BlockingDelayInTask`-ish errors (`TimingInFuncNotAllowed`) | SLANGERR/MAP |
| FUTURE | on | unknown -Wfuture name | V3Options | `unknown-warning-option` | OWN (own CLI) |
| GENUNNAMED | off | generate block unnamed | V3LinkParse | none (slang assigns `genblkN`) | OWN-S/A (`GenerateBlockSyntax` without label) |
| HIERBLOCK | on | misuse of hier_block | V3HierBlock | none | PORT-LATER |
| HIERPARAM | pretend-err | hierarchical ref in param | V3Param | slang errors (`ConstEvalHierarchical`) | SLANGERR |
| IEEEMAYDEPRECATE | on | feature maybe deprecated in next IEEE | verilog.y | none | OWN-S |
| IFDEPTH | off (not in -Wall) | deep if-else chain | V3Begin | none | OWN-S/A (`--if-depth`) |
| IGNOREDRETURN | on | non-void call as task | V3Task/V3Randomize | `unused-result` (extra) | MAP (check `void'()` cast logic) |
| IMPLICIT | on | implicit net | V3LinkDot | `implicit-net-port`? (pedantic) and *error* `ImplicitNetDeclaration`? slang: net-type implicit nets are allowed; warning option `implicit-net` ... (not in this checkout; only `unused-implicit-net`) | OWN-A (slang creates implicit-net symbols; flag by `NetSymbol::isImplicit`) |
| IMPLICITSTATIC | on | var in task/func implicitly static | V3LinkParse | `static-init-order`? no; `explicit-static` (default) is a related init warning | OWN-A (check `lifetime` explicit flag on `SubroutineSymbol`) |
| IMPORTSTAR | off | `import pkg::*` in $unit | V3LinkDot | none | OWN-S |
| IMPURE | pretend-err | no_inline_task + external refs | V3Task | none | PORT-LATER |
| INCABSPATH | off | absolute include path | V3PreShell | none | OWN-S (Directive trivia) |
| INFINITELOOP | on | `while(1)`/`for(;;)` constant true | V3Const | none (slang `loop-cond-not-modified` is different) | OWN-A (const-eval cond) |
| INSECURE | on | protect options conflict | V3Options | none | OWN |
| INSIDETRUE | on | `inside [$:$]` | V3Ast | none | OWN-A |
| LATCH | on | inferred latch in always_comb | V3Active | `inferred-latch` (extra) | MAP |
| NOLATCH | on | no latch in always_latch | V3Active | `inferred-comb` (extra) | MAP |
| LIFETIME (E) | error | var outlives fork | V3Fork | slang handles via `fork-loop-var`? partial | OWN-A when emitting fork |
| MINTYPMAXDLY | on | min:typ:max delay | verilog.y | none | OWN-S |
| MISINDENT | on | misleading indentation | V3LinkParse | `misleading-indentation` (extra) | MAP |
| MODDUP | on | duplicate module def | V3LinkCells | `duplicate-definition` (error in Default compat) / `redefinition` | MAP |
| MODMISSING | pretend-err | module not found | V3LinkCells | `UnknownModule` (error) | MAP |
| MULTIDRIVEN | on | multi proc drivers / always_ff written elsewhere | V3Undriven/V3Delayed | `multiple-always-assigns`, `multiple-cont-assigns`, `mixed-var-assigns` | MAP (partial; clocking-block output variant is OWN) |
| MULTIDRIVENPROC | off | two plain `always` drive var | V3Undriven | none | OWN-A (driver tracking: slang `AnalysisManager`/`DriverTracker`) |
| MULTITOP | on | >1 uninstantiated top | V3LinkLevel | `missing-top`? no; slang just picks all roots | OWN-A (`Compilation::getRoot().topInstances`) |
| NEEDTIMINGOPT (E) | err | timing needs --timing/--no-timing | V3Assert*/Delayed/LinkJump | none | OWN |
| NOTIMING (E) | err | timing with --no-timing | same | none | OWN |
| NEVERMATCH | on | SVA seq never matches | V3AssertNfa | `seq-no-match` (default) | MAP |
| NEWERSTD | on | feature needs newer std | V3LinkParse | `WrongLanguageVersion` (error) / keyword set | MAP (severity differs: slang error vs Verilator warning) |
| NOEFFECT | on | statement no effect | V3Begin | `empty-body`, `empty-stmt` (partial) | OWN-A |
| NONSTD | on | non-standard feature | verilog.y/LinkParse | `nonstandard-*` family (`-generate,-foreach,-inside,-dist,-sys-func,...`) | MAP (many; pick set that match `$psprintf` etc.) |
| NORETURN | on | function lacks return | V3Width | `missing-return`, `incomplete-return` (extra) | MAP |
| NOTREDOP | pretend-err | `!|a` | V3ParseImp | none | OWN-S |
| NULLPORT | on | empty port `(a, )` | verilog.y | `null-port` (default) | MAP |
| PARAMNODEFAULT | pretend-err | param w/o default | verilog.y | slang `BodyParamNoInitializer` / `ParamHasNoValue` (errors) | SLANGERR/MAP |
| PINCONNECTEMPTY | off | `.p()` explicit | V3LinkCells | `empty-input-connection`, `empty-output-connection`, `empty-inout-connection` (group `empty-connection`) | MAP |
| PINMISSING | on | pin not in instance | V3LinkCells | `unconnected-input-port`, `-output-port`, `-inout-port`, `unconnected-unnamed-port` (group `unconnected-port`, default on) | MAP |
| PINNOCONNECT | off | pin unconnected | V3LinkCells | `unused-port`/`undriven-port`? closer: `unconnected-*` w/ explicit-empty | MAP (merge sets by explicitness) |
| PINNOTFOUND | pretend-err | port/param not found | V3LinkDot | `PortDoesNotExist`, `ParameterDoesNotExist` (`undefined-param-override`) | MAP; NB Verilator also errors in non-instantiated generate branches - slang skips them: gap, needs syntax pass |
| PKGNODECL | - | historical | | | N/I |
| PORTSHORT (E) | err | output connected to constant | V3Inst | slang error `ConstantOutPort`? (check) | MAP/OWN-A |
| PREPROCZERO | on | `` `ifdef (X)`` where X==0 | V3PreProc | none | OWN-S (preproc expr; slang evaluates, no hook) |
| PROCASSINIT | off | init + driven in always | V3Undriven | none | OWN-A |
| PROCASSWIRE | pretend-err | proc assign to wire | V3Undriven | slang `AssignmentToNet`? (error) | SLANGERR |
| PROFOUTOFDATE | on | PGO data stale | V3ExecGraph | none | PORT-LATER |
| PROTECTED | on | pragma protect region | V3PreProc | slang handles pragma protect, `protected-envelope` (default) | MAP |
| PROTOTYPEMIS | pretend-err | extern proto mismatch | V3LinkDot/Width | `MethodReturnMismatch`, `VirtualReturnMismatch`, others (errors) | SLANGERR |
| REALCVT | on | real->int implicit | V3Width | `float-int-conv` (conversion group) | MAP |
| REDEFMACRO | on | macro redefined differently | V3PreProc | `redef-macro` (default) | MAP |
| RISEFALLDLY | on | 3rd delay ignored | verilog.y | none | OWN-S |
| SELRANGE | on | out-of-range select | V3Width/Const | `index-oob`, `range-oob`, `range-width-oob`, `consteval-index/range` (default, error in Default compat) | MAP |
| SHORTREAL | on | shortreal -> real | verilog.y | none | OWN-A/S |
| SIDEEFFECT | on | side effect in subscript | V3Ast | `multi-write`, `read-write` (default) closest | OWN-A |
| SIMILARNAME | off | names differ only by case | V3LinkDot | none | OWN-A |
| SPECIFYIGN | on | specify construct ignored | verilog.y | none | OWN |
| SPLITVAR | on | split_var not applied | V3BitBlast/Decompose | none | OWN-IR |
| STMTDLY | on | `#` delay with --no-timing | V3Width | none | OWN-A |
| SUPERNFIRST | pretend-err | `super.new` not first | V3Width | `InvalidSuperNew` (error) | SLANGERR |
| SYMRSVDWORD | on | C++ reserved word | V3Name | none | N/A-RUST (Rust keywords: apply own escape `r#`; keep code as accepted-name) |
| SYNCASYNCNET | off | sync+async reset mix | V3Gate | none | OWN-IR |
| TICKCOUNT | on | $past > 10 ticks | V3Width | none | OWN-A |
| TIMESCALEMOD | on | `` `timescale`` some modules | V3LinkLevel | `MismatchedTimeScales`, `TimeScaleFirstInScope` (errors) - different rule | OWN-A (scan `DefinitionSymbol::timeScale` presence) |
| UNDRIVEN | off | signal no driver | V3Undriven | `undriven-net`, `unassigned-variable`, `undriven-port` | MAP |
| UNOPTFLAT | on | combinational loop (perf) | V3SchedAcyclic | none (slang no loop detection) | OWN-IR (SCC on comb graph) |
| UNOPTPUBLIC | on | public prevents opt | V3LinkResolve | none | PORT-LATER |
| UNOPTTHREADS | on | threads unfilled | V3OrderMTaskContraction | none | PORT-LATER |
| UNSATCONSTR | runtime | randomize unsat | runtime | none | runtime lib |
| UNSIGNED | on | `unsigned < 0` | V3Const | `tautological-range-compare`, `tautological-limit-compare` | MAP |
| UNSUPPORTED (E) | err | construct not supported | many | none | OWN: every Carcilator unsupported feature must emit this |
| UNUSEDGENVAR | off | genvar unused | V3Undriven | `unused-genvar` | MAP |
| UNUSEDLOOP | off | loop never executes | V3Const/Gate | `loop-cond-not-modified`? no; none | OWN-A |
| UNUSEDPARAM | off | param unused | V3Undriven | `unused-parameter`, `unused-type-parameter` | MAP |
| UNUSEDSIGNAL | off | signal unused | V3Undriven | `unused-net`, `unused-variable`, `unused-but-set-net`, `unused-but-set-variable`, `unused-port`, `unused-but-set-port` (group `unused`) | MAP; Verilator-specific suppression regex `--unused-regexp` and public/array-element rules must be re-applied |
| USERERROR / USERFATAL / USERINFO / USERWARN | err/fatal/info/warn | elaboration `$error/$fatal/$info/$warning` | V3Width | slang evaluates elaboration system tasks (`ElabSystemTaskSymbol`; diagnostics `StaticAssert`, `ElabTask*`) | MAP (slang emits as warning/error already; render as USER*) |
| VARHIDDEN | off | local hides outer | V3LinkDot | `shadow-value`, `shadow-hierarchy` (group `shadow`) | MAP |
| WAITCONST | on | `wait(const)` | V3Timing | none | OWN-A |
| WIDTH (group) / WIDTHEXPAND / WIDTHTRUNC / WIDTHXZEXPAND / WIDTHDIGITS / WIDTHCONCAT | on | width mismatch | V3Width / V3Number | `width-trunc`, `width-expand`, `port-width-trunc`, `port-width-expand`, `implicit-conv` (extra/conversion); no slang for XZEXPAND, DIGITS, CONCAT (`unsized-concat` default is closest to WIDTHCONCAT) | MAP + OWN: Verilator's WIDTH is the highest-volume warning; Verilator's rules (propagation of unsized const min-widths, `'0` auto-size, parameter widths) differ from slang's `conversion` so message set will not match 1:1 - need own width checker over slang `Expression` types (slang gives self-determined and context-determined types) |
| ZERODLY | on | `#0`/variable delay scheduling | V3Timing | none | OWN-A |
| ZEROREPL | pretend-err | replication 0 | V3Width | slang error `ReplicationZero`-like | SLANGERR |
| TASKNSVAR (E) | err | task inout to non-var | V3Task | none (listed but no emit site found) | N/I-ish |
| CONTASSINIT (E) | err | cont assign initializer to input | V3Undriven | slang `PortInitializer`? errors | SLANGERR |
| CONSTWRITTEN (E) | err | write to const | V3Width | slang `AssignToConst`-family errors | SLANGERR |
| DIDNOTCONVERGE | runtime fatal | | runtime lib | none | runtime lib |

(Caveats: rows tagged "check" mean the exact slang option name was matched by topic, not confirmed against slang's per-diag text; `grep diagnostics.txt` before wiring.)

### 2.3 Mapping tables (slang -> Verilator) for driver code

Warning-name routing (slang `DiagCode`/option -> Verilator code):

| slang option(s) | Verilator code |
|---|---|
| width-trunc, port-width-trunc | WIDTHTRUNC |
| width-expand, port-width-expand | WIDTHEXPAND |
| implicit-conv, constant-conversion, sign-conversion | WIDTH (+UNSIGNED for sign) - approximation |
| float-int-conv | REALCVT |
| unused-net, unused-variable, unused-port, unused-but-set-* | UNUSEDSIGNAL |
| unused-parameter, unused-type-parameter | UNUSEDPARAM |
| unused-genvar | UNUSEDGENVAR |
| undriven-net, unassigned-variable, undriven-port | UNDRIVEN |
| unconnected-input/output/inout-port, unconnected-unnamed-port | PINMISSING |
| empty-input/output/inout-connection | PINCONNECTEMPTY |
| shadow-value, shadow-hierarchy | VARHIDDEN |
| case-incomplete (and case-enum) | CASEINCOMPLETE |
| case-overlap, case-dup, case-unreachable | CASEOVERLAP |
| case-not-wildcard, casez-with-x | CASEWITHX |
| inferred-latch | LATCH ; inferred-comb | NOLATCH |
| missing-return, incomplete-return | NORETURN |
| tautological-range-compare, -limit-compare, -self-compare, -bitwise-compare | CMPCONST / UNSIGNED (route by operand signedness vs 0) |
| colon-plus | COLONPLUS |
| misleading-indentation | MISINDENT |
| redef-macro | REDEFMACRO |
| null-port | NULLPORT |
| nonblocking-final | FINALDLY |
| unused-result | IGNOREDRETURN |
| seq-no-match | NEVERMATCH |
| index-oob, range-oob, range-width-oob | SELRANGE |
| unsized-concat | WIDTHCONCAT |
| multiple-always-assigns, multiple-cont-assigns, mixed-var-assigns | MULTIDRIVEN |
| duplicate-definition / redefinition (module) | MODDUP |
| UnknownModule (error) | MODMISSING |
| undefined-param-override, PortDoesNotExist | PINNOTFOUND |
| unknown-pragma, extra-pragma-args | BADSTDPRAGMA |
| protected-envelope | PROTECTED |
| nonstandard-* | NONSTD |
| unknown-warning-option | FUTURE (our CLI parser) |
| elaboration `$error/$fatal/$warning/$info` | USERERROR/USERFATAL/USERWARN/USERINFO |

Mechanism: set slang's `DiagnosticEngine` to *capture* every diagnostic; a `DiagRouter` table (`slang DiagCode -> (V3ErrorCode, message_template)`) re-labels, applies Verilator severity/enable state (lint_off/-Wno/-Wall/-Wno-fatal) and re-renders (`%Warning-WIDTHTRUNC: file:l:c: ...` + context + caret). Unrouted slang errors become plain `%Error: ...` (hard syntax/semantic error, same exit code semantics). Unrouted slang warnings: dropped by default (slang's own warnings beyond Verilator's set must not appear: enable only routed groups in `DiagnosticEngine`).

Slang-diag gaps to be aware of: slang warnings are generated lazily and some (unused, undriven, case-*) run in the `AnalysisManager` pass (`Analysis` subsystem) - Carcilator must run analysis (`Compilation::getSemanticDiagnostics()` plus analysis) even in non-lint builds when `-Wall` or any routed warning is enabled.

### 2.4 Carcilator-owned implementation list (not available from slang)

Syntax/trivia/token level (OWN-S): ASCRANGE, ASSIGNEQEXPR, BSSPACE, CASEX, DEFPARAM (syntax or symbol), EOFNEWLINE, GENUNNAMED, IEEEMAYDEPRECATE, IMPORTSTAR, INCABSPATH, MINTYPMAXDLY, NOTREDOP, PREPROCZERO, RISEFALLDLY, SHORTREAL, IFDEPTH, BADVLTPRAGMA, SPECIFYIGN.
AST/semantic (OWN-A): ALWCOMBORDER, ALWNEVER, ASSIGNDLY, BLKANDNBLK, BLKLOOPINIT, BLKSEQ, COMBDLY, CONTASSREG (legacy), DECLFILENAME, ENUMITEMWIDTH, IMPLICIT, IMPLICITSTATIC, INFINITELOOP, INSIDETRUE, MULTIDRIVENPROC, MULTITOP, NOEFFECT, PROCASSINIT, SIDEEFFECT, SIMILARNAME, STMTDLY, TICKCOUNT, TIMESCALEMOD, UNUSEDLOOP, WAITCONST, ZERODLY, WIDTHXZEXPAND, WIDTHDIGITS, parts of WIDTH/WIDTHCONCAT, PINNOTFOUND in dead generate branches, MODMISSING in unelaborated branches.
Needs Carcilator IR (OWN-IR): UNOPTFLAT, SPLITVAR, SYNCASYNCNET, IMPURE, UNOPTPUBLIC, UNOPTTHREADS, TICKCOUNT(final), DIDNOTCONVERGE (runtime), LIFETIME, HIERBLOCK, FSMMULTI, PROFOUTOFDATE, UNSUPPORTED.
Option-driven: NEEDTIMINGOPT, NOTIMING, FUTURE, DEPRECATED, INSECURE.

Recommended build order: (1) router + MAP set (≈50 codes, immediate), (2) OWN-S (cheap, token stream), (3) the WIDTH family checker (single most frequent), (4) UNUSED/UNDRIVEN usage-calculation with Verilator's liberal rules, (5) the rest.

---------------------------------------------------------------------------

## PART 3 - Control files and metacomments

### 3.1 Control file `.vlt` (V3Control.cpp, verilog.l `yVLT_*`, docs/guide/control.rst)

Parsed with Verilator's preprocessor + lexer starting at `` `verilator_config``; files named `.vlt` are read first. Applies only to files read afterwards. Commands (all take `-file "glob" -lines n[-m]` / `-module` / `-var` etc.; globs `*` and `?` match substring/one char):

| Command | Effect | Carcilator class |
|---|---|---|
| `lint_off/lint_on [-rule R] [-file F [-lines a[-b]]]` ; `lint_off ... [-contents W] [-match W]` | waiver; priority: no-file/`*` in order, then named-file, then `-match`; `-msg` is deprecated alias for `-rule` | MUST (V3Waiver); needs per-warning (file, line, text) context - the DiagRouter hook |
| `coverage_on/off [-file ... -lines]`, `coverage_block_off -file F -line N` / `-module M -block B` | coverage regions | PORT-LATER |
| `tracing_on/off [-file ... -lines]` ; `-scope S [-levels N]` | trace regions | PORT-LATER |
| `timing_on/off [-file ... -lines]` | ignore timing constructs in range; forks become begin/end | MUST (affects semantics) |
| `public/public_flat/public_flat_rd/public_flat_rw [-module M] [-task/-function T] [-var/-param/-port NAME] ["@(edge)"]` (wildcards) | mark signals/modules/tasks public | MUST (API surface) |
| `inline -module M` / `no_inline -module M` / `no_inline [-module M] -function/-task F` | inlining control | PORT-LATER (semantics-neutral; `no_inline_task` interacts with IMPURE) |
| `split_var [-module][-function/-task] -var V` | split variable | PORT-LATER (perf) |
| `sc_bv / sc_biguint -module M -var V` | SystemC pin types | N/A-RUST |
| `forceable -module M -var V` | gen `__VforceEn/__VforceVal` | MUST if `force` from outside is advertised (PORT-LATER otherwise) |
| `sformat [-module][-function/-task] -var V` | `$sformatf`-style variadic DPI arg | MUST with DPI |
| `full_case/parallel_case -file F -lines N` | synopsys case directives | MUST (affects codegen when assert-case off) |
| `hier_block -module M`, `hier_params`, `hier_workers`, `profile_data`, `verilator_lib` | hierarchical/PGO internal | PORT-LATER |
| `fsm_register_wrapper -module M -d -q -clock [-reset -reset_value]` | FSM coverage | PORT-LATER |
| `clock_enable`, `clocker`, `no_clocker`, `isolate_assignments` (5.050) | deprecated, no effect | ACCEPT-IGNORE |
| `` `verilator_config`` | start of control section; also `` `verilator`` / `` `verilator3`` / `` `VERILATOR`` / `` `SYSTEMVERILOG`` / `` `SYSTEMC_...`` macros predefined | MUST: predefine `VERILATOR`, `verilator`, `verilator3`, `SYSTEMVERILOG`, `VERILATOR_TIMING` (when timing), `coverage_block_off` macros through slang `-D`/PreprocessorOptions |

Recovery through slang: the `.vlt` file must be **removed from the slang compilation** (slang would choke on `lint_off`, etc.) and parsed by Carcilator itself (small recursive-descent over slang's `Lexer`/`Preprocessor` tokens to reuse `` `ifdef``/`` `define``). Result = table of rules `{kind, module/var/task/file/line glob}` consulted by (a) the DiagRouter (waivers), (b) the IR builder (public, timing_off ranges, case directives, inline, forceable). `-file` matching needs the *original* path as given on the command line / `` `line``-adjusted - use slang `SourceManager::getFileName` (+`getLineNumber` after `` `line``).

### 3.2 In-source metacomments (verilog.l: `/*verilator ...*/` and `//verilator ...`, also `// synopsys full_case`, `// ambit synthesis`, `// cadence`, `// pragma`)

| Metacomment | Where | Effect | Class | slang recovery |
|---|---|---|---|---|
| `lint_off/lint_on <codes>`, `lint_save`, `lint_restore` | anywhere (stack) | lint region; comma list; `//` form ends at newline or next `//` | MUST | trivia scan (below) producing (file, line-range, code) set |
| `public`, `public_flat`, `public_flat_rd`, `public_flat_rw [@(edge)]`, `public_module`, `public_[flat\|flat_rd\|flat_rw]_on/_off` | after var/param/task/func/typedef-enum/module decl; `_on`..`_off` region | export API | MUST | comment trivia attached to the *next* token after the decl's name (attach by position: nearest declarator whose end offset precedes the comment); `_on/_off`: region by source offset |
| `coverage_block_off`, `coverage_off`, `coverage_on` | in block / region | coverage | PORT-LATER | trivia |
| `tracing_off/on` | module or region | trace | PORT-LATER | trivia |
| `timing_off/on` | region | ignore timing | MUST | trivia -> source-range set; apply when lowering `TimingControl`/`ForkStatement` whose range falls in `off` region |
| `no_inline_module`, `inline_module`, `no_inline_task` | module/task body | inline hint | PORT-LATER | trivia |
| `sc_bv`, `sc_biguint`, `sc_clock` | port decl | SystemC | N/A-RUST | ignore |
| `split_var` | var decl | split | PORT-LATER | trivia |
| `isolate_assignments`, `clock_enable`, `clocker`, `no_clocker` | | deprecated | ACCEPT-IGNORE | none |
| `forceable` | var decl | force API | MUST/PORT | trivia |
| `sformat` | last `input string` arg | variadic DPI | MUST with DPI | trivia |
| `dpi_c_decl "<decl>"` | DPI import | override header decl | PORT-LATER | trivia text |
| `fargs <args>` | in file passed by `-f` | dev only | ACCEPT-IGNORE |
| `tag <text>` | var/member | passes into XML/JSON | PORT-LATER |
| `hier_block` | in module | hierarchical | PORT-LATER |
| `fsm_state[_auto|_auto_expand|_full]`, `fsm_reset_arc`(deprecated=fsm_state), `fsm_arc_include_cond[_auto|_auto_expand|_full]` | state var | FSM coverage | PORT-LATER |
| `unroll_disable`, `unroll_full` | before loop | unroll control | PORT-LATER |
| `parallel_block` (not in docs; internal), `trace_init_task` (removed in 5.024, confirmed in extensions.rst) | | | reject/ignore |
| `// synopsys full_case`, `parallel_case` (also `ambit synthesis`, `cadence`, `pragma`) | on case | assertion/semantic | MUST | trivia |
| `` `systemc_header/ctor/dtor/...`` , `$c("...")`, `$cpure` | C++ injection | N/A-RUST: no C++; either reject with UNSUPPORTED or accept `$c` with Rust text under `--rust-snippets`; document divergence |
| `` `coverage_block_off`` (macro) | | PORT-LATER |

Metacomments use a lexer state in Verilator, and `/*verilator public*/` after a declaration attaches to the declaration being built by the parser (grammar-attached), unlike a pure token lookahead; Carcilator's trivia approximation: associate by position (token whose *leading or trailing* trivia carries the comment; Verilator syntax places them after the identifier or after the declarator before `;`/`,`).

### 3.3 What slang exposes

* **Attributes** `(* ... *)`: slang binds them (`Symbol::attributes()`, `Statement::attributes()`, `Expression::attributes()`; Rust: `sv_lang::ast::ast_attributes` -> `AttributeSymbol`, `attribute_value`, `ast.rs` around line 5151/6141). Verilator does *not* read `(* verilator ... *)` attributes (only certain `(* ... *)` like `(* keep *)`? none), so attributes are a Carcilator extension channel only: **recommended** extension - accept `(* verilator_public *)` etc. as sugar.
* **Comments/trivia**: slang keeps comments as `TriviaKind::{LineComment, BlockComment, Directive, DisabledText, Whitespace, EndOfLine, SkippedTokens, SkippedSyntax}` attached as *leading* trivia of tokens (a comment before `;` is leading trivia of `;`). Rust `sv_lang::syntax::Token` currently exposes **only** `trivia_count()` and `trivia_kind(i)` (`rust/sv-lang/src/syntax/mod.rs` ~L801-835); the FFI `slang_token_trivia(token, i, &out)` already returns `text`, so the missing piece is a one-function wrapper `trivia_text(i) -> Option<Cow<str>>` (+ iterator `trivia()`), plus (a) token source offset/line (exists as `Token::range`/`location` - verify) and (b) `TriviaKind::Directive` text is the full `` `define`` etc. - this is the INCABSPATH/PREPROCZERO/REDEFMACRO hook. The `sv-lang-syntax` crate (rowan-style green/red tree, `Kind::Trivia(TriviaKind)` tokens interleaved as siblings, "trivia are interleaved siblings, not members") already models comments as ordinary tree tokens, so for a **syntax-tree walk** the comment text is available; for the **sv-lang FFI tree** it needs the wrapper above.
* Driver knob: `Driver::set_support_comments(bool)` / `support_comments()` (`driver.rs` L1073-1080) exists - verify it keeps comments in the lexer; if it is the slang `lexer option `` `keepComments`` mapping, required for `lint_off` support.
* Directives in disabled `` `ifdef`` regions: Verilator processes metacomments *only in live regions*; slang puts disabled text in `DisabledText` trivia so metacomments there are naturally skipped. Good.
* Macro-expanded metacomments: Verilator's lexer sees comments *after* preprocessing, so a macro that expands to `/*verilator public*/` works. slang drops comments inside macro bodies (they become part of macro tokens, not trivia): gap, rare.
* Pragmas: slang has own `` `pragma diagnostic ...`` (`pragma-diag-level`, `unknown-diag-arg`); not needed for Verilator compat but `` `pragma protect`` is handled by both.

---------------------------------------------------------------------------

## PART 4 - Language-support matrix

Legend: Verilator behaviour (V) vs slang-faithful behaviour (S) vs required Carcilator decision (C). "Drop-in" means C = V unless noted.

| Area | Verilator (V) | slang (S) | Carcilator decision / gap |
|---|---|---|---|
| Std versions | 1364-2001/2005, 1800-2005..2023 (VAMS tiny); default 1800-2023 | 1800-2017/2023 +`begin_keywords` | MAP via slang `--std`; Verilog-1995 keyword mode, VAMS = PORT-LATER |
| Preprocessor | full IEEE 1800-2023 incl. triple-quote strings, `` `ifdef`` expressions, `` `undefineall``, default macro args; `` `uselib`` ignored; `` `systemc_*`` | full | SLANG; add Verilator-predefined macros; emit preproc errors with Verilator text |
| **4-state values** | 2-state only (default `--no-fourstate`); `x`/`z` literals replaced per `--x-assign`; `===`/`!==` -> `==`/`!=` when neither side constant; `=== x` is false; `$isunknown` constant 0; tri-state converted to `__en/__out` for simple patterns | full 4-state constant evaluation (`SVInt` with unknown bits); `===`, `casex/z`, `x` propagation all exact | **Key divergence.** Carcilator lowering is 2-state by default (drop-in); constants coming out of slang's const-eval may contain `x`/`z` bits (e.g. parameters, `localparam [3:0] P = 4'bx`) - lowering must apply the `--x-assign` policy *after* slang folds (so `P` with x -> 0/1/unique). Case `casex/z` wildcard items still use the mask (x/z items treated as wildcards by slang-const; for casez `?`). `--fourstate` (Verilator experimental) = PORT-LATER; a faithful mode would use `(val, unk)` pairs - design the IR value repr to allow `Value{aval,bval}` later. |
| `--x-initial` | `unique` default: random/zero/ones by `+verilator+rand+reset`; clocks init 0; uninitialized `integer` is random not 0 (contradicts IEEE) | n/a (slang does not simulate) | MUST implement runtime init; note IEEE says `integer`=x, `bit`=0 |
| X on `inout`/`wire` multi-driver | resolved only for simple tristate (`bufif`, `?:z`), pullup/pulldown, tri0/tri1; tristate not supported inside functions/tasks; 3-state/MOS gates unsupported (`nmos/pmos` listed supported in languages.rst, rest UNSUPPORTED) | full net resolution/drive strengths in AST | Support simple pattern first: detect `assign w = en ? v : 'z`; others -> UNSUPPORTED (same as V); strengths/supply0/1 as constants |
| Timing (`--timing`) | all delays, event controls, intra-assign, net delays (typical only), `wait`, all `fork` flavors, `disable fork`, `#0` scheduling policy; needs coroutines | AST has `TimingControl`, `ForkStatement`, `WaitStatement` | MUST: async/state-machine lowering (Rust: generators not stable; use hand-lowered state machines or `async`+custom executor); `--no-timing` rules: delays ignored (STMTDLY), assignment delays ignored (ASSIGNDLY), forks error except trivial; `timing_off` regions |
| Delays | rise/fall supported since 5.048; turn-off ignored (RISEFALLDLY); min:typ:max -> typ (MINTYPMAXDLY) | full delay3 exprs | follow V |
| Specify blocks / timing checks / SDF | ignored (SPECIFYIGN, UNSUPPORTED for `$sdf_annotate`); `specparam` ok | parsed with checks | ignore; strip in lowering |
| Gate primitives | 2-state (`and/or/xor/nand/nor/xnor/buf/not`) lowered; MOS/3-state gate (bufif*/notif* w/ en handled as tristate) limited; UDP tables supported (comb + seq) | full | lower per V; UDP table -> lookup |
| Classes | members, methods, extend, parameters, virtual, abstract, polymorphism, `rand`; interface classes partial; garbage collection by refcount (`VlClassRef`); weak: `local`/`protected` enforced; no `bind`-to-instance | full | MUST (Rc/Arc-like handle model; cycles leak like V); `new`, `super`, `this`, `$cast`, `typedef class`, parameterized classes; slang's class representations (`ClassType`, `GenericClassDefSymbol`) give specialization already |
| `randomize()` / constraints | supported: `rand/randc`, `constraint`, `solve before`, `dist`, `inside`, `foreach`, `soft`; backed by an EXTERNAL SMT-LIB solver process (default z3, found on PATH or via `VERILATOR_SOLVER` env var; confirmed in install.rst and `include/verilated_random.cpp`); `UNSATCONSTR` runtime; `CONSTRAINTIGN` for ignored features; `$urandom_range`, `std::randomize` | parses all constraint forms; no solver | MUST (large): match Verilator and spawn an external SMT-LIB solver (z3) over a pipe, reusing the `VERILATOR_SOLVER` convention (no in-tree solver needed). Mark PORT-LATER; emit UNSUPPORTED until done |
| Assertions (SVA) | immediate (`assert/assume/cover`, deferred); concurrent properties: sequences with `##`, `[*]`, `[->]`, `[=]`, `intersect`, `throughout`, `within`, `and/or`, `first_match`, `$rose/$fell/$stable/$past/$changed`, `|->`, `|=>`, `accept_on`/`reject_on`/`sync_*`, `disable iff`, `$assertoff/on/kill/control`; NFA-based (V3AssertNfa); checker is treated as module; `expect`, `restrict` partial | parses all | MUST subset: immediate + simple concurrent; NFA lowering is a big port; `--assert` default on. `TICKCOUNT` for `$past(x,>10)` |
| Functional coverage | `covergroup/coverpoint/bins/cross/transition` partial since 5.04x; `--coverage-user`; `$set_coverage_db_name`; no `option.weight` processing? | parses all | PORT-LATER |
| Code coverage | line/branch/toggle/expr/FSM; `.dat` output | n/a | PORT-LATER; format-compatible |
| DPI-C | import/export, `pure/context`, `chandle`, open arrays, `svdpi.h` scope API, `--dpi-hdr-only`; `$c` injection | parsed (`DPIImport`) | MUST: `extern "C"` FFI + `#[no_mangle]` for exports + `svdpi`-compatible Rust shim crate; `string` ↔ `*const c_char`; `dpi_c_decl` metacomment |
| VPI | optional `--vpi`: callbacks (`cbValueChange`, `cbReadWriteSynch`, `cbAfterDelay`...), handles by name, `vpi_get_value/put_value`, `vpi_iterate`; subset | n/a | PORT-LATER: Rust `vpi_user` shim crate with C ABI (`#[no_mangle] extern "C" fn vpi_*`), needs hierarchy & signal registry emitted by codegen |
| Hierarchy / generate / bind | full; `bind` only to module name not instance path (limitation); `defparam` ok; `config` blocks limited; dotted refs: only const-index prefix; arrays of instances named `x__BRA__0__KET__` | all | slang elaborates everything; Carcilator handles `__BRA__`/`__DOT__` naming for public/VPI compat (rust names via `r#`/escapes); signal naming rule: non-alnum -> `__0hh`, `__` -> `___05F` |
| Structs/unions | packed and unpacked supported; "all members scheduled together" (mix blocking/non-blocking on members unsupported) | | follow V; `--structs-packed` removed |
| Arrays | packed/unpacked multi-dim, dynamic, queue, associative; out-of-bounds read: wrap on pow2, unspecified const otherwise; write OOB may alias (V quirk!) | no runtime semantics | Decide: Rust bounds-check panic vs V quirk. Drop-in = reproduce V (mask index), but "faithful" = x/0 for read OOB. Provide `--x-assign` rule: read OOB yields 0 (V gives wrap) - document |
| Strings, `$sformatf`, `$fopen` family, `$readmem`, `$value$plusargs`, `$test$plusargs`, `$random/$urandom`, `$stacktrace`, `$dumpvars` family (module arg ignored; `$dumpon/off/all/limit` ignored) | supported as listed | | MUST subset; `$random` algorithm must match V bit-for-bit (`VL_RANDOM_SEED`, `vl_rand64` xorshift128+ — runtime recon) for output parity |
| `force/release` | supported with listed deviations | | follow V |
| `disable` | only to enclosing block (break/continue idiom); `disable fork` supported with timing | | follow V; UNSUPPORTED else |
| `inside`, `case inside`, `case matches` | `inside` without unpacked traversal or `$` upper bound; case-inside/matches unsupported | | follow V |
| `interface`/`modport`/`virtual interface` | interfaces+modports ok; virtual interfaces partially (recent versions support); unnamed interfaces no | | PORT-LATER staged |
| `checker`, `program`, `clocking`, `let`, `sequence/property` | checker as module; program ok; clocking blocks partial | | follow V |
| `real/shortreal/string/chandle/event` | shortreal -> real (SHORTREAL); chandle -> longint; events supported (triggered, `->`, `->>`, wait) | | follow V |
| `uwire` | treated as `wire` | slang errors on multiple drivers of uwire (`MultipleUWireDrivers`) | slang stricter; accept (error only if slang does) |
| Signed/unsigned, width rules | IEEE rules + extra WIDTH lint; X/Z digits count | slang exact IEEE | codegen must follow IEEE expr typing; slang's `Expression::type` already context-determined |
| Latches, comb ordering | "Design Compiler" style: `always @(x) y = x & z;` recomputes when z changes too (more than IEEE) | IEEE exact | **Divergence**: V executes comb `always @(...)` as if `@*`. Required for drop-in; document |
| Initial/final | `final` supported; `initial` ordering by scheduler | | MUST |
| `$finish/$stop/$fatal` | `$finish(n)` arg ignored; `$stop` -> abort unless `--no-stop-fail`...; `$exit` -> `$finish` | | MUST |
| Compile-time system functions | `$clog2`, `$bits`, `$countones`, `$onehot*`, `$isunknown` (=0), `$typename`, `$sformatf` in const | slang const-eval has them | SLANG |
| Encrypted RTL (P1735) | unsupported; `pragma protect` regions ignored with PROTECTED | slang decodes some `pragma protect` encodings (base64/uuencode/raw) - not decrypt | ignore |
| Threads | `--threads` MTasks | n/a | single-thread first |

### Where slang-faithful (4-state, IEEE-exact) semantics differ from Verilator - checklist

1. X/Z in constants/parameters/enum values and `casex/casez/case`: V substitutes; slang keeps.
2. `===`/`!==`/`==?`/`!=?` and `$isunknown`: V folds to 2-state compare / 0.
3. Uninitialized variable init value (IEEE: `x`/`0`; V: random, `unique`).
4. `integer` init (IEEE x; V randomized).
5. Out-of-range array read/write (IEEE x/no-op; V wraps/aliases).
6. Combinational `always @(a)` sensitivity (V = `@*`).
7. Clock edge at time 0 from X (V: no unless `--x-initial-edge`).
8. Division by zero (IEEE x; V returns 0? mask) and shifts by x.
9. Tri-state resolution (full vs simple conversion), drive strengths, `trireg`.
10. Delay `#(a:b:c)` min/typ/max, rise/fall/turn-off.
11. `$random` distribution algorithm - must replicate V's for reproducibility.
12. `uwire` multiple drivers (slang error) and many lint cases V treats as warnings while slang errors (NEWERSTD, PINNOTFOUND-inside-dead-generate, WIDTHCONCAT forms): Carcilator must downgrade selected slang errors to Verilator-severity warnings by remapping `DiagnosticEngine::setSeverity` per code for the `lintOnly` and normal modes.

---------------------------------------------------------------------------

## Appendix - concrete follow-ups for Carcilator

1. Add `trivia_text()` + `trivia()` iterator to `sv_lang::syntax::Token` (FFI already returns text) - unblocks lint_off/metacomments/EOFNEWLINE/INCABSPATH.
2. Confirm `Driver::set_support_comments` semantics (`driver.rs:1073`).
3. Build `DiagRouter` (slang `DiagCode` -> `V3ErrorCode`) from `diagnostics.txt` option names listed in 2.3; generate from `sv-lang-kinds/src/generated/diag_code.rs` constants (9.4k lines) so adding a mapping is table-only.
4. Parse `.vlt` in Carcilator (not slang); implement V3Waiver semantics incl. `-contents`/`-match`/multiline.
5. Decide default for `--x-assign fast` and `--x-initial` early - it changes golden outputs.
6. Fix a global exit-code/format contract: `%Error:`/`%Warning-CODE:` format, footer lines, `Exiting due to N warning(s)` / `Exiting due to N error(s)` final line.
7. Reserve all historical warning names so `-Wno-X` never errors on them.
