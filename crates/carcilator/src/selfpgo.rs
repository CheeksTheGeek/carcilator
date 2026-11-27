// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Build-time self-profile of `--binary` (lane v9-selfpgo, `docs/spikes/v9-selfpgo.md`).
//!
//! A four-state model's executed code is bigger than the instruction caches (BlackParrot executes ~1.9 MB per
//! iteration against a 1 MB L2); no static layout rule closes that, a profile-guided block layout does
//! (docs/spikes/v9-xt.md: C906 -43 % cycles). So the native `--binary` flow, after code generation, builds the model
//! once with `-C profile-generate`, runs it for a few seconds (the design's own testbench, no plusargs unless
//! `--self-profile-args` names some), merges the raw profile with `llvm-profdata` and builds the model again with
//! `-C profile-use`. The generated source is the same both times, so the simulation output is the same; only the
//! layout, inlining and hot/cold placement change.
//!
//! A model is run at build time, so a design that can have effects outside the simulation (`$system`, DPI, VPI, file or
//! waveform output: [`side_effect`]) is never trained. The run happens in a private scratch directory with a minimal
//! environment (see [`train`]).
//!
//! Default on for designs whose generated source is at least [`MIN_SOURCE_BYTES`] (a smaller model fits the caches and
//! the second build is pure cost). `--no-self-profile` / `CARC_NO_SELF_PROFILE=1` switch it off. Every failure (no
//! `llvm-profdata`, a training run that crashes or leaves no profile, a failing profile build) falls back to the
//! normal build and says why on stderr; a missing tool is never an error. An own `CARC_RUSTC_PGO_GEN` /
//! `CARC_RUSTC_PGO_USE` or `profile-` flag in `RUSTFLAGS` wins and turns the self-profile off.
//!
//! The training run is bounded by wall time: the instrumented model's `carcilator_rt::selfprofile::arm` watchdog calls
//! `exit(0)` after `CARC_SELF_PROFILE_SECS` seconds so that the profile writer runs; the build also kills the child 30 s after the budget. The same profile with the same generated code gives the same binary.

use crate::options::Options;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

/// Smallest generated source (bytes of `.rs` under the workspace) that gets the self-profile. `CARC_SELF_PROFILE_MIN_BYTES` overrides.
pub(crate) const MIN_SOURCE_BYTES: u64 = 512 << 10;
/// Default wall-time budget (seconds) of the training run. `--self-profile-secs` / `CARC_SELF_PROFILE_SECS` override.
pub(crate) const DEFAULT_SECS: f64 = 10.0;

/// The budget of a giant design (`crates::GIANT_DESIGN_BYTES`). NVDLA four-state: its instrumented, recording model spent the 10 s on
/// start-up and 32 evaluations of reset, so the X region was the reset state (84 % of the variables), tier S never ran and gnet took
/// 761 s instead of 570 s without a profile (v11 analysis section 33). The run stops at `$finish` before the budget when it is shorter.
pub(crate) const GIANT_SECS: f64 = 180.0;

/// File name of the X-residency recording the training run writes into the raw-profile directory.
pub(crate) const XRES_FILE: &str = "xres.txt";
/// The tier report of a tiered training run (`tier <G->S> <S->G> <evaluations in G> <evaluations in S>`).
pub(crate) const TIER_FILE: &str = "tier.txt";

/// The least share (percent) of the training run's static evaluations that tier S must have run for the tiered model to be kept.
const TIER_MIN_S_PCT: u64 = 50;

/// Lane v10-hotsel: does the tier report of the training run say that tier S did not run for most of it? `None` without a report.
/// Tier S then costs a tiered model's overheads (unshared bodies, twin dispatch, a profile of two sources) and gains nothing.
fn tier_s_unused(report: &str, min_pct: u64) -> Option<bool> {
    let f: Vec<u64> = report
        .split_whitespace()
        .skip(1)
        .filter_map(|x| x.parse().ok())
        .collect();
    let [_, _, g, s] = f[..] else { return None };
    (g + s > 0).then(|| s * 100 < min_pct * (g + s))
}

/// One profile-guided build step.
pub(crate) enum Step {
    /// `-C profile-generate=<raw profile dir>`
    Generate(PathBuf),
    /// `-C profile-use=<merged profile>`
    Use(PathBuf),
    /// only the X-region recorder, at opt-level 0 (`CARC_TIERS=auto3`: the profile comes from a later instrumented build)
    Record,
}

/// Lane v11: the model being built is two-state (`--two-state`): its profile-use build sizes only cold code for size. LLVM's default
/// size-optimises every function outside the hottest 95 % of the training counts; the training run is `hello`, so clusters hot in the
/// benchmark are sized down too. Cold code only: BlackParrot two-state -4.3 % cmark / -3.7 % dhry; the four-state model is +0.5 / +1.2 %
/// (its X machinery runs in training but is not hot there and grows), so it keeps the default (docs/spikes/v11-analysis.md section 31).
static TWO_STATE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Tell the profile-use build whether the model is two-state.
pub(crate) fn set_two_state(on: bool) {
    TWO_STATE.store(on, std::sync::atomic::Ordering::Relaxed);
}

impl Step {
    /// The rustc flags of the step.
    pub(crate) fn flags(&self) -> String {
        match self {
            // `--cfg carc_xres` compiles the X-residency recorder into the instrumented model (`carcilator_rt::native::xres`);
            // the normal and the profile-use builds contain none of it
            // The instrumented model only has to run for a few seconds and count: its code after the instrumentation point (inlining,
            // vectorisation) does not change the counters, which are inserted per function before the inliner, so none of that is
            // spent on it (VeeR-EH1: -7 % of the instrumented build's CPU time, profile counts identical).
            // `CARC_PGO_FULL_INSTR=1` builds it with the full pipeline.
            Step::Generate(d) => format!(
                "-C profile-generate={}{}{}{}",
                d.display(),
                // a giant design's instrumented code is more than 2 GB (NVDLA four-state: jump tables in `.rodata` out of `R_X86_64_PC32`
                // range of their targets): the large code model, for the few seconds of training it runs (v11 analysis section 33)
                if carc_codegen_native::last_design_giant() {
                    " -C code-model=large -C force-unwind-tables=no"
                } else {
                    ""
                },
                if carc_codegen_native::recorder_wanted() {
                    " --cfg carc_xres"
                } else {
                    ""
                },
                if std::env::var_os("CARC_PGO_FULL_INSTR").is_some() {
                    ""
                } else {
                    " -C no-vectorize-slp -C no-vectorize-loops -C llvm-args=-inline-threshold=0"
                }
            ),
            // (opt-level 0 is the largest code of all: a giant design's recorder needs the large code model like its instrumented model)
            Step::Record => format!(
                "--cfg carc_xres -C opt-level=0{}",
                if carc_codegen_native::last_design_giant() {
                    " -C code-model=large -C force-unwind-tables=no"
                } else {
                    ""
                }
            ),
            Step::Use(f) => format!(
                "-C profile-use={} -C llvm-args=-pgo-warn-missing-function=false{}",
                f.display(),
                // `CARC_NO_PGSO=1` (measuring): no profile-guided size optimisation. The training run is `hello`, so a cluster that is
                // hot in the benchmark and cold in training is optimised for size (a 72-byte copy becomes `rep movs`)
                if std::env::var_os("CARC_NO_PGSO").is_some() {
                    " -C llvm-args=-pgso=false".to_string()
                } else if TWO_STATE.load(std::sync::atomic::Ordering::Relaxed)
                    && std::env::var_os("CARC_PGO_USE_EXTRA").is_none()
                {
                    " -C llvm-args=-pgso-cold-code-only=true".to_string()
                } else {
                    // `CARC_PGO_USE_EXTRA="<rustc flags>"` (measuring): more flags for the profile-use build
                    std::env::var("CARC_PGO_USE_EXTRA")
                        .map(|e| format!(" {e}"))
                        .unwrap_or_default()
                }
            ),
        }
    }
}

