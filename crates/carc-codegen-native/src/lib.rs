// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! CIR to a standalone Rust model (design-v2 section 3.3): per-Definition state structs with
//! native fields, one function per process, and a generated `V<top>` implementing
//! `carcilator_rt::VerilatedModel`. Unlike `carc-codegen-rust` (the interim hybrid) the output
//! has no `carc-interp` dependency and embeds no IR.
//!
//! # Verilator code read, and departures
//!
//! Read: `V3EmitCModel.cpp` (the `eval`/`eval_step`/`m_evalLoop` model class, lines ~200-475),
//! `V3EmitCFunc.h` (`visit(AstNodeAssign)` at 581, `AstCReturn`, `AstDisplay` at 1018-1025) and
//! the `V3EmitCFunc.cpp` `displayNode` (241-330; the format string is passed to a run-time formatter, as the rt `$display` renderer does). Departures (also in `docs/divergences.md`): Verilator
//! emits statically ordered functions over C words and runs them from `eval()`; this generator
//! emits one function per process over `BitVec` values and a runtime kernel that reproduces the
//! interpreter's scheduler, because milestone 1 is gated on equality with `carc-interp`. The
//! static schedule (`carc-schedule`), word-sized values and the `V<top>` model class come later.
//!
//! Every construct the generator cannot yet emit makes [`generate`] return
//! [`GenError::Unsupported`] with the reason, so callers can fall back to the hybrid instead of
//! silently producing something different.

mod asyn;
mod bitfold;
mod bitlane;
mod body;
mod ceil;
mod ceil_arm;
mod coldsec;
mod crates;
mod deadfn;
mod design;
mod dpi;
mod dpi_stat;
mod evalsplit;
mod fast;
mod fieldorder;
mod fuse;
mod gate;
mod guard;
mod hier;
mod hot;
mod idxsel;
mod inittab;
pub mod inline_rust;
mod loopr;
mod nbalatch;
mod parity;
mod qacc;
mod qsplit;
mod sparse;
mod sshare;
mod tiers;
mod tiers_arm;
mod tiers_carm;
mod tiers_cold;
mod tiers_fine;
mod tiers_hot;
mod traceunroll;
pub use bitfold::{Config as BitFoldConfig, fold_bit_loops};
pub use bitlane::{
    Stats as BitLaneStats, Wires as BitLaneWires, fold_bit_lanes, fold_bit_lanes_with,
};
pub use crates::last_design_giant;
pub use nbalatch::fold_nba_latches;
pub use parity::fold_parity;
pub use traceunroll::{Config as TraceUnrollConfig, unroll_const_loops};
mod mincut;
mod model;
mod modsplit;
mod region;
mod stat;
mod tidy;
mod trace;
mod ty;
mod vpi;
mod widechg;
mod xq;
mod xres;
mod xslow;
mod xsub;
pub use xres::{
    Window as XWindow, XMapStats, XPlanMap, XRegion, recorder_wanted, set_xregion, xmap_stats,
};

pub use tiers::{set_tiers_auto, set_tiers_default_auto, tiers_auto_mode};
pub use trace::{TraceFormat, TraceOpts};

use carc_ir::Design;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};

/// Generation options.
#[derive(Clone, Debug)]
pub struct GenOptions {
    /// Prefix of every generated crate name (unique per design in a shared `out_dir`).
    pub crate_prefix: String,
    /// Definitions per group crate.
    pub defs_per_group: usize,
    /// Ops per generated function before it is split.
    pub max_ops_per_fn: usize,
    /// Directory holding the `carc-*`/`carcilator-*` workspace crates.
    pub crates_root: PathBuf,
    /// Rust source defining `fn testbench(top: &mut V<top>) -> i32` (the exit code). The binary
    /// then runs it against the generated `V<top>` model instead of the event kernel's main.
    pub testbench: Option<String>,
    /// Source of the Rust DPI module (`docs/dpi.md`). When set, every DPI import is a call to
    /// `pub fn <name>` of this module (copied to `src/dpi_user.rs`), with no C ABI involved.
    pub dpi_rust: Option<String>,
    /// Static archive holding the user's compiled C/C++ DPI code (C compatibility layer).
    pub dpi_archive: Option<PathBuf>,
    /// Further link inputs for the C layer: absolute paths of `.a`/`.so` files or `-l` names.
    pub dpi_link: Vec<String>,
    /// The C layer includes C++ code (links `libstdc++`).
    pub dpi_cxx: bool,
    /// A hierarchy without a per-Definition static schedule is inlined into one instance to try
    /// the static schedule (`carc_schedule::flatten`). Off: it goes straight to `hier.rs`.
    pub inline_hier: bool,
    /// Build a `--vpi` model: register the scope/variable table and run the VPI main loop
    /// (`docs/vpi.md`).
    pub vpi: bool,
    /// `contextp->fatalOnVpiError(false)` before the model runs (the `TestVpiMain.cpp` main).
    pub vpi_nonfatal: bool,
    /// VPI follows clauses 37-38 rather than Verilator (`--lrm-vpi`, off with `--verilator-compat`).
    pub vpi_lrm: bool,
    /// The testbench builds the model with the empty name (`new Vtop{ctx, ""}`): the top scope
    /// is the top module's own name (`t`), not `top.t`.
    pub vpi_flat_scope: bool,
    /// A C++ `main` drives the model (`carcilator_vpi::shim`): DPI exports are emitted even
    /// without imports, and the model is found through the VPI access pointers when no import
    /// wrapper is running.
    pub cxx_main: bool,
    /// Extra `[dependencies]` lines (`name = { path = "..." }`) for the top crate, for a
    /// `testbench` that calls into them.
    pub extra_deps: Vec<String>,
    /// Rust text appended to the generated `main.rs` (items that keep a linked-in crate used).
    pub main_tail: String,
    /// Build a traceable model (`--trace*`, `$dumpvars`): the signal table `trace::table_code`
    /// emits. `None`: no tracing code at all.
    pub trace: Option<TraceOpts>,
    /// `--x-initial-edge`: every sensitivity trigger fires once at initialisation.
    pub x_initial_edge: bool,
    /// `--legacy-change-init` (Verilator 5.053): the change terms of an `always @(a or b)` fire once
    /// at time 0, so the block runs without any change (master keeps that only for combinational
    /// blocks).
    pub change_init: bool,
    /// `--legacy-random-stream`: one global RNG stream for all processes (Verilator's).
    pub legacy_random_stream: bool,
    /// A per-instance storage struct with more fields than this is held in `ManuallyDrop` (its
    /// drop glue is one function with an unwind edge per field: minutes of rustc/LLVM time).
    pub no_drop_fields: usize,
}

impl Default for GenOptions {
    fn default() -> Self {
        Self {
            crate_prefix: "gen".into(),
            defs_per_group: 20,
            max_ops_per_fn: 3000,
            crates_root: Path::new(env!("CARGO_MANIFEST_DIR"))
                .parent()
                .map(Path::to_path_buf)
                .unwrap_or_default(),
            testbench: None,
            dpi_rust: None,
            dpi_archive: None,
            dpi_link: Vec::new(),
            dpi_cxx: false,
            inline_hier: true,
            vpi: false,
            vpi_nonfatal: false,
            vpi_lrm: true,
            vpi_flat_scope: false,
            cxx_main: false,
            extra_deps: Vec::new(),
            main_tail: String::new(),
            trace: None,
            x_initial_edge: false,
            change_init: false,
            legacy_random_stream: false,
            no_drop_fields: 1024,
        }
    }
}

/// What `generate` produced.
#[derive(Clone, Debug, Default)]
pub struct GenReport {
    /// The cargo workspace root.
    pub workspace: PathBuf,
    /// Package (and binary) name of the top crate.
    pub binary: String,
    /// File name of the executable: unique per workspace, so builds that share a cargo target
    /// directory (the regression harness) do not overwrite each other's `target/release/<bin>`.
    pub exe: String,
    /// Group crate package names.
    pub groups: Vec<String>,
    /// Number of generated functions.
    pub functions: usize,
    /// Units run by the generated static `eval` (0: the whole design runs on the event kernel).
    pub static_units: usize,
    /// Operations emitted into the static unit functions.
    pub static_ops: usize,
    /// Files whose content changed on disk.
    pub files_written: usize,
    /// Why the static partition was not taken for a single-instance design that fell back to the
    /// event kernel (`None`: it was taken, or there was nothing static to run).
    pub static_why: Option<String>,
    /// Units the emitter could not express, which stay on the event kernel (`Incomplete`).
    pub forced_dynamic: usize,
    /// Ops of the largest generated unit function. `docs/spikes/s1-build-time.md` caps a
    /// function at 20000 ops (LLVM time grows superlinearly above that); a single unit above it
    /// is not split yet (straight-line chunks of the eval functions are, at 400 statements).
    pub max_fn_ops: usize,
}

/// Why generation failed.
#[derive(Debug)]
pub enum GenError {
    /// The design uses a construct the native generator does not emit yet.
    Unsupported(String),
    /// Writing the workspace failed.
    Io(std::io::Error),
}

impl std::fmt::Display for GenError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            GenError::Unsupported(s) => write!(f, "unsupported by the native generator: {s}"),
            GenError::Io(e) => write!(f, "{e}"),
        }
    }
}

impl std::error::Error for GenError {}

impl From<std::io::Error> for GenError {
    fn from(e: std::io::Error) -> Self {
        GenError::Io(e)
    }
}

