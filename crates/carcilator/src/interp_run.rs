// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! The `--interp` path: slang design -> CIR (`carc-elab`) -> interpreter (`carc-interp`).
//!
//! * `carcilator --interp [opts] files` elaborates and runs at once.
//! * `carcilator --interp --binary --Mdir D [opts] files` elaborates (so unsupported constructs
//!   fail at "build" time, as a compiler would) and writes `D/<prefix>`, a shell launcher that
//!   re-runs the design: `carcilator --interp-run <runtime args> -- <compile args>`.
//!   A launcher is cheaper than serialising CIR and keeps the interpreter path free of any
//!   generated Rust.

use crate::options::Options;
use carc_interp::{ExitStatus, Interp, RtOptions, XInitial};
use carc_util::Diag;
use carcilator_rt::context::Context;
use carcilator_rt::driver_main::{DriverMain, apply_context, run_driver_main};
use std::path::Path;

/// May a `--four-state` design that cannot hold X or Z be run as a two-state one? Not when the
/// run shows or lets the outside write the variables it would have started as X (waves, VPI,
/// coverage, `--x-initial`), and not when `CARC_XFREE=0` turns it off (A/B runs).
fn xfree_allowed(opts: &Options) -> bool {
    std::env::var_os("CARC_XFREE").is_none_or(|v| v != "0")
        && !(opts.trace
            || opts.trace_enabled_vcd
            || opts.trace_enabled_fst
            || opts.trace_enabled_saif
            || opts.flag("vpi")
            || opts.flag("coverage")
            || opts.flag("coverage-line")
            || opts.flag("coverage-toggle")
            || opts.flag("coverage-user")
            || opts.flag("public-flat-rw")
            || opts.flag("public")
            || opts.x_initial_set
            || opts.lint_only)
}