/// What the user asked for and what the environment says.
pub(crate) struct Plan {
    /// plusargs of the training run (`--self-profile-args`, split on whitespace)
    pub args: Vec<String>,
    /// wall-time budget of the training run
    pub secs: f64,
    /// a bare run (no `args`) that reads the input files present in the current directory: a real workload, so a run
    /// cut at the budget is still a good profile ([`inputs_present`])
    pub inputs: bool,
    /// the training run is confined by [`crate::sandbox`] (always when the host can, required for a design with side effects)
    pub sandbox: bool,
    /// the generated workspace (its `.rs` files are rewritten between the training run and the profile-guided build)
    pub workspace: PathBuf,
}

/// Why the self-profile does not run, or the plan when it does. `Err(None)` is the silent "off" (switch, own PGO flags,
/// small design); `Err(Some(why))` is worth a line on stderr.
/// The switches that turn the self-profile off (before anything is generated: the tiered default of `CARC_TIERS`
/// depends on it, `carc_codegen_native::set_tiers_default_auto`).
pub(crate) fn switched_off(opts: &Options) -> bool {
    let env = |k: &str| std::env::var(k).ok().filter(|v| !v.is_empty());
    let rustflags = std::env::var("RUSTFLAGS").unwrap_or_default();
    opts.flag_set("self-profile") == Some(false)
        || env("CARC_NO_SELF_PROFILE").is_some()
        || env("CARC_RUSTC_PGO_GEN").is_some()
        || env("CARC_RUSTC_PGO_USE").is_some()
        || rustflags.contains("profile-generate")
        || rustflags.contains("profile-use")
}

pub(crate) fn plan(opts: &Options, d: &carc_ir::Design, ws: &Path) -> Result<Plan, Option<String>> {
    let env = |k: &str| std::env::var(k).ok().filter(|v| !v.is_empty());
    if switched_off(opts) {
        return Err(None);
    }
    let args: Vec<String> = Some(opts.string("self-profile-args").to_owned())
        .filter(|v| !v.is_empty())
        .or_else(|| env("CARC_SELF_PROFILE_ARGS"))
        .unwrap_or_default()
        .split_whitespace()
        .map(str::to_owned)
        .collect();
    // A confined run (read-only mount tree, no network, `crate::sandbox`) is safe whatever the design does; where the host
    // cannot confine, the design is only run when nothing in it can reach outside the scratch directory.
    let sandbox = crate::sandbox::available();
    if let Some(why) = side_effect(opts, d, &args)
        && let Err(no) = &sandbox
    {
        return Err(Some(format!(
            "{why}, and the training sandbox is not available here ({no}), so the training simulation is not run at build time"
        )));
    }
    let given =
        !opts.string("self-profile-args").is_empty() || env("CARC_SELF_PROFILE_ARGS").is_some();
    let inputs = !given && reads_inputs(d) && inputs_present(d, Path::new("."));
    if !given && !inputs && reads_inputs(d) {
        return Err(Some(
            "the testbench reads plusargs or memory files that are not all in the current directory and no --self-profile-args was given: a run without inputs would profile an idle design; build where its input files are, or pass the plusargs of a short workload"
                .to_string(),
        ));
    }
    let min = env("CARC_SELF_PROFILE_MIN_BYTES")
        .and_then(|v| v.parse::<u64>().ok())
        .unwrap_or(MIN_SOURCE_BYTES);
    if min > 0 && source_bytes(ws) < min {
        return Err(None);
    }
    let secs = [
        env("CARC_SELF_PROFILE_SECS"),
        Some(opts.string("self-profile-secs").to_owned()).filter(|v| !v.is_empty()),
    ]
    .into_iter()
    .flatten()
    .find_map(|v| v.parse::<f64>().ok())
    .filter(|s| s.is_finite() && *s > 0.0)
    .unwrap_or(if carc_codegen_native::last_design_giant() {
        GIANT_SECS
    } else {
        DEFAULT_SECS
    });
    Ok(Plan {
        args,
        secs,
        inputs,
        sandbox: sandbox.is_ok(),
        workspace: ws.to_path_buf(),
    })
}

/// Why the training run of `d` could have a side effect outside the simulation (or `None`): a `$system`, DPI imports or
/// exports, inline C, VPI/PLI (`--vpi`, user system tasks), or a file-opening / file-writing / memory-writing / dump
/// system task (`$fopen`, `$fwrite`/`$fdisplay` to a handle, `$writemem*`, `$dumpfile`/`$dumpvars`/`$fdumpvars`). Decided
/// on the elaborated design, conservatively: any `$fopen` counts, whatever its mode.
pub(crate) fn side_effect(
    opts: &Options,
    d: &carc_ir::Design,
    train: &[String],
) -> Option<&'static str> {
    use carc_ir::{Op, SysFn};
    if !d.imports.is_empty() || !d.exports.is_empty() {
        return Some("the design uses DPI");
    }
    if !d.inline_c.is_empty() {
        return Some("the design uses inline C");
    }
    if opts.flag("vpi") || !d.systf.is_empty() {
        return Some("the design uses VPI/PLI");
    }
    let find = |di: Option<usize>, b: &carc_ir::Body| -> Option<&'static str> {
        let ok = |arg: Option<&carc_ir::Arg>| {
            confined_name(b, arg) || plusarg_name(d, di, b, arg, train)
        };
        b.values.iter().find_map(|v| match &v.op {
            Op::Dpi(..) | Op::DpiCall { .. } => Some("the design uses DPI"),
            Op::SysCall(f, args) => match f {
                SysFn::System => Some("the design runs $system"),
                // a write through a handle only reaches what a `$fopen` opened, and every `$fopen` is checked
                SysFn::Fopen if !ok(args.first()) => {
                    Some("the design opens files ($fopen) outside the training directory")
                }
                SysFn::WriteMem { .. } if !ok(args.first()) => Some(
                    "the design writes memory files ($writemem) outside the training directory",
                ),
                SysFn::DumpFile if !args.is_empty() && !ok(args.first()) => {
                    Some("the design dumps waveforms to a file outside the training directory")
                }
                SysFn::DumpVars { .. }
                | SysFn::DumpCtl(_)
                | SysFn::DumpPorts { .. }
                | SysFn::DumpPortsCtl { .. } => Some("the design dumps waveforms"),
                _ => None,
            },
            _ => None,
        })
    };
    d.defs
        .iter()
        .enumerate()
        .find_map(|(i, x)| x.bodies.iter().find_map(|b| find(Some(i), b)))
        .or_else(|| {
            d.packages
                .iter()
                .flat_map(|x| x.bodies.iter())
                .chain(d.classes.iter().flat_map(|x| x.bodies.iter()))
                .find_map(|b| find(None, b))
        })
}