/// Run the generator's analysis and emission for `design` without writing anything: `Ok` when
/// [`generate`] would accept it, else the first reason it would not. Used by `carcilator
/// --native-check` to rank the remaining gaps without building.
///
/// # Errors
/// [`GenError::Unsupported`] when the design needs a construct not emitted natively yet.
pub fn check(design: &Design, opts: &GenOptions) -> Result<(), GenError> {
    let lay = design::Layout {
        prefix: &opts.crate_prefix,
        defs_per_group: opts.defs_per_group,
        dpi_rust: opts.dpi_rust.is_some(),
        inline_hier: opts.inline_hier,
        vpi: opts.vpi,
        vpi_nonfatal: opts.vpi_nonfatal,
        vpi_lrm: opts.vpi_lrm,
        vpi_flat_scope: opts.vpi_flat_scope,
        cxx_main: opts.cxx_main,
        max_ops: opts.max_ops_per_fn,
        trace: opts.trace.as_ref(),
        x_initial_edge: opts.x_initial_edge,
        change_init: opts.change_init,
        legacy_random_stream: opts.legacy_random_stream,
        no_drop_fields: opts.no_drop_fields,
        needs_model: !opts.main_tail.is_empty(),
    };
    design::emit(design, opts.testbench.as_deref(), &lay).map(|_| ())
}

