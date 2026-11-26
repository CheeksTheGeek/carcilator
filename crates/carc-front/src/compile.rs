// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Compile the design with slang's driver.
//!
//! Include semantics follow Verilator (recon/06 `--relative-includes`): an include name
//! resolves against the current directory first and then the `-I` directories; only with
//! `--relative-includes` is the including file's directory searched first. slang's default
//! is the opposite (file-relative first), so unless the flag is given slang's local lookup
//! is disabled (`--disable-local-includes`) and `.` is searched first.

use std::path::Path;

use carc_options::options::Options;
use carc_util::{Code, Diag, FileLineId, Severity};
use sv_lang::kinds::diag;
use sv_lang::{Diagnostic, Driver};

use crate::diag_router::{DiagRouter, RoutePolicy};
use crate::routing_table;

/// slang `--std` value for a Verilator `--language` name.
fn slang_std(language: &str) -> &'static str {
    match language {
        "1364-1995" | "1364-2001" | "1364-2005" => "1364-2005",
        "1800-2005" | "1800-2009" | "1800-2012" | "1800-2017" => "1800-2017",
        _ => "1800-2023",
    }
}

/// Macros Verilator predefines (V3PreShell.cpp:44-80 `V3PreShellImp::boot`), before user `-D`s.
fn builtin_defines(opts: &Options) -> Vec<(String, String)> {
    let mut v: Vec<(&str, &str)> = vec![
        ("VERILATOR", "1"),
        ("verilator", "1"),
        ("verilator3", "1"),
        ("coverage_block_off", ""),
    ];
    if !opts.default_language.starts_with("1364") {
        v.extend([
            ("SYSTEMVERILOG", "1"),
            ("SV_COV_START", "0"),
            ("SV_COV_STOP", "1"),
            ("SV_COV_RESET", "2"),
            ("SV_COV_CHECK", "3"),
            ("SV_COV_MODULE", "10"),
            ("SV_COV_HIER", "11"),
            ("SV_COV_ASSERTION", "20"),
            ("SV_COV_FSM_STATE", "21"),
            ("SV_COV_STATEMENT", "22"),
            ("SV_COV_TOGGLE", "23"),
            ("SV_COV_OVERFLOW", "-2"),
            ("SV_COV_ERROR", "-1"),
            ("SV_COV_NOCOV", "0"),
            ("SV_COV_OK", "1"),
            ("SV_COV_PARTIAL", "2"),
        ]);
    }
    // V3Options.cpp:1091
    if opts.timing == Some(true) {
        v.push(("VERILATOR_TIMING", "1"));
    }
    v.into_iter()
        .map(|(a, b)| (a.to_string(), b.to_string()))
        .collect()
}

/// slang compatibility switches that make slang accept what Verilator accepts. Each was
/// checked against the Verilator goldens that expect the matching error (see docs/divergences.md).
pub const COMPAT_FLAGS: &[&str] = &[
    "--allow-hierarchical-const",
    "--relax-string-conversions",
    "--allow-toplevel-iface-ports",
    "--allow-recursive-implicit-call",
    "--allow-bare-value-param-assigment",
    "--allow-merging-ansi-ports",
    "--allow-genblk-reference",
    "--allow-virtual-iface-with-override",
];

/// Verilog-XL compatibility directives Verilator's lexer swallows and slang does not know
/// (verilog.l:1136-1183 `FL_FWD; FL_BRK;` rules, plus `` `verilog`` which t_pp_pragmas uses).
const IGNORED_DIRECTIVES: &str = "verilog,uselib,suppress_faults,nosuppress_faults,\
enable_portfaults,disable_portfaults,expand_vectornets,noexpand_vectornets,remove_netnames,\
noremove_netnames,remove_gatenames,noremove_gatenames,accelerate,noaccelerate,portcoerce,\
autoexpand_vectornets,delay_mode_distributed,delay_mode_unit,delay_mode_zero,default_decay_time";

/// A command-line source file, found as given or, like Verilator's `V3Options::filePath`, in the
/// `-y` / `+incdir` search directories.
pub(crate) fn resolve_file(opts: &Options, f: &str) -> Option<String> {
    if Path::new(f).is_file() {
        return Some(f.to_string());
    }
    opts.incdirs
        .iter()
        .chain(&opts.incdir_fallbacks)
        .map(|d| Path::new(d).join(f))
        .find(|p| p.is_file())
        .map(|p| p.to_string_lossy().into_owned())
}

pub fn resolved_files(opts: &Options) -> Vec<String> {
    opts.files
        .iter()
        .map(|f| resolve_file(opts, f).unwrap_or_else(|| f.clone()))
        .collect()
}

/// The slang argument vector (without a program name) for `opts`.
/// `allow_use_before_declare` adds slang's `--allow-use-before-declare`.
/// Exponent (a power of ten of a second) of one `<1|10|100><unit>` word of `--timescale`
/// (`VTimescale::VTimescale(const string&)`), or `None` when it is not one.
fn timescale_word(w: &str) -> Option<i8> {
    let w = w.trim();
    let digits = w.bytes().take_while(u8::is_ascii_digit).count();
    let mag = match &w[..digits] {
        "1" => 0,
        "10" => 1,
        "100" => 2,
        _ => return None,
    };
    let base = match &w[digits..] {
        "s" => 0,
        "ms" => -3,
        "us" => -6,
        "ns" => -9,
        "ps" => -12,
        "fs" => -15,
        "as" => -18,
        _ => return None,
    };
    Some(base + mag)
}

