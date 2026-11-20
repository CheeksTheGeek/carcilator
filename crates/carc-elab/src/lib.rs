// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Elaboration: slang design to CIR (`docs/cir-spec.md` section 7).
//!
//! # Phases
//!
//! 1. **Definitions (serial, cheap).** Walk the instance tree once. Instances whose bodies have the
//!    same type (`instance_body_has_same_type`: same definition and parameter values) share one
//!    [`carc_ir::Definition`]. For every definition record its variables, functions and children
//!    ([`defs::DefInfo`]) so that phase 2 can name any variable or callee without looking at
//!    another worker's output.
//! 2. **Bodies (parallel).** Each definition's bodies (initialisers, processes, functions and the
//!    port-connection bodies for its children) are lowered by a worker that owns a copy of the
//!    type table and a private diagnostic list. The frozen slang design is shared read-only
//!    (`Symbol`/`Expression` are `Send + Sync`).
//! 3. **Merge (serial).** Worker type tables and diagnostics are merged in definition order, so
//!    the result is byte-identical whether phase 2 ran on one thread or many. Instances and port
//!    bindings are assembled and the design is verified.
//!
//! # Departures from Verilator
//!
//! Verilator elaborates by cloning and parameter-specialising modules (`V3Param.cpp`) and lowers
//! expressions with its own width pass (`V3Width.cpp`). Here slang is authoritative for types,
//! widths and constants (`docs/lane-rules.md` rule 2): expressions are lowered with the types slang
//! already computed, implicit conversions slang inserted become explicit `ZExt`/`SExt`/`Trunc`/
//! `Cast` ops, and packed selects are turned into zero-based bit offsets here instead of being
//! interpreted by views at run time. Anything outside the supported subset is reported as
//! `%Error-CARC-UNSUPPORTED` with the slang location; elaboration never panics on user input.
#![forbid(unsafe_code)]

mod agg;
mod assertctl;
mod assertion;
mod checker;
mod class;
mod clocking;
mod codecov;
mod covergroup;
mod defdis;
mod defs;
mod enummeth;
mod events;
mod expr;
mod force;
mod fsmcov;
mod loc;
mod prim;
pub mod randinit;
mod randomize;
mod randseq;
mod release_drive;
mod sampled;
mod sdf;
mod specify;
mod stdclass;
mod stmt;
mod strops;
mod sva;
mod sva_ast;
mod sva_prop;
mod sys;
mod tagged;
mod timing;
mod tricheck;
mod types;
mod vpiassert;
mod zset;

use carc_ir::Design;
use carc_util::{Code, Diag, Severity};

pub use codecov::CodeCov;
pub use fsmcov::{AttrEntry as FsmAttrEntry, Expand as FsmExpand, VarAttr as FsmVarAttr};

