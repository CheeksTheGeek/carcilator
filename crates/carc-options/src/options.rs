// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Command-line option storage and parsing.
//!
//! Mirrors `V3Options.cpp` of Verilator 5.053: `V3Options::parseOptsList`
//! (`V3Options.cpp:2053`), `V3Options::parseOptsFile` (`:2128`),
//! `V3Options::parseFileArg` (`:2307`), `V3Options::addDefine` (`:293`),
//! `V3Options::addParameter` (`:315`), `V3Options::optimize` (`:2433`) and the
//! `DECL_OPTION` handlers of `V3Options::parseOptsList` (`:1245-2049`), plus
//! `V3Os::filenameSubstitute` (`V3Os.cpp:198`) and `AstNode::encodeName`
//! (`V3Ast.cpp:155`).  Table, lookup and spelling suggestions are in
//! `optparse.rs` (`V3OptionParser.cpp`).
//!
//! Only parsing and storing is done here; no option has any effect yet.
//! Warning controls are stored as Verilator's code spellings (`WIDTH`, ...)
//! because the `Code` enum belongs to `carc-util`.

use std::collections::{BTreeMap, BTreeSet};

use crate::optparse::{self, Kind, Parsed};

/// `V3Error` footer printed once after the first error (`V3Error.cpp`).
const FOOTER: &str = "        ... See the manual at https://verilator.org/verilator_doc.html?v=latest for more assistance.";

/// Language names (`V3LangCode`, `V3LangCode.h`).
const LANGUAGES: [&str; 8] = [
    "1364-1995",
    "1364-2001",
    "1364-2005",
    "1800-2005",
    "1800-2009",
    "1800-2012",
    "1800-2017",
    "1800-2023",
];

/// Warning codes that are hard errors (`V3ErrorCode::hardError`, `V3Error.h:263`).
const ERROR_CODES: [&str; 8] = [
    "CONTASSINIT",
    "CONSTWRITTEN",
    "LIFETIME",
    "NEEDTIMINGOPT",
    "NOTIMING",
    "PORTSHORT",
    "TASKNSVAR",
    "UNSUPPORTED",
];

/// Disable-able warning codes after `EC_FIRST_WARN` (`V3Error.h:232`).
const WARN_CODES: [&str; 128] = [
    "ALWCOMBORDER",
    "ALWNEVER",
    "ASCRANGE",
    "ASSIGNDLY",
    "ASSIGNEQEXPR",
    "ASSIGNIN",
    "BADSTDPRAGMA",
    "BADVLTPRAGMA",
    "BLKANDNBLK",
    "BLKLOOPINIT",
    "BLKSEQ",
    "BSSPACE",
    "CASEINCOMPLETE",
    "CASEOVERLAP",
    "CASEWITHX",
    "CASEX",
    "CASTCONST",
    "CDCRSTLOGIC",
    "CLKDATA",
    "CMPCONST",
    "COLONPLUS",
    "COMBDLY",
    "CONSTRAINTIGN",
    "CONTASSREG",
    "COVERIGN",
    "DECLFILENAME",
    "DEFOVERRIDE",
    "DEFPARAM",
    "DEPRECATED",
    "ENCAPSULATED",
    "ENDLABEL",
    "ENUMITEMWIDTH",
    "ENUMVALUE",
    "EOFNEWLINE",
    "FINALDLY",
    "FSMMULTI",
    "FUNCTIMECTL",
    "FUTURE",
    "GENCLK",
    "GENUNNAMED",
    "HIERBLOCK",
    "HIERPARAM",
    "IEEEMAYDEPRECATE",
    "IFDEPTH",
    "IGNOREDRETURN",
    "IMPERFECTSCH",
    "IMPLICIT",
    "IMPLICITSTATIC",
    "IMPORTSTAR",
    "IMPURE",
    "INCABSPATH",
    "INFINITELOOP",
    "INITIALDLY",
    "INSECURE",
    "INSIDETRUE",
    "LATCH",
    "LITENDIAN",
    "MINTYPMAXDLY",
    "MISINDENT",
    "MODDUP",
    "MODMISSING",
    "MULTIDRIVEN",
    "MULTIDRIVENPROC",
    "MULTITOP",
    "NEVERMATCH",
    "NEWERSTD",
    "NOEFFECT",
    "NOLATCH",
    "NONSTD",
    "NORETURN",
    "NOTREDOP",
    "NULLPORT",
    "PARAMNODEFAULT",
    "PINCONNECTEMPTY",
    "PINMISSING",
    "PINNOCONNECT",
    "PINNOTFOUND",
    "PKGNODECL",
    "PREPROCZERO",
    "PROCASSINIT",
    "PROCASSWIRE",
    "PROFOUTOFDATE",
    "PROTECTED",
    "PROTOTYPEMIS",
    "RANDC",
    "REALCVT",
    "REDEFMACRO",
    "RISEFALLDLY",
    "SELRANGE",
    "SHORTREAL",
    "SIDEEFFECT",
    "SIMILARNAME",
    "SPECIFYIGN",
    "SPLITVAR",
    "STATICVAR",
    "STMTDLY",
    "SUPERNFIRST",
    "SYMRSVDWORD",
    "SYNCASYNCNET",
    "TICKCOUNT",
    "TIMESCALEMOD",
    "UNDRIVEN",
    "UNOPT",
    "UNOPTFLAT",
    "UNOPTPUBLIC",
    "UNOPTTHREADS",
    "UNPACKED",
    "UNSATCONSTR",
    "UNSIGNED",
    "UNUSED",
    "UNUSEDGENVAR",
    "UNUSEDLOOP",
    "UNUSEDPARAM",
    "UNUSEDSIGNAL",
    "USERERROR",
    "USERFATAL",
    "USERINFO",
    "USERWARN",
    "VARHIDDEN",
    "WAITCONST",
    "WIDTH",
    "WIDTHCONCAT",
    "WIDTHDIGITS",
    "WIDTHEXPAND",
    "WIDTHTRUNC",
    "WIDTHXZEXPAND",
    "ZERODLY",
    "ZEROREPL",
];

/// Integer options kept in `Options::ints` with their defaults
/// (`V3Options::V3Options` initialisers in `V3Options.cpp`/`V3Options.h`).
const INT_DEFAULTS: &[(&str, i64)] = &[
    ("comp-limit-blocks", 0),
    ("comp-limit-members", 64),
    ("comp-limit-parens", 240),
    ("comp-limit-syms", -1),
    ("constraint-array-limit", 64),
    ("converge-limit", 100),
    ("coverage-expr-max", 32),
    ("coverage-fsm-max-arcs", 4096),
    ("coverage-max-bins", 1024),
    ("pulse-reject-percent", 100),
    ("pulse-error-percent", 100),
    ("coverage-max-real-bins", 1024),
    ("coverage-max-width", 256),
    ("debug-runtime-timeout", 0),
    ("error-limit", 50),
    ("expand-limit", 256),
    ("fslice-element-limit", 256),
    ("func-recursion-depth", 1000),
    ("gate-stmts", 100),
    ("hierarchical-threads", 0),
    ("if-depth", 0),
    ("inline-cfuncs", 20),
    ("inline-cfuncs-product", 200),
    ("inline-mult", 2000),
    ("instr-count-dpi", 200),
    ("localize-max-size", 1024),
    ("max-num-width", 65536),
    ("output-groups-size", 0),
    ("output-split", 20000),
    ("output-split-cfuncs", -1),
    ("output-split-ctrace", -1),
    ("pins-bv", 65),
    ("preproc-token-limit", 40000),
    ("public-depth", 0),
    ("reloop-limit", 40),
    ("replication-limit", 8192),
    ("threads-max-mtasks", 0),
    ("trace-depth", 0),
    ("trace-max-array", 32),
    ("trace-max-width", 4096),
    ("unroll-count", 64),
    ("unroll-limit", 16384),
    ("unroll-stmts", 30000),
];

/// Boolean options whose default is true (`V3Options::V3Options`).
const FLAG_DEFAULTS_TRUE: &[&str] = &[
    "std-package",
    "std-waiver",
    "skip-identical",
    "verilate",
    "trace-params",
];

/// Optimisations that default to off.
const FOPT_DEFAULTS_FALSE: &[&str] = &["dfg-synthesize-all", "taskify-all-forked"];

/// Parsed command line (`V3Options`).
#[derive(Clone, Debug)]
pub struct Options {
    // Mode flags
    pub binary: bool,
    pub build: bool,
    pub exe: bool,
    pub main: bool,
    pub cc: bool,
    pub sc: bool,
    pub trace: bool,
    pub lint_only: bool,
    pub relative_includes: bool,
    pub hierarchical: bool,
    pub pedantic: bool,
    pub trace_enabled_fst: bool,
    pub trace_enabled_vcd: bool,
    pub trace_enabled_saif: bool,
    /// `m_timing`: `None` until `--timing`, `--no-timing` or `--binary`.
    pub timing: Option<bool>,
    /// `-O<n>`, `None` if not given.
    pub opt_level: Option<u8>,
    /// `-fico-change-detect` tri-state.
    pub fico_change_detect: Option<bool>,