/// The unit and precision exponents `text` (`unit`, `unit/prec` or, for the override, `/prec`)
/// names (`VTimescale::parseSlashed`, V3Options.cpp:231). A malformed word is `None`.
pub fn parse_timescale(text: &str) -> (Option<i8>, Option<i8>) {
    let (u, p) = text.split_once('/').unwrap_or((text, ""));
    (timescale_word(u), timescale_word(p))
}

fn exp_word(e: i8) -> String {
    let (unit, mag) = match e.rem_euclid(3) {
        0 => (e, "1"),
        1 => (e - 1, "10"),
        _ => (e - 2, "100"),
    };
    let u = match unit {
        0 => "s",
        -3 => "ms",
        -6 => "us",
        -9 => "ns",
        -12 => "ps",
        -15 => "fs",
        _ => "as",
    };
    format!("{mag}{u}")
}

/// The default time unit and precision of a module without `timescale`: `--timescale-override`
/// wins over `--timescale` (V3Options.cpp:1878-1898), a missing half is Verilator's 1ps
/// (`VTimescale::TS_DEFAULT`). `None` when neither option is given (slang's own default).
pub fn default_timescale(opts: &Options) -> Option<String> {
    let (tu, tp) = parse_timescale(&opts.timescale);
    let (ou, op) = parse_timescale(&opts.timescale_override);
    let unit = ou.or(tu);
    let prec = op.or(tp);
    if unit.is_none() && prec.is_none() {
        return None;
    }
    let unit = unit.unwrap_or(-12);
    let prec = prec.unwrap_or(-12).min(unit);
    Some(format!("{}/{}", exp_word(unit), exp_word(prec)))
}

pub fn driver_args(opts: &Options, diag: &Diag, allow_use_before_declare: bool) -> Vec<String> {
    let mut a: Vec<String> = Vec::new();
    let mut push = |s: &str| a.push(s.to_string());

    push("--std");
    push(slang_std(&opts.default_language));
    if let Some(ts) = default_timescale(opts) {
        push("--timescale");
        push(&ts);
    }

    // Verilator feeds every source file (command-line, `-v`, `-y`) through one preprocessor, so
    // `define`s persist from file to file (`V3PreShell.cpp` `s_preprocp`, created once in `boot`,
    // never reset in `openFile`), and all files share one `$unit` package (`V3AstNodes.cpp:2257`
    // `m_dollarUnitPkgp`). slang's default is one compilation unit per file.
    push("--single-unit");
    push("--libraries-inherit-macros");
    if !opts.relative_includes {
        push("--disable-local-includes");
    }
    // Rewritten copies of the sources (hierarchical type references) come first.
    let shadow_dir = SHADOW.with(|s| s.borrow().as_ref().map(|sh| sh.dir().to_path_buf()));
    if let Some(d) = &shadow_dir {
        push("-I");
        push(&d.to_string_lossy());
    }
    // Verilator searches the current directory before any -I directory.
    push("-I");
    push(".");
    // Verilator silently skips a search directory that does not exist (V3Options.cpp
    // `filePathCheckOneDir`); slang rejects the whole command line, so drop them here.
    for d in opts.incdirs.iter().filter(|d| Path::new(d).is_dir()) {
        push("-I");
        push(d);
        // Verilator also looks for `module x` in files `x.<ext>` of every include directory.
        push("-y");
        push(d);
    }
    for d in opts
        .incdir_fallbacks
        .iter()
        .filter(|d| Path::new(d).is_dir())
    {
        push("-I");
        push(d);
    }
    for ext in &opts.lib_exts {
        push("-Y");
        push(ext);
    }
    for f in &opts.libraries {
        push("-v");
        push(f);
    }
    // Library map files (33.3): library names, the files of each library, per-library search paths.
    for f in &opts.libmap_files {
        push("--libmap");
        push(f);
    }
    for (name, value) in builtin_defines(opts) {
        push("-D");
        push(&format!("{name}={value}"));
    }
    // Always `NAME=value`: slang's bare `-D NAME` means `NAME` = 1, Verilator's `+define+NAME`
    // (and `+define+NAME=`) is an empty macro.
    for (name, value) in &opts.defines {
        push("-D");
        push(&format!("{name}={value}"));
    }
    for name in &opts.undefines {
        push("-U");
        push(name);
    }
    if !opts.top_module.is_empty() {
        push("--top");
        // `lib.cell` names the top module of a library (33.5); the option parser encodes a `.` for
        // Verilator's escaped names.
        push(&opts.top_module.replace("__02e", "."));
    }
    for (name, value) in &opts.params {
        push("-G");
        push(&format!("{name}={value}"));
    }

    for f in COMPAT_FLAGS {
        push(f);
    }
    push("--ignore-directive");
    push(IGNORED_DIRECTIVES);
    if allow_use_before_declare {
        push("--allow-use-before-declare");
    }

    // Verilator has no counterpart for most slang warnings, and they must not affect its
    // behaviour: start from `-Wnone` (unless `-Wall` asks for them) and then ask for each
    // diagnostic that has a Verilator row whose code is enabled; `Diag` decides what prints.
    if !opts.wall {
        push("-Wnone");
    }
    let mut seen = std::collections::BTreeSet::new();
    for r in routing_table::ROUTES {
        if let Some(opt) = r.slang.option_name()
            && !diag.warn_is_off(r.code)
            && seen.insert(opt)
        {
            push(&format!("-W{opt}"));
        }
    }

    for c in crate::slang_reword::needed_slang_warnings() {
        if let Some(opt) = c.option_name()
            && seen.insert(opt)
        {
            push(&format!("-W{opt}"));
        }
    }

    // Experiment hook for the RTLMeter bench harness: extra slang arguments, e.g. `--single-unit`.
    if let Ok(extra) = std::env::var("CARC_SLANG_ARGS") {
        for x in extra.split_whitespace() {
            push(x);
        }
    }
    for (given, f) in opts.files.iter().zip(resolved_files(opts)) {
        let shadow = SHADOW.with(|s| {
            s.borrow()
                .as_ref()
                .and_then(|sh| sh.file(given).map(|p| p.to_string_lossy().into_owned()))
        });
        a.push(shadow.unwrap_or(f));
    }
    a
}