/// Generate a cargo workspace for `design` under `out_dir`.
///
/// # Errors
/// [`GenError::Unsupported`] when the design needs a construct not emitted natively yet.
pub fn generate(design: &Design, opts: &GenOptions, out_dir: &Path) -> Result<GenReport, GenError> {
    let lay = design::Layout {
        prefix: &opts.crate_prefix,
        defs_per_group: opts.defs_per_group,
        dpi_rust: opts.dpi_rust.is_some(),
        inline_hier: opts.inline_hier,
        vpi: opts.vpi,
        vpi_nonfatal: opts.vpi_nonfatal,
        vpi_lrm: opts.vpi_lrm,
        vpi_flat_scope: opts.vpi_flat_scope,
        cxx_main: opts.cxx_main,
        max_ops: opts.max_ops_per_fn,
        trace: opts.trace.as_ref(),
        x_initial_edge: opts.x_initial_edge,
        change_init: opts.change_init,
        legacy_random_stream: opts.legacy_random_stream,
        no_drop_fields: opts.no_drop_fields,
        needs_model: !opts.main_tail.is_empty(),
    };
    let em = design::emit(design, opts.testbench.as_deref(), &lay)?;
    let name = format!("{}_top", opts.crate_prefix);
    let mut files = 0usize;
    let one_crate_bytes = em.main_rs.len()
        + opts.main_tail.len()
        + em.groups.iter().map(|g| g.src.len()).sum::<usize>()
        + em.pre_rs.as_ref().map_or(0, String::len);
    write_if_changed(
        &out_dir.join("Cargo.toml"),
        workspace_toml(one_crate_bytes).as_bytes(),
        &mut files,
    )?;
    if let Ok(lock) = std::fs::read(opts.crates_root.join("../Cargo.lock"))
        && !out_dir.join("Cargo.lock").exists()
    {
        std::fs::write(out_dir.join("Cargo.lock"), lock)?;
    }
    let rt_dep = format!(
        "carcilator-rt = {{ path = {:?} }}\n",
        opts.crates_root.join("carcilator-rt").display().to_string()
    );
    let pkg =
        |n: &str| format!("[package]\nname = \"{n}\"\nversion = \"0.1.0\"\nedition = \"2024\"\n\n");
    let mut group_names: Vec<String> = Vec::new();
    if let Some(pre) = &em.pre_rs {
        let n = format!("{}_pre", opts.crate_prefix);
        let d = out_dir.join("c").join(&n);
        write_if_changed(
            &d.join("Cargo.toml"),
            format!("{}[dependencies]\n{rt_dep}", pkg(&n)).as_bytes(),
            &mut files,
        )?;
        write_if_changed(
            &d.join("src/lib.rs"),
            tidy::tidy_text(pre).as_bytes(),
            &mut files,
        )?;
    }
    for (gi, g) in em.groups.iter().enumerate() {
        let n = format!("{}_g{gi}", opts.crate_prefix);
        let d = out_dir.join("c").join(&n);
        let mut t = format!("{}[dependencies]\n{rt_dep}", pkg(&n));
        let _ = writeln!(
            t,
            "{}_pre = {{ path = \"../{}_pre\" }}",
            opts.crate_prefix, opts.crate_prefix
        );
        for dep in &g.deps {
            let _ = writeln!(
                t,
                "{0}_g{dep} = {{ path = \"../{0}_g{dep}\" }}",
                opts.crate_prefix
            );
        }
        write_if_changed(&d.join("Cargo.toml"), t.as_bytes(), &mut files)?;
        write_if_changed(
            &d.join("src/lib.rs"),
            tidy::tidy_text(&g.src).as_bytes(),
            &mut files,
        )?;
        group_names.push(n);
    }
    let dir = out_dir.join("c").join(&name);
    let exe = {
        use std::hash::{Hash, Hasher};
        let mut h = std::collections::hash_map::DefaultHasher::new();
        out_dir.hash(&mut h);
        format!("{name}_{:012x}", h.finish() & 0xffff_ffff_ffff)
    };
    let mut toml = format!(
        "{}[[bin]]\nname = \"{exe}\"\npath = \"src/main.rs\"\n\n[dependencies]\n{rt_dep}",
        pkg(&name)
    );
    if em.pre_rs.is_some() {
        let _ = writeln!(
            toml,
            "{0}_pre = {{ path = \"../{0}_pre\" }}",
            opts.crate_prefix
        );
        for g in &group_names {
            let _ = writeln!(toml, "{g} = {{ path = \"../{g}\" }}");
        }
    }
    for dep in &opts.extra_deps {
        toml.push_str(dep);
        toml.push('\n');
    }
    let mut main_rs = em.main_rs.clone();
    main_rs.push_str(&opts.main_tail);
    // the cold functions (guarded slow sequences, four-state bodies) in a section of their own (`coldsec.rs`)
    if coldsec::enabled(main_rs.len()) {
        main_rs = coldsec::mark(&main_rs);
    }
    let mut build_body = String::new();
    let mut dpi_dep = String::new();
    if em.uses_dpi || opts.dpi_archive.is_some() {
        dpi_dep = format!(
            "carcilator-dpi = {{ path = {:?} }}\n",
            opts.crates_root
                .join("carcilator-dpi")
                .display()
                .to_string()
        );
        toml.push_str(&dpi_dep);
        if let Some(user) = &opts.dpi_rust {
            write_if_changed(&dir.join("src/dpi_user.rs"), user.as_bytes(), &mut files)?;
            main_rs.push_str("\nmod dpi_user;\n");
        } else {
            // The C layer: link the user's archive and make the linker keep the `svdpi.h`
            // symbols of carcilator-dpi that the C code calls (`force_link`, called from `make`).
            let build = &mut build_body;
            if let Some(a) = &opts.dpi_archive {
                let dirp = a.parent().map(Path::to_path_buf).unwrap_or_default();
                let stem = a.file_stem().and_then(|x| x.to_str()).unwrap_or_default();
                let stem = stem.strip_prefix("lib").unwrap_or(stem);
                let _ = writeln!(
                    build,
                    "    println!(\"cargo:rustc-link-search=native={}\");\n    println!(\"cargo:rustc-link-lib=static:+whole-archive={stem}\");",
                    dirp.display()
                );
                let _ = writeln!(
                    build,
                    "    println!(\"cargo:rerun-if-changed={}\");",
                    a.display()
                );
            }
            for l in &opts.dpi_link {
                let _ = writeln!(build, "    println!(\"cargo:rustc-link-arg={l}\");");
            }
            if opts.dpi_cxx {
                build.push_str("    println!(\"cargo:rustc-link-lib=stdc++\");\n");
            }
        }
    }
    if opts.vpi {
        let _ = writeln!(
            toml,
            "carcilator-vpi = {{ path = {:?} }}",
            opts.crates_root
                .join("carcilator-vpi")
                .display()
                .to_string()
        );
        // The VPI library (`dlopen`ed `libvpi.so`, or linked PLI code) resolves `vpi_*` against
        // the executable.
        build_body.push_str("    println!(\"cargo:rustc-link-arg-bins=-Wl,--export-dynamic\");\n");
    }
    // A design too big for one rustc: library crates cut along the reference graph (`crates.rs`).
    if !opts.vpi
        && opts.trace.is_none()
        && em.pre_rs.is_none()
        && em.groups.is_empty()
        && let Some((t, n)) = tidy::drop_dead_fields(&main_rs)
    {
        if n > 0 && std::env::var_os("CARC_NATIVE_LOG").is_some() {
            eprintln!("carc-native: {n} state fields nothing names were dropped");
        }
        main_rs = t;
    }
    memlog("emitted, before state split");
    let mut main_rs =
        tidy::split_state(&main_rs, tidy::STATE_SPLIT_FIELDS, tidy::STATE_GROUP).unwrap_or(main_rs);
    memlog("state split done");
    // lane v10-arm (`CARC_ARM_CNT=1`): count the NBA commits of values with unknown bits (measurement instrument)
    if ceil_arm::count_enabled() {
        let (t, n) = ceil_arm::instrument(&main_rs);
        if std::env::var_os("CARC_NATIVE_LOG").is_some() {
            eprintln!("carc-native: CARC_ARM_CNT: {n} commit sites counted");
        }
        main_rs = t;
    }
    // lane v10-ceil (`CARC_CEIL=<hot-unit file>`): the tier-S ceiling build, see `ceil.rs`
    if let Some(hot) = ceil::hot_units_from_env() {
        // lane v10-arm (`CARC_CEIL_ARM=1`): the clocked side (NBA flags, crun arms), before the guards become constants
        if ceil_arm::enabled() {
            let (t, st) = ceil_arm::rewrite(&main_rs, &hot);
            if std::env::var_os("CARC_NATIVE_LOG").is_some() {
                eprintln!("carc-native: CARC_CEIL_ARM: {}", ceil_arm::describe(&st));
            }
            main_rs = t;
        }
        let (t, st) = ceil::rewrite(&main_rs, &hot);
        if std::env::var_os("CARC_NATIVE_LOG").is_some() {
            eprintln!("carc-native: CARC_CEIL: {}", ceil::describe(&st));
        }
        main_rs = t;
    }
    // the four-state unit bodies of the instances of one module are one function (`sshare.rs`)
    if std::env::var_os("CARC_NATIVE_LOG").is_some() {
        eprintln!(
            "carc-native: generated source {} bytes before the shared bodies",
            main_rs.len()
        );
    }
    let src_len = main_rs.len();
    let mut sh_cfg = sshare::Cfg::from_env(src_len);
    let sh = sshare::decide(&main_rs, &sh_cfg);
    // the clocked arms are shared only where the four-state footprint is that of C906 (lane v9-armeh, `sshare::ARMS_MIN_UNIQUE_BYTES`)
    if sh.on && sh_cfg.arms && !sshare::arms_take_pass(&sh) {
        sh_cfg.arms = false;
    }
    if std::env::var_os("CARC_NATIVE_LOG").is_some() {
        eprintln!(
            "carc-native: shared four-state bodies: {} = {} {} (threshold {}) -> {}",
            sh.name,
            sh.quantity,
            if sh.quantity >= sh.threshold {
                ">="
            } else {
                "<"
            },
            sh.threshold,
            if sh.on { "on" } else { "off" }
        );
    }
    // lane v11-xsub: four-state bodies specialised to the inputs of the recorded X region (`xsub.rs`)
    if xsub::enabled() {
        let (t, st) = xsub::specialise(&main_rs);
        if std::env::var_os("CARC_NATIVE_LOG").is_some() {
            eprintln!(
                "carc-native: {} of {} four-state bodies specialised to their X-region inputs ({} input planes read as zero, {} as their recorded constant; left: {} call out, {} nothing to fold, {} no region input)",
                st.specialised, st.bodies, st.planes, st.konst, st.calls, st.no_sub, st.no_x
            );
        }
        main_rs = t;
    }
    if xslow::enabled(src_len, sh.on) {
        let (t, n) = xslow::slow_calls_to_four_state(&main_rs);
        if std::env::var_os("CARC_NATIVE_LOG").is_some() {
            let (seqs, bytes) = xslow::slow_seq_census(&main_rs);
            eprintln!(
                "carc-native: {n} unit calls of {seqs} slow sequences ({bytes} bytes of {src_len}) call the four-state body"
            );
        }
        main_rs = t;
    }
    if sh.on {
        let (t, st) = sshare::share(&main_rs, &sh_cfg);
        if std::env::var_os("CARC_NATIVE_LOG").is_some() {
            eprintln!(
                "carc-native: shared four-state bodies: {} of {} units in {} functions ({} -> {} source bytes), {} small classes left unshared",
                st.shared_units,
                st.units,
                st.classes,
                st.bytes_before,
                st.bytes_after,
                st.unshared_classes
            );
        }
        main_rs = t;
        memlog("shared bodies");
    }
    // lane v10-tiers (`CARC_TIERS=1`): tier S next to tier G, see `tiers.rs`
    if tiers::on() {
        let (t, st) = tiers::rewrite(&main_rs);
        if std::env::var_os("CARC_NATIVE_LOG").is_some() {
            eprintln!("carc-native: CARC_TIERS: {}", tiers::describe(&st));
        }
        main_rs = t;
    } else if tiers::active()
        && let Some((t, _)) = tiers_cold::split(&main_rs)
    {
        // (no plan: the merged cold arms of lane v10-arm2s are not used)
        main_rs = t;
    }
    // lane v10-build2: the unit functions no call site names are not compiled (`deadfn.rs`)
    if em.pre_rs.is_none() && em.groups.is_empty() && opts.main_tail.is_empty() {
        let (t, n) = deadfn::drop_dead_fns(&main_rs);
        if n > 0 && std::env::var_os("CARC_NATIVE_LOG").is_some() {
            eprintln!(
                "carc-native: {n} unit functions nothing calls were dropped ({} -> {} source bytes)",
                main_rs.len(),
                t.len()
            );
        }
        main_rs = t;
    }
    let mut lib_names: Vec<String> = Vec::new();
    // A design that calls DPI imports is cut like any other: the glue (the `#[no_mangle]` exports,
    // `main`, the `build.rs` that links the user's archive) stays in the binary crate, and the
    // library crates call C through `dpi_c`'s `extern "C"` declarations, which the final link
    // resolves. `CARC_NO_DPI_SPLIT=1` keeps the single crate.
    let dpi_split = std::env::var_os("CARC_NO_DPI_SPLIT").is_none();
    let split_min: usize = std::env::var("CARCILATOR_SPLIT_MIN")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(SPLIT_MIN_BYTES);
    let budget: usize = std::env::var("CARCILATOR_CRATE_BYTES")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(CRATE_BYTES);
    let split_ok = em.pre_rs.is_none()
        && em.groups.is_empty()
        && (dpi_split || !em.uses_dpi)
        && !opts.vpi
        && opts.main_tail.is_empty()
        && opts.extra_deps.is_empty()
        && opts.dpi_rust.is_none()
        && (dpi_split || opts.dpi_archive.is_none())
        && (dpi_split || build_body.is_empty());
    // A big design is linked with 2 MB segment alignment: the kernel then loads the image at a 2 MB boundary and the text
    // segment starts 2 MB after the read-only one, so `carcilator_rt::hugetext` (lane v9-xfoot) backs the whole text with huge
    // pages and not a window of 6 or 8 MB of 9.8 MB depending on where ASLR put the binary. `CARC_NO_TEXT_ALIGN=1` leaves it.
    let text_align_min: usize = std::env::var("CARC_TEXT_ALIGN_MIN")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(TEXT_ALIGN_MIN_BYTES);
    if cfg!(all(target_os = "linux", target_arch = "x86_64"))
        && main_rs.len() >= text_align_min
        && std::env::var_os("CARC_NO_HUGE_TEXT").is_none()
        && std::env::var_os("CARC_NO_TEXT_ALIGN").is_none()
    {
        build_body.push_str(
            "    println!(\"cargo:rustc-link-arg-bins=-Wl,-z,max-page-size=0x200000\");\n",
        );
    }
    let mut xs_mode = false;
    // `CARC_DUMP_PRESPLIT=<file>`: the text the crate split reads, `<file>.<n>` for the n-th generation of the process
    if let Some(p) = std::env::var_os("CARC_DUMP_PRESPLIT") {
        static N: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
        let n = N.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let mut f = p;
        f.push(format!(".{n}"));
        let _ = std::fs::write(f, &main_rs);
    }
    let mut found = if split_ok && main_rs.len() >= split_min {
        crates::split(&main_rs, &opts.crate_prefix, budget, 20_000)
    } else {
        None
    };
    if std::env::var_os("CARC_NATIVE_LOG").is_some() {
        // why a design stays one crate (one serial rustc front end over all of it: compile time)
        let why: Vec<&str> = [
            (em.pre_rs.is_some(), "pre_rs"),
            (!em.groups.is_empty(), "hierarchy groups"),
            (!dpi_split && em.uses_dpi, "dpi"),
            (opts.vpi, "vpi"),
            (!opts.main_tail.is_empty(), "main tail"),
            (!opts.extra_deps.is_empty(), "extra deps"),
            (opts.dpi_rust.is_some(), "dpi rust"),
            (!dpi_split && opts.dpi_archive.is_some(), "dpi archive"),
            (!dpi_split && !build_body.is_empty(), "build.rs"),
            (main_rs.len() < split_min, "below split_min"),
        ]
        .iter()
        .filter(|(c, _)| *c)
        .map(|(_, w)| *w)
        .collect();
        eprintln!(
            "carc-native: crate split: {} ({} source bytes; blocked by: {})",
            if found.is_some() {
                "split"
            } else {
                "one crate"
            },
            main_rs.len(),
            if why.is_empty() {
                "nothing (the splitter found no cut)".to_string()
            } else {
                why.join(", ")
            }
        );
    }
    // The four-state bodies of units are cold code (they run when an input has an unknown bit) and 40 to 60 % of
    // the generated bytes of a four-state design: they are cut into crates of their own, at a lower opt-level and
    // built beside the hot crate (`crates::split_xs`; `CARC_NO_XCRATE=1` keeps one crate).
    if found.is_none()
        && split_ok
        && std::env::var_os("CARC_NO_XCRATE").is_none()
        && crates::xs_bytes(&main_rs) >= xs_min_bytes()
    {
        found = crates::split_xs(&main_rs, &opts.crate_prefix, XS_CRATE_BYTES, 20_000);
        xs_mode = found.is_some();
    }
    if let Some(sp) = found {
        memlog("crate split done");
        for (k, l) in sp.libs.iter().enumerate() {
            let n = format!("{}_c{k}", opts.crate_prefix);
            let d = out_dir.join("c").join(&n);
            let mut t = format!("{}[dependencies]\n{rt_dep}{dpi_dep}", pkg(&n));
            for dep in &l.deps {
                let _ = writeln!(
                    t,
                    "{0}_c{dep} = {{ path = \"../{0}_c{dep}\" }}",
                    opts.crate_prefix
                );
            }
            write_if_changed(&d.join("Cargo.toml"), t.as_bytes(), &mut files)?;
            write_if_changed(
                &d.join("src/lib.rs"),
                tidy::tidy_text(&l.src).as_bytes(),
                &mut files,
            )?;
            lib_names.push(n);
        }
        for dep in &sp.main_deps {
            let _ = writeln!(
                toml,
                "{0}_c{dep} = {{ path = \"../{0}_c{dep}\" }}",
                opts.crate_prefix
            );
        }
        main_rs = sp.main_rs;
        // A split design is too big to build at -O2 in reasonable time (rustc/LLVM time is
        // proportional to the bytes: an 8 MB crate took 257 s at -O1 against more than 10 minutes
        // at -O2); the event-kernel code it holds is dominated by `BitVec` calls either way.
        // -O2 for a split design of up to `SPLIT_O2_MAX_BYTES` of source (OpenPiton 4x4, 322 MB: build
        // +6 %, 9 % fewer instructions; 2x2 the same), -O1 beyond: build time grows with the bytes
        // (`CARC_NO_SPLIT_O2=1` keeps -O1 everywhere).
        let total_src: usize = sp.libs.iter().map(|l| l.src.len()).sum::<usize>() + main_rs.len();
        let default_opt = if xs_mode
            || (total_src <= SPLIT_O2_MAX_BYTES && std::env::var_os("CARC_NO_SPLIT_O2").is_none())
        {
            hot_opt_level(total_src)
        } else {
            SPLIT_OPT_LEVEL
        };
        let xs_opt: String = std::env::var("CARC_XCRATE_OPT")
            .ok()
            .filter(|v| matches!(v.as_str(), "0" | "1" | "2" | "3" | "s" | "z"))
            .unwrap_or_else(|| XS_CRATE_OPT.to_string());
        let opt: String = std::env::var("CARCILATOR_SPLIT_OPT")
            .ok()
            .filter(|v| matches!(v.as_str(), "0" | "1" | "2" | "3" | "s" | "z"))
            .unwrap_or_else(|| default_opt.to_string());
        write_if_changed(
            &out_dir.join("Cargo.toml"),
            {
                let huge_opt: u32 = std::env::var("CARCILATOR_HUGE_OPT")
                    .ok()
                    .and_then(|v| v.parse().ok())
                    .unwrap_or(HUGE_FN_OPT_LEVEL);
                let mut t = format!(
                    "{}\n{NON_MEMBER_PROFILE}",
                    workspace_base().replace(
                        "opt-level = 2",
                        &if opt.chars().all(|c| c.is_ascii_digit()) {
                            format!("opt-level = {opt}")
                        } else {
                            format!("opt-level = \"{opt}\"")
                        }
                    )
                );
                for (k, l) in sp.libs.iter().enumerate() {
                    if l.low {
                        let _ = write!(
                            t,
                            "\n[profile.release.package.{}_c{k}]\nopt-level = {xs_opt}\n",
                            opts.crate_prefix
                        );
                    } else if crates::lib_opt_is_huge(l) {
                        let _ = write!(
                            t,
                            "\n[profile.release.package.{}_c{k}]\nopt-level = {huge_opt}\n",
                            opts.crate_prefix
                        );
                    } else if (l.big || (l.mid && std::env::var_os("CARC_NO_BIG_OPT").is_none()))
                        && opt.parse::<u32>().is_ok_and(|o| o > BIG_FN_OPT_LEVEL)
                    {
                        let _ = write!(
                            t,
                            "\n[profile.release.package.{}_c{k}]\nopt-level = {BIG_FN_OPT_LEVEL}\n",
                            opts.crate_prefix
                        );
                    }
                }
                if total_src <= SPLIT_ALIGN_MAX_BYTES {
                    t.insert_str(0, ALIGN_MARK);
                }
                t
            }
            .as_bytes(),
            &mut files,
        )?;
    }
    group_names.extend(lib_names);
    if !build_body.is_empty() {
        let build = format!("fn main() {{\n{build_body}}}\n");
        write_if_changed(&dir.join("build.rs"), build.as_bytes(), &mut files)?;
        toml = toml.replacen(
            "edition = \"2024\"\n",
            "edition = \"2024\"\nbuild = \"build.rs\"\n",
            1,
        );
    }
    write_if_changed(&dir.join("Cargo.toml"), toml.as_bytes(), &mut files)?;
    write_if_changed(
        &dir.join("src/main.rs"),
        tidy::tidy_text(&main_rs).as_bytes(),
        &mut files,
    )?;
    memlog("crates written");
    Ok(GenReport {
        workspace: out_dir.to_path_buf(),
        binary: name,
        exe,
        groups: group_names,
        functions: em.functions,
        static_units: em.static_units,
        static_ops: em.static_ops,
        files_written: files,
        static_why: em.static_why,
        forced_dynamic: em.forced_dynamic,
        max_fn_ops: em.max_fn_ops,
    })
}