/// Elaborate `design`, converting a panic inside the elaborator to a located-free
/// `%Error-CARC-INTERNAL` rather than a crash.
pub fn elaborate(
    design: &sv_lang::Design,
    diag: &mut Diag,
    opts: &Options,
) -> Option<carc_ir::Design> {
    let eo = carc_elab::ElabOptions {
        four_state: opts.flag("four-state"),
        x_assign_ones: opts.x_assign == "1",
        x_assign_unique: opts.x_assign == "unique",
        no_timing: opts.timing == Some(false),
        no_assert: opts.flag_set("assert") == Some(false),
        no_stop_fail: !opts.flag("stop-fail"),
        cover_actions: opts.flag("cover-actions"),
        legacy_packed_inout: opts.flag("legacy-packed-inout"),
        lrm_strength: opts.flag("lrm-strength"),
        neg_tchk: opts.flag("neg-tchk"),
        pulse_r: opts.int("pulse-reject-percent"),
        pulse_e: opts
            .int("pulse-error-percent")
            .max(opts.int("pulse-reject-percent")),
        pulse_ondetect: if opts.flag("pulse-on-detect") {
            Some(true)
        } else if opts.flag("pulse-on-event") {
            Some(false)
        } else {
            None
        },
        pulse_showcancelled: if opts.flag("showcancelled") {
            Some(true)
        } else if opts.flag("noshowcancelled") {
            Some(false)
        } else {
            None
        },
        trace: opts.trace
            || opts.trace_enabled_vcd
            || opts.trace_enabled_fst
            || opts.trace_enabled_saif,
        dump_lrm: opts.flag("dump-lrm"),
        lrm_sysio: opts.flag("lrm-sysio"),
        lrm_strict: opts.flag("lrm-strict"),
        legacy_star_init: opts.flag("legacy-star-init"),
        lrm_assertions: !opts.flag("legacy-assertions"),
        coverage: opts.flag("coverage") || opts.flag("coverage-user"),
        coverage_user: opts.flag("coverage-user"),
        lint_only: opts.lint_only,
        inline_rust: opts.flag("inline-rust"),
        vpi: opts.flag("vpi"),
        time_override: carc_front::compile::parse_timescale(&opts.timescale_override),
        coverage_max_bins: u32::try_from(opts.int("coverage-max-bins")).unwrap_or(u32::MAX),
        coverage_merge_instances: opts.flag("coverage-merge-instances"),
        code_cov: carc_elab::CodeCov {
            line: opts.flag("coverage-line"),
            branch: opts.flag("coverage-branch"),
            toggle: opts.flag("coverage-toggle"),
            expr: opts.flag("coverage-expr"),
            user: opts.flag("coverage-user"),
            fsm: opts.flag("coverage-fsm"),
            underscore: opts.flag("coverage-underscore"),
            per_instance: opts.flag("coverage-per-instance"),
            max_width: u32::try_from(opts.int("coverage-max-width")).unwrap_or(256),
            expr_max: u32::try_from(opts.int("coverage-expr-max")).unwrap_or(32),
            fsm_expand: match Some(opts.string("coverage-fsm-expand")) {
                Some("auto-expand") => carc_elab::FsmExpand::AutoExpand,
                Some("full") => carc_elab::FsmExpand::Full,
                _ => carc_elab::FsmExpand::Auto,
            },
            fsm_max_arcs: opts.int("coverage-fsm-max-arcs"),
            fsm_wrappers: if opts.flag("coverage-fsm") {
                Box::leak(carc_front::fsm_spec::collect_wrappers(opts).into_boxed_slice())
            } else {
                &[]
            },
            fsm_attrs: if opts.flag("coverage-fsm") {
                Box::leak(
                    carc_front::fsm_spec::collect(opts)
                        .into_iter()
                        .map(|e| carc_elab::FsmAttrEntry {
                            module: e.module,
                            var: e.var,
                            attr: carc_elab::FsmVarAttr {
                                state: e.state,
                                arc_incl_cond: e.incl_cond,
                                expand: match e.expand {
                                    carc_front::fsm_spec::Expand::Auto => {
                                        carc_elab::FsmExpand::Auto
                                    }
                                    carc_front::fsm_spec::Expand::AutoExpand => {
                                        carc_elab::FsmExpand::AutoExpand
                                    }
                                    carc_front::fsm_spec::Expand::Full => {
                                        carc_elab::FsmExpand::Full
                                    }
                                    carc_front::fsm_spec::Expand::Default => {
                                        carc_elab::FsmExpand::Default
                                    }
                                },
                            },
                        })
                        .collect::<Vec<_>>()
                        .into_boxed_slice(),
                )
            } else {
                &[]
            },
        },
        // The regression driver's main names the model (`top`): `%m` starts with it.
        model_prefix: match crate::dpi_lib::classify(opts) {
            Ok(crate::dpi_lib::Parts {
                driver: Some((_, dm)),
                ..
            }) if !dm.top_name.is_empty() => {
                Box::leak(format!("{}.", dm.top_name).into_boxed_str())
            }
            // A test's own C++ `main` names the model the same way (`TOP` when it does not).
            Ok(crate::dpi_lib::Parts {
                cpp_main: Some(main),
                ..
            }) if !opts.flag("vpi") => {
                let text = std::fs::read_to_string(&main).unwrap_or_default();
                let prefix = if opts.prefix.is_empty() {
                    crate::default_prefix(opts)
                } else {
                    opts.prefix.clone()
                };
                match crate::dpi_lib::cxx_top_name(&text, &prefix).as_deref() {
                    Some("") => "",
                    Some(n) => Box::leak(format!("{n}.").into_boxed_str()),
                    None => "TOP.",
                }
            }
            _ => "",
        },
        ..carc_elab::ElabOptions::default()
    };
    let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        carc_elab::elaborate_with(design, diag, eo)
    }));
    match r {
        Ok(mut d) => {
            let xfree = if eo.four_state && xfree_allowed(opts) {
                let r = carc_analyze::xfree::analyze(&d);
                if let Err(why) = &r
                    && std::env::var_os("CARC_XFREE_WHY").is_some()
                {
                    eprintln!("%Info: carcilator: four-state kept: {why}");
                }
                r.is_ok()
            } else {
                false
            };
            if xfree {
                // No bit of the design can be X or Z: elaborate it as the two-state design it is,
                // which the static path and the typed emitter handle (`carc_analyze::xfree`).
                let mut scratch = Diag::new_buffered();
                let eo2 = carc_elab::ElabOptions {
                    four_state: false,
                    ..eo
                };
                let again = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    carc_elab::elaborate_with(design, &mut scratch, eo2)
                }));
                if let Ok(d2) = again
                    && scratch.error_count() == 0
                {
                    d = d2;
                    crate::stats::count("Four-state, designs proved X-free (planes elided)", 1);
                    if std::env::var_os("CARC_XFREE_WHY").is_some() {
                        eprintln!(
                            "%Info: carcilator: four-state elided: the design cannot hold X or Z"
                        );
                    }
                }
            }
            // `--x-assign unique` variables, and with an explicit `--x-initial unique` every
            // variable, start at a value seeded by scope and name (`carc_elab::randinit`).
            let no_inline = carc_front::inline_spec::no_inline_modules(opts);
            let root = match crate::dpi_lib::classify(opts) {
                Ok(crate::dpi_lib::Parts {
                    driver: Some((_, dm)),
                    ..
                }) => dm.top_name,
                _ => String::new(),
            };
            if crate::comb_nba::enabled(opts.flag("comb-nba-blocking")) {
                crate::stats::count(
                    "Elab, combinational processes with `<=` made blocking",
                    crate::comb_nba::apply(&mut d) as u64,
                );
            }
            d.no_inline = no_inline;
            d.x_initial = x_initial_is_x(opts);
            d.compute_vl_rank();
            carc_elab::randinit::apply(
                &mut d,
                &carc_elab::randinit::ResetSpec {
                    root: &root,
                    reset_vars: opts.x_initial_set && opts.x_initial == "unique",
                },
            );
            d.compute_static_rng();
            Some(d)
        }
        Err(p) => {
            let msg = p
                .downcast_ref::<&str>()
                .map(|s| (*s).to_string())
                .or_else(|| p.downcast_ref::<String>().cloned())
                .unwrap_or_default();
            eprintln!("%Error-CARC-INTERNAL: elaboration panicked: {msg}");
            None
        }
    }
}