thread_local! {
    /// Rewritten sources in force for this thread's compile ([`crate::hier_types`]).
    static SHADOW: std::cell::RefCell<Option<crate::hier_types::Shadow>> =
        const { std::cell::RefCell::new(None) };
}

/// Apply the parsed `-W*` options to `diag`, in Verilator's order: the global
/// lint/style switches, then per-code `-Wno-X`/`-Wwarn-X`, then `-Werror-X`.
pub fn apply_warning_options(opts: &Options, diag: &mut Diag) {
    diag.set_warn_fatal(opts.warn_fatal);
    diag.set_context(opts.context);
    if let Some(off) = opts.lint_off {
        diag.set_warn_enabled(Code::I_LINT, !off);
    }
    if let Some(off) = opts.style_off {
        diag.set_warn_enabled(Code::I_STYLE, !off);
    }
    for name in &opts.warn_off {
        diag.set_warn_enabled(Code::from_name(name), false);
    }
    for name in &opts.warn_on {
        diag.set_warn_enabled(Code::from_name(name), true);
    }
    for name in &opts.werror {
        diag.set_pretend_error(Code::from_name(name), true);
    }
}

/// Compile `opts.files` with slang and route every diagnostic into `diag`.
///
/// Returns `None` when nothing could be compiled (no input files, a missing file,
/// rejected arguments, or slang's freeze failing); the reason is already in `diag`.
/// A design with source errors still comes back as `Some`: callers check
/// `diag.error_count()` / `diag.exit_if_errors()` (design: slang errors exit 1).
pub fn compile(opts: &Options, diag: &mut Diag) -> Option<sv_lang::Design> {
    compile_with(opts, diag, None)
}

/// `-E`: print the preprocessed text of `opts.files` to stdout and nothing else (no parse, no
/// elaboration, so constructs the later stages do not support still preprocess). Returns `false`
/// when preprocessing failed; slang has already printed why. `-P` needs no work: slang emits no
/// line directives.
pub fn preprocess_only(opts: &Options, diag: &mut Diag) -> bool {
    use std::io::Write;
    apply_warning_options(opts, diag);
    let args = driver_args(opts, diag, false);
    let run = |args: Vec<String>| -> Result<bool, sv_lang::Error> {
        let mut driver = Driver::new()?;
        driver.parse_args(std::iter::once("slang".to_string()).chain(args))?;
        driver.process_options()?;
        driver.run_preprocessor(sv_lang::PreprocessFlags::NONE)
    };
    // slang prints the text itself, to C stdout; capture it to drop what Verilator does not print:
    // the blank lines left by directives before the first line of text, and everything when
    // nothing but directives and comments remain (t_preproc_ttempty).
    let (result, text) = match capture_stdout(|| run(args.clone())) {
        Some(r) => r,
        None => (run(args), Vec::new()),
    };
    let ok = match result {
        Ok(ok) => ok,
        Err(e) => {
            diag.emit(
                Severity::Error,
                None,
                FileLineId::NONE,
                &format!("slang rejected the command line: {e}"),
            );
            false
        }
    };
    let start = text
        .iter()
        .position(|b| !b.is_ascii_whitespace())
        .map_or(text.len(), |first| {
            text[..first]
                .iter()
                .rposition(|&b| b == b'\n')
                .map_or(0, |nl| nl + 1)
        });
    let _ = std::io::stdout().write_all(&text[start..]);
    let _ = std::io::stdout().flush();
    crate::own_lints::run_preprocessor(opts, &resolved_files(opts), diag);
    ok
}