thread_local! {
    /// Units the schedule of the last static plan made on this thread left event-driven (its
    /// `dynamic` count, the units forced by the emitter included).
    pub(crate) static LAST_DYNAMIC: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    /// Arrays the last emission on this thread took out of the native fields.
    pub(crate) static LAST_EXCLUDED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// Event-driven units of the last static plan made on this thread (a test observable: a
/// design that runs entirely in the static schedule has the few units the schedule itself keeps
/// dynamic).
pub fn last_dynamic_units() -> usize {
    LAST_DYNAMIC.with(|c| c.get())
}

/// Arrays the last emission on this thread kept out of the native fields (the replans of
/// `design.rs`): 0 when every unpacked array is a native field.
pub fn last_excluded_arrays() -> usize {
    LAST_EXCLUDED.with(|c| c.get())
}

/// `CARC_NATIVE_LOG=1`: print the resident and peak memory of the process at a generator milestone.
pub(crate) fn memlog(what: &str) {
    if std::env::var_os("CARC_NATIVE_LOG").is_none() {
        return;
    }
    let st = std::fs::read_to_string("/proc/self/status").unwrap_or_default();
    let get = |k: &str| {
        st.lines()
            .find(|l| l.starts_with(k))
            .and_then(|l| l.split_whitespace().nth(1))
            .and_then(|v| v.parse::<u64>().ok())
            .unwrap_or(0)
            / 1024
    };
    static T0: std::sync::OnceLock<std::time::Instant> = std::sync::OnceLock::new();
    let t = T0
        .get_or_init(std::time::Instant::now)
        .elapsed()
        .as_secs_f64();
    eprintln!(
        "carc-native: mem {what}: rss {} MB, peak {} MB (t+{t:.1}s)",
        get("VmRSS:"),
        get("VmHWM:")
    );
}

/// A generated source at least this big is cut into library crates (`crates.rs`); below it one
/// crate builds fine and keeps cross-function inlining.
/// Generated source size from which the binary is linked with 2 MB segment alignment (its text is over a 2 MB page).
const TEXT_ALIGN_MIN_BYTES: usize = 4 << 20;
const SPLIT_MIN_BYTES: usize = 64 << 20;

/// `opt-level` of a design that was split into crates.
const SPLIT_OPT_LEVEL: u32 = 1;

/// Bytes of the crates of four-state unit bodies (`crates::split_xs`).
const XS_CRATE_BYTES: usize = 6 << 20;

/// `opt-level` of the crates of four-state unit bodies (`CARC_XCRATE_OPT`).
const XS_CRATE_OPT: u32 = 1;

/// The four-state bodies are cut into their own crates when they are at least this many bytes
/// (`CARC_XCRATE_MIN`; a small design builds as one crate faster).
fn xs_min_bytes() -> usize {
    std::env::var("CARC_XCRATE_MIN")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(4 << 20)
}

/// `opt-level` of the hot crates of a design of up to [`HOT_O3_MAX_BYTES`] of source (`CARC_NO_O3=1`: 2).
///
/// -O3 is the inliner and the SLP vectoriser: the lane compares and selects of the generated clusters shrink (EH2
/// `dhry_mt` -6.4 % instructions, EH1 -3.3 %; BlackParrot, E902, Vortex, Servant -0.6 to -1.6 %) and it costs no build time. With
/// `-x86-cmov-converter=false` (`rustflags`) the pair is -8.0 % / -6.8 % cycles on EH2 / EH1 and equal (within
/// +-0.3 %, the spread of the runs) on BlackParrot, E902, Vortex, Servant and OpenPiton 1x1 (`docs/spikes/v9-o0hot.md`).
/// Only the range that was measured takes it: a bigger design stays at -O2.
const HOT_OPT_LEVEL: u32 = 3;

/// Largest source (all crates) of a design that is built at [`HOT_OPT_LEVEL`]; EH2 (89 MB) is the biggest measured.
const HOT_O3_MAX_BYTES: usize = 128 << 20;

/// The level of the hot crates of a design of `bytes` of generated source.
fn hot_opt_level(bytes: usize) -> u32 {
    if bytes <= HOT_O3_MAX_BYTES && std::env::var_os("CARC_NO_O3").is_none() {
        HOT_OPT_LEVEL
    } else {
        2
    }
}

/// Largest total source of a split design that is built at -O2 instead of `SPLIT_OPT_LEVEL`.
const SPLIT_O2_MAX_BYTES: usize = 1536 << 20;

/// `opt-level` of a split-design crate that holds a function of `crates::BIG_FN_BYTES` or more (but no megabyte one).
const BIG_FN_OPT_LEVEL: u32 = 1;

/// `opt-level` of a split-design crate that holds a function of a megabyte or more.
const HUGE_FN_OPT_LEVEL: u32 = 0;

/// Target size of one library crate's source (rustc needs ~190 bytes of memory per byte).
const CRATE_BYTES: usize = 8 << 20;

/// LLVM's full-unroll threshold for the single-crate designs (`CARC_UNROLL_THRESHOLD=<n>` sets it, `0` or
/// `CARC_NO_UNROLL=1` keeps rustc's default, 150 at opt-level 2).
///
/// The generated cluster code is wide-value limb loops (`for i in 0..N` over `[u64; N]`, `w_sel`, `w_ins`, the
/// bitwise and shift helpers) of a constant trip count. At the default threshold LLVM leaves most of them as loops
/// over a stack array: each limb goes through memory, each loop pays its branch, and a wide value written limb by
/// limb and copied as a vector fails store forwarding. Fully unrolled, the array lives in registers. Vortex mini
/// sgemm reducer (`+iterations=1`): 105.1 G -> 74.8 G instructions, 42 G -> 34.7 G cycles at the same build time
/// and binary size (`docs/spikes/v8-vx2.md`); a design without wide-value loops (XuanTie-E902) is unchanged to the
/// instruction.
const UNROLL_THRESHOLD: u32 = 1000;

/// Marker line of a manifest whose crate gets [`UNROLL_THRESHOLD`] (read back by [`rustflags_for`]).
const UNROLL_MARK: &str = "# carc: unroll\n";

/// The workspace manifest of a design of `bytes` of source that stays one crate: `WORKSPACE_TOML` plus the unroll
/// marker. A split design (`SPLIT_MIN_BYTES`) writes its own manifest later, without it.
fn workspace_toml(bytes: usize) -> String {
    let t = workspace_toml_with(bytes, std::env::var_os("CARC_NO_UNROLL").is_some());
    // `CARCILATOR_SPLIT_OPT` is the level of the hot crates of a split design; a design that stays one crate has only
    // hot code, so it takes the same switch (and the same default, `hot_opt_level`).
    let o = std::env::var("CARCILATOR_SPLIT_OPT")
        .ok()
        .filter(|v| matches!(v.as_str(), "0" | "1" | "2" | "3" | "s" | "z"))
        .unwrap_or_else(|| hot_opt_level(bytes).to_string());
    if o == "2" {
        return t;
    }
    let t = if o.chars().all(|c| c.is_ascii_digit()) {
        t.replacen("opt-level = 2", &format!("opt-level = {o}"), 1)
    } else {
        t.replacen("opt-level = 2", &format!("opt-level = \"{o}\""), 1)
    };
    // The runtime and its dependencies stay at the level the pool builds them at ([`NON_MEMBER_PROFILE`]), as in a split design's
    // manifest: at the design's level (3 since v9-o0hot) cargo would hash them differently from the pooled build and compile them
    // again in the design's target directory (17-20 CPU-seconds, a second `libcarcilator_rt`).
    format!("{t}\n{NON_MEMBER_PROFILE}")
}

/// [`workspace_toml`] with the switch given.
fn workspace_toml_with(bytes: usize, off: bool) -> String {
    if bytes < SPLIT_MIN_BYTES && !off {
        format!("{UNROLL_MARK}{}", workspace_base())
    } else {
        workspace_base()
    }
}

/// [`rustflags`] for the generated workspace at `workspace`: with the unroll threshold and the function alignment
/// when its manifest carries the marker ([`UNROLL_MARK`]) and `existing` does not set them itself.
#[must_use]
pub fn rustflags_for(workspace: &Path, existing: &str) -> String {
    let mut out = rustflags(existing);
    for f in [unroll_flag(workspace, &out), align_flag(workspace, &out)]
        .into_iter()
        .flatten()
    {
        if !out.is_empty() {
            out.push(' ');
        }
        out.push_str(&f);
    }
    out
}

/// Is the manifest of `workspace` marked ([`UNROLL_MARK`]: a design that stays one crate)?
fn marked(workspace: &Path) -> bool {
    std::fs::read_to_string(workspace.join("Cargo.toml")).is_ok_and(|t| t.starts_with(UNROLL_MARK))
}

/// Does the manifest of `workspace` ask for the function alignment ([`UNROLL_MARK`] or [`ALIGN_MARK`])?
fn align_marked(workspace: &Path) -> bool {
    std::fs::read_to_string(workspace.join("Cargo.toml"))
        .is_ok_and(|t| t.starts_with(UNROLL_MARK) || t.starts_with(ALIGN_MARK))
}

/// The `-C llvm-args=-unroll-threshold=<n>` flag of the generated workspace at `workspace`: `Some` when its manifest
/// carries the marker ([`UNROLL_MARK`]), the threshold is not switched off and `existing` does not set one itself.
#[must_use]
pub fn unroll_flag(workspace: &Path, existing: &str) -> Option<String> {
    let n = std::env::var("CARC_UNROLL_THRESHOLD")
        .ok()
        .and_then(|v| v.parse::<u32>().ok())
        .unwrap_or(UNROLL_THRESHOLD);
    if !marked(workspace) || n == 0 || existing.contains("unroll-threshold") {
        return None;
    }
    Some(format!("-C llvm-args=-unroll-threshold={n}"))
}

/// Log2 of the alignment of every function of a single-crate design (`CARC_ALIGN_FN=<log2>` sets it, `0` or
/// `CARC_NO_ALIGN_FN=1` keeps LLVM's default of 16 bytes).
///
/// The hot code is a few thousand cluster functions of 1 to 4 KB. Starting each at 128 bytes took BlackParrot dhry
/// from 9.65 to 9.44 G cycles (-2.2 %, min of 11 interleaved runs) at the same instruction count: branch misses
/// 26 M -> 20 M (32 bytes -0.8 %, 64 bytes -0.8 %, 256 bytes -1.9 %). The text grows by 2.5 % (5.42 -> 5.56 MB);
/// VeeR-EL2 two-state and XuanTie-E902 are 0.8 % and 1.1 % faster. A design that stays one crate (the marker of
/// the unroll threshold) takes it, and so does a split design of at most [`SPLIT_ALIGN_MAX_BYTES`] (64 MB) of source
/// ([`ALIGN_MARK`]): VeeR-EL2 dhry (four-state, LRM default) -1.0 % cycles at 128 bytes, E902 cmark -3.3 %, EH1 asic
/// dhry -1.1 % (min of 15 interleaved runs, instructions identical; text +9 %), `docs/spikes/v9-front.md`. A larger
/// split design has tens of thousands of small unit functions that nothing measured.
const ALIGN_FN_LOG2: u32 = 7;

/// Marker line of a split manifest whose crates get [`ALIGN_FN_LOG2`] (read back by [`rustflags_for`]).
const ALIGN_MARK: &str = "# carc: align\n";

/// Largest total source of a split design that is built with the function alignment: VeeR-EL2 (47 MB of source, 11 MB
/// of text), E902 and EH1 (31 MB) gain; VeeR-EH2 asic (98 MB, 21 MB of text, an executed footprint over the 1 MB L2)
/// loses 4.8 % (min) / 2.7 % (median) cycles at 128 bytes, its text growing 8 %.
const SPLIT_ALIGN_MAX_BYTES: usize = 64 << 20;

/// The `-C llvm-args=-align-all-functions=<log2>` flag of the generated workspace at `workspace` (see [`ALIGN_FN_LOG2`]):
/// `Some` when its manifest carries the marker, it is not switched off and `existing` does not set one itself.
#[must_use]
pub fn align_flag(workspace: &Path, existing: &str) -> Option<String> {
    let n = std::env::var("CARC_ALIGN_FN")
        .ok()
        .and_then(|v| v.parse::<u32>().ok())
        .unwrap_or(ALIGN_FN_LOG2);
    if !align_marked(workspace)
        || n == 0
        || std::env::var_os("CARC_NO_ALIGN_FN").is_some()
        || existing.contains("align-all-functions")
    {
        return None;
    }
    Some(format!("-C llvm-args=-align-all-functions={n}"))
}

/// The manifest of the workspace that builds the runtime crate alone (`carcilator::rtpool`): a generated design's
/// workspace manifest, with the one member `anchor` instead of `c/*`, so that the runtime crate gets the same profile
/// (opt-level 2, 16 codegen units, ...) and cargo reuses the build in the design's target directory.
#[must_use]
pub fn rt_pool_manifest() -> String {
    format!(
        "{}\n{NON_MEMBER_PROFILE}",
        workspace_base().replace("members = [\"c/*\"]", "members = [\"anchor\"]")
    )
}

/// The profile of every package that is not a workspace member (the runtime, its dependencies and their build scripts), at the
/// pool's level whatever the design's own `opt-level` is. Cargo mixes the resolved profile of a crate and of its dependencies into the
/// `-C metadata` of the crate, so the pool's manifest ([`rt_pool_manifest`]) and every design's manifest must resolve them the same way
/// -- including the build scripts, which the `"*"` override reaches too (`tests/rt_prebuilt.rs`).
const NON_MEMBER_PROFILE: &str = "[profile.release.package.\"*\"]\nopt-level = 2\n";

/// [`WORKSPACE_TOML`] with `panic = "abort"` unless `CARC_PANIC_UNWIND=1`.
///
/// Nothing in a generated model catches a Rust panic (an SV `disable` is the kernel's own unwind
/// table, `coro.rs`), so a panic is a bug report either way; with `abort` the compiler drops every
/// landing pad and cleanup edge from the straight-line unit and cluster code.
fn workspace_base() -> String {
    let base = if std::env::var_os("CARC_PANIC_UNWIND").is_some() {
        WORKSPACE_TOML.to_string()
    } else {
        WORKSPACE_TOML.replace(
            "incremental = false\n",
            "incremental = false\npanic = \"abort\"\n",
        )
    };
    // `CARC_DEBUG_LINES=1`: line tables in the model (byte attribution to generated source lines; no code change).
    if std::env::var_os("CARC_DEBUG_LINES").is_some() {
        base.replace("debug = false", "debug = \"line-tables-only\"")
    } else {
        base
    }
}

const WORKSPACE_TOML: &str = "[workspace]\nresolver = \"3\"\nmembers = [\"c/*\"]\n\n[profile.release]\nopt-level = 2\ncodegen-units = 16\nlto = \"off\"\ndebug = false\nincremental = false\n";

/// Write `path` only when the content differs (keeps mtimes, so cargo does not rebuild).
fn write_if_changed(path: &Path, content: &[u8], count: &mut usize) -> std::io::Result<()> {
    if std::fs::read(path).is_ok_and(|old| old == content) {
        return Ok(());
    }
    if let Some(p) = path.parent() {
        std::fs::create_dir_all(p)?;
    }
    std::fs::write(path, content)?;
    *count += 1;
    Ok(())
}

/// `RUSTFLAGS` for building a generated workspace: `existing` (the caller's value) plus
/// `-C relro-level=partial`.
///
/// rustc defaults to full RELRO on x86-64 Linux and then disables the PLT, so every call from one
/// generated crate to a function of another (a cluster calling its unit functions: 66 000 of them
/// in NVDLA) is `call *foo@GOTPCREL(%rip)`, an indirect call through the GOT that the linker does
/// not relax (rustc emits the non-relaxable relocation). With partial RELRO the call is
/// `call foo@PLT`, which the linker resolves to a direct `call foo` for a function defined in the
/// executable. A model that executes tens of thousands of distinct call sites per simulated cycle
/// is front-end bound and a synthetic 20 000-function benchmark runs 1.6-2x faster with direct
/// calls (docs/spikes/v8-nvdla2.md). `CARC_FULL_RELRO=1` keeps rustc's default.
///
/// `CARC_EMIT_RELOCS=1` adds `-C link-arg=-Wl,--emit-relocs`: the executable keeps its relocations,
/// which `llvm-bolt` needs to reorder whole functions (`tools/bench/bolt.sh`). Off by default (the
/// relocation sections make the file about a third larger; the loaded image is unchanged).
#[must_use]
pub fn rustflags(existing: &str) -> String {
    let base = rustflags_with(
        existing,
        std::env::var_os("CARC_EMIT_RELOCS").is_some(),
        std::env::var_os("CARC_NO_EXT_TSP").is_none(),
    );
    let base = with_cmov(&base, std::env::var_os("CARC_CMOV_CONVERTER").is_none());
    let env = |k: &str| std::env::var(k).ok().filter(|v| !v.is_empty());
    match pgo_flags(
        env("CARC_RUSTC_PGO_GEN").as_deref(),
        env("CARC_RUSTC_PGO_USE").as_deref(),
        &base,
    ) {
        None => base,
        Some(f) if base.is_empty() => f,
        Some(f) => format!("{base} {f}"),
    }
}

/// `flags` plus `-C llvm-args=-x86-cmov-converter=false` when `on` and `flags` do not name the pass. LLVM's x86 cmov
/// converter turns the `select`s of the generated lane logic back into branches; keeping the cmov takes EH2 `dhry_mt`
/// -1 to -6 % of its cycles (-15 % branch misses), EH1 -2.2 %, BlackParrot -0.8 %, and leaves E902, Vortex and Servant
/// equal (lane v9-o0hot). `CARC_CMOV_CONVERTER=1` keeps LLVM's default.
fn with_cmov(flags: &str, on: bool) -> String {
    if !on || flags.contains("x86-cmov-converter") {
        return flags.to_string();
    }
    if flags.is_empty() {
        "-C llvm-args=-x86-cmov-converter=false".to_string()
    } else {
        format!("{flags} -C llvm-args=-x86-cmov-converter=false")
    }
}

/// Profile-guided build of a workspace generated with the cold-section rule: drop the section attribute of the cold functions in the
/// `.rs` files under `root` (the profile places them; lane v9-bp5). Returns the changed files, for [`restore_cold_section`].
/// `CARC_PGO_KEEP_COLD_SECTION=1` leaves the files alone.
#[must_use]
pub fn drop_cold_section_for_pgo(root: &Path) -> Vec<PathBuf> {
    if std::env::var_os("CARC_PGO_KEEP_COLD_SECTION").is_some() {
        return Vec::new();
    }
    // a crate that takes no profile keeps its cold section (nothing would place its functions otherwise)
    let skip: Vec<PathBuf> = pgo_plain_crates(root)
        .iter()
        .map(|n| root.join("c").join(n))
        .collect();
    coldsec::unmark_workspace(root, &skip)
}

/// The packages of the generated workspace at `root` whose manifest builds them at opt-level 0 or 1 (`[profile.release.package.<name>]`
/// with `opt-level = 0|1`): the four-state body crates, the start-up and huge-function crates. They hold cold or slow-path code.
#[must_use]
pub fn low_opt_crates(root: &Path) -> Vec<String> {
    let Ok(t) = std::fs::read_to_string(root.join("Cargo.toml")) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    let mut cur: Option<String> = None;
    for l in t.lines() {
        let l = l.trim();
        if l.starts_with('[') {
            cur = l
                .strip_prefix("[profile.release.package.")
                .and_then(|r| r.strip_suffix(']'))
                .map(|n| n.trim_matches('"').to_owned());
        } else if let Some(n) = &cur
            && let Some(v) = l.strip_prefix("opt-level")
            && matches!(v.trim_start_matches([' ', '=']).trim(), "0" | "1")
        {
            out.push(n.clone());
        }
    }
    out
}

/// The crates of the generated workspace at `root` that take no profile in the self-profile build, so that the instrumented and the
/// profile build compile each of them once (same flags, same sources, one target directory): the [`low_opt_crates`] and every crate
/// they depend on (a changed dependency rebuilds its dependents). Empty when that would leave the profile with too little to say: the
/// dependencies of the low crates then hold more than a quarter of the generated source (BlackParrot: a start-up crate sits on top
/// of nearly every function crate), and every crate takes the profile as before. Opt-in: `CARC_PGO_SHARE_COLD=1`.
#[must_use]
pub fn pgo_plain_crates(root: &Path) -> Vec<String> {
    // Off by default: the four-state body crates then lack the profile's placement and run slower where the slow bodies are
    // executed a lot (Vortex mini saxpy +9.7 % cycles, VeeR-EH1 dhry +4 %) for -27 to -35 % of the build's CPU seconds.
    if std::env::var_os("CARC_PGO_SHARE_COLD").is_none() {
        return Vec::new();
    }
    let low = low_opt_crates(root);
    if low.is_empty() {
        return Vec::new();
    }
    let deps_of = |n: &str| -> Vec<String> {
        std::fs::read_to_string(root.join("c").join(n).join("Cargo.toml"))
            .unwrap_or_default()
            .lines()
            .filter_map(|l| {
                let (name, rest) = l.split_once(" = ")?;
                (rest.contains("path = \"../")).then(|| name.trim().to_owned())
            })
            .collect()
    };
    let size = |n: &str| -> u64 {
        std::fs::read_dir(root.join("c").join(n).join("src"))
            .map(|rd| {
                rd.flatten()
                    .filter_map(|e| e.metadata().ok())
                    .map(|m| m.len())
                    .sum()
            })
            .unwrap_or(0)
    };
    let mut plain: Vec<String> = low.clone();
    let mut todo = low.clone();
    while let Some(n) = todo.pop() {
        for d in deps_of(&n) {
            if !plain.contains(&d) {
                plain.push(d.clone());
                todo.push(d);
            }
        }
    }
    let total: u64 = std::fs::read_dir(root.join("c"))
        .map(|rd| {
            rd.flatten()
                .map(|e| size(&e.file_name().to_string_lossy()))
                .sum()
        })
        .unwrap_or(0);
    let hot_deps: u64 = plain
        .iter()
        .filter(|n| !low.contains(n))
        .map(|n| size(n))
        .sum();
    if hot_deps * 4 > total {
        return Vec::new();
    }
    plain.sort();
    plain
}

/// Undo [`drop_cold_section_for_pgo`] (the profile-guided build failed and the normal build follows).
pub fn restore_cold_section(files: &[PathBuf]) {
    coldsec::remark_files(files);
}

/// The rustc profile-guided-optimisation flags of the opt-in two-pass build (lane v8-xbody; `tools/bench/pgo_rustc.sh`):
/// `CARC_RUSTC_PGO_GEN=<dir>` builds an instrumented model (it writes `*.profraw` into `<dir>` or `$LLVM_PROFILE_FILE`),
/// `CARC_RUSTC_PGO_USE=<file.profdata>` builds with the merged profile. The profile decides block layout, inlining and
/// hot/cold function placement; the model's behaviour is unchanged. EL2 at the LRM default is front-end bound (1.5x the
/// L1i misses, 14x the iTLB misses and 4x the decoder redirects of its two-state build) and the profile removes 14 to 18 %
/// of its cycles. The same profile file with the same generated code gives the same binary. `GEN` wins when both are set;
/// a caller's own `profile-` flag wins over both.
#[must_use]
pub fn pgo_flags(gen_dir: Option<&str>, use_file: Option<&str>, existing: &str) -> Option<String> {
    if existing.contains("profile-generate") || existing.contains("profile-use") {
        return None;
    }
    match (gen_dir, use_file) {
        (Some(d), _) => Some(format!("-C profile-generate={d}")),
        (None, Some(f)) => Some(format!(
            "-C profile-use={f} -C llvm-args=-pgo-warn-missing-function=false"
        )),
        (None, None) => None,
    }
}

fn rustflags_with(existing: &str, emit_relocs: bool, ext_tsp: bool) -> String {
    let mut out = existing.to_string();
    let mut add = |f: &str| {
        if !out.is_empty() {
            out.push(' ');
        }
        out.push_str(f);
    };
    if std::env::var_os("CARC_FULL_RELRO").is_none() && !existing.contains("relro-level") {
        add("-C relro-level=partial");
    }
    if emit_relocs && !existing.contains("emit-relocs") {
        add("-C link-arg=-Wl,--emit-relocs");
    }
    if ext_tsp && !existing.contains("ext-tsp") {
        add("-C llvm-args=-enable-ext-tsp-block-placement=true");
    }
    out
}

/// Cargo profile used by [`build`].
pub const PROFILE: &str = "release";

/// The nightly that generated designs are compiled with by default (lane v10-nightly2). The ONE place the pin lives; move it
/// deliberately (docs/build.md, "Moving the pinned nightly"). `CARC_NIGHTLY_PIN=<toolchain>` overrides it for one run (tests,
/// trying a newer nightly).
pub const PINNED_NIGHTLY: &str = "nightly-2026-11-17";

/// Generated source (bytes of `.rs`) above which the DEFAULT toolchain is stable, not the nightly (`CARC_NIGHTLY_MAX_BYTES`
/// overrides; 0 = no limit). nightly-2026-11-17 compiled NVDLA's instrumented build several times slower than stable (one
/// 5 MB crate: more than 114 minutes against about 25), so the very large designs keep stable until the pin moves
/// (docs/spikes/v10-nightly2.md). An explicit `CARC_RUSTC_TOOLCHAIN` is never overridden.
pub const NIGHTLY_MAX_BYTES: u64 = 128 << 20;

static DESIGN_BYTES: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(u64::MAX);

/// Tell [`rustc_toolchain`] how large the generated design is. Call once, after generation and before the first build step.
pub fn note_design_bytes(bytes: u64) {
    DESIGN_BYTES.store(bytes, std::sync::atomic::Ordering::Relaxed);
}

/// What [`rustc_toolchain`] picks before the design size matters: `(toolchain, chosen_by_default)`.
fn base_toolchain() -> &'static (Option<String>, bool) {
    static CHOICE: std::sync::OnceLock<(Option<String>, bool)> = std::sync::OnceLock::new();
    CHOICE.get_or_init(|| {
        let var = std::env::var("CARC_RUSTC_TOOLCHAIN").ok();
        match var.as_deref() {
            Some("" | "stable") => (None, false),
            Some(t) => (Some(t.to_string()), false),
            None => {
                let pin = std::env::var("CARC_NIGHTLY_PIN")
                    .ok()
                    .filter(|v| !v.is_empty())
                    .unwrap_or_else(|| PINNED_NIGHTLY.to_string());
                if nightly_usable(&pin) {
                    (Some(pin), true)
                } else {
                    eprintln!(
                        "%Warning: carcilator: toolchain {pin} (with the llvm-tools component) is not installed; building the design \
                         with the stable toolchain (install it: rustup toolchain install {pin} --profile minimal && rustup component add \
                         llvm-tools --toolchain {pin}; CARC_RUSTC_TOOLCHAIN=stable silences this)"
                    );
                    (None, false)
                }
            }
        }
    })
}