    // Warning state
    pub warn_fatal: bool,
    pub context: bool,
    /// `I_LINT` globally: `Some(true)` after `-Wno-lint`, `Some(false)` after `-Wall`/`-Wwarn-lint`,
    /// `None` if untouched (codes keep their default on/off state).
    pub lint_off: Option<bool>,
    /// `I_STYLE` globally, as for `lint_off`.
    pub style_off: Option<bool>,
    /// `-Wall` was given (also asks for slang-only diagnostics, printed as non-fatal info).
    pub wall: bool,
    pub warn_off: Vec<String>,
    pub warn_on: Vec<String>,
    pub werror: Vec<String>,
    pub futures: Vec<String>,
    pub future0s: Vec<String>,
    pub future1s: Vec<String>,

    // Strings
    pub top_module: String,
    /// Empty when unset: the `"V" + top` default belongs to a later stage.
    pub prefix: String,
    pub mod_prefix: String,
    pub mdir: String,
    pub exe_name: String,
    pub x_assign: String,
    pub x_initial: String,
    /// `--x-initial` was given on the command line.
    pub x_initial_set: bool,
    pub l2_name: String,
    pub work: String,
    pub default_language: String,
    pub timescale: String,
    pub timescale_override: String,
    pub unused_regexp: String,
    pub lib_create: String,

    // Numbers
    pub threads: i32,
    /// `-1` until set; defaults applied after parsing.
    pub build_jobs: i32,
    /// `-j` or `--build-jobs` was given (`build_jobs` is 1 otherwise, which cargo must not be
    /// held to: its own default is every CPU).
    pub build_jobs_given: bool,
    pub verilate_jobs: i32,
    pub output_groups: i32,

    // Lists
    pub defines: Vec<(String, String)>,
    pub undefines: Vec<String>,
    pub incdirs: Vec<String>,
    pub incdir_fallbacks: Vec<String>,
    /// `-G` / `-pvalue+`: a `std::map` in Verilator, so ordered by name.
    pub params: Vec<(String, String)>,
    pub files: Vec<String>,
    pub cpp_files: Vec<String>,
    pub ld_lib_files: Vec<String>,
    /// `.rs` files (Carcilator extension): a Rust DPI module or an `--exe` testbench.
    pub rs_files: Vec<String>,
    pub vlt_files: Vec<String>,
    pub libraries: Vec<String>,
    pub libmap_files: Vec<String>,
    pub lib_exts: Vec<String>,
    pub lang_exts: Vec<(String, String)>,
    pub force_incs: Vec<String>,
    pub cflags_passthrough: Vec<String>,
    /// `--rust-dep <name>=<path>`: path dependencies of the generated model crate (carcilator-only)
    pub rust_deps: Vec<(String, String)>,
    pub ldflags: Vec<String>,
    pub dfg_peephole_disabled: BTreeSet<String>,

    /// `%Warning-...` lines produced while parsing.
    pub warnings: Vec<String>,
    /// Text to print on stdout before exiting 0 (`--version`, `--getenv`, ...).
    pub early_exit: Option<String>,

    // Generic storage for options that are accepted but not yet used.
    flags: BTreeMap<String, bool>,
    ints: BTreeMap<String, i64>,
    fopts: BTreeMap<String, bool>,
    strings: BTreeMap<String, String>,
    /// `m_dumpLevel`: `--dump-<name>` (3), `--no-dump-<name>` (0), `--dumpi-<name> N`.
    dump_levels: BTreeMap<String, i32>,

    // Diagnostics
    diag: Vec<String>,
    error_count: usize,
    fatal: bool,
}

impl Default for Options {
    fn default() -> Self {
        let mut flags = BTreeMap::new();
        for f in FLAG_DEFAULTS_TRUE {
            flags.insert((*f).to_string(), true);
        }
        let mut fopts = BTreeMap::new();
        for f in FOPT_DEFAULTS_FALSE {
            fopts.insert((*f).to_string(), false);
        }
        Options {
            binary: false,
            build: false,
            exe: false,
            main: false,
            cc: false,
            sc: false,
            trace: false,
            lint_only: false,
            relative_includes: false,
            hierarchical: false,
            pedantic: false,
            trace_enabled_fst: false,
            trace_enabled_vcd: false,
            trace_enabled_saif: false,
            timing: None,
            opt_level: None,
            fico_change_detect: None,
            warn_fatal: true,
            context: true,
            lint_off: None,
            style_off: None,
            wall: false,
            warn_off: Vec::new(),
            warn_on: Vec::new(),
            werror: Vec::new(),
            futures: Vec::new(),
            future0s: Vec::new(),
            future1s: Vec::new(),
            top_module: String::new(),
            prefix: String::new(),
            mod_prefix: String::new(),
            mdir: String::new(),
            exe_name: String::new(),
            x_assign: "fast".into(),
            x_initial: "unique".into(),
            x_initial_set: false,
            l2_name: String::new(),
            work: "work".into(),
            default_language: "1800-2023".into(),
            timescale: String::new(),
            timescale_override: String::new(),
            unused_regexp: String::new(),
            lib_create: String::new(),
            threads: 1,
            build_jobs: -1,
            build_jobs_given: false,
            verilate_jobs: -1,
            output_groups: -1,
            defines: Vec::new(),
            undefines: Vec::new(),
            incdirs: Vec::new(),
            incdir_fallbacks: Vec::new(),
            params: Vec::new(),
            files: Vec::new(),
            cpp_files: Vec::new(),
            ld_lib_files: Vec::new(),
            rs_files: Vec::new(),
            vlt_files: Vec::new(),
            libraries: Vec::new(),
            libmap_files: Vec::new(),
            lib_exts: vec![".v".into(), ".sv".into()],
            lang_exts: Vec::new(),
            force_incs: Vec::new(),
            cflags_passthrough: Vec::new(),
            rust_deps: Vec::new(),
            ldflags: Vec::new(),
            dfg_peephole_disabled: BTreeSet::new(),
            warnings: Vec::new(),
            early_exit: None,
            flags,
            ints: INT_DEFAULTS
                .iter()
                .map(|(k, v)| ((*k).to_string(), *v))
                .collect(),
            fopts,
            strings: BTreeMap::new(),
            dump_levels: BTreeMap::new(),
            diag: Vec::new(),
            error_count: 0,
            fatal: false,
        }
    }
}

// ---------------------------------------------------------------------------
/// `--help`: the carcilator-only behaviour that surprises (the options are Verilator's, see its manual).
const HELP_TEXT: &str = "Usage: carcilator [options] <files>  (Verilator's options; manual: https://verilator.org/verilator_doc.html)

carcilator-only options:
  --binary --build        build the model into an executable
  --two-state             Verilator's two-state values instead of the LRM's four-state default
  --no-self-profile       `--binary` is profile-guided by default for big designs: after generating the code it builds
                          the model instrumented, RUNS A SHORT TRAINING SIMULATION of the design's own testbench
                          (about 10 s, in a private scratch directory, no stdin, minimal environment) and rebuilds with
                          the profile. Where Linux allows it, the run is CONFINED to stop accidental side effects of
                          the testbench (user, mount, network, IPC and PID namespaces): the whole filesystem is
                          read-only except the scratch directory, there is no network (no TCP/UDP, no abstract unix
                          sockets), /run, /var/run, /tmp, /var/tmp, /dev/shm and $XDG_RUNTIME_DIR are empty (so no
                          host unix socket there is reachable), SysV IPC is private, the model is PID 1 of its own
                          pid namespace with its own /proc (it cannot see or signal your other processes), and
                          no privileges remain. DPI, $c, VPI, $system and any file or waveform output are therefore
                          trained too. NOT confined: files stay READABLE (including anything under $HOME), and a
                          unix socket outside those emptied directories can still be connected to. It is a guard
                          against careless side effects, NOT a security boundary against hostile code. Where the
                          namespaces are denied (or CARC_NO_SANDBOX=1), a design that uses $system, DPI, VPI,
                          $fopen/$writemem/$dumpfile to a file name that could leave the scratch directory, or other
                          waveform dumps is never run at build time. The files of the current directory are copied
                          there: a testbench that loads a program ($readmemh) trains on the program present at build
                          time; without it, it needs --self-profile-args. This switch, or CARC_NO_SELF_PROFILE=1,
                          turns it off.
  --self-profile-args <plusargs>   plusargs of the training run (default none)
  --self-profile-secs <n>          wall-time budget of the training run (default 10; CARC_SELF_PROFILE_SECS)
  CARC_LLVM_PROFDATA=<path>        llvm-profdata to use (else the rustup llvm-tools component, then PATH; none: normal build)
";

// Small helpers

