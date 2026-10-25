// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Reference Verilator build (`ref-verilator`) and tree-dump driver (`dump-ref`).
//!
//! The pristine checkout `/root/verilator-og-reference` is never touched: it is
//! copied with `cp -a` to `/mnt/bulk/carc-ref/src` and built there.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};

pub const ORIGINAL: &str = "/root/verilator-og-reference";
pub const REF_ROOT: &str = "/mnt/bulk/carc-ref";

pub fn ref_bin() -> PathBuf {
    Path::new(REF_ROOT).join("install/bin/verilator")
}

fn sh(dir: &Path, script: &str) -> bool {
    eprintln!("+ ({}) {script}", dir.display());
    Command::new("bash")
        .arg("-c")
        .arg(script)
        .current_dir(dir)
        .status()
        .is_ok_and(|s| s.success())
}

fn original_commit() -> Result<String, String> {
    let out = Command::new("git")
        .args(["-C", ORIGINAL, "rev-parse", "HEAD"])
        .output()
        .map_err(|e| format!("git: {e}"))?;
    if !out.status.success() {
        return Err("git rev-parse failed in the reference checkout".into());
    }
    Ok(String::from_utf8_lossy(&out.stdout).trim().to_string())
}

/// True when the install exists and `COMMIT` matches `commit`.
pub fn up_to_date(root: &Path, commit: &str) -> bool {
    root.join("install/bin/verilator").exists()
        && fs::read_to_string(root.join("COMMIT")).is_ok_and(|c| c.trim() == commit)
}

pub fn ref_verilator() -> ExitCode {
    let commit = match original_commit() {
        Ok(c) => c,
        Err(e) => {
            eprintln!("ref-verilator: {e}");
            return ExitCode::FAILURE;
        }
    };
    let root = Path::new(REF_ROOT);
    if up_to_date(root, &commit) {
        println!("{} (up to date, {commit})", ref_bin().display());
        return ExitCode::SUCCESS;
    }
    let src = root.join("src");
    if let Err(e) = fs::create_dir_all(root) {
        eprintln!("ref-verilator: mkdir {REF_ROOT}: {e}");
        return ExitCode::FAILURE;
    }
    let _ = fs::remove_file(root.join("COMMIT"));
    if src.exists() && fs::remove_dir_all(&src).is_err() {
        eprintln!("ref-verilator: cannot clear {}", src.display());
        return ExitCode::FAILURE;
    }
    // help2man is not installed here and man pages are not needed: blank
    // VL_INST_MAN_FILES so neither `all_nomsg` nor `install` builds them.
    let steps = [
        format!("cp -a {ORIGINAL} {}", src.display()),
        "nice autoconf".to_string(),
        format!("nice ./configure --prefix={REF_ROOT}/install"),
        "nice make -j24 all_nomsg VL_INST_MAN_FILES=".to_string(),
        "nice make install VL_INST_MAN_FILES=".to_string(),
    ];
    for step in &steps {
        let dir = if step.starts_with("cp ") { root } else { &src };
        if !sh(dir, step) {
            eprintln!("ref-verilator: step failed: {step}");
            return ExitCode::FAILURE;
        }
    }
    if let Err(e) = fs::write(root.join("COMMIT"), format!("{commit}\n")) {
        eprintln!("ref-verilator: write COMMIT: {e}");
        return ExitCode::FAILURE;
    }
    println!("{}", ref_bin().display());
    ExitCode::SUCCESS
}

