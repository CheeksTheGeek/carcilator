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
use std::path::Path;

/// Elaborate `design`, converting a panic inside the elaborator to a located-free
/// `%Error-CARC-INTERNAL` rather than a crash.
pub(crate) fn elaborate(
    design: &sv_lang::Design,
    diag: &mut Diag,
    opts: &Options,
) -> Option<carc_ir::Design> {
    let eo = carc_elab::ElabOptions {
        four_state: opts.flag("four-state"),
        x_assign_ones: opts.x_assign == "1",
        ..carc_elab::ElabOptions::default()
    };
    let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        carc_elab::elaborate_with(design, diag, eo)
    }));
    match r {
        Ok(d) => Some(d),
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

/// Run `d`; returns the process exit status.
fn run(d: &carc_ir::Design, plusargs: &[String], copts: &Options) -> i32 {
    let sched = want_sched(copts);
    // Two-state types never hold X, so the initial value only matters with `--four-state`, where
    // the LRM says X; `--x-initial 0|fast` selects 0 as in Verilator.
    let x_initial = if copts.flag("four-state") && !matches!(copts.x_initial.as_str(), "0" | "fast")
    {
        XInitial::X
    } else {
        XInitial::Zero
    };
    let opts = RtOptions {
        x_initial,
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
            if sched {
                let a = carc_analyze::analyze_design(d, Default::default());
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
            it.ctx.stats_print_summary();
            it.ctx.flush();
            st
        })
        .expect("spawn interpreter thread");
    match h.join() {
        Ok(ExitStatus::Finish | ExitStatus::Quiescent) => 0,
        Ok(ExitStatus::Stop) => 1,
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
    if opts.exe && !opts.binary && !opts.main {
        // A hand-written C++ harness drives the model through the generated C++ class.
        eprintln!(
            "%Error-UNSUPPORTED: --interp cannot run a C++ harness (--exe without --binary/--main)\n%Error: Exiting due to 1 error(s)"
        );
        return 1;
    }
    let Some(d) = elaborate(design, diag, opts) else {
        return 1;
    };
    diag.exit_if_errors();
    if opts.binary {
        let prefix = if opts.prefix.is_empty() {
            crate::default_prefix(opts)
        } else {
            opts.prefix.clone()
        };
        let exe = std::env::current_exe()
            .map(|p| p.display().to_string())
            .unwrap_or_default();
        let cwd = std::env::current_dir()
            .map(|p| p.display().to_string())
            .unwrap_or_default();
        let mut script = format!(
            "#!/bin/sh\nexec ${{CARC_INTERP_TIMEOUT:+timeout $CARC_INTERP_TIMEOUT}} {} --interp-run --interp-cwd {} \"$@\" --",
            sh_quote(&exe),
            sh_quote(&cwd)
        );
        for a in launcher_args(args) {
            script.push(' ');
            script.push_str(&sh_quote(&a));
        }
        script.push('\n');
        let exe_name = if opts.exe_name.is_empty() {
            prefix
        } else {
            opts.exe_name.clone()
        };
        let path = Path::new(&opts.mdir).join(&exe_name);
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
    run(&d, &[], opts)
}

/// Entry for the launcher: `--interp-run [--interp-cwd D] runtime-args -- compile-args`.
pub fn main_run(args: &[String]) -> i32 {
    let mut rest = &args[1..];
    let mut cwd = None;
    if rest.first().map(String::as_str) == Some("--interp-cwd") && rest.len() >= 2 {
        cwd = Some(rest[1].clone());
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
    run(&d, runtime, &opts)
}