/// C `atoi`: optional blanks and sign, then digits, junk ignored.
fn atoi(s: &str) -> i32 {
    atoll(s).clamp(i32::MIN as i64, i32::MAX as i64) as i32
}

/// C `atoll`.
fn atoll(s: &str) -> i64 {
    let b = s.trim_start().as_bytes();
    let (neg, mut i) = match b.first() {
        Some(b'-') => (true, 1),
        Some(b'+') => (false, 1),
        _ => (false, 0),
    };
    let mut v: i64 = 0;
    while i < b.len() && b[i].is_ascii_digit() {
        v = v.saturating_mul(10).saturating_add((b[i] - b'0') as i64);
        i += 1;
    }
    if neg { -v } else { v }
}

/// `VlOs::getProcessDefaultParallelism`.
fn default_parallelism() -> i32 {
    std::thread::available_parallelism().map_or(1, |n| n.get() as i32)
}

/// `VString::isIdentifier` (`V3String.cpp:274`).
fn is_identifier(s: &str) -> bool {
    s.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'_')
}

/// `AstNode::encodeName` (`V3Ast.cpp:155`), without the `VName` hashing of
/// over-long names.
fn encode_name(name: &str) -> String {
    let b = name.as_bytes();
    let mut out = String::with_capacity(b.len());
    let mut pos = 0;
    while pos < b.len() {
        let c = b[pos];
        let ok = if pos == 0 {
            c.is_ascii_alphabetic()
        } else {
            c.is_ascii_alphanumeric()
        };
        if ok {
            out.push(c as char);
        } else if c == b'_' {
            out.push('_');
            if pos + 1 == b.len() {
                break;
            }
            if b[pos + 1] == b'_' {
                pos += 1;
                out.push_str("__05F");
            }
        } else {
            out.push_str(&format!("__0{c:02x}"));
        }
        pos += 1;
    }
    out
}

/// `V3Os::filenameIsRel`.
fn filename_is_rel(f: &str) -> bool {
    !f.starts_with('/')
}

/// `V3Os::filenameJoin` (`V3Os.cpp:152`).
fn filename_join(paths: &[&str]) -> String {
    let mut full = String::new();
    for item in paths {
        if item.is_empty() || *item == "." {
            continue;
        }
        if !full.is_empty() {
            full.push('/');
        }
        full.push_str(item);
    }
    full
}

/// `V3Os::filenameDir` (`V3Os.cpp:162`).
fn filename_dir(f: &str) -> String {
    match f.rfind('/') {
        Some(0) | None => ".".to_string(),
        Some(i) => f[..i].to_string(),
    }
}

/// `VString::escapeStringForPath` (`V3String.cpp:131`), used by `V3Os::getenvStr`.
fn escape_string_for_path(s: &str) -> String {
    if s.contains("\\\\") || s.contains('/') {
        return s.to_string();
    }
    let mut r = String::new();
    for c in s.chars() {
        if c == ' ' || c == '\\' {
            r.push('\\');
        }
        r.push(c);
    }
    r
}

/// `V3Os::getenvStr`.
fn getenv_str(var: &str, default: &str) -> String {
    match std::env::var(var) {
        Ok(v) => escape_string_for_path(&v),
        Err(_) => escape_string_for_path(default),
    }
}

/// `V3Options::getenvBuiltins` (`V3Options.cpp:733`).
fn getenv_builtins(var: &str) -> String {
    match var {
        "MAKE" => getenv_str("MAKE", "make"),
        "PERL" => getenv_str("PERL", "perl"),
        "PYTHON3" => getenv_str("PYTHON3", "python3"),
        _ => getenv_str(var, ""),
    }
}

/// `V3Options::getSupported` (`V3Options.cpp:886`): this port has coroutine
/// support in its runtime design and nothing else.
fn get_supported(var: &str) -> String {
    if var == "COROUTINES" {
        "1".into()
    } else {
        String::new()
    }
}

/// `V3Options::showVersion` text.
fn version_text(verbose: bool) -> String {
    let mut s = format!(
        "Carcilator {} (Verilator-compatible 5.053)\n",
        env!("CARGO_PKG_VERSION")
    );
    if verbose {
        s.push_str("\nSupported features (compiled-in or forced by environment):\n");
        s.push_str("    COROUTINES         = 1\n");
    }
    s
}

/// The `-Wno-` / `-Wwarn-` spellings pushed as suggestion candidates
/// (`V3Options.cpp:1982`).
fn warn_suggestion_candidates() -> Vec<String> {
    let mut v = Vec::new();
    for c in WARN_CODES {
        v.push(format!("-Wno-{c}"));
        v.push(format!("-Wwarn-{c}"));
    }
    v
}

/// Canonical spelling of a warning or error code name (`V3ErrorCode{name}`),
/// matched case-insensitively.  Returns `(canonical, is_hard_error)`.
fn lookup_code(name: &str) -> Option<(&'static str, bool)> {
    let up = name.to_ascii_uppercase();
    if let Some(c) = ERROR_CODES.iter().find(|c| **c == up) {
        return Some((c, true));
    }
    WARN_CODES.iter().find(|c| **c == up).map(|c| (*c, false))
}

fn push_unique(v: &mut Vec<String>, s: &str) {
    if !v.iter().any(|x| x == s) {
        v.push(s.to_string());
    }
}

fn remove_item(v: &mut Vec<String>, s: &str) {
    v.retain(|x| x != s);
}

/// `V3Os::filenameSubstitute` (`V3Os.cpp:198`).  Returns the substituted name,
/// or the fatal message text.
fn filename_substitute(filename: &str) -> Result<String, String> {
    #[derive(PartialEq, Clone, Copy)]
    enum Br {
        None,
        Paren,
        Curly,
    }
    let f = filename.as_bytes();
    // Out-of-range reads give NUL like std::string::operator[] at size().
    let at = |i: usize| -> u8 { f.get(i).copied().unwrap_or(0) };
    let mut result: Vec<u8> = Vec::new();
    let mut pos = 0usize;
    while pos < f.len() {
        if f[pos] == b'$' && pos + 1 < f.len() {
            let br = match f[pos + 1] {
                b'{' => Br::Curly,
                b'(' => Br::Paren,
                _ => Br::None,
            };
            if br != Br::None {
                pos += 1;
            }
            let mut endpos = pos + 1;
            while endpos + 1 < f.len()
                && ((br == Br::None
                    && (at(endpos + 1).is_ascii_alphanumeric() || at(endpos + 1) == b'_'))
                    || (br == Br::Curly && at(endpos + 1) != b'}')
                    || (br == Br::Paren && at(endpos + 1) != b')'))
            {
                endpos += 1;
            }
            if (br == Br::Curly && at(endpos + 1) != b'}')
                || (br == Br::Paren && at(endpos + 1) != b')')
            {
                return Err(format!(
                    "Unmatched brackets in variable substitution in file: {filename}"
                ));
            }
            let envvar =
                String::from_utf8_lossy(&f[(pos + 1).min(f.len())..(endpos + 1).min(f.len())])
                    .into_owned();
            let envvalue = if envvar.is_empty() {
                String::new()
            } else {
                getenv_str(&envvar, "")
            };
            if !envvalue.is_empty() {
                result.extend_from_slice(envvalue.as_bytes());
                pos = if br == Br::None { endpos } else { endpos + 1 };
            } else {
                result.push(f[pos]);
            }
        } else {
            result.push(f[pos]);
        }
        pos += 1;
    }
    Ok(String::from_utf8_lossy(&result).into_owned())
}

/// Case-insensitive match against the language names (`V3LangCode{valp}`).
fn legal_language(s: &str) -> Option<&'static str> {
    LANGUAGES
        .iter()
        .find(|l| l.eq_ignore_ascii_case(s))
        .copied()
}

// ---------------------------------------------------------------------------
// Diagnostics

impl Options {
    /// `FileLine::v3error` without a location.
    fn error(&mut self, msg: &str) {
        self.push_error(msg);
        self.error_count += 1;
    }

    /// `FileLine::v3fatal`: stop parsing, no "Exiting due to" summary.
    fn fatal(&mut self, msg: &str) {
        self.push_error(msg);
        self.fatal = true;
    }

    fn push_error(&mut self, msg: &str) {
        let first = self.diag.is_empty();
        self.diag.push(format!("%Error: {msg}"));
        if first {
            self.diag.push(FOOTER.to_string());
        }
    }

    /// `FileLine::v3warn` for a code that is not disabled by default.
    fn warn(&mut self, code: &str, msg: &str) {
        if self.warn_off.iter().any(|c| c == code) {
            return;
        }
        self.warnings.push(format!("%Warning-{code}: {msg}"));
    }

    fn stopped(&self) -> bool {
        self.fatal || self.early_exit.is_some()
    }

    fn suggest(&self, goal: &str) -> String {
        optparse::get_suggestion(goal, &warn_suggestion_candidates())
    }