/// `CARC_RUSTC_TOOLCHAIN` unset: the [`PINNED_NIGHTLY`] when it is installed and has its own `llvm-profdata` and the design is
/// below [`NIGHTLY_MAX_BYTES`], else stable (one warning when the nightly is missing). `stable` (or empty) forces the stable
/// toolchain; any other value is a rustup toolchain used as given. The answer cannot change after [`note_design_bytes`], so the
/// instrumented build, the profile build, the runtime pool and the design never disagree.
#[must_use]
pub fn rustc_toolchain() -> Option<String> {
    let (tc, by_default) = base_toolchain();
    if *by_default {
        let max = std::env::var("CARC_NIGHTLY_MAX_BYTES")
            .ok()
            .and_then(|v| v.parse::<u64>().ok())
            .unwrap_or(NIGHTLY_MAX_BYTES);
        let bytes = DESIGN_BYTES.load(std::sync::atomic::Ordering::Relaxed);
        if max > 0 && bytes != u64::MAX && bytes > max {
            static WARN: std::sync::Once = std::sync::Once::new();
            WARN.call_once(|| {
                eprintln!(
                    "carcilator: the generated design is {:.1} MB (> {:.1} MB): building it with the stable toolchain (CARC_RUSTC_TOOLCHAIN=<toolchain> or CARC_NIGHTLY_MAX_BYTES=0 overrides)",
                    bytes as f64 / 1_048_576.0,
                    max as f64 / 1_048_576.0
                );
            });
            return None;
        }
    }
    tc.clone()
}