/// Elaboration options.
#[derive(Clone, Copy, Debug)]
pub struct ElabOptions {
    /// Build the definitions on the rayon pool.
    pub parallel: bool,
    /// LRM four-state values (`--four-state`). The default is Verilator's two-state model:
    /// `logic`/`reg`/net types are lowered to two-state types and literal X/Z bits are replaced
    /// per `x_assign_ones`. Tri-state designs keep four-state nets (see `types::Mode`).
    pub four_state: bool,
    /// Two-state mode: literal X/Z bits become 1 (`--x-assign 1`) instead of 0.
    pub x_assign_ones: bool,
    /// `--x-assign unique`: every literal with X bits in two-state mode becomes a variable that
    /// holds a random value fixed per run (`V3Unknown.cpp:330-385`), see [`randinit`].
    pub x_assign_unique: bool,
    /// `--no-timing`: delays and intra-assignment delays are ignored, as in Verilator
    /// (`V3Width.cpp:915-925` for statements, `:7055-7067` for assignments).
    pub no_timing: bool,
    /// `--no-assert`: assertion checks are removed (V3Assert `assertOn()`).
    pub no_assert: bool,
    /// `--no-stop-fail`: a failing assertion reports but does not `$stop` (V3Assert
    /// `newFireAssertUnchecked`).
    pub no_stop_fail: bool,
    /// LRM 16.14.3: the pass action of a `cover property`/`cover sequence`/immediate `cover` runs
    /// (default). Off (Verilator, without `--coverage-user`): the directive is removed.
    pub cover_actions: bool,
    /// Lower every assertion through the event kernel (as `CARC_NO_SVA_STATIC=1` does) instead of a
    /// static unit. A per-elaboration switch: tests must not toggle the process environment, which
    /// races with every other test elaborating at the same time.
    pub no_static_sva: bool,
    /// `--legacy-packed-inout` (Verilator issue #4925): the connection of an `inout` port of packed
    /// struct type is dropped. Off: the port is connected (LRM 23.3.3).
    pub legacy_packed_inout: bool,
    /// LRM drive strengths (6.3.2.2, 28.11): the V3Tristate "unequal strength specifier" rejection is off.
    pub lrm_strength: bool,
    /// `--neg-tchk`: the negative-limit option of 31.9.4 (delayed reference/data signals really delayed).
    pub neg_tchk: bool,
    /// 30.7.2 global pulse limits (percent of each module path delay) and the global pulse style
    /// and showcancelled options of 30.7.4.
    pub pulse_r: i64,
    pub pulse_e: i64,
    pub pulse_ondetect: Option<bool>,
    pub pulse_showcancelled: Option<bool>,
    /// The model's instance name and a dot (`top.`) when the run gives the model a name: `%m` of
    /// a subroutine that no instance prefixes (package function, class method) starts with it.
    pub model_prefix: &'static str,
    /// `--trace`, `--trace-vcd`, `--trace-fst` or `--trace-saif`: `$dumpvars` opens the dumper.
    /// Without it Verilator prints `-Info: $dumpvar ignored, as Verilated without --trace`.
    pub trace: bool,
    /// `$dumpvars` and the other clause 21.7.1 tasks dump a four-state VCD (IEEE 1800-2023) when
    /// no `--trace*` option is given; false keeps Verilator's "ignored, as Verilated without
    /// --trace" (`--verilator-dump-compat`).
    pub dump_lrm: bool,
    /// IEEE 1800-2023 clause 20/21 text and value rules where Verilator differs (the `$printtimescale`
    /// layout, ...): false (`--no-lrm-sysio`, implied by `--verilator-compat`) keeps Verilator's.
    pub lrm_sysio: bool,
    /// `--lrm-strict` (default; off with `--verilator-compat`): string conversions such as `atoi`
    /// follow IEEE 1800-2023 6.16.9 (no sign, no leading white space).
    pub lrm_strict: bool,
    /// `--legacy-star-init` (Verilator; on with `--verilator-compat`): `always @*` runs once at time 0 as
    /// `always_comb` does. False (the default, LRM 9.2.2.2.2): it waits for a change of what it reads.
    pub legacy_star_init: bool,
    /// IEEE 1800-2023 16.14.1 assertion semantics (every attempt evaluated and reported separately, actions
    /// in the Reactive region); false (`--legacy-assertions`, implied by `--verilator-compat`) merges the
    /// attempts that end at one tick and runs in the Active region, as Verilator does. The library
    /// default is the LRM's, the state the elaboration tests exercise.
    pub lrm_assertions: bool,
    /// `--coverage`: covergroups register in the coverage database and the run writes it.
    pub coverage: bool,
    /// `--coverage-user` (also implied by `--coverage`): the pass action of `cover` directives
    /// runs. Without it Verilator removes the whole `cover` (V3Assert.cpp:777-779).
    pub coverage_user: bool,
    /// `--coverage-max-bins`: the most bins a bin array may create (Verilator's default 1024).
    pub coverage_max_bins: u32,
    /// `--coverage-merge-instances`: the default of `type_option.merge_instances` is 1.
    pub coverage_merge_instances: bool,
    /// Code coverage kinds (`--coverage-line`, `-branch`, `-toggle`, ...), see [`codecov`].
    pub code_cov: CodeCov,
    /// `--lint-only`: report only the located warnings of the elaboration (FSM coverage), not the
    /// constructs it cannot lower.
    pub lint_only: bool,
    /// `--inline-rust`: the text of `$c`/`$cpure` is Rust, not C++. The calls become imports
    /// flagged `inline_rust` whose operands keep their natural types (`docs/rust-api.md`).
    pub inline_rust: bool,
    /// `--vpi`: a `$name` no built-in handles is a call of a user system task or function that a
    /// PLI library registers (`vpi_register_systf`, IEEE 1800-2023 36.5); it reaches the host
    /// through `SysFn::Ignored("systf...")` (resolved by `sys::resolve_systf`).
    pub vpi: bool,
    /// `--timescale-override`: the time unit and precision exponents (powers of ten of a second)
    /// every definition takes whatever its own `timescale` says (`V3LinkLevel.cpp:132`,
    /// `V3Options::timeComputeUnit`/`timeComputePrec`); `None` leaves that one alone.
    pub time_override: (Option<i8>, Option<i8>),
}