/// Run `f` with the process's stdout (fd 1) redirected to a memory file; the bytes written and
/// `f`'s result. `None` if the redirection could not be set up (nothing was run).
fn capture_stdout<T>(f: impl FnOnce() -> T) -> Option<(T, Vec<u8>)> {
    use std::io::{Read, Seek, SeekFrom, Write};
    use std::os::fd::FromRawFd;
    let _ = std::io::stdout().flush();
    // SAFETY: plain fd plumbing on descriptors this function creates and closes.
    unsafe {
        libc::fflush(std::ptr::null_mut());
        let mem = libc::memfd_create(c"carc-preproc".as_ptr(), 0);
        if mem < 0 {
            return None;
        }
        let saved = libc::dup(1);
        if saved < 0 || libc::dup2(mem, 1) < 0 {
            libc::close(mem);
            return None;
        }
        let r = f();
        libc::fflush(std::ptr::null_mut());
        libc::dup2(saved, 1);
        libc::close(saved);
        let mut file = std::fs::File::from_raw_fd(mem);
        let mut out = Vec::new();
        let _ = file.seek(SeekFrom::Start(0));
        let _ = file.read_to_end(&mut out);
        Some((r, out))
    }
}

/// A post-analysis lint hook: sees the frozen design and slang's analysis diagnostics, emits
/// its own Verilator-format diagnostics into `diag`, and returns the analysis diagnostics it
/// did not take over (those are routed as usual). Used by `carc-lint`, which sits above this
/// crate.
pub type AnalysisHook<'a> = &'a mut dyn FnMut(
    &sv_lang::Design,
    Option<&sv_lang::Analysis<'_>>,
    Vec<Diagnostic>,
    &Options,
    &mut Diag,
) -> Vec<Diagnostic>;

/// A pre-routing filter over slang's elaboration diagnostics: sees the frozen design and the
/// diagnostics about to be routed, returns the ones to keep. Used by `carc-lint` to apply
/// Verilator's own conditions (which need the expression tree) to diagnostics slang raises
/// more eagerly (width conversions, compares).
pub type ItemFilter<'a> =
    &'a mut dyn FnMut(&sv_lang::Design, Vec<Diagnostic>, &Options, &mut Diag) -> Vec<Diagnostic>;

/// [`compile`] with an optional [`AnalysisHook`].
pub fn compile_with(
    opts: &Options,
    diag: &mut Diag,
    hook: Option<AnalysisHook<'_>>,
) -> Option<sv_lang::Design> {
    compile_with_filter(opts, diag, hook, None)
}