/// Do four-state variables nothing wrote start as X? LRM 6.8 says so; two-state types never hold
/// X, so it only matters with `--four-state`, and `--x-initial 0|fast` selects 0 as in Verilator.
pub fn x_initial_is_x(opts: &Options) -> bool {
    opts.flag("four-state") && !matches!(opts.x_initial.as_str(), "0" | "fast")
}

/// Run `d`; returns the process exit status.
fn run(d: &carc_ir::Design, plusargs: &[String], copts: &Options, dpi: Option<&str>) -> i32 {
    let dpi = dpi.map(str::to_owned);
    let sched = want_sched(copts);
    // Two-state types never hold X, so the initial value only matters with `--four-state`, where
    // the LRM says X; `--x-initial 0|fast` selects 0 as in Verilator.
    let x_initial = if x_initial_is_x(copts) {
        XInitial::X
    } else {
        XInitial::Zero
    };
    let opts = RtOptions {
        x_initial,
        x_initial_edge: copts.flag("x-initial-edge"),
        legacy_random_stream: copts.flag("legacy-random-stream"),
        plusargs: plusargs
            .iter()
            .filter(|a| a.starts_with('+'))
            .cloned()
            .collect(),
        wake_verilator_order: true,
        ..RtOptions::default()
    };
    let mut ctx = Context::new();
    ctx.command_args(plusargs);
    // Deep recursion in user functions needs more than the main thread's default stack.
    let d: &'static carc_ir::Design = Box::leak(Box::new(d.clone()));
    let h = std::thread::Builder::new()
        .stack_size(1 << 30)
        .spawn(move || {
            let mut it = Interp::new(d, opts, ctx);
            if dpi.is_some() || !d.imports.is_empty() {
                match dpi_host(dpi.as_deref()) {
                    Ok(h) => it.set_dpi_host(h),
                    Err(e) => return ExitStatus::Error(e),
                }
            }
            if sched {
                let a = carc_analyze::analyze_design(d, carc_analyze::AnalysisOptions::lean());
                let s = carc_schedule::schedule(d, &a, &carc_schedule::SchedOptions::default());
                if let Some(v) = std::env::var_os("CARC_SCHED_STATS") {
                    // a path: append there (so a test driver's logs stay clean); else stderr
                    let (dynamic, total) = s.counts();
                    let line = format!(
                        "CARC_SCHED_STATS static={} total={total}\n",
                        total - dynamic
                    );
                    match std::path::Path::new(&v).is_absolute() {
                        true => {
                            use std::io::Write;
                            if let Ok(mut f) = std::fs::OpenOptions::new()
                                .create(true)
                                .append(true)
                                .open(&v)
                            {
                                let _ = f.write_all(line.as_bytes());
                            }
                        }
                        false => eprint!("{line}"),
                    }
                }
                it = it.with_schedule(s);
            }
            let st = it.run();
            it.ctx.write_coverage();
            it.ctx.stats_print_summary();
            it.ctx.flush();
            st
        })
        .expect("spawn interpreter thread");
    match h.join() {
        Ok(ExitStatus::Finish | ExitStatus::Quiescent) => 0,
        Ok(ExitStatus::Stop) => 1,
        Ok(ExitStatus::Error(e)) if e.starts_with("Testbench C called") => {
            // Verilator's `VL_FATAL_MT("unknown", 0, ...)`.
            // Without the interpreter's "(at file:line)" and phase decorations.
            let msg = e.split(" (at ").next().unwrap_or(&e);
            eprintln!("%Error: unknown:0: {msg}\nAborting...");
            1
        }
        Ok(ExitStatus::Error(e)) => {
            eprintln!("%Error-CARC-INTERP: {e}");
            1
        }
        Err(_) => {
            eprintln!("%Error-CARC-INTERNAL: the interpreter panicked");
            1
        }
    }
}