/// A relative path that stays inside the current directory: non-empty, no leading `/` or `~`, no `..` component.
fn safe_path(name: &[u8]) -> bool {
    !name.is_empty()
        && !name.contains(&0)
        && name[0] != b'/'
        && name[0] != b'~'
        && !name.split(|c| *c == b'/').any(|c| c == b"..")
}

/// The value of a file-name operand that is a compile-time constant string (a literal, possibly under `FromBits`).
fn const_name(b: &carc_ir::Body, arg: Option<&carc_ir::Arg>) -> Option<Vec<u8>> {
    use carc_ir::{Arg, Const, Op, StrOp};
    let Some(Arg::Val(mut v)) = arg.cloned() else {
        return None;
    };
    // a string literal is a packed constant converted to `string`
    while let Op::Str(StrOp::FromBits, xs) = &b.values[v].op {
        match xs.as_slice() {
            [x] => v = *x,
            _ => return None,
        }
    }
    Some(match &b.values[v].op {
        Op::Const(Const::Str(s)) => s.as_bytes().to_vec(),
        Op::Const(Const::Bits(c)) => {
            if c.unknown.iter().any(|w| *w != 0) {
                return None;
            }
            // most significant byte first; leading NULs are padding
            let nbytes = (c.width as usize).div_ceil(8);
            let byte = |i: usize| (c.value.get(i / 8).copied().unwrap_or(0) >> (8 * (i % 8))) as u8;
            let v: Vec<u8> = (0..nbytes).rev().map(byte).collect();
            let first = v.iter().position(|x| *x != 0).unwrap_or(v.len());
            v[first..].to_vec()
        }
        _ => return None,
    })
}

/// True when the file-name operand `arg` of a system call is a compile-time constant string that names a file inside the
/// current directory ([`safe_path`]). The training run's current directory is its private scratch directory, so such a
/// name cannot reach anything of the user's. A runtime string is not provable here ([`plusarg_name`] handles one case).
fn confined_name(b: &carc_ir::Body, arg: Option<&carc_ir::Arg>) -> bool {
    const_name(b, arg).is_some_and(|n| safe_path(&n))
}

/// True when the file-name operand is a variable of definition `di` that is written ONLY by `$value$plusargs` (no other
/// write, alias or hierarchical reference, no initializer) and, for every plusarg the training arguments `train` offer to
/// it, the value is a [`safe_path`]. An absent plusarg leaves the variable unwritten, so nothing is ever opened with it.
/// Without training arguments (`train` empty) nothing is known and this is false.
fn plusarg_name(
    d: &carc_ir::Design,
    di: Option<usize>,
    b: &carc_ir::Body,
    arg: Option<&carc_ir::Arg>,
    train: &[String],
) -> bool {
    use carc_ir::{Arg, Idx, Op, Place, PortBinding, StrOp, SysFn, VarKind};
    let (Some(di), Some(Arg::Val(mut v))) = (di, arg.cloned()) else {
        return false;
    };
    if train.is_empty() {
        return false;
    }
    while let Op::Str(StrOp::FromBits, xs) = &b.values[v].op {
        match xs.as_slice() {
            [x] => v = *x,
            _ => return false,
        }
    }
    let Op::Read(Place::Var(var)) = &b.values[v].op else {
        return false;
    };
    let var = *var;
    let vd = &d.defs[carc_ir::id::<carc_ir::DefId>(di)].vars[var];
    if vd.init.is_some() || !matches!(vd.kind, VarKind::Variable { .. }) {
        return false;
    }
    if d.insts.iter().any(|i| {
        i.ports
            .iter()
            .any(|p| matches!(p, PortBinding::Alias { target, .. } if target.var == var))
    }) {
        return false;
    }
    // Can the hierarchical `path`, used by a body of definition `from` (`None`: a package or class), reach an instance
    // of definition `di`? Every instance of `from` is tried; a package or class body is answered conservatively.
    let reaches = |from: Option<usize>, path: &carc_ir::HierPath| -> bool {
        let Some(from) = from else { return true };
        d.insts.iter().enumerate().any(|(ii, inst)| {
            if inst.def.index() != from {
                return false;
            }
            let mut cur = carc_ir::id::<carc_ir::InstId>(ii);
            match path.root {
                carc_ir::HierRoot::Up(n) => {
                    for _ in 0..n {
                        match d.insts[cur].parent {
                            Some(p) => cur = p,
                            None => return false,
                        }
                    }
                }
                carc_ir::HierRoot::Top(t) => match d.tops.get(t as usize) {
                    Some(t) => cur = *t,
                    None => return false,
                },
            }
            for st in &path.steps {
                match d.insts[cur].children.get(*st as usize) {
                    Some(c) => cur = *c,
                    None => return false,
                }
            }
            d.insts[cur].def.index() == di
        })
    };
    // does `p` write (part of) the variable, here or through a hierarchical path?
    fn hits(
        p: &Place,
        here: bool,
        var: carc_ir::VarId,
        reaches: &dyn Fn(&carc_ir::HierPath) -> bool,
    ) -> bool {
        match p {
            Place::Var(x) => here && *x == var,
            Place::Hier(path, x) => *x == var && reaches(path),
            Place::Index(b, _) | Place::Slice(b, ..) | Place::Field(b, _) => {
                hits(b, here, var, reaches)
            }
            Place::Concat(ps) => ps.iter().any(|p| hits(p, here, var, reaches)),
            _ => false,
        }
    }
    let mut fmts: Vec<String> = vec![];
    let mut other = false;
    let mut scan = |from: Option<usize>, b: &carc_ir::Body| {
        let here = from == Some(di);
        let rc = |p: &carc_ir::HierPath| reaches(from, p);
        for val in b.values.iter() {
            match &val.op {
                Op::Write { place, .. } | Op::Agg { target: place, .. } => {
                    other |= hits(place, here, var, &rc)
                }
                Op::Call { args, .. } | Op::DpiCall { args, .. } => {
                    for a in args {
                        if let Arg::Place(p) = a {
                            other |= hits(p, here, var, &rc);
                        }
                    }
                }
                Op::SysCall(f, args) => {
                    for a in args {
                        let Arg::Place(p) = a else { continue };
                        match f {
                            SysFn::ValuePlusargs { fmt } if here && *p == Place::Var(var) => {
                                fmts.push(fmt.clone())
                            }
                            _ => other |= hits(p, here, var, &rc),
                        }
                    }
                }
                _ => {}
            }
        }
    };
    for (i, def) in d.defs.iter().enumerate() {
        def.bodies.iter().for_each(|b| scan(Some(i), b));
    }
    d.packages
        .iter()
        .flat_map(|x| x.bodies.iter())
        .chain(d.classes.iter().flat_map(|x| x.bodies.iter()))
        .for_each(|b| scan(None, b));
    if other || fmts.is_empty() {
        return false;
    }
    // How many bytes the variable keeps: a `string` all of them, a packed vector its rightmost width/8 bytes (a longer value is
    // truncated at the left, which could turn a relative name into an absolute or `..` one, so it is rejected instead).
    let max_len = match d.types.get(vd.ty) {
        carc_ir::Type::String => usize::MAX,
        _ => match d.types.bits_info(vd.ty) {
            Some(bi) => (bi.width / 8) as usize,
            None => return false,
        },
    };
    fmts.iter().all(|fmt| {
        // Only `<text without %>%s` is understood: the runtimes differ on `%0s`, `%%` and a second conversion (the native
        // kernel does not skip zero flags), so any other format is rejected.
        let Some(prefix) = fmt.strip_suffix("%s").filter(|p| !p.contains('%')) else {
            return false;
        };
        // an argument matches `+<prefix>...`; the native kernel also strips repeated `+`, so try both readings
        train.iter().filter(|a| a.starts_with('+')).all(|a| {
            [&a[1..], a.trim_start_matches('+')]
                .into_iter()
                .filter_map(|t| t.strip_prefix(prefix))
                .all(|val| val.len() <= max_len && safe_path(val.as_bytes()))
        })
    })
}