    fn validate_identifier(&mut self, arg: &str, opt: &str) {
        if !is_identifier(arg) {
            self.error(&format!(
                "{opt} argument must be a legal C++ identifier: '{arg}'"
            ));
        }
    }
}

// ---------------------------------------------------------------------------
// Public accessors

impl Options {
    /// Integer option by Verilator name without leading dashes
    /// (`converge-limit`, ...); 0 if unknown.
    pub fn int(&self, name: &str) -> i64 {
        self.ints.get(name).copied().unwrap_or(0)
    }

    /// Boolean option stored generically; false if never set.
    pub fn flag(&self, name: &str) -> bool {
        self.flags.get(name).copied().unwrap_or(false)
    }

    /// OnOff option as given on the command line: `None` when neither `-x` nor `-no-x` was used.
    pub fn flag_set(&self, name: &str) -> Option<bool> {
        self.flags.get(name).copied()
    }

    /// `-f<name>` optimisation switch; true unless disabled.
    pub fn fopt(&self, name: &str) -> bool {
        self.fopts.get(name).copied().unwrap_or(true)
    }

    /// `V3Options::dumpLevel(tag)`: 0 when never set.
    pub fn dump_level(&self, tag: &str) -> i32 {
        self.dump_levels.get(tag).copied().unwrap_or(0)
    }

    /// String option stored generically; empty if unset.
    pub fn string(&self, name: &str) -> &str {
        self.strings.get(name).map_or("", String::as_str)
    }

    /// Parse the command line; `args` excludes argv[0].
    ///
    /// `Err` holds the complete diagnostic text as Verilator would print it
    /// (without a trailing newline).
    pub fn parse(args: &[String]) -> Result<Options, String> {
        let mut o = Options::default();
        o.parse_opts_list(".", args);
        if o.fatal {
            return Err(o.diag.join("\n"));
        }
        if o.early_exit.is_none() {
            o.notify();
        }
        if o.error_count > 0 {
            let mut text = o.diag.join("\n");
            text.push_str(&format!(
                "\n%Error: Exiting due to {} error(s)",
                o.error_count
            ));
            return Err(text);
        }
        if o.early_exit.is_none() {
            o.finish();
        }
        Ok(o)
    }

    /// Cross-option consistency errors (`V3Options::notify`, `V3Options.cpp:947-1085`), run once
    /// all arguments are parsed. The "Need --binary, --cc, ..." check is not reproduced: the
    /// driver reports an unimplemented mode itself.
    fn notify(&mut self) {
        // m_build, m_preprocOnly, m_dpiHdrOnly, m_lintOnly and m_jsonOnly are mutually exclusive
        // (V3Options.cpp:968-985).
        let mut backend: Vec<&str> = Vec::new();
        if self.build {
            backend.push(if self.binary { "--binary" } else { "--build" });
        }
        if self.flag("E") {
            backend.push("-E");
        }
        if self.flag("dpi-hdr-only") {
            backend.push("--dpi-hdr-only");
        }
        if self.lint_only {
            backend.push("--lint-only");
        }
        if self.flag("json-only") {
            backend.push("--json-only");
        }
        if backend.len() > 1 {
            self.error(&format!(
                "The following cannot be used together: {}. Suggest see manual",
                backend.join(", ")
            ));
        }
        // V3Options.cpp:1008-1015: `--trace` alone means VCD; two formats are an error.
        let formats = [
            self.trace_enabled_fst,
            self.trace_enabled_saif,
            self.trace_enabled_vcd,
        ];
        if formats.iter().filter(|&&f| f).count() > 1 {
            self.error("Only one of --trace-fst, --trace-saif or --trace--vcd may be used");
        }
        // V3Options.cpp:1017-1034: `--protect-ids` renames what `--public`, `--trace` and `--vpi`
        // expose. Printed in order here (the error and the warnings share one stream).
        if self.flag("protect-ids") {
            let off = |c: &str| self.warn_off.iter().any(|x| x == c);
            let pad = " ".repeat(20);
            let mut out: Vec<String> = Vec::new();
            let mut n_err = 0;
            if self.flag("public") && !off("UNSUPPORTED") {
                out.push(format!(
                    "%Error-UNSUPPORTED: Unsupported: Using --protect-ids with --public\n{pad}... Suggest remove --public.\n{pad}... For error description see https://verilator.org/warn/UNSUPPORTED?v=latest"
                ));
                n_err += 1;
            }
            let mut first = true;
            for (on, opt) in [
                (
                    self.trace
                        || self.trace_enabled_fst
                        || self.trace_enabled_vcd
                        || self.trace_enabled_saif,
                    "--trace",
                ),
                (self.flag("vpi"), "--vpi"),
            ] {
                if on && !off("INSECURE") {
                    let pad = " ".repeat(19);
                    let mut m = format!(
                        "%Warning-INSECURE: Using --protect-ids with {opt} may expose private design details\n{pad}... Suggest remove {opt}."
                    );
                    if first {
                        m.push_str(&format!(
                            "\n{pad}... For warning description see https://verilator.org/warn/INSECURE?v=latest\n{pad}... Use \"/* verilator lint_off INSECURE */\" and lint_on around source to disable this message."
                        ));
                        first = false;
                    }
                    out.push(m);
                }
            }
            if n_err == 0 {
                self.warnings.extend(out);
            } else {
                self.diag.extend(out);
                self.error_count += n_err;
            }
        }
        // V3Options.cpp:1072-1077. `--lint-only` and `--json-only` default `--timing` on
        // (V3Options.cpp:1043), which counts as set for this check.
        let savable = self.flag("savable");
        if self.flag("coverage") && savable {
            self.error("Unsupported: --coverage and --savable not supported together");
        }
        let timing_on = match self.timing {
            Some(t) => t,
            None => self.lint_only || self.flag("json-only"),
        };
        if timing_on && savable {
            self.error("Unsupported: --timing and --savable not supported together");
        }
    }

    /// Post-parse defaults (`V3Options::parseOptsList` tail, `V3Options.cpp:1086`).
    /// The LRM-or-Verilator defaults (`docs/divergences.md`, "LRM default and `--verilator-compat`").
    /// Each behaviour an explicit option set stays as given; the rest follow `--verilator-compat`.
    fn resolve_lrm_defaults(&mut self) {
        let compat = self.flag("verilator-compat");
        // (flag, value when `--verilator-compat` is given, value without it)
        for (k, with_compat, plain) in [
            ("four-state", false, true),
            ("stop-fail", true, false),
            ("cover-actions", false, true),
            ("legacy-change-init", true, false),
            ("legacy-star-init", true, false),
            ("comb-nba-blocking", true, false),
            ("legacy-packed-inout", true, false),
            // one global RNG stream (Verilator's vl_thread_rng) instead of the per-process RNGs of 18.14
            ("legacy-random-stream", true, false),
            // `$dumpvars` & co. without `--trace*` are ignored (Verilator) instead of writing a 21.7 VCD
            ("dump-lrm", false, true),
            // clause 20/21 text and value rules (`$printtimescale` layout, ...) where Verilator differs
            ("lrm-sysio", false, true),
            // concurrent assertions: attempts merged per tick and run in the Active region (Verilator)
            // instead of per-attempt reports in the Reactive region (16.14.1)
            ("legacy-assertions", true, false),
            // errors for code the LRM makes illegal and Verilator accepts (6.5, 7.4.6, 6.14)
            ("lrm-strict", false, true),
            // VPI object classes/iteration and routines per clauses 37-38 (Verilator: `vpiReg` for every
            // integral variable, one flat variable iteration, several routines unimplemented)
            ("lrm-vpi", false, true),
            // drive strengths: highz0/highz1 and unequal-strength assigns accepted (6.3.2.2, 28.11)
            ("lrm-strength", false, true),
        ] {
            if !self.flags.contains_key(k) {
                self.flags
                    .insert(k.to_string(), if compat { with_compat } else { plain });
            }
        }
    }