/// Dump stage name (the `<stage>` of `V<top>_NN_<stage>.tree`) to the
/// Verilator call that writes it (`V3Global::dumpCheckGlobalTree`), in
/// pipeline order. Some stages occur several times (`const`, `life`, ...).
/// Mirrors `Verilator.cpp:process()` at the reference commit.
pub const STAGES: &[(&str, &str)] = &[
    ("cells", "V3Global.cpp:154 (readFiles; level 9 only)"),
    ("cellsort", "V3LinkLevel.cpp:91 (modSortByLevel)"),
    ("linkparse", "V3LinkParse.cpp:1673"),
    ("prelinkdot", "V3LinkDot.cpp:6792 (linkDotPrimary pre-pass)"),
    ("prelinkdot-find", "V3LinkDot.cpp:6792"),
    ("prelinkdot-findiface", "V3LinkDot.cpp:6792"),
    ("prelinkdot-param", "V3LinkDot.cpp:6792"),
    ("prelinkdot-scoped", "V3LinkDot.cpp:6792 (after V3Scope)"),
    (
        "linkdot",
        "V3LinkDot.cpp:6832/6844 (linkDotPrimary, linkDotScope)",
    ),
    ("linkresolve", "V3LinkResolve.cpp:512"),
    ("linklvalue", "V3LinkLValue.cpp:392"),
    ("linkjump", "V3LinkJump.cpp:665"),
    ("linkinc", "V3LinkInc.cpp:317"),
    ("param-predel", "V3Param.cpp:3935 (level 9 only)"),
    ("param", "V3Param.cpp:3988"),
    ("linkdotparam", "V3LinkDot.cpp:6838"),
    ("linkwith", "V3LinkWith.cpp:148"),
    ("deadModules", "V3Dead.cpp:872 (deadifyModules)"),
    ("udp", "V3Udp.cpp:264"),
    ("width", "V3Width.cpp:11399 (V3Width::width)"),
    (
        "widthcommit",
        "V3WidthCommit.cpp:646 (V3WidthCommit::widthCommit)",
    ),
    ("wraptop", "V3LinkLevel.cpp:210 (wrapTop/nonWrapTop)"),
    ("coverage", "V3Coverage.cpp:1168"),
    ("coveragefunc", "V3Covergroup.cpp:4641"),
    ("randsequence", "V3RandSequence.cpp:652"),
    ("randomize", "V3Randomize.cpp:7209"),
    (
        "const",
        "V3Const.cpp:4829/4862/4872 (constifyAll/Live/Lint; many)",
    ),
    ("assertseqevent", "V3Assert.cpp:155 (lowerSequenceEvents)"),
    ("assertnfa", "V3AssertNfa.cpp:3625"),
    ("assertpre", "V3AssertPre.cpp:1920"),
    ("assert", "V3Assert.cpp:1504"),
    ("fork_dynscope", "V3Fork.cpp:783"),
    ("fork_tasks", "V3Fork.cpp:789"),
    ("begin", "V3Begin.cpp:497 (debeginAll)"),
    ("tristate", "V3Tristate.cpp:2590"),
    ("lift_expr", "V3LiftExpr.cpp:541"),
    ("unknown", "V3Unknown.cpp:564"),
    ("interface", "V3Interface.cpp:96"),
    ("deadDtypes", "V3Dead.cpp:878"),
    ("inst", "V3Inst.cpp:401"),
    ("scope", "V3Scope.cpp:433"),
    ("fsm-detect", "V3FsmDetect.cpp:2533"),
    ("inline", "V3Inline.cpp:754"),
    ("class", "V3Class.cpp:291"),
    ("deadDtypesScoped", "V3Dead.cpp:884"),
    ("case", "V3Case.cpp:1293"),
    ("task", "V3Task.cpp:2580"),
    ("name", "V3Name.cpp:179"),
    ("unroll", "V3Unroll.cpp:641"),
    ("slice", "V3Slice.cpp:322"),
    ("active", "V3Active.cpp:833"),
    ("decompose", "V3Decompose.cpp:1406"),
    ("bitblast", "V3BitBlast.cpp:498"),
    ("life", "V3Life.cpp:526 (twice: pre-sched and post-clock)"),
    ("table", "V3Table.cpp:425"),
    ("split", "V3Split.cpp:466"),
    ("tracedecl", "V3TraceDecl.cpp:1036"),
    ("force", "V3Force.cpp:1581"),
    ("assign-deassign", "V3Force.cpp:1620"),
    ("dfg-optimize", "V3DfgOptimizer.cpp:215"),
    ("gate", "V3Gate.cpp:1344"),
    ("coveragejoin", "V3CoverageJoin.cpp:120"),
    ("deadAllScoped", "V3Dead.cpp:896"),
    ("reorder", "V3Reorder.cpp:551"),
    ("timing", "V3Timing.cpp:1577"),
    ("delayed", "V3Delayed.cpp:1477"),
    ("activetop", "V3ActiveTop.cpp:153"),
    ("sampled", "V3Sampled.cpp:140"),
    ("sched", "V3Sched.cpp:1048"),
    ("sched_vif", "V3SchedVirtIface.cpp:177"),
    ("transform_forks", "V3SchedTiming.cpp:579"),
    ("clock", "V3Clock.cpp:112"),
    ("life_post", "V3LifePost.cpp:363"),
    ("trace", "V3Trace.cpp:1344"),
    ("deepblock", "V3DepthBlock.cpp:120"),
    ("localize", "V3Localize.cpp:244"),
    ("descope", "V3Descope.cpp:317"),
    ("combine", "V3Combine.cpp:239"),
    ("funcopt", "V3FuncOpt.cpp:396"),
    ("deadAll", "V3Dead.cpp:890"),
    ("clean", "V3Clean.cpp:360"),
    ("premit", "V3Premit.cpp:542"),
    ("expand", "V3Expand.cpp:1305"),
    ("const_cpp", "V3Const.cpp:4838 (constifyCpp)"),
    ("subst", "V3Subst.cpp:467"),
    ("merge_cond", "V3MergeCond.cpp:958"),
    ("reloop", "V3Reloop.cpp:265"),
    ("inlinecfuncs", "V3InlineCFuncs.cpp:501"),
    ("depth", "V3Depth.cpp:152"),
    ("branch", "V3Branch.cpp:79"),
    ("cast", "V3Cast.cpp:279"),
    ("cctors", "V3CCtors.cpp:290"),
    ("common", "V3Common.cpp:348"),
    ("variableorder", "V3VariableOrder.cpp:267"),
    ("cuse", "V3CUse.cpp:124"),
    ("final", "Verilator.cpp:758 (always file number 990)"),
];