/// True when the design reads plusargs or memory files (`$value$plusargs`, `$test$plusargs`, `$readmemh/b`): its testbench needs
/// inputs, and a bare run without them shows the design idle (see [`run`]). A foreign module (`docs/design/foreign.md`) counts
/// too: its Rust code can read plusargs and files that no SV call shows (the carc-models PCIe shell requires `+PCIE4_HOST`, and
/// a training run without it stopped the model at once).
pub(crate) fn reads_inputs(d: &carc_ir::Design) -> bool {
    use carc_ir::{Op, SysFn};
    if d.imports
        .iter()
        .any(|i| carc_ir::foreign::reserved(i.name.as_str()).is_some())
    {
        return true;
    }
    let find = |b: &carc_ir::Body| {
        b.values.iter().any(|v| {
            matches!(
                &v.op,
                Op::SysCall(
                    SysFn::ValuePlusargs { .. } | SysFn::TestPlusargs | SysFn::ReadMem { .. },
                    _
                )
            )
        })
    };
    d.defs
        .iter()
        .flat_map(|x| x.bodies.iter())
        .chain(d.packages.iter().flat_map(|x| x.bodies.iter()))
        .chain(d.classes.iter().flat_map(|x| x.bodies.iter()))
        .any(find)
}

/// True when the design loads at least one memory file and every `$readmemh/b` names a constant relative file ([`safe_path`])
/// that exists in `dir`: a bare run of the testbench then executes whatever program those files hold (the workload the
/// user is about to run), not an idle design.
pub(crate) fn inputs_present(d: &carc_ir::Design, dir: &Path) -> bool {
    use carc_ir::{Op, SysFn};
    let mut any = false;
    let mut ok = true;
    let mut scan = |b: &carc_ir::Body| {
        for v in &b.values {
            if let Op::SysCall(SysFn::ReadMem { .. }, args) = &v.op {
                any = true;
                ok &= const_name(b, args.first()).is_some_and(|n| {
                    safe_path(&n) && std::str::from_utf8(&n).is_ok_and(|n| dir.join(n).is_file())
                });
            }
        }
    };
    d.defs
        .iter()
        .flat_map(|x| x.bodies.iter())
        .chain(d.packages.iter().flat_map(|x| x.bodies.iter()))
        .chain(d.classes.iter().flat_map(|x| x.bodies.iter()))
        .for_each(&mut scan);
    any && ok
}

/// Bytes of Rust source of the generated workspace.
pub(crate) fn source_bytes(ws: &Path) -> u64 {
    fn walk(dir: &Path, total: &mut u64) {
        let Ok(rd) = std::fs::read_dir(dir) else {
            return;
        };
        for e in rd.flatten() {
            let p = e.path();
            if p.is_dir() {
                if e.file_name() != "target" {
                    walk(&p, total);
                }
            } else if p.extension().is_some_and(|x| x == "rs")
                && let Ok(m) = e.metadata()
            {
                *total += m.len();
            }
        }
    }
    let mut t = 0;
    walk(&ws.join("c"), &mut t);
    t
}

/// `llvm-profdata`: `$CARC_LLVM_PROFDATA`, the `llvm-tools` component of the active toolchain, then `PATH`.
pub(crate) fn find_profdata() -> Option<PathBuf> {
    if let Some(p) = std::env::var_os("CARC_LLVM_PROFDATA").filter(|v| !v.is_empty()) {
        let p = PathBuf::from(p);
        return p.is_file().then_some(p);
    }
    let rustc = std::env::var("RUSTC").unwrap_or_else(|_| "rustc".into());
    // With `CARC_RUSTC_TOOLCHAIN` the profile is written by that toolchain's LLVM: only its own `llvm-profdata` (the
    // `llvm-tools` component of the toolchain) reads the raw format (nightly-2026-11-17 writes version 11; LLVM 22's tool reads 10).
    let mut sr = Command::new(&rustc);
    carc_codegen_native::apply_toolchain(&mut sr);
    let sysroot = sr
        .args(["--print", "sysroot"])
        .output()
        .ok()
        .filter(|o| o.status.success())
        .map(|o| PathBuf::from(String::from_utf8_lossy(&o.stdout).trim()));
    let mut hc = Command::new(&rustc);
    carc_codegen_native::apply_toolchain(&mut hc);
    let host = hc.arg("-vV").output().ok().and_then(|o| {
        String::from_utf8_lossy(&o.stdout)
            .lines()
            .find_map(|l| l.strip_prefix("host: ").map(str::to_owned))
    });
    if let (Some(root), Some(host)) = (sysroot, host) {
        let p = root
            .join("lib/rustlib")
            .join(host)
            .join("bin/llvm-profdata");
        if p.is_file() {
            return Some(p);
        }
    }
    if carc_codegen_native::rustc_toolchain().is_some() {
        return None; // a `llvm-profdata` of another LLVM cannot be trusted with this toolchain's raw profile
    }
    let path = std::env::var_os("PATH")?;
    for dir in std::env::split_paths(&path) {
        let p = dir.join("llvm-profdata");
        if p.is_file() {
            return Some(p);
        }
    }
    None
}