/// [`compile_with`] plus an optional [`ItemFilter`] over the elaboration diagnostics.
pub fn compile_with_filter(
    opts: &Options,
    diag: &mut Diag,
    hook: Option<AnalysisHook<'_>>,
    filter: Option<ItemFilter<'_>>,
) -> Option<sv_lang::Design> {
    apply_warning_options(opts, diag);
    if opts.files.is_empty() {
        // Verilator: V3Options.cpp:1177
        diag.emit(
            Severity::Fatal,
            None,
            FileLineId::NONE,
            "verilator: No input Verilog file specified on command line, \
             see 'verilator --help' for more information",
        );
        return None;
    }
    let mut missing = false;
    for f in &opts.files {
        if resolve_file(opts, f).is_none() {
            // Verilator: V3PreProc.cpp:865 `V3PreProcImp::openFile`
            diag.emit(
                Severity::Error,
                None,
                FileLineId::NONE,
                &format!("File not found: {f}"),
            );
            missing = true;
        }
    }
    if missing {
        return None;
    }

    register_input_names(&resolved_files(opts));
    let policy = RoutePolicy {
        show_slang_only: opts.wall,
        lrm_strict: opts.flag("lrm-strict"),
    };
    SHADOW.with(|s| *s.borrow_mut() = crate::inline_c::plan(opts));
    let (mut design, mut items) = build(opts, diag, false, false)?;
    // foreign modules (`foreign.rs`): their generated bodies, then the compile again (the `$c` rewrite of `--inline-rust` applied on
    // top of them)
    let foreign = crate::foreign::plan(opts, &design);
    if !foreign.is_empty() {
        let mut files = crate::inline_c::rewritten(opts);
        for (f, text) in foreign {
            let text = if opts.flag("inline-rust") {
                crate::inline_c::rewrite(&text).unwrap_or(text)
            } else {
                text
            };
            files.insert(f, text);
        }
        SHADOW.with(|s| *s.borrow_mut() = crate::hier_types::shadow_from(&files));
        (design, items) = build(opts, diag, false, false)?;
    }
    // slang rejects a type named through an instance (`if0.rq_t`); Verilator accepts it.
    if items.iter().any(|d| {
        d.code == diag::TypeHierarchical
            || d.code == diag::AssignToNet
            || d.code == diag::FormatUnspecifiedType
            || (d.code == diag::BadAssignment
                && d.message.contains("chandle")
                && opts.flag("verilator-compat"))
    }) && let Some(shadow) = crate::hier_types::plan(opts, &items)
    {
        SHADOW.with(|s| *s.borrow_mut() = Some(shadow));
        (design, items) = build(opts, diag, false, false)?;
    }
    let _shadow_guard = ShadowGuard;
    // Verilator accepts an integral value connected to an enum-typed port (no `checkEnum` on
    // pins) but rejects it in assignments. slang's `--relax-enum-conversions` relaxes both, so
    // when a conversion error sits on a port connection the design is compiled again relaxed and
    // the strict pass's conversion errors elsewhere are kept: the relaxed pass then reports only
    // the non-enum pin errors and the strict one every assignment Verilator rejects.
    let conv: Vec<Diagnostic> = items
        .iter()
        .filter(|d| crate::slang_reroute::is_conversion_error(d))
        .cloned()
        .collect();
    let mut kept: Vec<Diagnostic> = Vec::new();
    let relax_enum = !conv.is_empty() && {
        let names = instance_names(&design);
        let (pins, rest): (Vec<_>, Vec<_>) = conv
            .into_iter()
            .partition(|d| crate::slang_reroute::at_named_port(d, &names));
        if pins.is_empty() {
            false
        } else {
            (design, items) = build(opts, diag, false, true)?;
            kept = rest;
            true
        }
    };
    // Verilator accepts a value (variable, parameter, function) used before its declaration
    // but rejects a type or struct member used before its declaration (V3LinkDot.cpp:3841
    // `checkDeclOrder`, goldens t_typedef_fwd_bad, t_struct_type_bad). slang has one switch for
    // both, so recompile leniently and keep only the type-like errors from the strict pass.
    if items.iter().any(|d| d.code == diag::UsedBeforeDeclared) {
        let strict = items;
        (design, items) = build(opts, diag, true, relax_enum)?;
        items.extend(
            strict
                .into_iter()
                .filter(|d| d.code == diag::UsedBeforeDeclared && is_type_like_use(d)),
        );
    }
    if !kept.is_empty() {
        let key = |d: &Diagnostic| (d.file.clone(), d.line, d.column, d.message.clone());
        let have: std::collections::HashSet<_> = items.iter().map(key).collect();
        items.extend(kept.into_iter().filter(|d| !have.contains(&key(d))));
    }
    // V3LinkLevel.cpp:130-136: TIMESCALEMOD is only raised when neither --timescale nor
    // --timescale-override supplies a unit for modules that lack one.
    if !opts.timescale.is_empty() || !opts.timescale_override.is_empty() {
        items.retain(|d| d.code != diag::MissingTimeScale);
    }
    if std::env::var_os("CARC_SLANG_DUMP").is_some() {
        for d in &items {
            eprintln!(
                "SLANG {:?} {} {}:{} {} [off={} len={} src={}]",
                d.severity,
                d.code.name(),
                d.file,
                d.line,
                d.message,
                d.byte_offset,
                d.byte_len,
                d.source.is_some()
            );
        }
    }
    crate::vlt_config::apply(opts, diag);
    // Verilator order: MODDUP (V3LinkCells) comes before MULTITOP (V3LinkLevel), which comes
    // before the link-dot and width diagnostics.
    let (dups, items): (Vec<_>, Vec<_>) = items
        .into_iter()
        .partition(|d| d.code == diag::DuplicateDefinition);
    DiagRouter::route_items(&dups, diag, policy);
    if !items
        .iter()
        .any(|d| d.is_error() && d.code.subsystem <= sv_lang::kinds::DiagSubsystem::Parser)
    {
        crate::multitop::run(opts, &design, &resolved_files(opts), diag);
    }
    let items = match filter {
        Some(f) => f(&design, items, opts, diag),
        None => items,
    };
    // Verilator's grammar rejects these while parsing, before any link-time diagnostic.
    let items = if crate::strength_unsup::run(opts, &resolved_files(opts), diag) {
        Vec::new()
    } else {
        items
    };
    DiagRouter::route_items(&items, diag, policy);
    crate::own_lints::run(opts, &resolved_files(opts), diag);
    // Lints that come from slang's analysis pass (unused/undriven nets, latches,
    // multi-driven variables) are not in `Design::diagnostics()`; run the
    // analysis on the frozen design and route its diagnostics too. Skipped
    // when the design already has errors, as slang's own driver does.
    if diag.error_count() == 0 {
        let analysis = design.analyze(sv_lang::AnalysisFlags::CHECK_UNUSED, 0);
        let items = match &analysis {
            Ok(analysis) => Some(crate::with_diag_format_lock(|| {
                analysis.diagnostics().items().to_vec()
            })),
            // slang's analysis pass only feeds lints; a crash inside it is not a design error
            // (Verilator has nothing like it), so it is shown only under -Wall.
            Err(e) => {
                if opts.wall {
                    diag.emit(
                        Severity::Info,
                        None,
                        FileLineId::NONE,
                        &format!("slang analysis failed: {e}"),
                    );
                }
                None
            }
        };
        let items = match hook {
            Some(h) => h(
                &design,
                analysis.as_ref().ok(),
                items.unwrap_or_default(),
                opts,
                diag,
            ),
            None => items.unwrap_or_default(),
        };
        DiagRouter::route_items(&items, diag, policy);
    }
    Some(design)
}

/// Removes the shadow sources when the compile ends.
struct ShadowGuard;

impl Drop for ShadowGuard {
    fn drop(&mut self) {
        SHADOW.with(|s| *s.borrow_mut() = None);
    }
}