/// Source call for a dump file name like `Vtop_023_widthcommit.tree`.
pub fn stage_source(file: &str) -> Option<&'static str> {
    let stem = file.strip_suffix(".tree")?;
    STAGES
        .iter()
        .filter(|(s, _)| {
            stem.strip_suffix(*s).is_some_and(|p| {
                p.ends_with('_')
                    && p.trim_end_matches('_')
                        .rsplit('_')
                        .next()
                        .is_some_and(|d| d.bytes().all(|b| b.is_ascii_digit()) && !d.is_empty())
            })
        })
        .max_by_key(|(s, _)| s.len())
        .map(|(_, src)| *src)
}

const DUMP_REF_USAGE: &str =
    "usage: xtask dump-ref <file.sv> [--top <module>] [-o <dir>] [-- <extra verilator args>]";

/// `cargo xtask dump-ref <file.sv> [--top t] [-o dir] [-- extra args]`.
///
/// Runs the reference Verilator with `--dumpi-tree 9 --dump-tree-addrids`
/// (every pass, address-free ids) into `dir`, then writes `dir/PASSES.txt`
/// mapping each dump file to the Verilator pass that produced it.
pub fn dump_ref(args: &[String]) -> ExitCode {
    let mut file = None;
    let mut top = None;
    let mut out = None;
    let mut extra: Vec<String> = Vec::new();
    let mut it = args.iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "--top" => top = it.next().cloned(),
            "-o" => out = it.next().cloned(),
            "--" => {
                extra.extend(it.by_ref().cloned());
            }
            s if s.starts_with('-') => {
                eprintln!("unknown option {s}\n{DUMP_REF_USAGE}");
                return ExitCode::from(2);
            }
            _ => file = Some(a.clone()),
        }
    }
    let Some(file) = file else {
        eprintln!("{DUMP_REF_USAGE}");
        return ExitCode::from(2);
    };
    let bin = ref_bin();
    if !bin.exists() {
        eprintln!(
            "dump-ref: {} missing; run `cargo xtask ref-verilator`",
            bin.display()
        );
        return ExitCode::FAILURE;
    }
    let stem = Path::new(&file)
        .file_stem()
        .map_or_else(|| "design".into(), |s| s.to_string_lossy().to_string());
    let dir = out.map_or_else(
        // Default under the cargo target dir (user-owned), not a shared,
        // predictable /tmp path another user could pre-create as a symlink.
        || {
            std::env::var_os("CARGO_TARGET_DIR")
                .map_or_else(|| PathBuf::from("target"), PathBuf::from)
                .join("carc-dump-ref")
                .join(&stem)
        },
        PathBuf::from,
    );
    if dir.exists() {
        // Stale dumps would be mixed in with new ones (numbering differs per run).
        if let Ok(rd) = fs::read_dir(&dir) {
            for e in rd.flatten() {
                if e.file_name().to_string_lossy().ends_with(".tree") {
                    let _ = fs::remove_file(e.path());
                }
            }
        }
    }
    if let Err(e) = fs::create_dir_all(&dir) {
        eprintln!("dump-ref: mkdir {}: {e}", dir.display());
        return ExitCode::FAILURE;
    }
    let mut cmd = Command::new(&bin);
    cmd.env("LC_ALL", "C")
        .args([
            "--cc",
            "--no-skip-identical",
            "--dumpi-tree",
            "9",
            "--dump-tree-addrids",
        ])
        .arg("-Mdir")
        .arg(&dir);
    if let Some(t) = &top {
        cmd.args(["--top-module", t]);
    }
    cmd.args(&extra).arg(&file);
    eprintln!("+ {cmd:?}");
    if !cmd.status().is_ok_and(|s| s.success()) {
        eprintln!("dump-ref: verilator failed");
        return ExitCode::FAILURE;
    }
    let mut names: Vec<String> = fs::read_dir(&dir)
        .map(|rd| {
            rd.flatten()
                .map(|e| e.file_name().to_string_lossy().to_string())
                .filter(|n| n.ends_with(".tree"))
                .collect()
        })
        .unwrap_or_default();
    names.sort();
    let mut index = String::from(
        "# dump file -> Verilator call that wrote it (V3Global::dumpCheckGlobalTree)\n",
    );
    for n in &names {
        index.push_str(&format!("{n}\t{}\n", stage_source(n).unwrap_or("?")));
    }
    if let Err(e) = fs::write(dir.join("PASSES.txt"), index) {
        eprintln!("dump-ref: write PASSES.txt: {e}");
        return ExitCode::FAILURE;
    }
    println!("{} ({} dumps, see PASSES.txt)", dir.display(), names.len());
    ExitCode::SUCCESS
}