/// Is `tc` a nightly rustup toolchain that runs and ships `llvm-profdata` (the self-profile needs the toolchain's own)?
fn nightly_usable(tc: &str) -> bool {
    let mut rc =
        std::process::Command::new(std::env::var("RUSTC").unwrap_or_else(|_| "rustc".into()));
    rc.env("RUSTUP_TOOLCHAIN", tc);
    let Some(v) = rc.arg("-vV").output().ok().filter(|o| o.status.success()) else {
        return false;
    };
    let v = String::from_utf8_lossy(&v.stdout);
    let Some(host) = v.lines().find_map(|l| l.strip_prefix("host: ")) else {
        return false;
    };
    if !v
        .lines()
        .any(|l| l.starts_with("release:") && l.contains("nightly"))
    {
        return false; // e.g. RUSTC names a fixed compiler that ignores RUSTUP_TOOLCHAIN
    }
    let mut sr =
        std::process::Command::new(std::env::var("RUSTC").unwrap_or_else(|_| "rustc".into()));
    sr.env("RUSTUP_TOOLCHAIN", tc);
    sr.args(["--print", "sysroot"])
        .output()
        .ok()
        .filter(|o| o.status.success())
        .is_some_and(|o| {
            std::path::Path::new(String::from_utf8_lossy(&o.stdout).trim())
                .join("lib/rustlib")
                .join(host)
                .join("bin/llvm-profdata")
                .is_file()
        })
}