/// The names of every instance (and instance array) in the design.
fn instance_names(design: &sv_lang::Design) -> std::collections::HashSet<String> {
    use sv_lang::kinds::SymbolKind;
    let mut out = std::collections::HashSet::new();
    let mut stack = vec![design.root()];
    while let Some(s) = stack.pop() {
        s.visit(|m| match m.kind() {
            SymbolKind::Instance => {
                out.insert(m.name().to_string());
                if let Some(b) = m.instance_body() {
                    stack.push(b);
                }
                sv_lang::Walk::Skip
            }
            SymbolKind::InstanceArray => {
                out.insert(m.name().to_string());
                sv_lang::Walk::Continue
            }
            _ => sv_lang::Walk::Continue,
        });
    }
    out
}

/// One slang compilation; `None` when it could not run (the reason is already in `diag`).
fn build(
    opts: &Options,
    diag: &mut Diag,
    allow_use_before_declare: bool,
    relax_enum: bool,
) -> Option<(sv_lang::Design, Vec<Diagnostic>)> {
    let mut args = driver_args(opts, diag, allow_use_before_declare);
    if relax_enum {
        args.insert(0, "--relax-enum-conversions".to_string());
    }
    let mut driver = match Driver::from_args(args) {
        Ok(d) => d,
        Err(e) => {
            diag.emit(
                Severity::Error,
                None,
                FileLineId::NONE,
                &format!("slang rejected the command line: {e}"),
            );
            return None;
        }
    };
    match driver.compile() {
        Ok(d) => {
            let items = shadow_items(crate::with_diag_format_lock(|| {
                d.diagnostics().items().to_vec()
            }));
            if items.iter().any(is_unknown_c_function)
                && let Some(r) = compile_with_c_functions(&driver)
            {
                return Some(r);
            }
            if opts.flag("vpi")
                && let Some(r) = compile_with_user_systf(&driver, &items)
            {
                return Some(r);
            }
            Some((d, items))
        }
        Err(e) => {
            diag.emit(
                Severity::Error,
                None,
                FileLineId::NONE,
                &format!("slang elaboration failed: {e}"),
            );
            None
        }
    }
}

/// Undo the rewrites of [`crate::hier_types`] in `items`: drop what is about the dummy
/// variables and restore the user's source text.
fn shadow_items(mut items: Vec<Diagnostic>) -> Vec<Diagnostic> {
    if SHADOW.with(|s| s.borrow().is_none()) {
        return items;
    }
    items.retain(|d| !crate::hier_types::is_dummy_diag(d));
    for d in &mut items {
        crate::hier_types::strip_directive(d);
    }
    items
}

/// slang's "unknown system name '$c...'" for Verilator's inline-C functions `$c` / `$cN`.
fn is_unknown_c_function(d: &Diagnostic) -> bool {
    d.code == diag::UnknownSystemName
        && d.message.split('\'').nth(1).is_some_and(|n| {
            n.strip_prefix("$c").is_some_and(|r| {
                r.is_empty() || r == "pure" || r.bytes().all(|b| b.is_ascii_digit())
            })
        })
}

/// Recompile the driver's parsed sources with `$c` and `$c1`..`$c64` registered as
/// non-constant system functions (Verilator's inline C, `verilog.y` `yD_C`/`yD_CI`...). slang's
/// driver has no hook for this (BR-elab-7), so the compilation is assembled by hand from the
/// driver's option bag and trees; library maps are not carried over, which is why this path
/// only runs when the ordinary compile reported an unknown `$c`. `$c` yields a 32-bit value
/// (Verilator sizes it from context), `$cN` N bits; one string argument is modelled.
fn compile_with_c_functions(driver: &Driver) -> Option<(sv_lang::Design, Vec<Diagnostic>)> {
    use sv_lang::SystemFunctionType as T;
    let bag = driver.create_option_bag().ok()?;
    let mut comp = sv_lang::Compilation::from_option_bag(driver.session(), &bag).ok()?;
    comp.add_nonconstant_system_function_sized("$c", 32, false, &[T::String])
        .ok()?;
    comp.add_nonconstant_system_function_sized("$cpure", 32, false, &[T::String])
        .ok()?;
    for n in 1..=64u32 {
        comp.add_nonconstant_system_function_sized(&format!("$c{n}"), n, false, &[T::String])
            .ok()?;
    }
    for t in driver.trees() {
        comp.add(&t).ok()?;
    }
    let d = comp.compile().ok()?;
    let mut items = crate::with_diag_format_lock(|| d.diagnostics().items().to_vec());
    // Unnumbered `$c` takes its width from the context and never warns about it
    // (`V3Width.cpp` visit `AstCExpr`), and a bare `$c("...");` statement is not an ignored
    // return. Drop those slang diagnostics; `$cN` keeps its real width diagnostics.
    items.retain(|i| {
        // `$c` is variadic (verilog.y `yD_C '(' cStrList ')'`): the one-string signature
        // registered above must not reject the extra arguments (t_extend, t_dpi_var).
        if i.code == diag::TooManyArguments {
            return !i.message.contains("for '$c");
        }
        if i.code == diag::UnusedResult {
            return !i.message.contains("'$c'");
        }
        if i.code != diag::WidthTruncate && i.code != diag::WidthExpand {
            return true;
        }
        let line = i.source.as_deref().and_then(|src| {
            let at = i.byte_offset.min(src.len());
            let a = src[..at].rfind('\n').map_or(0, |k| k + 1);
            let b = src[at..].find('\n').map_or(src.len(), |k| at + k);
            src.get(a..b)
        });
        !line.is_some_and(|l| l.contains("$c(") || l.contains("$cpure"))
    });
    Some((d, items))
}