/// The directory beside `target` that holds the instrumented build and the profile (`<target>-selfpgo`).
fn side_dir(target: &Path) -> PathBuf {
    let mut n = target.file_name().unwrap_or_default().to_os_string();
    n.push("-selfpgo");
    target.with_file_name(n)
}

/// Largest file and total size copied into the training directory.
const COPY_FILE_MAX: u64 = 64 << 20;
const COPY_TOTAL_MAX: u64 = 256 << 20;

/// A fresh private working directory for the training run. The regular files of the current directory (a program image
/// or memory file the testbench reads by a relative name) are COPIED into it, so nothing the model does reaches the
/// user's files; sub-directories, the output directory and anything over the size caps are not copied.
fn scratch_cwd(dir: &Path, skip: &Path) -> std::io::Result<PathBuf> {
    use std::os::unix::fs::DirBuilderExt;
    let cwd = dir.join("run");
    std::fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(&cwd)?;
    let mut total = 0;
    if let Ok(here) = std::env::current_dir()
        && let Ok(rd) = std::fs::read_dir(&here)
    {
        for e in rd.flatten() {
            let p = e.path();
            // `metadata` follows links: a link to a regular file is copied as that file
            let Ok(m) = std::fs::metadata(&p) else {
                continue;
            };
            if !m.is_file()
                || m.len() > COPY_FILE_MAX
                || total + m.len() > COPY_TOTAL_MAX
                || std::fs::canonicalize(&p).is_ok_and(|c| c.starts_with(skip))
            {
                continue;
            }
            if std::fs::copy(&p, cwd.join(e.file_name())).is_ok() {
                total += m.len();
            }
        }
    }
    Ok(cwd)
}

/// `carcilator_rt::selfprofile::CUT_EXIT`: the exit status of a run that the watchdog stopped.
const CUT_EXIT: i32 = 91;

/// Run the instrumented model `exe` for the plan's budget in the private directory `cwd`, with the raw profiles going to
/// `raw`. The child gets a minimal environment (`PATH`, `HOME` = `cwd`, the profile file and the budget), no stdin, its
/// output discarded, a cap on the size of any file it writes (`ulimit -f`, 4 GB) and a hard wall-time limit.
fn train(
    exe: &Path,
    plan: &Plan,
    cwd: &Path,
    raw: &Path,
) -> Result<(Duration, bool, Vec<u8>), String> {
    let mut cmd = Command::new("/bin/sh");
    if plan.sandbox {
        // the scratch (also the working directory) and raw-profile directories are the only writable places (absolute: the hook runs after `fork`)
        let abs = |p: &Path| std::fs::canonicalize(p).map_err(|e| format!("{}: {e}", p.display()));
        let (cwd, raw) = (abs(cwd)?, abs(raw)?);
        // the executable's directory stays visible (read-only) even when the build lives under /tmp, which is hidden
        let exe_dir = exe.parent().map(abs).transpose()?;
        let ro: Vec<&Path> = exe_dir.iter().map(|p| p.as_path()).collect();
        crate::sandbox::confine(&mut cmd, &[&cwd, &raw], &ro)
            .map_err(|e| format!("cannot set up the training sandbox: {e}"))?;
    }
    let mut child = cmd
        .arg("-c")
        .arg("ulimit -f 4194304 2>/dev/null; exec \"$0\" \"$@\" 2>&1")
        .arg(exe)
        .args(&plan.args)
        .current_dir(cwd)
        .env_clear()
        .env(
            "PATH",
            std::env::var_os("PATH").unwrap_or_else(|| "/usr/bin:/bin".into()),
        )
        .env("HOME", cwd)
        .env("CARC_SELF_PROFILE_SECS", plan.secs.to_string())
        .env("LLVM_PROFILE_FILE", raw.join("p-%p.profraw"))
        // the X-residency recording of the run (`docs/spikes/v10-xres.md`), next to the raw profiles (writable in the sandbox)
        .env("CARC_XRES_OUT", raw.join(XRES_FILE))
        // a tiered model writes how many static evaluations ran in each tier (lane v10-hotsel: the flow leaves tier S out when it never ran)
        .env("CARC_TIER_STATS_OUT", raw.join(TIER_FILE))
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| {
            let how = if plan.sandbox {
                " inside the sandbox"
            } else {
                ""
            };
            format!("cannot run the instrumented model{how}: {e}")
        })?;
    // the head of the run's output (stdout and stderr), for [`outputs_disagree`]; the rest is read and dropped. The reader
    // sends its buffer over a channel and the waiter gives up after a short grace period, so a grandchild that keeps the pipe
    // open cannot hold the build past the hard limit
    let (tx, rx) = std::sync::mpsc::channel::<Vec<u8>>();
    if let Some(mut o) = child.stdout.take() {
        std::thread::spawn(move || {
            use std::io::Read;
            let mut head = Vec::new();
            let mut buf = [0u8; 8192];
            while let Ok(n) = o.read(&mut buf) {
                if n == 0 {
                    break;
                }
                let room = OUT_HEAD.saturating_sub(head.len());
                head.extend_from_slice(&buf[..n.min(room)]);
            }
            let _ = tx.send(head);
        });
    }
    let head = move || rx.recv_timeout(Duration::from_secs(5)).unwrap_or_default();
    let t0 = Instant::now();
    let hard = Duration::from_secs_f64(plan.secs + 30.0);
    loop {
        match child.try_wait() {
            Ok(Some(st)) => {
                // any exit status that left a profile is fine (`$fatal` and non-zero `$finish` codes still run the profile writer)
                return if st.code().is_some() {
                    Ok((t0.elapsed(), st.code() == Some(CUT_EXIT), head()))
                } else {
                    // the model's last line says why (a Rust panic aborts, and inside the sandbox the model is PID 1 of its
                    // namespace, which ignores SIGABRT: the abort ends as SIGSEGV, so the signal alone misleads)
                    let out = head();
                    let last = String::from_utf8_lossy(&out)
                        .lines()
                        .rev()
                        .find(|l| {
                            !l.trim().is_empty() && !l.starts_with("note: run with `RUST_BACKTRACE")
                        })
                        .map(|l| format!("; its last output: {}", l.trim()))
                        .unwrap_or_default();
                    Err(format!("the training run died on a signal ({st}){last}"))
                };
            }
            Ok(None) if t0.elapsed() > hard => {
                let _ = child.kill();
                let _ = child.wait();
                drop(head);
                return Err("the training run did not stop".to_string());
            }
            Ok(None) => std::thread::sleep(Duration::from_millis(50)),
            Err(e) => return Err(format!("waiting for the training run: {e}")),
        }
    }
}