/// A [`carc_dpi::CHost`] for the shared object `so`, as an interpreter DPI host.
/// With no library (`None`) the host resolves imports in the running program: the C library and
/// libm (`import "DPI-C" function real sin(real)`).
fn dpi_host(so: Option<&str>) -> Result<Box<dyn carc_interp::DpiHost>, String> {
    Ok(Box::new(match so {
        Some(so) => carc_dpi::CHost::open(so)?,
        None => carc_dpi::CHost::open_self()?,
    }))
}

/// Make models built on this thread load the DPI library `so` and bind `svdpi.h` to their context.
fn install_dpi(so: Option<&str>, has_imports: bool) {
    if so.is_none() && !has_imports {
        return;
    }
    let so = so.map(str::to_owned);
    carc_interp::model::InterpModel::install_dpi(move |ctx| {
        carcilator_dpi::set_thread_context(Some(ctx.clone()));
        match dpi_host(so.as_deref()) {
            Ok(h) => h,
            Err(e) => {
                eprintln!("%Error: {e}");
                std::process::exit(1)
            }
        }
    });
}

/// Run `d` under the driver's generated main (`dm`) through [`carc_interp::model::InterpModel`].
fn run_driver(
    d: &carc_ir::Design,
    plusargs: &[String],
    copts: &Options,
    dm: DriverMain,
    dpi: Option<&str>,
) -> i32 {
    let dpi = dpi.map(str::to_owned);
    let d: &'static carc_ir::Design = Box::leak(Box::new(d.clone()));
    let sched = want_sched(copts);
    let x_initial = if x_initial_is_x(copts) {
        XInitial::X
    } else {
        XInitial::Zero
    };
    let opts = RtOptions {
        x_initial,
        x_initial_edge: copts.flag("x-initial-edge"),
        legacy_random_stream: copts.flag("legacy-random-stream"),
        plusargs: plusargs
            .iter()
            .filter(|a| a.starts_with('+'))
            .cloned()
            .collect(),
        wake_verilator_order: true,
        ..RtOptions::default()
    };
    let plusargs = plusargs.to_vec();
    let h = std::thread::Builder::new()
        .stack_size(1 << 30)
        .spawn(move || {
            let ctx = carcilator_rt::ContextRef::new();
            apply_context(&ctx, &dm, &plusargs);
            install_dpi(dpi.as_deref(), !d.imports.is_empty());
            let mut top = carc_interp::model::InterpModel::create(&ctx, &dm.top_name, d, opts);
            if sched {
                let a = carc_analyze::analyze_design(d, carc_analyze::AnalysisOptions::lean());
                top = top.with_schedule(carc_schedule::schedule(
                    d,
                    &a,
                    &carc_schedule::SchedOptions::default(),
                ));
            }
            let rc = run_driver_main(&mut top, &dm);
            ctx.flush();
            rc
        })
        .expect("spawn interpreter thread");
    h.join().unwrap_or_else(|_| {
        eprintln!("%Error-CARC-INTERNAL: the interpreter panicked");
        1
    })
}