/// The user system tasks and functions a PLI library may register (IEEE 1800-2023 36.5, 38.37):
/// with `--vpi`, an unknown `$name` is not an error but a call of a routine that
/// `vpi_register_systf` provides at run time. The names are not known here, so the compile is
/// repeated with every unknown `$name` registered as a non-constant function (result `integer`;
/// the argument count is the one at its call sites, read from the source: slang's signatures
/// are fixed) and the elaborator lowers a call of a name no built-in handles to the host
/// (`carc-elab` `user_systf`). A name called with differing argument counts keeps slang's
/// argument-count error for the odd call sites.
fn compile_with_user_systf(
    driver: &Driver,
    items: &[Diagnostic],
) -> Option<(sv_lang::Design, Vec<Diagnostic>)> {
    use sv_lang::SystemFunctionType as T;
    let mut names: std::collections::BTreeMap<String, usize> = std::collections::BTreeMap::new();
    for d in items {
        if d.code != diag::UnknownSystemName || is_unknown_c_function(d) {
            continue;
        }
        let Some(name) = quoted_name(&d.message) else {
            continue;
        };
        let arity = d.source.as_deref().map_or(0, |src| {
            call_arity(src, d.byte_offset.min(src.len()) + name.len())
        });
        names.entry(name.to_string()).or_insert(arity);
    }
    if names.is_empty() {
        return None;
    }
    let bag = driver.create_option_bag().ok()?;
    let mut comp = sv_lang::Compilation::from_option_bag(driver.session(), &bag).ok()?;
    for (n, k) in &names {
        let args = vec![T::Time; *k];
        comp.add_nonconstant_system_function_typed(n, T::Integer, &args)
            .ok()?;
    }
    for t in driver.trees() {
        comp.add(&t).ok()?;
    }
    let d = comp.compile().ok()?;
    let mut items = crate::with_diag_format_lock(|| d.diagnostics().items().to_vec());
    // A task call (`$name(a);`) ignores the function result; a wide or real argument is
    // converted to the signature's type for slang only (the elaborator reads the unconverted
    // operand).
    items.retain(|i| {
        if i.code == diag::UnusedResult {
            return !names.keys().any(|n| i.message.contains(&format!("'{n}'")));
        }
        if i.code != diag::WidthTruncate && i.code != diag::WidthExpand {
            return true;
        }
        let line = i.source.as_deref().and_then(|src| {
            let at = i.byte_offset.min(src.len());
            let a = src[..at].rfind('\n').map_or(0, |k| k + 1);
            let b = src[at..].find('\n').map_or(src.len(), |k| at + k);
            src.get(a..b)
        });
        !line.is_some_and(|l| names.keys().any(|n| l.contains(n.as_str())))
    });
    Some((d, items))
}

/// The number of top-level arguments of the call whose name ends at byte `at` of `src` (zero
/// without parentheses or with an empty list).
fn call_arity(src: &str, at: usize) -> usize {
    let b = src.as_bytes();
    let mut i = at;
    while i < b.len() && b[i].is_ascii_whitespace() {
        i += 1;
    }
    if i >= b.len() || b[i] != b'(' {
        return 0;
    }
    let (mut depth, mut commas, mut any) = (0i32, 0usize, false);
    while i < b.len() {
        match b[i] {
            b'(' | b'[' | b'{' => depth += 1,
            b')' | b']' | b'}' => {
                depth -= 1;
                if depth == 0 {
                    break;
                }
            }
            b',' if depth == 1 => commas += 1,
            b'"' => {
                i += 1;
                while i < b.len() && b[i] != b'"' {
                    if b[i] == b'\\' {
                        i += 1;
                    }
                    i += 1;
                }
                any = true;
            }
            c if depth >= 1 && !c.is_ascii_whitespace() => any = true,
            _ => {}
        }
        i += 1;
    }
    if any { commas + 1 } else { 0 }
}

/// The identifier of an "identifier 'X' used before its declaration" message.
pub(crate) fn quoted_name(msg: &str) -> Option<&str> {
    let a = msg.find('\'')? + 1;
    let b = a + msg[a..].find('\'')?;
    Some(&msg[a..b])
}

/// True when the name reported by a use-before-declare diagnostic is declared in the same
/// buffer as a type (`typedef ... NAME;`, `class NAME`) or as a member of a struct/union.
fn is_type_like_use(d: &Diagnostic) -> bool {
    let (Some(name), Some(src)) = (quoted_name(&d.message), d.source.as_deref()) else {
        return false;
    };
    declares_type(src, name) || used_in_aggregate_before_member(src, name, d.byte_offset)
}

fn is_ident_char(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_' || b == b'$'
}