/// How much of a training run's output is kept for the comparison of the passes.
const OUT_HEAD: usize = 1 << 20;

/// Lane v10-twinreg: do the outputs of two training runs of the same design and arguments disagree? The runs are deterministic, so one
/// may be a prefix of the other (a run the watchdog cut) but must not differ in the part both have. A recorder revision of lane
/// v10-hotsel mis-simulated BlackParrot (assertion failures, `hello` never finished) and the X region of that run made the tiered model
/// 5.7x slower; the output was discarded, so nothing noticed.
///
/// Lane v10-c906rec: the profile runtime's own stderr lines (`LLVM Profile Warning: Unable to track new values: Running out of static
/// counters`, printed by the instrumented tiered C906 model at exit) are not the design's output and are dropped first: they made
/// every C906 tiered build fall back to the plain model although both runs simulated the same thing.
fn outputs_disagree(a: &[u8], b: &[u8]) -> bool {
    let strip = |x: &[u8]| -> Vec<u8> {
        let mut out = Vec::with_capacity(x.len());
        for l in x.split_inclusive(|c| *c == b'\n') {
            if !l.starts_with(b"LLVM Profile ") {
                out.extend_from_slice(l);
            }
        }
        out
    };
    let (a, b) = (strip(a), strip(b));
    let n = a.len().min(b.len());
    a[..n] != b[..n]
}

/// The raw profiles of `raw`, sorted (the merge order is fixed).
fn raw_files(raw: &Path) -> Vec<PathBuf> {
    let mut v: Vec<PathBuf> = std::fs::read_dir(raw)
        .map(|rd| {
            rd.flatten()
                .map(|e| e.path())
                .filter(|p| p.extension().is_some_and(|x| x == "profraw"))
                .filter(|p| std::fs::metadata(p).is_ok_and(|m| m.len() > 0))
                .collect()
        })
        .unwrap_or_default();
    v.sort();
    v
}

/// `cargo build` of the generated workspace into a target directory with an optional profile step.
pub(crate) type BuildFn<'a> = dyn Fn(&Path, Option<&Step>) -> Result<PathBuf, String> + 'a;

/// Generates the workspace again (the generator already holds the X region: `carc_codegen_native::set_xregion`).
pub(crate) type RegenFn<'a> = dyn Fn() -> Result<(), String> + 'a;

/// The X-residency recording of the training run (`docs/spikes/v10-xres.md`): read it, say how big the region is, keep a
/// copy for `CARC_XRES_SAVE=<file>`. `None` when the run wrote none (an old runtime, a design with no four-state variable).
fn read_xres(raw: &Path, verbose: bool) -> Option<carc_codegen_native::XRegion> {
    let f = raw.join(XRES_FILE);
    let x = carc_codegen_native::XRegion::load(&f).ok()?;
    if let Some(to) = std::env::var_os("CARC_XRES_SAVE").filter(|v| !v.is_empty()) {
        let _ = std::fs::copy(&f, to);
    }
    // `CARC_XRES_STOP=1` (measurement only, lane v10-hotsel): the recording is all a census needs; leave before the tiered builds
    if std::env::var_os("CARC_XRES_STOP").is_some_and(|v| !v.is_empty() && v != "0") {
        std::process::exit(0);
    }
    if verbose {
        let n = x.vars.values().filter(|e| e.flags & 1 != 0).count();
        eprintln!(
            "%Info: carcilator: self-profile: x region {} of {} four-state variable(s) ({} samples)",
            n,
            x.vars.len(),
            x.header.samples
        );
    }
    Some(x)
}

/// `CARC_BUILD_PHASES=1`: one `%Info: carcilator: phase <name>: wall .. s, cpu .. s` line per step of the build (the CPU is the
/// children's user+sys from `getrusage`, plus this process's own for the steps it runs itself; builds are sequential, so a
/// delta is the step's).
struct Phases {
    on: bool,
    wall: Instant,
    cpu: f64,
}

impl Phases {
    fn new() -> Self {
        let on = std::env::var_os("CARC_BUILD_PHASES").is_some_and(|v| !v.is_empty());
        let cpu = Self::cpu_now();
        if on {
            eprintln!(
                "%Info: carcilator: phase front-end+generation: cpu {cpu:.1} s (this process, before any build)"
            );
        }
        Phases {
            on,
            wall: Instant::now(),
            cpu,
        }
    }

    fn cpu_now() -> f64 {
        let mut total = 0.0;
        for who in [libc::RUSAGE_SELF, libc::RUSAGE_CHILDREN] {
            // SAFETY: `getrusage` fills the zeroed struct it is given.
            let mut ru: libc::rusage = unsafe { std::mem::zeroed() };
            if unsafe { libc::getrusage(who, &mut ru) } == 0 {
                let tv = |t: libc::timeval| t.tv_sec as f64 + t.tv_usec as f64 * 1e-6;
                total += tv(ru.ru_utime) + tv(ru.ru_stime);
            }
        }
        total
    }

    fn lap(&mut self, name: &str) {
        let (w, c) = (self.wall.elapsed().as_secs_f64(), Self::cpu_now());
        if self.on {
            eprintln!(
                "%Info: carcilator: phase {name}: wall {w:.1} s, cpu {:.1} s",
                c - self.cpu
            );
        }
        self.wall = Instant::now();
        self.cpu = c;
    }
}

/// The line of cargo's failure text worth showing in the one-line skip message: the first `error` line (the first line of the text is
/// only "cargo build of generated crate .. failed:").
fn first_error_line(e: &str) -> String {
    e.lines()
        .find(|l| l.starts_with("error"))
        .or_else(|| e.lines().next())
        .unwrap_or("")
        .to_owned()
}