    fn finish(&mut self) {
        if self.mdir.is_empty() {
            self.mdir = "obj_dir".into();
        }
        if self.output_groups == -1 {
            self.output_groups = if self.build_jobs != -1 {
                self.build_jobs
            } else {
                0
            };
        }
        self.resolve_lrm_defaults();
        self.build_jobs_given = self.build_jobs != -1;
        if self.build_jobs == -1 {
            self.build_jobs = 1;
        }
        if self.verilate_jobs == -1 {
            self.verilate_jobs = 1;
        }
        let split = self.int("output-split");
        for k in ["output-split-cfuncs", "output-split-ctrace"] {
            if self.int(k) < 0 {
                self.ints.insert(k.to_string(), split);
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Parsing

impl Options {
    /// `V3Options::parseFileArg` (`V3Options.cpp:2307`).
    fn parse_file_arg(&mut self, optdir: &str, name: &str) -> String {
        let mut filename = match filename_substitute(name) {
            Ok(f) => f,
            Err(m) => {
                self.fatal(&m);
                name.to_string()
            }
        };
        if optdir != "." && filename_is_rel(&filename) {
            filename = filename_join(&[optdir, &filename]);
        }
        filename
    }

    /// `V3Options::parseOptsList` (`V3Options.cpp:2053`).
    fn parse_opts_list(&mut self, optdir: &str, argv: &[String]) {
        let mut i = 0;
        while i < argv.len() && !self.stopped() {
            let arg = argv[i].as_str();
            let first = arg.as_bytes().first().copied();
            if first == Some(b'-') || first == Some(b'+') {
                let b = arg.as_bytes();
                let strip = if b.len() > 1 && b[0] == b[1] { 2 } else { 1 };
                let arg_name = &arg[strip.min(arg.len())..];
                let consumed;
                if first == Some(b'-') && arg_name == "j" {
                    // -j has an optional argument.
                    let mut c = 1;
                    let mut val = 0;
                    if let Some(next) = argv.get(i + 1)
                        && next.as_bytes().first().is_some_and(u8::is_ascii_digit)
                    {
                        val = atoi(next);
                        if val == 0 {
                            val = default_parallelism();
                        }
                        c = 2;
                    }
                    if self.build_jobs == -1 {
                        self.build_jobs = val;
                    }
                    if self.verilate_jobs == -1 {
                        self.verilate_jobs = val;
                    }
                    if self.output_groups == -1 {
                        self.output_groups = val;
                    }
                    consumed = c;
                } else {
                    match optparse::parse(i, argv) {
                        Parsed::Match {
                            found,
                            optp,
                            value,
                            consumed: c,
                        } => {
                            self.apply(optdir, found, optp, value);
                            consumed = c;
                        }
                        Parsed::NoMatch => {
                            if self.future0s.iter().any(|f| f == arg_name) {
                                consumed = 1;
                            } else if self.future1s.iter().any(|f| f == arg_name) {
                                consumed = 2;
                            } else {
                                let sugg = self.suggest(arg);
                                self.fatal(&format!("Invalid option: {arg}{sugg}"));
                                consumed = 1;
                            }
                        }
                    }
                }
                i += consumed;
                continue;
            }
            // Filename
            let filename = self.parse_file_arg(optdir, arg);
            let ends = |s: &str| filename.ends_with(s);
            if ends(".cpp") || ends(".cxx") || ends(".cc") || ends(".c") || ends(".sp") {
                self.cpp_files.push(filename);
            } else if ends(".a") || ends(".o") || ends(".so") {
                self.ld_lib_files.push(filename);
            } else if ends(".rs") {
                self.rs_files.push(filename);
            } else if ends(".vlt") {
                self.vlt_files.push(filename);
            } else {
                self.files.push(filename);
            }
            i += 1;
        }
    }

    /// `V3Options::parseOptsFile` (`V3Options.cpp:2128`).
    fn parse_opts_file(&mut self, filename: &str, rel: bool) {
        let Ok(bytes) = std::fs::read(filename) else {
            self.error(&format!("Cannot open -f command file: {filename}"));
            return;
        };
        let mut has_fargs = false;
        let mut whole_file: Vec<u8> = Vec::new();
        let mut in_cmt = false;
        for line in bytes.split(|&c| c == b'\n') {
            let b = line.strip_suffix(b"\r").unwrap_or(line);
            let mut lastch = b' ';
            let mut space_begin = true;
            let mut p = 0;
            while p < b.len() {
                let c = b[p];
                let n = b.get(p + 1).copied().unwrap_or(0);
                if in_cmt {
                    if c == b'*' && n == b'/' {
                        in_cmt = false;
                        p += 1;
                    }
                } else if c == b'/' && n == b'/' && lastch.is_ascii_whitespace() {
                    self.parse_fargs_cmt(&b[p..], &mut has_fargs, &mut whole_file);
                    break;
                } else if c == b'#' && space_begin {
                    break;
                } else if c == b'/' && n == b'*' {
                    self.parse_fargs_cmt(&b[p..], &mut has_fargs, &mut whole_file);
                    in_cmt = true;
                    space_begin = false;
                    p += 1;
                } else {
                    if !c.is_ascii_whitespace() {
                        space_begin = false;
                    }
                    if !has_fargs {
                        whole_file.push(c);
                    }
                }
                lastch = b[p];
                p += 1;
            }
            if !has_fargs {
                whole_file.push(b' ');
            }
            if self.fatal {
                return;
            }
        }
        whole_file.push(b'\n'); // So the word splitter sees a final separator
        if in_cmt {
            self.error("Unterminated /* comment inside -f file.");
        }
        let args = Self::split_fargs(&String::from_utf8_lossy(&whole_file));
        let optdir = if rel {
            filename_dir(filename)
        } else {
            ".".to_string()
        };
        self.parse_opts_list(&optdir, &args);
    }

    /// `parse_fargs_cmt` lambda of `parseOptsFile`; `p` starts at the comment opener.
    fn parse_fargs_cmt(&mut self, p: &[u8], has_fargs: &mut bool, whole_file: &mut Vec<u8>) {
        let block = p.get(1) == Some(&b'*');
        let skip_ws =
            |s: &[u8]| -> usize { s.iter().take_while(|c| c.is_ascii_whitespace()).count() };
        let mut s = &p[2.min(p.len())..];
        s = &s[skip_ws(s)..];
        let Some(r) = s.strip_prefix(b"verilator") else {
            return;
        };
        if !r.first().is_some_and(u8::is_ascii_whitespace) {
            return;
        }
        let r = &r[skip_ws(r)..];
        let Some(r) = r.strip_prefix(b"fargs") else {
            return;
        };
        if !r.first().is_some_and(u8::is_ascii_whitespace) {
            return;
        }
        let r = &r[skip_ws(r)..];
        if !*has_fargs {
            *has_fargs = true;
            whole_file.clear();
        }
        whole_file.extend_from_slice(r);
        if block {
            match whole_file.windows(2).position(|w| w == b"*/") {
                None => {
                    self.fatal("/* verilator fargs */ must be on single line");
                    return;
                }
                Some(pos) => whole_file.truncate(pos),
            }
        }
        whole_file.push(b' ');
    }

    /// The word-splitting state machine of `parseOptsFile` (`V3Options.cpp:2226`).
    fn split_fargs(whole_file: &str) -> Vec<String> {
        #[derive(Clone, Copy, PartialEq)]
        enum St {
            InOption,
            Escaped,
            InQuoted,
            InDouble,
        }
        let chars: Vec<char> = whole_file.chars().collect();
        let mut args = Vec::new();
        let mut arg = String::new();
        let mut st = St::InOption;
        let mut last_st = St::InOption;
        let mut pos = 0;
        while pos < chars.len() {
            let mut c = chars[pos];
            match st {
                St::InOption => {
                    if c.is_ascii_whitespace() {
                        if !arg.is_empty() {
                            args.push(std::mem::take(&mut arg));
                        }
                        arg.clear();
                    } else if c == '\\' {
                        last_st = st;
                        st = St::Escaped;
                    } else if c == '\'' {
                        pos += 1;
                        if pos < chars.len() {
                            c = chars[pos];
                        }
                        if c == '"' {
                            st = St::InQuoted;
                        } else {
                            arg.push('\'');
                        }
                        arg.push(c);
                    } else if c == '"' {
                        st = St::InDouble;
                    } else {
                        arg.push(c);
                    }
                }
                St::InQuoted => {
                    if c != '\'' {
                        arg.push(c);
                    } else {
                        st = St::InOption;
                    }
                }
                St::InDouble => {
                    if c != '"' {
                        if c == '\\' {
                            last_st = st;
                            st = St::Escaped;
                        } else {
                            arg.push(c);
                        }
                    } else {
                        st = St::InOption;
                    }
                }
                St::Escaped => {
                    arg.push(c);
                    st = last_st;
                }
            }
            pos += 1;
        }
        if !arg.is_empty() {
            args.push(arg);
        }
        args
    }

    /// `V3Options::addDefine` (`V3Options.cpp:293`).
    fn add_define(&mut self, defline: &str, allow_plus: bool) {
        let mut left = defline.to_string();
        while !left.is_empty() {
            let mut def = left.clone();
            if let (true, Some(pos)) = (allow_plus, left.find('+')) {
                left = left[pos + 1..].to_string();
                def.truncate(pos);
            } else {
                left.clear();
            }
            let mut value = String::new();
            if let Some(pos) = def.find('=') {
                value = def[pos + 1..].to_string();
                def.truncate(pos);
            }
            if !def.is_empty() {
                self.defines.push((def, value));
            }
        }
    }

    /// `V3Options::addParameter` (`V3Options.cpp:315`): map semantics, so the
    /// list stays ordered by name and a later value replaces an earlier one.
    fn add_parameter(&mut self, paramline: &str, allow_plus: bool) {
        let mut left = paramline.to_string();
        while !left.is_empty() {
            let mut param = left.clone();
            if let (true, Some(pos)) = (allow_plus, left.find('+')) {
                left = left[pos + 1..].to_string();
                param.truncate(pos);
            } else {
                left.clear();
            }
            let mut value = String::new();
            if let Some(pos) = param.find('=') {
                value = param[pos + 1..].to_string();
                param.truncate(pos);
            }
            self.params.retain(|(k, _)| *k != param);
            self.params.push((param, value));
            self.params.sort_by(|a, b| a.0.cmp(&b.0));
        }
    }

    /// `V3Options::optimize` (`V3Options.cpp:2433`).
    fn optimize(&mut self, level: u8) {
        let on = level > 0;
        for k in [
            "acyc-simp",
            "assemble",
            "bit-scan-loops",
            "bitblast",
            "case-decoder",
            "case-table",
            "case-tree",
            "combine",
            "const",
            "const-bit-op-tree",
            "dedupe",
            "dfg",
            "dead-assigns",
            "dead-cells",
            "dead-methods",
            "decompose-packed",
            "decompose-unpacked",
            "expand",
            "gate",
            "inline",
            "inline-cfuncs",
            "life",
            "life-post",
            "localize",
            "merge-cond",
            "reloop",
            "reorder",
            "split",
            "subst",
            "subst-const",
            "table",
        ] {
            self.fopts.insert(k.to_string(), on);
        }
        if level == 3 {
            self.ints.insert("inline-mult".into(), -1);
        }
        self.opt_level = Some(level);
    }

    fn set_fopt_group(&mut self, names: &[&str], v: bool) {
        for n in names {
            self.fopts.insert((*n).to_string(), v);
        }
    }

    fn set_int_checked(
        &mut self,
        key: &str,
        val: &str,
        opt: &str,
        ok: impl Fn(i64) -> bool,
        req: &str,
    ) {
        let v = atoi(val) as i64;
        self.ints.insert(key.to_string(), v);
        if !ok(v) {
            self.error(&format!("{opt} must be {req}: {val}"));
        }
    }

    /// `parseBinsLimit` lambda (`V3Options.cpp:1397`).
    fn set_bins_limit(&mut self, key: &str, opt: &str, val: &str) {
        let t = val.trim_start();
        let t2 = t.strip_prefix('+').unwrap_or(t);
        let digits = t2.bytes().take_while(u8::is_ascii_digit).count();
        let parsed = t2[..digits].parse::<u64>().ok();
        let neg = t.starts_with('-');
        let bad_tail = digits == 0 || digits != t2.len() || neg;
        match parsed {
            Some(v) if !bad_tail && (1..=u32::MAX as u64).contains(&v) => {
                self.ints.insert(key.to_string(), v as i64);
            }
            _ => self.error(&format!(
                "{opt} requires an integer from 1 to {}, but '{val}' was passed",
                u32::MAX
            )),
        }
    }

    fn set_onoff(&mut self, name: &str, v: bool) {
        match name {
            "-exe" => self.exe = v,
            "-main" => self.main = v,
            "-trace" => self.trace = v,
            "-lint-only" => self.lint_only = v,
            "-relative-includes" => self.relative_includes = v,
            "-hierarchical" => self.hierarchical = v,
            "-timing" => self.timing = Some(v),
            _ => {
                self.flags.insert(name[1..].to_string(), v);
            }
        }
    }

    /// Run the handler for one matched option (`DECL_OPTION` bodies).
    fn apply(&mut self, optdir: &str, found: optparse::Found, optp: &str, value: Option<&str>) {
        let name = found.spec.name;
        let flag = found.flag;
        match found.spec.kind {
            Kind::OnOff => return self.apply_onoff(name, flag),
            Kind::FOnOff => return self.apply_fonoff(name, flag),
            Kind::Part => {
                let rest = &optp[name.len()..];
                return self.apply_part(optdir, name, rest);
            }
            Kind::PartVal | Kind::Val => {}
            Kind::Call => return self.apply_call(name),
        }
        // PartVal options: -dumpi-X N is recorded, -debugi-X N is accepted and ignored.
        let Some(val) = value else { return };
        if found.spec.kind == Kind::PartVal {
            if name == "-dumpi-" {
                let tag = &optp[name.len()..];
                let level = val.trim().parse::<i32>().unwrap_or(0);
                self.dump_levels.insert(tag.to_string(), level);
            }
            return;
        }
        self.apply_val(optdir, name, val);
    }

    fn apply_onoff(&mut self, name: &str, flag: bool) {
        match name {
            "-assert" => {
                self.flags.insert("assert".into(), flag);
                self.flags.insert("assert-case".into(), flag);
            }
            // Verilator's spelling (V3Options.cpp:1494) of this simulator's `--four-state`.
            "-fourstate" => {
                self.flags.insert("four-state".into(), flag);
            }
            "-bbox-unsup" => {
                self.flags.insert("bbox-unsup".into(), flag);
                push_unique(&mut self.warn_off, "UNSUPPORTED");
            }
            "-coverage" => {
                for k in ["line", "branch", "toggle", "expr", "fsm", "user"] {
                    self.flags.insert(format!("coverage-{k}"), flag);
                }
                self.flags.insert("coverage".into(), flag);
            }
            "-E" => {
                if flag {
                    self.flags.insert("std-package".into(), false);
                    self.flags.insert("std-waiver".into(), false);
                }
                self.flags.insert("E".into(), flag);
            }
            "-order-clock-delay" => {
                self.warn(
                    "DEPRECATED",
                    "Option order-clock-delay is deprecated and has no effect.",
                );
            }
            "-pins-sc-uint" => {
                self.flags.insert("pins-sc-uint".into(), flag);
                if !self.flag("pins-sc-biguint") {
                    self.ints.insert("pins-bv".into(), 65);
                }
            }
            "-pins-sc-biguint" => {
                self.flags.insert("pins-sc-biguint".into(), flag);
                self.ints.insert("pins-bv".into(), 513);
            }
            "-public" => {
                self.flags.insert("public".into(), flag);
                if flag {
                    self.warn(
                        "UNOPTPUBLIC",
                        "Option '--public' prevents optimization\n        ... Suggest use 'public_flat_rw' on only the needed signals instead",
                    );
                }
            }
            "-public-flat-rw" => {
                self.flags.insert("public-flat-rw".into(), flag);
            }
            "-quiet" => {
                for k in ["quiet-build", "quiet-exit", "quiet-stats"] {
                    self.flags.insert(k.into(), flag);
                }
            }
            "-stats-vars" => {
                self.flags.insert("stats-vars".into(), flag);
                if flag {
                    self.flags.insert("stats".into(), true);
                }
            }
            "-std" => {
                self.flags.insert("std-package".into(), flag);
                self.flags.insert("std-waiver".into(), flag);
            }
            _ => self.set_onoff(name, flag),
        }
    }

    fn apply_fonoff(&mut self, name: &str, flag: bool) {
        let base = &name[2..];
        match base {
            "case" => self.set_fopt_group(&["case-decoder", "case-table", "case-tree"], flag),
            "decompose" => self.set_fopt_group(&["decompose-packed", "decompose-unpacked"], flag),
            "func-opt" => {
                self.set_fopt_group(&["func-opt-split-cat", "func-opt-balance-cat"], flag)
            }
            "dedup" => {
                self.fopts.insert("dedupe".into(), flag);
            }
            "ico-change-detect" => self.fico_change_detect = Some(flag),
            "dfg-scoped" => {
                self.warn(
                    "DEPRECATED",
                    "Option '-fno-dfg-scoped' is deprecated, use '-fno-dfg' instead.",
                );
                self.fopts.insert("dfg".into(), flag);
            }
            "dfg-break-cycles" | "dfg-pre-inline" | "dfg-post-inline" | "lift-expr"
            | "merge-const-pool" | "var-split" => {
                self.warn(
                    "DEPRECATED",
                    &format!("Option '-fno-{base}' is deprecated and has no effect"),
                );
            }
            _ => {
                self.fopts.insert(base.to_string(), flag);
            }
        }
    }

    fn apply_call(&mut self, name: &str) {
        match name {
            "-binary" => {
                self.binary = true;
                self.build = true;
                self.exe = true;
                self.main = true;
                if self.timing.is_none() {
                    self.timing = Some(true);
                }
            }
            "-build" => self.build = true,
            "-interp" => {
                self.flags.insert("interp".into(), true);
            }
            "-sched" => {
                self.flags.insert("sched".into(), true);
            }
            "-four-state" => {
                self.flags.insert("four-state".into(), true);
            }
            "-two-state" => {
                self.flags.insert("four-state".into(), false);
            }
            "-verilator-compat" => {
                self.flags.insert("verilator-compat".into(), true);
            }
            "-reference-port" => {
                self.flags.insert("reference-port".into(), true);
            }
            "-cc" => {
                self.cc = true;
                self.sc = false;
            }
            "-sc" => {
                self.sc = true;
                self.cc = false;
            }
            "-sv" => self.default_language = "1800-2023".into(),
            "-decoration" => {
                self.strings.insert("decorations".into(), "medium".into());
            }
            "-no-decoration" => {
                self.strings.insert("decorations".into(), "none".into());
            }
            "-l2name" => self.l2_name = "v".into(),
            "-no-l2name" => self.l2_name.clear(),
            "-O0" => self.optimize(0),
            "-O1" => self.optimize(1),
            "-O2" => self.optimize(2),
            "-O3" => self.optimize(3),
            "-pins64" => {
                self.ints.insert("pins-bv".into(), 65);
            }
            "-no-pins64" => {
                self.ints.insert("pins-bv".into(), 33);
            }
            "-private" => {
                self.flags.insert("public".into(), false);
            }
            "-prof-cfuncs" | "-profile-cfuncs" => {
                self.flags.insert("prof-c".into(), true);
                self.flags.insert("prof-cfuncs".into(), true);
            }
            "-runtime-debug" => {
                self.strings.insert("decorations".into(), "node".into());
                for f in [
                    "-ggdb",
                    "-fsanitize=address,undefined",
                    "-D_GLIBCXX_DEBUG",
                    "-DVL_DEBUG=1",
                ] {
                    self.cflags_passthrough.push(f.to_string());
                }
                self.ldflags.push("-ggdb".into());
                self.ldflags.push("-fsanitize=address,undefined".into());
            }
            "-no-threads" => {
                self.warn(
                    "DEPRECATED",
                    "Option --no-threads is deprecated, use '--threads 1' instead",
                );
                self.threads = 1;
            }
            "-trace-saif" => self.trace_enabled_saif = true,
            "-trace-vcd" => self.trace_enabled_vcd = true,
            "-trace-fst" => {
                self.trace_enabled_fst = true;
                self.ldflags.push("-lz".into());
            }
            "-trace-fst-thread" => {
                self.warn(
                    "DEPRECATED",
                    "Option '--trace-fst-thread' is deprecated and has no effect.",
                );
            }
            "-help" => self.early_exit = Some(HELP_TEXT.to_string()),
            "-V" => self.early_exit = Some(version_text(true)),
            "-version" => self.early_exit = Some(version_text(false)),
            "-Wall" => {
                self.lint_off = Some(false);
                self.wall = true;
            }
            "-Wno-context" => self.context = false,
            "-Wno-fatal" => self.warn_fatal = false,
            "-Wno-lint" => self.lint_off = Some(true),
            "-Wno-style" => self.style_off = Some(true),
            "-Wpedantic" => {
                self.pedantic = true;
                remove_item(&mut self.werror, "ASSIGNIN");
            }
            "-Wwarn-lint" => self.lint_off = Some(false),
            "-Wwarn-style" => self.style_off = Some(false),
            // -debug*, -gdb, -rr, -valgrind, -P, +librescan, ...: accepted, no effect yet.
            // -debug-abort/-fatalsrc/-sigsegv crash Verilator on purpose and are ignored.
            // -generate-key prints a random protect key; not ported.
            _ => {
                self.flags
                    .insert(name.trim_start_matches('-').to_string(), true);
            }
        }
    }

    fn apply_part(&mut self, optdir: &str, name: &str, rest: &str) {
        match name {
            "-D" => self.add_define(rest, false),
            "+define+" => self.add_define(rest, true),
            "-U" => self.undefines.push(rest.to_string()),
            "-G" | "-pvalue+" => self.add_parameter(rest, false),
            "-I" => {
                let d = self.parse_file_arg(optdir, rest);
                self.incdirs.push(d);
            }
            "+incdir+" => {
                for dir in rest.split('+').filter(|d| !d.is_empty()) {
                    let d = self.parse_file_arg(optdir, dir);
                    self.incdirs.push(d);
                }
            }
            "+libext+" => {
                for ext in rest.split('+').filter(|e| !e.is_empty()) {
                    self.lib_exts.push(ext.to_string());
                }
            }
            "+systemverilogext+" => self.add_lang_exts(rest, "1800-2017"),
            "+verilog1995ext+" => self.add_lang_exts(rest, "1364-1995"),
            "+verilog2001ext+" => self.add_lang_exts(rest, "1364-2001"),
            "-fdfg-peephole-" => {
                self.dfg_peephole_disabled.remove(rest);
            }
            "-fno-dfg-peephole-" => {
                self.dfg_peephole_disabled.insert(rest.to_string());
            }
            "-Wfuture-" => push_unique(&mut self.futures, rest),
            "-Wno-" => self.wno(rest),
            "-Wwarn-" => self.wwarn(rest),
            "-Werror-" => self.werror_opt(rest),
            "-dump-" => {
                self.dump_levels.insert(rest.to_string(), 3);
            }
            "-no-dump-" => {
                self.dump_levels.insert(rest.to_string(), 0);
            }
            _ => {
                // +<lang>ext+ family
                if let Some(lang) = name
                    .strip_prefix('+')
                    .and_then(|n| n.strip_suffix("ext+"))
                    .and_then(legal_language)
                {
                    self.add_lang_exts(rest, lang);
                }
            }
        }
    }

    fn add_lang_exts(&mut self, exts: &str, lang: &str) {
        for ext in exts.split('+').filter(|e| !e.is_empty()) {
            self.lang_exts.push((ext.to_string(), lang.to_string()));
        }
    }

    /// `-Wno-<codes>` (`FileLine::globalWarnOffParse`).
    fn wno(&mut self, optp: &str) {
        let mut bad = false;
        for msg in optp.split(',') {
            match lookup_code(msg) {
                Some((code, false)) => {
                    push_unique(&mut self.warn_off, code);
                    remove_item(&mut self.warn_on, code);
                }
                _ => {
                    if !self.futures.iter().any(|f| f == msg) {
                        bad = true;
                    }
                }
            }
        }
        if bad {
            let full = format!("-Wno-{optp}");
            let sugg = self.suggest(&full);
            self.fatal(&format!("Unknown warning specified: {full}{sugg}"));
        }
    }

    fn wwarn(&mut self, optp: &str) {
        match lookup_code(optp) {
            Some((code, _)) => {
                remove_item(&mut self.warn_off, code);
                push_unique(&mut self.warn_on, code);
                remove_item(&mut self.werror, code);
            }
            None => {
                if !self.futures.iter().any(|f| f == optp) {
                    let full = format!("-Wwarn-{optp}");
                    let sugg = self.suggest(&full);
                    self.fatal(&format!("Unknown warning specified: {full}{sugg}"));
                }
            }
        }
    }

    fn werror_opt(&mut self, optp: &str) {
        match lookup_code(optp) {
            Some((code, _)) => push_unique(&mut self.werror, code),
            None => {
                if !self.futures.iter().any(|f| f == optp) {
                    self.fatal(&format!("Unknown warning specified: -Werror-{optp}"));
                }
            }
        }
    }

    fn apply_val(&mut self, optdir: &str, name: &str, val: &str) {
        match name {
            "-f" | "-F" => {
                let f = self.parse_file_arg(optdir, val);
                if !self.fatal {
                    self.parse_opts_file(&f, name == "-F");
                }
            }
            "-FI" => {
                let f = self.parse_file_arg(optdir, val);
                self.force_incs.push(f);
            }
            "-v" => {
                let f = self.parse_file_arg(optdir, val);
                self.libraries.push(f);
            }
            "-y" => {
                let f = self.parse_file_arg(optdir, val);
                self.incdirs.push(f);
            }
            "-libmap" => self.libmap_files.push(val.to_string()),
            "-top" | "-top-module" => self.top_module = encode_name(val),
            "-top-module-encoded" => self.top_module = val.to_string(),
            "-prefix" => {
                self.validate_identifier(val, "--prefix");
                self.prefix = val.to_string();
            }
            "-mod-prefix" => {
                self.validate_identifier(val, "--mod-prefix");
                self.mod_prefix = val.to_string();
            }
            "-lib-create" => {
                self.validate_identifier(val, "--lib-create");
                self.lib_create = val.to_string();
            }
            "-protect-lib" => {
                self.validate_identifier(val, "--protect-lib");
                self.lib_create = val.to_string();
                self.flags.insert("protect-ids".into(), true);
            }
            "-l2-name" => self.l2_name = val.to_string(),
            "-o" => self.exe_name = val.to_string(),
            "-Mdir" => {
                self.mdir = val.to_string();
                self.incdir_fallbacks.push(val.to_string());
            }
            "-work" => self.work = val.to_string(),
            "-CFLAGS" => self.cflags_passthrough.push(val.to_string()),
            "-rust-dep" => match val.split_once('=') {
                Some((n, p)) if !n.is_empty() && !p.is_empty() => {
                    let p = std::path::Path::new(p);
                    let abs = if p.is_absolute() {
                        p.to_path_buf()
                    } else {
                        std::env::current_dir().map(|c| c.join(p)).unwrap_or_else(|_| p.to_path_buf())
                    };
                    self.rust_deps.push((n.to_string(), abs.display().to_string()));
                }
                _ => self.error(&format!("--rust-dep expects <name>=<path>, got '{val}'")),
            },
            "-LDFLAGS" => self.ldflags.push(val.to_string()),
            "-timescale" => self.timescale = val.to_string(),
            "-timescale-override" => self.timescale_override = val.to_string(),
            "-unused-regexp" => self.unused_regexp = val.to_string(),
            "-future0" => push_unique(&mut self.future0s, val),
            "-future1" => push_unique(&mut self.future1s, val),
            "-getenv" => self.early_exit = Some(format!("{}\n", getenv_builtins(val))),
            "-get-supported" => self.early_exit = Some(format!("{}\n", get_supported(val))),
            "-x-assign" => match val {
                "0" | "1" | "fast" | "unique" => self.x_assign = val.to_string(),
                _ => self.error(&format!(
                    "Unknown setting for --x-assign: '{val}'\n        ... Suggest '0', '1', 'fast', or 'unique'"
                )),
            },
            "-x-initial" => match val {
                "0" | "fast" | "unique" => {
                    self.x_initial = val.to_string();
                    self.x_initial_set = true;
                }
                _ => self.error(&format!(
                    "Unknown setting for --x-initial: '{val}'\n        ... Suggest '0', 'fast', or 'unique'"
                )),
            },
            "-default-language" | "-language" => match legal_language(val) {
                Some(l) => self.default_language = l.to_string(),
                None => {
                    let sugg = optparse::best_candidate_msg(val, LANGUAGES.iter().copied());
                    self.error(&format!("Unknown language specified: {val}{sugg}"));
                }
            },
            "-compiler" => {
                let lim = match val {
                    "clang" => Some((80, 64, 240)),
                    "gcc" => Some((0, 64, 240)),
                    "msvc" => Some((80, 0, 80)),
                    _ => None,
                };
                match lim {
                    Some((b, m, p)) => {
                        self.ints.insert("comp-limit-blocks".into(), b);
                        self.ints.insert("comp-limit-members".into(), m);
                        self.ints.insert("comp-limit-parens".into(), p);
                    }
                    None => self.error(&format!(
                        "Unknown setting for --compiler: '{val}'\n        ... Suggest 'clang', 'gcc', or 'msvc'"
                    )),
                }
            }
            "-decorations" => match val {
                "none" | "node" | "medium" => {
                    self.strings.insert("decorations".into(), val.to_string());
                }
                _ => self.error(&format!(
                    "Unknown setting for --decorations: '{val}'\n        ... Suggest 'none', 'medium', or 'node'"
                )),
            },
            "-coverage-fsm-expand" => match val {
                "auto" | "auto-expand" | "full" => {
                    self.strings.insert("coverage-fsm-expand".into(), val.to_string());
                }
                _ => self.error(&format!(
                    "Unknown setting for --coverage-fsm-expand: '{val}'\n        ... Suggest 'auto', 'auto-expand', or 'full'"
                )),
            },
            "-threads-dpi" => match val {
                "all" | "none" | "pure" => {
                    self.strings.insert("threads-dpi".into(), val.to_string());
                }
                _ => self.error(&format!(
                    "Unknown setting for --threads-dpi: '{val}'\n        ... Suggest 'all', 'none', or 'pure'"
                )),
            },
            "-make" => match val {
                "gmake" | "json" => {
                    self.strings.insert("make".into(), val.to_string());
                }
                _ => self.error(&format!("Unknown --make system specified: '{val}'")),
            },
            "-pulse-reject-percent" | "-pulse-error-percent" => {
                match val.trim().parse::<i64>() {
                    Ok(v) if (0..=100).contains(&v) => {
                        self.ints.insert(name.trim_start_matches('-').to_string(), v);
                    }
                    _ => self.error(&format!(
                        "{name} requires an integer from 0 to 100 (30.7.2), but '{val}' was passed"
                    )),
                }
            }
            "-coverage-max-bins" => self.set_bins_limit("coverage-max-bins", "--coverage-max-bins", val),
            "-coverage-max-real-bins" => {
                self.set_bins_limit("coverage-max-real-bins", "--coverage-max-real-bins", val);
            }
            "-threads" => {
                let n = atoi(val);
                self.threads = n;
                if n < 0 {
                    self.fatal(&format!("--threads must be >= 0: {val}"));
                } else if n == 0 {
                    self.warn(
                        "DEPRECATED",
                        "Option --threads 0 is deprecated, use '--threads 1' instead",
                    );
                    self.threads = 1;
                }
            }
            "-hierarchical-threads" => {
                let n = atoi(val);
                self.ints.insert("hierarchical-threads".into(), n as i64);
                if n < 0 {
                    self.fatal(&format!("--hierarchical-threads must be >= 0: {val}"));
                }
            }
            "-threads-max-mtasks" => {
                let n = atoi(val);
                self.ints.insert("threads-max-mtasks".into(), n as i64);
                if n < 1 {
                    self.fatal(&format!("--threads-max-mtasks must be >= 1: {val}"));
                }
            }
            "-fslice-element-limit" => {
                let n = atoi(val);
                self.ints.insert("fslice-element-limit".into(), n as i64);
                if n < 0 {
                    self.fatal(&format!("--fslice-element-limit must be >= 0: {val}"));
                }
            }
            "-instr-count-dpi" => {
                let n = atoi(val);
                self.ints.insert("instr-count-dpi".into(), n as i64);
                if n < 0 {
                    self.fatal(&format!("--instr-count-dpi must be non-negative: {val}"));
                }
            }
            "-build-jobs" | "-verilate-jobs" => {
                let mut n = atoi(val);
                if n < 0 {
                    self.error(&format!(
                        "{} requires a non-negative integer, but '{val}' was passed",
                        if name == "-build-jobs" { "--build-jobs" } else { "--verilate-jobs" }
                    ));
                    n = 1;
                } else if n == 0 {
                    n = default_parallelism();
                }
                if name == "-build-jobs" {
                    self.build_jobs = n;
                } else {
                    self.verilate_jobs = n;
                }
            }
            "-output-groups" => {
                let n = atoi(val);
                self.output_groups = n;
                if n < -1 {
                    self.error(&format!("--output-groups must be >= -1: {val}"));
                }
            }
            "-output-groups-size" => {
                let n = atoll(val);
                self.ints.insert("output-groups-size".into(), n);
                if n < 0 {
                    self.error(&format!("--output-groups-size must be >= 0: {val}"));
                }
            }
            "-output-split-cfuncs" => {
                self.set_int_checked("output-split-cfuncs", val, "--output-split-cfuncs", |v| v >= 0, ">= 0");
            }
            "-output-split-ctrace" => {
                self.set_int_checked("output-split-ctrace", val, "--output-split-ctrace", |v| v >= 0, ">= 0");
            }
            "-pins-bv" => {
                let n = atoi(val);
                self.ints.insert("pins-bv".into(), n as i64);
                if n > 65 {
                    self.error(&format!("--pins-bv maximum is 65: {val}"));
                }
            }
            "-preproc-token-limit" => {
                self.set_int_checked("preproc-token-limit", val, "--preproc-token-limit", |v| v > 0, "> 0");
            }
            "-reloop-limit" => {
                self.set_int_checked("reloop-limit", val, "--reloop-limit", |v| v >= 2, ">= 2");
            }
            "-replication-limit" => {
                self.set_int_checked("replication-limit", val, "--replication-limit", |v| v >= 0, ">= 0");
            }
            "-clk" => self.warn("DEPRECATED", "Option '--clk' is deprecated and has no effect."),
            "-no-clk" => self.warn("DEPRECATED", "Option '--no-clk' is deprecated and has no effect."),
            "-assert-unroll-limit" => self.warn(
                "DEPRECATED",
                "Option '--assert-unroll-limit' is deprecated and has no effect.",
            ),
            "-trace-threads" => self.warn(
                "DEPRECATED",
                "Option '--trace-threads' is deprecated and has no effect.",
            ),
            "-diagnostics-sarif-output" => {
                self.flags.insert("diagnostics-sarif".into(), true);
                self.strings.insert("diagnostics-sarif-output".into(), val.to_string());
            }
            "-json-only-output" | "-json-only-meta-output" => {
                self.flags.insert("json-only".into(), true);
                self.strings.insert(name[1..].to_string(), val.to_string());
            }
            "-debugi" => {}
            _ => {
                let key = &name[1..];
                if self.ints.contains_key(key) {
                    self.ints.insert(key.to_string(), atoi(val) as i64);
                } else {
                    self.strings.insert(key.to_string(), val.to_string());
                }
            }
        }
    }
}