/// Byte offsets of whole-word occurrences of `word` in `src`.
pub(crate) fn word_positions<'a>(src: &'a str, word: &'a str) -> impl Iterator<Item = usize> + 'a {
    let bytes = src.as_bytes();
    src.match_indices(word).filter_map(move |(i, _)| {
        let before_ok = i == 0 || !is_ident_char(bytes[i - 1]);
        let after = i + word.len();
        let after_ok = after >= bytes.len() || !is_ident_char(bytes[after]);
        (before_ok && after_ok).then_some(i)
    })
}

/// `typedef <anything, braces balanced> NAME [dims] ;`, or `class NAME` / `interface class NAME`.
fn declares_type(src: &str, name: &str) -> bool {
    let bytes = src.as_bytes();
    for t in word_positions(src, "typedef") {
        let mut depth = 0i32;
        let mut end = None;
        for (k, &c) in bytes[t..].iter().enumerate() {
            match c {
                b'{' => depth += 1,
                b'}' => depth -= 1,
                b';' if depth <= 0 => {
                    end = Some(t + k);
                    break;
                }
                _ => {}
            }
        }
        let Some(end) = end else { continue };
        // Strip trailing dimensions then take the last identifier.
        let mut stmt = src[t..end].trim_end();
        while stmt.ends_with(']') {
            match stmt.rfind('[') {
                Some(i) => stmt = stmt[..i].trim_end(),
                None => break,
            }
        }
        let last = stmt
            .rsplit(|c: char| !(c.is_ascii_alphanumeric() || c == '_' || c == '$'))
            .next()
            .unwrap_or("");
        if last == name {
            return true;
        }
    }
    word_positions(src, "class").any(|c| {
        src[c + 5..]
            .trim_start()
            .strip_prefix(name)
            .is_some_and(|r| r.as_bytes().first().is_none_or(|&b| !is_ident_char(b)))
    })
}

/// The use at `use_off` lies inside a `struct`/`union` body that declares `name` later as a
/// member (`T name;` before the closing brace).
fn used_in_aggregate_before_member(src: &str, name: &str, use_off: usize) -> bool {
    let bytes = src.as_bytes();
    let use_off = use_off.min(bytes.len());
    // Find the innermost enclosing `{` of the use.
    let mut depth = 0i32;
    let mut open = None;
    for i in (0..use_off).rev() {
        match bytes[i] {
            b'}' => depth += 1,
            b'{' if depth == 0 => {
                open = Some(i);
                break;
            }
            b'{' => depth -= 1,
            _ => {}
        }
    }
    let Some(open) = open else { return false };
    let head = src[..open].trim_end();
    let kw_ok = head.ends_with("struct")
        || head.ends_with("union")
        || head.ends_with("packed")
        || head.ends_with("tagged")
        || head.ends_with("signed");
    if !kw_ok || !(head.contains("struct") || head.contains("union")) {
        return false;
    }
    // Closing brace of that body.
    let mut d = 0i32;
    let mut close = bytes.len();
    for (k, &c) in bytes[open..].iter().enumerate() {
        match c {
            b'{' => d += 1,
            b'}' => {
                d -= 1;
                if d == 0 {
                    close = open + k;
                    break;
                }
            }
            _ => {}
        }
    }
    word_positions(&src[use_off..close], name).next().is_some()
}

/// Absolute input file names, keyed by the cwd-relative spelling slang reports for them.
static INPUT_NAMES: std::sync::Mutex<Vec<(String, String)>> = std::sync::Mutex::new(Vec::new());

/// Lexically normalise `p` (drops `.` and resolves `..`).
fn normalize(p: &Path) -> std::path::PathBuf {
    let mut out = std::path::PathBuf::new();
    for c in p.components() {
        match c {
            std::path::Component::CurDir => {}
            std::path::Component::ParentDir => {
                out.pop();
            }
            other => out.push(other.as_os_str()),
        }
    }
    out
}

/// slang reports a file given by absolute path relative to the cwd (`../../x.sv`), while
/// Verilator prints the name exactly as given: remember the absolute spellings.
fn register_input_names(files: &[String]) {
    let Ok(cwd) = std::env::current_dir() else {
        return;
    };
    let mut names = INPUT_NAMES.lock().unwrap_or_else(|e| e.into_inner());
    for f in files {
        let p = Path::new(f);
        if p.is_absolute() {
            let mut rel = std::path::PathBuf::new();
            let (a, b) = (normalize(p), normalize(&cwd));
            let ac: Vec<_> = a.components().collect();
            let bc: Vec<_> = b.components().collect();
            let common = ac.iter().zip(&bc).take_while(|(x, y)| x == y).count();
            for _ in common..bc.len() {
                rel.push("..");
            }
            for c in &ac[common..] {
                rel.push(c.as_os_str());
            }
            names.push((rel.to_string_lossy().into_owned(), f.clone()));
        }
    }
}

/// The spelling Verilator would print for slang's `file`.
pub fn display_name(file: &str) -> String {
    let names = INPUT_NAMES.lock().unwrap_or_else(|e| e.into_inner());
    names
        .iter()
        .find(|(rel, _)| rel == file)
        .map_or_else(|| file.to_string(), |(_, abs)| abs.clone())
}