/// Run the Rust port `stem` of a hand-written C++ testbench against `d`.
fn run_tb(
    d: &carc_ir::Design,
    plusargs: &[String],
    copts: &Options,
    stem: &str,
    dpi: Option<&str>,
) -> i32 {
    let dpi = dpi.map(str::to_owned);
    let d: &'static carc_ir::Design = Box::leak(Box::new(d.clone()));
    let sched = want_sched(copts);
    let rt = RtOptions {
        x_initial: if d.x_initial {
            XInitial::X
        } else {
            XInitial::Zero
        },
        plusargs: plusargs
            .iter()
            .filter(|a| a.starts_with('+'))
            .cloned()
            .collect(),
        wake_verilator_order: true,
        ..RtOptions::default()
    };
    // `Makefile_obj` compiles the C++ with -D<TEST_NAME> and the test's `-CFLAGS -D...`.
    let mut defines = std::collections::BTreeMap::new();
    let prefix = if copts.prefix.is_empty() {
        crate::default_prefix(copts)
    } else {
        copts.prefix.clone()
    };
    defines.insert(prefix.trim_start_matches('V').to_uppercase(), String::new());
    for f in &copts.cflags_passthrough {
        for w in f.split_whitespace() {
            if let Some(m) = w.strip_prefix("-D") {
                let (k, v) = m.split_once('=').unwrap_or((m, ""));
                defines.insert(k.to_owned(), v.to_owned());
            }
        }
    }
    let (args, obj_dir, stem) = (plusargs.to_vec(), copts.mdir.clone(), stem.to_owned());
    let h = std::thread::Builder::new()
        .stack_size(1 << 30)
        .spawn(move || {
            let s = sched.then(|| {
                let a = carc_analyze::analyze_design(d, carc_analyze::AnalysisOptions::lean());
                carc_schedule::schedule(d, &a, &carc_schedule::SchedOptions::default())
            });
            carc_interp::model::InterpModel::install_scheduled(d, rt, s);
            install_dpi(dpi.as_deref(), !d.imports.is_empty());
            let env = test_regress_rs::Env::new(args, defines, &obj_dir);
            let Some(port) = test_regress_rs::lookup::<carc_interp::model::InterpModel>(&stem)
            else {
                eprintln!("%Error: no Rust port of {stem}.cpp");
                return 1;
            };
            let rc = port(&env);
            env.flush_all();
            rc
        })
        .expect("spawn interpreter thread");
    h.join().unwrap_or_else(|_| {
        eprintln!("%Error-CARC-INTERNAL: the interpreter panicked");
        1
    })
}

/// Compile arguments for the launcher: the original ones without the build-only options.
fn launcher_args(args: &[String]) -> Vec<String> {
    let with_value = [
        "-Mdir",
        "--Mdir",
        "--prefix",
        "-prefix",
        "--mod-prefix",
        "-o",
        "--build-jobs",
        "-j",
    ];
    let flags = [
        "--binary", "-binary", "--build", "-build", "--exe", "--main", "--cc", "--timing",
    ];
    let mut out = Vec::new();
    let mut i = 0;
    while i < args.len() {
        let a = &args[i];
        if with_value.contains(&a.as_str()) {
            i += 2;
            continue;
        }
        if flags.contains(&a.as_str()) {
            i += 1;
            continue;
        }
        out.push(a.clone());
        i += 1;
    }
    out
}