/// The whole self-profile: instrumented build, training run, merge, profile build. `build` runs `cargo build` of the
/// generated workspace into the given target directory with the given step (`None` = the normal build).
/// `Ok(Some(exe))` is the profile-guided executable, `Ok(None)` a fallback after the message printed here.
pub(crate) fn run(
    plan: &Plan,
    target: &Path,
    build: &BuildFn,
    regen: &RegenFn,
    verbose: bool,
) -> Option<PathBuf> {
    let skip = |why: String| {
        eprintln!("%Info: carcilator: self-profile skipped ({why}); using the normal build");
        None
    };
    let Some(profdata) = find_profdata() else {
        // a missing tool costs the whole speedup without anything failing: say so as a warning, naming the toolchain
        // the model is built with (rustup's choice in the build directory, not necessarily carcilator's own)
        eprintln!(
            "%Warning: carcilator: self-profile skipped: no llvm-profdata for the toolchain that builds the model; \
             run `rustup component add llvm-tools` (or set CARC_LLVM_PROFDATA) for a faster model; using the normal build"
        );
        return None;
    };
    let side = side_dir(target);
    let _ = std::fs::remove_dir_all(&side);
    let raw = side.join("raw");
    if let Err(e) = std::fs::create_dir_all(&raw) {
        return skip(format!("cannot create {}: {e}", raw.display()));
    }
    // `CARC_SELF_PROFILE_KEEP=1` leaves the side directory (instrumented build, `run/` scratch, raw profiles) for inspection
    let keep = std::env::var_os("CARC_SELF_PROFILE_KEEP").is_some_and(|v| !v.is_empty());
    let done = |r: Option<PathBuf>| {
        if !keep {
            let _ = std::fs::remove_dir_all(&side);
        }
        r
    };
    let t0 = Instant::now();
    let mut ph = Phases::new();
    // The two builds share one target directory when some crates take no profile (`pgo_plain_crates`): they have the same flags and
    // sources in both and are compiled once. Otherwise (every crate takes the profile) the instrumented build stays apart.
    let gen_target = if carc_codegen_native::pgo_plain_crates(&plan.workspace).is_empty() {
        side.join("target")
    } else {
        target.to_path_buf()
    };
    // `CARC_TIERS=auto`: the instrumented build of the NORMAL source records the X region and the profile; the source is then
    // regenerated WITH tier S before the profile-use build (tier-G functions keep their profile, the tier-S twins have none).
    // `CARC_TIERS=auto2`: the regenerated source gets its own instrumented build and training run, so the profile covers tier S too
    // (docs/spikes/v10-m4.md).
    let auto = carc_codegen_native::tiers_auto_mode();
    let mut tiered = false;
    // leave tier S out again after a failure: the fallback `cargo build` then builds the plain source
    let untier = |tiered: bool| {
        if tiered {
            carc_codegen_native::set_tiers_auto(false);
            carc_codegen_native::set_xregion(None);
            let _ = regen();
        }
    };
    let mut t_gen;
    let mut ran;
    let mut files;
    let mut cwd_dir = side.clone();
    let mut raw = raw;
    let mut pass = 0;
    let mut pass0_out: Option<Vec<u8>> = None;
    loop {
        let record_only = auto == Some(3) && pass == 0;
        let step = if record_only {
            Step::Record
        } else {
            Step::Generate(raw.clone())
        };
        // the instrumented model without the cold section too: the profile-use build drops it anyway, and in a giant design the
        // instrumented code in `.carc_cold` lies more than 2 GB from what it references (NVDLA four-state: `R_X86_64_PC32 out of
        // range`, so the model lost its profile and its tiers: gnet 570 s instead of ~155 s; v11 analysis section 33)
        let unmarked = carc_codegen_native::drop_cold_section_for_pgo(&plan.workspace);
        let built = build(&gen_target, Some(&step));
        carc_codegen_native::restore_cold_section(&unmarked);
        let exe = match built {
            Ok(p) => p,
            Err(e) => {
                let first = first_error_line(&e);
                // the whole compiler output, for `CARC_SELF_PROFILE_KEEP=1` (the message keeps only its first error line)
                let _ = std::fs::write(side.join("build.err"), &e);
                // (and beside the side directory, which is removed unless kept: the last failure stays readable)
                let mut beside = side.clone().into_os_string();
                beside.push(".build.err");
                let _ = std::fs::write(beside, &e);
                untier(tiered);
                let r = skip(format!("the instrumented build failed: {first}"));
                return done(r);
            }
        };
        t_gen = t0.elapsed();
        ph.lap("instrumented-build");
        let cwd = match scratch_cwd(&cwd_dir, target) {
            Ok(c) => c,
            Err(e) => {
                untier(tiered);
                return done(skip(format!("cannot create the training directory: {e}")));
            }
        };
        let (r, cut, out) = match train(&exe, plan, &cwd, &raw) {
            Ok(t) => t,
            Err(e) => {
                untier(tiered);
                return done(skip(e));
            }
        };
        ran = r;
        // the recording run (pass 0) is the reference for the tiered run (pass 1)
        let disagree = match (pass, &pass0_out) {
            (0, _) => {
                pass0_out = Some(out);
                false
            }
            (1, Some(first)) => {
                let d = outputs_disagree(first, &out);
                if d {
                    // say where (lane v10-c906rec): the first differing line of each run
                    let (a, b) = (
                        String::from_utf8_lossy(first),
                        String::from_utf8_lossy(&out),
                    );
                    let cut = |l: &str| l.chars().take(160).collect::<String>();
                    if let Some((x, y)) = a.lines().zip(b.lines()).find(|(x, y)| x != y) {
                        eprintln!(
                            "%Info: carcilator: self-profile: first differing line: recording run {:?}, tiered run {:?}",
                            cut(x),
                            cut(y)
                        );
                    }
                }
                d
            }
            _ => false,
        };
        // A bare run (no `--self-profile-args`, input files absent) that is still going when the budget ends is a testbench that waits for inputs
        // it was not given or runs a workload of its own choosing: its profile marks the code of the real workloads cold
        // (VeeR-EH2: +74 % cycles, C906 +2 %), so it is not used. A testbench that finishes by itself is a complete run.
        if cut && plan.args.is_empty() && !plan.inputs {
            untier(tiered);
            return done(skip(format!(
                "the training run without --self-profile-args was still running after {:.0} s, so its profile would not say what the design does; pass --self-profile-args with a short workload (its plusargs, its input files in the current directory)",
                plan.secs
            )));
        }
        ph.lap("training-run");
        files = raw_files(&raw);
        if files.is_empty() && !record_only {
            untier(tiered);
            return done(skip(
                "the training run left no profile (the model did not exit normally)".into(),
            ));
        }
        // the X region of the training run (`docs/spikes/v10-xres.md`): `CARC_XRES_REGEN=1` regenerates the source from it
        // before the profile build, `CARC_TIERS=auto|auto2` does so with tier S switched on
        if pass == 0
            && (auto.is_some()
                || std::env::var_os("CARC_XRES_REGEN").is_some_and(|v| !v.is_empty()))
        {
            // (no X region, a design with no four-state state or none the run saw: no tier S, but the instrumented build below
            // still profiles the source, so the build keeps its profile as in the plain flow)
            if let Some(x) = read_xres(&raw, verbose) {
                carc_codegen_native::set_xregion(Some(x));
                if auto.is_some() {
                    carc_codegen_native::set_tiers_auto(true);
                    tiered = true;
                }
                let r = regen();
                if auto.is_none() {
                    carc_codegen_native::set_xregion(None);
                }
                if let Err(e) = r {
                    untier(tiered);
                    return done(skip(format!("regenerating from the X region failed: {e}")));
                }
            }
            ph.lap("regenerate");
            if auto >= Some(2) {
                // second instrumented build + training run of the tiered source, profile in a fresh directory
                let raw2 = side.join("raw2");
                if let Err(e) = std::fs::create_dir_all(&raw2) {
                    untier(tiered);
                    return done(skip(format!("cannot create {}: {e}", raw2.display())));
                }
                raw = raw2;
                cwd_dir = side.join("t2");
                let _ = std::fs::create_dir_all(&cwd_dir);
                pass = 1;
                continue;
            }
        }
        // Lane v10-hotsel: the tiered training run (`auto2`/`auto`) stayed in tier G for most of its evaluations (X in a cold variable
        // from the start, or tier S left and never entered again): the tiered model would pay its overheads for nothing. Generate the
        // plain source again and train it (one more instrumented build, the cost of the default flow).
        if pass == 1 && tiered && disagree {
            // Lane v10-twinreg: the recording run and the tiered run printed different things, so one of the two models mis-simulates and
            // the X region (or the tiered code) cannot be trusted. Nothing is kept (`CARC_TIER_KEEP` does not override): the plain model
            // is trained and built.
            eprintln!(
                "%Warning: carcilator: self-profile: the recording run and the tiered run of the training simulation printed different output; building the plain model (the X region is not used)"
            );
            untier(true);
            tiered = false;
            let raw3 = side.join("raw3");
            if std::fs::create_dir_all(&raw3).is_err() {
                return done(skip(format!("cannot create {}", raw3.display())));
            }
            raw = raw3;
            cwd_dir = side.join("t3");
            let _ = std::fs::create_dir_all(&cwd_dir);
            pass = 2;
            continue;
        }
        if pass == 1
            && tiered
            && !std::env::var_os("CARC_TIER_KEEP").is_some_and(|v| !v.is_empty() && v != "0")
        {
            let min_pct = std::env::var("CARC_TIER_MIN_S")
                .ok()
                .and_then(|v| v.parse().ok())
                .unwrap_or(TIER_MIN_S_PCT);
            let rep = std::fs::read_to_string(raw.join(TIER_FILE)).unwrap_or_default();
            if verbose {
                eprintln!(
                    "%Info: carcilator: self-profile: tier report of the training run: {}",
                    rep.trim()
                );
            }
            if tier_s_unused(&rep, min_pct) == Some(true) {
                if verbose {
                    eprintln!(
                        "%Info: carcilator: self-profile: tier S ran in under {min_pct} % of the training run's evaluations ({}); building the plain model",
                        rep.trim()
                    );
                }
                untier(true);
                tiered = false;
                let raw3 = side.join("raw3");
                if std::fs::create_dir_all(&raw3).is_err() {
                    return done(skip(format!("cannot create {}", raw3.display())));
                }
                raw = raw3;
                cwd_dir = side.join("t3");
                let _ = std::fs::create_dir_all(&cwd_dir);
                pass = 2;
                continue;
            }
        }
        break;
    }
    let merged = side.join("model.profdata");
    let out = Command::new(&profdata)
        .arg("merge")
        .arg("-o")
        .arg(&merged)
        .args(&files)
        .output();
    match out {
        Ok(o) if o.status.success() && merged.is_file() => {}
        Ok(o) => {
            let msg = String::from_utf8_lossy(&o.stderr);
            let first = msg.lines().next().unwrap_or("").to_owned();
            untier(tiered);
            return done(skip(format!("llvm-profdata merge failed: {first}")));
        }
        Err(e) => {
            untier(tiered);
            return done(skip(format!("cannot run {}: {e}", profdata.display())));
        }
    }
    let t_merge = t0.elapsed();
    ph.lap("profile-merge");
    let unmarked = carc_codegen_native::drop_cold_section_for_pgo(&plan.workspace);
    let built = match build(target, Some(&Step::Use(merged.clone()))) {
        Ok(p) => p,
        Err(e) => {
            carc_codegen_native::restore_cold_section(&unmarked);
            let first = first_error_line(&e);
            untier(tiered);
            return done(skip(format!("the profile-guided build failed: {first}")));
        }
    };
    ph.lap("profile-use-build");
    if verbose {
        eprintln!(
            "%Info: carcilator: self-profile: instrumented build {:.1}s, training {:.1}s ({} profile file(s)), merge+profile build {:.1}s",
            t_gen.as_secs_f64(),
            ran.as_secs_f64(),
            files.len(),
            (t0.elapsed() - t_merge).as_secs_f64()
        );
    }
    // the executable lives in the real target directory, which is not removed
    done(Some(built))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn training_outputs_may_differ_only_beyond_the_shorter_one() {
        assert!(
            !outputs_disagree(b"a\nb\n", b"a\nb\nc\n"),
            "a cut run is a prefix"
        );
        assert!(!outputs_disagree(b"", b"anything"));
        // the profile runtime's warnings are not output
        assert!(!outputs_disagree(
            b"a\nb\n",
            b"LLVM Profile Warning: Unable to track new values\na\nb\n"
        ));
        assert!(outputs_disagree(b"a\nb\n", b"a\nX\nc\n"));
        assert!(outputs_disagree(b"%Error: assertion\n", b"[PASS]\n"));
    }

    #[test]
    fn a_tier_report_with_little_time_in_tier_s_is_unused() {
        assert_eq!(tier_s_unused("tier 1 1 900 100", 50), Some(true));
        assert_eq!(tier_s_unused("tier 1 0 100 900", 50), Some(false));
        assert_eq!(tier_s_unused("tier 0 0 500 500", 50), Some(false));
        assert_eq!(tier_s_unused("tier 0 0 0 0", 50), None);
        assert_eq!(tier_s_unused("", 50), None);
        assert_eq!(tier_s_unused("tier x", 50), None);
    }

    #[test]
    fn step_flags_are_rustc_profile_flags() {
        assert_eq!(
            Step::Generate("/r".into()).flags(),
            "-C profile-generate=/r -C no-vectorize-slp -C no-vectorize-loops -C llvm-args=-inline-threshold=0"
        );
        assert_eq!(
            Step::Use("/m.profdata".into()).flags(),
            "-C profile-use=/m.profdata -C llvm-args=-pgo-warn-missing-function=false"
        );
    }

    #[test]
    fn the_side_directory_is_a_sibling_of_the_target() {
        assert_eq!(
            side_dir(Path::new("/t/slot3")),
            PathBuf::from("/t/slot3-selfpgo")
        );
    }
}