/// Make a child `cargo`/`rustc` command use [`rustc_toolchain`] (through `RUSTUP_TOOLCHAIN`).
pub fn apply_toolchain(cmd: &mut std::process::Command) {
    if let Some(t) = rustc_toolchain() {
        cmd.env("RUSTUP_TOOLCHAIN", t);
    }
}

/// The rustc flags that give the front end `n` threads (`None`: one). The stable pinned compiler takes `-Zthreads=<n>`
/// (through `RUSTC_BOOTSTRAP`); a nightly with the parallel front end on by default (>= 2026-11-14, two threads) takes
/// `-Zunstable-options --jobs-frontend=<n>` (`-Zthreads` is deprecated there). With a toolchain selected the answer
/// is always explicit, so that "no threads" means one thread, not the nightly's default.
#[must_use]
pub fn frontend_threads_flags(n: Option<usize>) -> Vec<String> {
    frontend_threads_flags_for(rustc_toolchain().is_some(), n)
}

fn frontend_threads_flags_for(nightly: bool, n: Option<usize>) -> Vec<String> {
    if nightly {
        vec![
            "-Zunstable-options".into(),
            format!("--jobs-frontend={}", n.unwrap_or(1)),
        ]
    } else {
        n.map(|n| format!("-Zthreads={n}")).into_iter().collect()
    }
}

/// `cargo build --offline` the generated binary into `target_dir`; returns the executable path.
///
/// # Errors
/// If cargo fails (its stderr is the error message).
pub fn build(report: &GenReport, target_dir: &Path) -> std::io::Result<PathBuf> {
    let mut cmd = std::process::Command::new("cargo");
    apply_toolchain(&mut cmd);
    let out = cmd
        .args(["build", "--offline", "--release", "-p", &report.binary])
        .arg("--manifest-path")
        .arg(report.workspace.join("Cargo.toml"))
        .env("CARGO_TARGET_DIR", target_dir)
        .env(
            "RUSTFLAGS",
            rustflags_for(
                &report.workspace,
                &std::env::var("RUSTFLAGS").unwrap_or_default(),
            ),
        )
        // rustc recurses on nested expressions and blocks; a generated unit nests deeper than the
        // default 8 MB thread stack allows (XuanTie-C910: SIGSEGV in a 100 MB crate).
        .env(
            "RUST_MIN_STACK",
            std::env::var("RUST_MIN_STACK").unwrap_or_else(|_| "1073741824".to_string()),
        )
        .output()?;
    if !out.status.success() {
        return Err(std::io::Error::other(format!(
            "cargo build of generated crate {} failed:\n{}",
            report.binary,
            String::from_utf8_lossy(&out.stderr)
        )));
    }
    Ok(target_dir.join(PROFILE).join(&report.exe))
}

#[cfg(test)]
mod unroll_tests {
    use super::*;

    #[test]
    fn a_single_crate_manifest_carries_the_unroll_marker() {
        let t = workspace_toml_with(16 << 20, false);
        assert!(t.starts_with(UNROLL_MARK), "{t}");
        assert!(t.ends_with(&workspace_base()), "{t}");
    }