/// The library default is Verilator's model (the state the codegen and interpreter tests exercise); the
/// `carcilator` driver resolves the LRM defaults and `--verilator-compat` in `carc-options` and fills every
/// field explicitly (`interp_run::elaborate`).
impl Default for ElabOptions {
    fn default() -> Self {
        ElabOptions {
            parallel: true,
            four_state: false,
            x_assign_ones: false,
            x_assign_unique: false,
            no_timing: false,
            no_assert: false,
            no_stop_fail: false,
            model_prefix: "",
            trace: false,
            dump_lrm: false,
            lrm_sysio: true,
            lrm_strict: true,
            legacy_star_init: false,
            lrm_assertions: true,
            coverage: false,
            coverage_user: false,
            cover_actions: false,
            no_static_sva: false,
            legacy_packed_inout: true,
            lrm_strength: false,
            neg_tchk: false,
            pulse_r: 100,
            pulse_e: 100,
            pulse_ondetect: None,
            pulse_showcancelled: None,
            coverage_max_bins: 1024,
            coverage_merge_instances: false,
            code_cov: CodeCov::default(),
            lint_only: false,
            inline_rust: false,
            vpi: false,
            time_override: (None, None),
        }
    }
}

/// A diagnostic raised by a worker, emitted into the [`Diag`] at merge time.
#[derive(Clone, Debug)]
pub(crate) struct Msg {
    pub file: String,
    pub line: u32,
    pub col: u32,
    pub text: String,
    /// A warning or error of its own code (`%Warning-COVERIGN`) instead of `UNSUPPORTED`.
    pub diag: Option<Box<DiagInfo>>,
}

/// A located warning or error: the code, the extent of its caret, the instance note and an
/// optional second location.
#[derive(Clone, Debug)]
pub(crate) struct DiagInfo {
    pub error: bool,
    pub code: &'static str,
    /// Length of the first location (the caret and tildes).
    pub len: u32,
    /// `... note: In instance 'x'`.
    pub inst: String,
    /// `file`, `line`, `col`, `len` and the text after `warnOther()`.
    pub other: Option<(String, u32, u32, u32, String)>,
}