fn sh_quote(s: &str) -> String {
    format!("'{}'", s.replace('\'', "'\\''"))
}

/// Scheduled interpreter mode (internal): `--sched`, or `CARC_SCHED=1` in the environment (so the
/// regression driver, which passes only `--interp`, can run it).
fn want_sched(opts: &Options) -> bool {
    opts.flag("sched") || std::env::var_os("CARC_SCHED").is_some()
}

/// Entry for `--interp` on the normal command line. `design` is the compiled slang design.
pub fn main_interp(
    opts: &Options,
    args: &[String],
    design: &sv_lang::Design,
    diag: &mut Diag,
) -> i32 {
    diag.exit_if_errors();
    let parts = match crate::dpi_lib::classify(opts) {
        Ok(p) => p,
        Err(why) => {
            eprintln!(
                "%Error-UNSUPPORTED: --interp cannot run the generated main: {why}\n%Error: Exiting due to 1 error(s)"
            );
            return 1;
        }
    };
    let crate::dpi_lib::Parts {
        driver, tb, libs, ..
    } = parts;
    // The regression driver's generated `<prefix>__main.cpp` is emulated; any other C++ harness
    // drives the model through the generated C++ class and cannot run here.
    if opts.exe && !opts.binary && !opts.main && driver.is_none() && tb.is_none() {
        // FSM coverage warnings (fatal ones end the run) come first, as in Verilator's pipeline.
        if opts.flag("coverage-fsm") {
            let _ = elaborate(design, diag, opts);
        }
        eprintln!(
            "%Error-UNSUPPORTED: --interp cannot run a C++ harness (--exe without --binary/--main)\n%Error: Exiting due to 1 error(s)"
        );
        return 1;
    }
    let Some(d) = elaborate(design, diag, opts) else {
        return 1;
    };
    diag.exit_if_errors();
    let prefix = if opts.prefix.is_empty() {
        crate::default_prefix(opts)
    } else {
        opts.prefix.clone()
    };
    let dpi = match crate::dpi_lib::prepare(opts, &d, &prefix, &libs) {
        Ok(so) => so,
        Err(e) => {
            eprintln!("{e}\n%Error: Exiting due to 1 error(s)");
            return 1;
        }
    };
    if opts.binary || (opts.exe && opts.main) || driver.is_some() || tb.is_some() {
        let exe = std::env::current_exe()
            .map(|p| p.display().to_string())
            .unwrap_or_default();
        let cwd = std::env::current_dir()
            .map(|p| p.display().to_string())
            .unwrap_or_default();
        let mut script = format!(
            "#!/bin/sh\nexec ${{CARC_INTERP_TIMEOUT:+timeout $CARC_INTERP_TIMEOUT}} {} --interp-run --interp-cwd {}",
            sh_quote(&exe),
            sh_quote(&cwd),
        );
        if let Some(so) = &dpi {
            script.push_str(&format!(" --interp-dpi {}", sh_quote(so)));
        }
        if let Some((p, _)) = &driver {
            script.push_str(&format!(" --interp-driver {}", sh_quote(p)));
        } else if let Some(t) = &tb {
            script.push_str(&format!(" --interp-tb {}", sh_quote(t)));
        }
        script.push_str(" \"$@\" --");
        for a in launcher_args(args) {
            script.push(' ');
            script.push_str(&sh_quote(&a));
        }
        // The run elaborates again: keep the build's timing mode (`--binary` implies `--timing`,
        // V3Options.cpp:1324), which defines VERILATOR_TIMING and so can select other code
        // (BlackParrot bsg_nonsynth_clock_gen).
        match opts.timing {
            Some(true) => script.push_str(" --timing"),
            Some(false) => script.push_str(" --no-timing"),
            None => {}
        }
        if tb.is_some() {
            // The run derives the test's `-D<TEST_NAME>` define from the prefix
            // (`Makefile_obj`'s `CPPFLAGS_DRIVER`): `Vt_x_assign_1` -> `T_X_ASSIGN_1`.
            script.push_str(&format!(" --prefix {}", sh_quote(&prefix)));
        }
        script.push('\n');
        let exe_name = if opts.exe_name.is_empty() {
            prefix.clone()
        } else {
            opts.exe_name.clone()
        };
        let path = Path::new(&opts.mdir).join(&exe_name);
        if driver.is_some() || tb.is_some() || (opts.exe && opts.main && !opts.binary) {
            // The driver then runs `make -f Makefile_obj ... <prefix>`, which includes
            // `<prefix>.mk`; the launcher is already the finished program.
            let mk = Path::new(&opts.mdir).join(format!("{prefix}.mk"));
            if let Err(e) = std::fs::write(&mk, format!("{prefix}:\n\t@true\n")) {
                eprintln!("%Error: Can't write {}: {e}", mk.display());
                return 1;
            }
        }
        if let Err(e) = std::fs::write(&path, script) {
            eprintln!("%Error: Can't write {}: {e}", path.display());
            return 1;
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755));
        }
        return 0;
    }
    if opts.cc || opts.sc {
        // `-cc`/`-sc` only verilate (the C++ model is for a separate harness); nothing to run.
        return 0;
    }
    run(&d, &[], opts, dpi.as_deref())
}