    #[test]
    fn a_split_design_and_the_switch_have_no_marker() {
        assert_eq!(
            workspace_toml_with(SPLIT_MIN_BYTES, false),
            workspace_base()
        );
        assert_eq!(workspace_toml_with(1 << 20, true), workspace_base());
    }

    #[test]
    fn rustc_pgo_flags_are_opt_in_and_the_generating_build_wins() {
        assert_eq!(pgo_flags(None, None, ""), None);
        assert_eq!(
            pgo_flags(Some("/p"), Some("/q.profdata"), "").as_deref(),
            Some("-C profile-generate=/p")
        );
        assert_eq!(
            pgo_flags(None, Some("/q.profdata"), "").as_deref(),
            Some("-C profile-use=/q.profdata -C llvm-args=-pgo-warn-missing-function=false")
        );
        assert_eq!(pgo_flags(None, Some("/q"), "-C profile-use=/own"), None);
    }

    #[test]
    fn the_cmov_converter_is_off_unless_the_caller_names_it() {
        assert_eq!(
            with_cmov("", true),
            "-C llvm-args=-x86-cmov-converter=false"
        );
        assert_eq!(
            with_cmov("-C relro-level=partial", true),
            "-C relro-level=partial -C llvm-args=-x86-cmov-converter=false"
        );
        assert_eq!(
            with_cmov("-C relro-level=partial", false),
            "-C relro-level=partial"
        );
        let own = "-C llvm-args=-x86-cmov-converter=true";
        assert_eq!(with_cmov(own, true), own);
    }

    /// The hot crates are built at -O3 up to the measured source size and at -O2 beyond it; the one-crate manifest takes the same
    /// level, and `CARCILATOR_SPLIT_OPT` overrides both.
    #[test]
    fn hot_crates_are_o3_up_to_the_measured_size() {
        assert_eq!(hot_opt_level(1 << 20), 3);
        assert_eq!(hot_opt_level(HOT_O3_MAX_BYTES), 3);
        assert_eq!(hot_opt_level(HOT_O3_MAX_BYTES + 1), 2);
        assert!(workspace_toml(1 << 20).contains("opt-level = 3"));
    }

    /// The runtime and its dependencies are built at the pool's level (opt-level 2) whatever the design's level is, so that the pooled build is the one
    /// the design links (`tests/rt_prebuilt.rs`).
    #[test]
    fn the_one_crate_manifest_keeps_the_runtime_at_the_pool_level() {
        let t = workspace_toml(1 << 20);
        assert!(t.contains("opt-level = 3"));
        assert!(t.contains(NON_MEMBER_PROFILE), "{t}");
        assert!(rt_pool_manifest().contains(NON_MEMBER_PROFILE));
    }

    #[test]
    fn emit_relocs_is_opt_in() {
        assert_eq!(rustflags_with("", false, false), "-C relro-level=partial");
        assert_eq!(
            rustflags_with("-C opt-level=1", true, false),
            "-C opt-level=1 -C relro-level=partial -C link-arg=-Wl,--emit-relocs"
        );
        assert_eq!(
            rustflags_with("-C link-arg=-Wl,--emit-relocs", true, false),
            "-C link-arg=-Wl,--emit-relocs -C relro-level=partial"
        );
    }

    /// LLVM's block placement with the ext-TSP model (lane v8-front): hot paths of a function are laid out
    /// contiguously without a profile (BlackParrot dhry: beyond-L2 instruction fills -24 % to -38 %).
    /// `CARC_NO_EXT_TSP=1` leaves LLVM's default placement; a caller's own ext-tsp flag wins.
    #[test]
    fn ext_tsp_block_placement_is_a_flag_with_an_off_switch() {
        assert_eq!(
            rustflags_with("", false, true),
            "-C relro-level=partial -C llvm-args=-enable-ext-tsp-block-placement=true"
        );
        let own = rustflags_with(
            "-C llvm-args=-enable-ext-tsp-block-placement=false",
            false,
            true,
        );
        assert_eq!(own.matches("ext-tsp").count(), 1, "{own}");
        assert!(!rustflags_with("", false, false).contains("ext-tsp"));
    }

    #[test]
    fn the_flag_follows_the_marker() {
        let dir = std::env::temp_dir().join(format!("carc-unroll-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("Cargo.toml"), workspace_toml_with(1 << 20, false)).unwrap();
        let on = rustflags_for(&dir, "");
        assert!(on.contains("-C llvm-args=-unroll-threshold=1000"), "{on}");
        assert!(on.contains("-C llvm-args=-align-all-functions=7"), "{on}");
        assert!(on.contains("relro-level=partial"), "{on}");
        // a caller's own alignment wins
        let own = rustflags_for(&dir, "-C llvm-args=-align-all-functions=5");
        assert!(own.contains("=5") && !own.contains("=7"), "{own}");
        // a caller's own threshold wins
        let own = rustflags_for(&dir, "-C llvm-args=-unroll-threshold=77");
        assert!(!own.contains("=1000") && own.contains("=77"), "{own}");
        std::fs::write(dir.join("Cargo.toml"), workspace_base()).unwrap();
        assert!(!rustflags_for(&dir, "").contains("unroll"));
        assert!(!rustflags_for(&dir, "").contains("align-all-functions"));
        // a split design within the size limit marks itself for the alignment only (no unroll threshold)
        std::fs::write(
            dir.join("Cargo.toml"),
            format!("{ALIGN_MARK}{}", workspace_base()),
        )
        .unwrap();
        let split = rustflags_for(&dir, "");
        assert!(
            split.contains("-C llvm-args=-align-all-functions=7"),
            "{split}"
        );
        assert!(!split.contains("unroll"), "{split}");
        let _ = std::fs::remove_dir_all(&dir);
    }
}

#[cfg(test)]
mod pgo_crate_tests {
    use super::*;

    fn workspace(tag: &str, manifest: &str, crates: &[(&str, &[&str], usize)]) -> PathBuf {
        let root = std::env::temp_dir().join(format!("carc-plain-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("c")).unwrap();
        std::fs::write(root.join("Cargo.toml"), manifest).unwrap();
        for (n, deps, bytes) in crates {
            std::fs::create_dir_all(root.join("c").join(n).join("src")).unwrap();
            let mut t = String::from(
                "[package]\nname = \"x\"\n\n[dependencies]\ncarcilator-rt = { path = \"/rt\" }\n",
            );
            for d in *deps {
                t.push_str(&format!("{d} = {{ path = \"../{d}\" }}\n"));
            }
            std::fs::write(root.join("c").join(n).join("Cargo.toml"), t).unwrap();
            std::fs::write(
                root.join("c").join(n).join("src/lib.rs"),
                "x".repeat(*bytes),
            )
            .unwrap();
        }
        root
    }

    const MANIFEST: &str = "[profile.release]\nopt-level = 3\n\n[profile.release.package.carcilator-rt]\nopt-level = 2\n\n[profile.release.package.n_c1]\nopt-level = 1\n\n[profile.release.package.n_c2]\nopt-level = 0\n\n[profile.release.package.n_c3]\nopt-level = 3\n";

    #[test]
    fn the_low_opt_crates_are_the_ones_the_manifest_builds_at_level_0_or_1() {
        let root = workspace(
            "low",
            MANIFEST,
            &[("n_c0", &[], 10), ("n_c1", &["n_c0"], 10)],
        );
        assert_eq!(low_opt_crates(&root), vec!["n_c1", "n_c2"]);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_crate_that_takes_no_profile_drags_its_dependencies_along_unless_they_are_most_of_the_source()
     {
        let _g = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        unsafe { std::env::set_var("CARC_PGO_SHARE_COLD", "1") };
        // c0 (types) is a dependency of the low crate c1: small, so c0 and c1 are plain and top (hot) is not
        let root = workspace(
            "share",
            MANIFEST,
            &[
                ("n_c0", &[], 10),
                ("n_c1", &["n_c0"], 100),
                ("n_top", &["n_c0", "n_c1"], 100),
            ],
        );
        assert_eq!(pgo_plain_crates(&root), vec!["n_c0", "n_c1", "n_c2"]);
        let _ = std::fs::remove_dir_all(&root);
        // the low crate sits on a big hot crate (BlackParrot): nothing is shared
        let root = workspace(
            "noshare",
            MANIFEST,
            &[
                ("n_c0", &[], 10),
                ("n_c4", &["n_c0"], 500),
                ("n_c1", &["n_c4"], 100),
            ],
        );
        assert!(pgo_plain_crates(&root).is_empty());
        let _ = std::fs::remove_dir_all(&root);
        unsafe { std::env::remove_var("CARC_PGO_SHARE_COLD") };
        let root = workspace(
            "off",
            MANIFEST,
            &[("n_c0", &[], 10), ("n_c1", &["n_c0"], 100)],
        );
        assert!(pgo_plain_crates(&root).is_empty(), "off by default");
        let _ = std::fs::remove_dir_all(&root);
    }

    static ENV_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
}

#[cfg(test)]
mod toolchain_flag_tests {
    use super::frontend_threads_flags_for as f;

    #[test]
    fn stable_gets_zthreads_only_when_threads_are_wanted() {
        assert_eq!(f(false, Some(4)), ["-Zthreads=4"]);
        assert!(f(false, None).is_empty());
    }

    #[test]
    fn a_selected_toolchain_gets_jobs_frontend_and_never_the_nightly_default() {
        assert_eq!(
            f(true, Some(4)),
            ["-Zunstable-options", "--jobs-frontend=4"]
        );
        // no threads means ONE on a nightly whose own default is two
        assert_eq!(f(true, None), ["-Zunstable-options", "--jobs-frontend=1"]);
    }
}