/// Emit a warning or error with its own code, a caret and an instance note.
fn emit_located(diag: &mut Diag, m: &Msg, i: &DiagInfo) {
    use std::collections::HashMap;
    fn src_of(f: &str) -> Option<String> {
        std::fs::read_to_string(f).ok()
    }
    let name = carc_front::compile::display_name(&m.file);
    if let Some(src) = src_of(&m.file) {
        diag.files.set_source(&name, &src);
    }
    let fl = diag
        .files
        .intern(&name, m.line, m.col, m.line, m.col + i.len.max(1));
    let mut msg = m.text.clone();
    let mut no_context = false;
    if let Some((f, l, c, n, t)) = &i.other {
        let oname = carc_front::compile::display_name(f);
        if let Some(src) = src_of(f) {
            diag.files.set_source(&oname, &src);
        }
        let ofl = diag.files.intern(&oname, *l, *c, *l, *c + (*n).max(1));
        msg.push('\n');
        msg += diag.files.warn_context_primary(fl).trim_end_matches('\n');
        msg.push('\n');
        msg += &diag.files.warn_other(ofl);
        msg += t;
        msg.push('\n');
        msg += diag.files.warn_context_primary(ofl).trim_end_matches('\n');
        no_context = true;
    }
    let _: HashMap<(), ()> = HashMap::new();
    let extra = if i.inst.is_empty() {
        String::new()
    } else {
        format!("... note: In instance '{}'", i.inst)
    };
    let code = carc_util::Code::from_name(i.code);
    let sev = if i.error {
        Severity::Error
    } else {
        Severity::Warning
    };
    diag.emit_ex(sev, Some(code), fl, &msg, &extra, no_context);
}

/// The V3Tristate restrictions of a lint run (`carc_elab::tricheck`) without elaborating the
/// design: a lint run reports what Verilator's front end reports, and an elaboration gap of
/// Carcilator's own is not one of those (t_display mentions `'bx` and must still lint clean).
pub fn lint_tristate(design: &sv_lang::Design, diag: &mut Diag, lrm_strength: bool) {
    let mut located = false;
    for m in tricheck::check(design, lrm_strength) {
        if let Some(i) = &m.diag {
            emit_located(diag, &m, i);
            located = true;
        }
    }
    if located {
        diag.abort_if_warnings();
    }
}

/// Elaborate `design` into CIR. Unsupported constructs are reported through `diag` as
/// `%Error-CARC-UNSUPPORTED` (the returned design is then incomplete and must not be run).
pub fn elaborate(design: &sv_lang::Design, diag: &mut Diag) -> Design {
    elaborate_with(design, diag, ElabOptions::default())
}

/// [`elaborate`] with explicit options.
pub fn elaborate_with(design: &sv_lang::Design, diag: &mut Diag, opts: ElabOptions) -> Design {
    let lint_only = opts.lint_only;
    let inline_rust = opts.inline_rust;
    let (mut d, msgs) = defs::elaborate(design, opts);
    sys::resolve_inline_c(&mut d, inline_rust);
    sys::resolve_systf(&mut d);
    release_drive::run(&mut d);
    let mut located = false;
    for m in msgs {
        if let Some(i) = &m.diag {
            emit_located(diag, &m, i);
            located = true;
            continue;
        }
        if lint_only {
            continue;
        }
        let fl = if m.line == 0 {
            carc_util::FileLineId::NONE
        } else {
            diag.files.intern(&m.file, m.line, m.col, m.line, m.col)
        };
        diag.emit(Severity::Error, Some(Code::Unsupported), fl, &m.text);
    }
    if located {
        // Verilator.cpp: `V3Error::abortIfWarnings()` after the pass that warned.
        diag.abort_if_warnings();
    }
    // `CARC_DUMP_CIR=<file>`: the design as printed CIR (to find the body a verification error
    // names, or to read how a construct was lowered).
    if let Some(p) = std::env::var_os("CARC_DUMP_CIR") {
        let _ = std::fs::write(p, carc_ir::print(&d));
    }
    if diag.error_count() == 0
        && let Err(errs) = carc_ir::verify(&d)
    {
        for e in errs {
            diag.emit(
                Severity::Error,
                None,
                carc_util::FileLineId::NONE,
                &format!("internal: CIR verification failed: {e}"),
            );
        }
    }
    d
}