/// Entry for the launcher: `--interp-run [--interp-cwd D] runtime-args -- compile-args`.
pub fn main_run(args: &[String]) -> i32 {
    // Keep the svdpi.h C ABI linked and exported for dlopen'ed user DPI libraries.
    std::hint::black_box(carcilator_dpi::force_link());
    carcilator_dpi::native::line_buffer_stdout();
    std::hint::black_box(carc_dpi::carc_dpi_export as *const () as usize);
    let mut rest = &args[1..];
    let mut cwd = None;
    let mut driver = None;
    let mut tb = None;
    let mut dpi = None;
    if rest.first().map(String::as_str) == Some("--interp-cwd") && rest.len() >= 2 {
        cwd = Some(rest[1].clone());
        rest = &rest[2..];
    }
    if rest.first().map(String::as_str) == Some("--interp-dpi") && rest.len() >= 2 {
        dpi = Some(rest[1].clone());
        rest = &rest[2..];
    }
    if rest.first().map(String::as_str) == Some("--interp-driver") && rest.len() >= 2 {
        driver = Some(rest[1].clone());
        rest = &rest[2..];
    }
    if rest.first().map(String::as_str) == Some("--interp-tb") && rest.len() >= 2 {
        tb = Some(rest[1].clone());
        rest = &rest[2..];
    }
    let Some(split) = rest.iter().position(|a| a == "--") else {
        eprintln!("%Error: --interp-run needs `--` before the compile arguments");
        return 1;
    };
    let (runtime, compile) = (&rest[..split], &rest[split + 1..]);
    let run_dir = std::env::current_dir().ok();
    if let Some(c) = &cwd {
        let _ = std::env::set_current_dir(c);
    }
    let opts = match Options::parse(compile) {
        Ok(o) => o,
        Err(t) => {
            eprintln!("{t}");
            return 1;
        }
    };
    carc_front::own_lints::set_replay(true);
    // The build step already reported warnings; only errors matter when re-running.
    let mut diag = Diag::new_buffered();
    let design = carc_front::compile(&opts, &mut diag);
    let d = design.and_then(|design| {
        if diag.error_count() == 0 {
            elaborate(&design, &mut diag, &opts)
        } else {
            None
        }
    });
    let Some(d) = d.filter(|_| diag.error_count() == 0) else {
        eprint!("{}", diag.take_output());
        return 1;
    };
    if let Some(r) = run_dir {
        let _ = std::env::set_current_dir(r);
    }
    if let Some(p) = driver {
        let dm = std::fs::read_to_string(&p)
            .ok()
            .and_then(|t| DriverMain::parse(&t));
        let Some(dm) = dm else {
            eprintln!("%Error: --interp-driver {p}: not a driver-generated main");
            return 1;
        };
        return run_driver(&d, runtime, &opts, dm, dpi.as_deref());
    }
    if let Some(stem) = tb {
        return run_tb(&d, runtime, &opts, &stem, dpi.as_deref());
    }
    run(&d, runtime, &opts, dpi.as_deref())
}
