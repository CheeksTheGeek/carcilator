// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Shared helpers: build CIR, run it on the interpreter and as generated Rust, compare.
#![allow(dead_code)]
use carc_interp::{ExitStatus, Interp, RtOptions, XInitial};
use carc_ir::*;
use carcilator_rt::context::Context;

pub fn var(name: &str, ty: TypeId) -> Var {
    Var {
        name: Symbol::new(name),
        ty,
        kind: VarKind::Variable {
            lifetime: Lifetime::Static,
        },
        init: None,
        attrs: VarAttrs::default(),
        loc: SrcLoc::NONE,
    }
}

pub fn module(f: impl FnOnce(&mut Design, &mut Definition)) -> Design {
    let mut d = Design::new();
    let mut def = Definition::new("t", DefKind::Module);
    f(&mut d, &mut def);
    let did = d.defs.push(def);
    let inst = d.insts.push(Instance {
        name: Symbol::new("t"),
        def: did,
        parent: None,
        children: vec![],
        ports: vec![],
        loc: SrcLoc::NONE,
    });
    d.tops.push(inst);
    verify(&d).expect("design verifies");
    d
}

pub fn one_initial(
    vars: &[(&str, u32)],
    f: impl FnOnce(&mut BodyBuilder, &[VarId], &[TypeId]),
) -> Design {
    module(|d, def| {
        let mut ids = Vec::new();
        let mut tys = Vec::new();
        for (n, w) in vars {
            let ty = d.types.bits(*w, false, true);
            ids.push(def.vars.push(var(n, ty)));
            tys.push(ty);
        }
        let mut b = BodyBuilder::new(&mut d.types);
        f(&mut b, &ids, &tys);
        let body = def.bodies.push(b.finish());
        def.procs.push(Process {
            kind: ProcKind::Initial,
            sens: Sensitivity::None,
            body,
            loc: SrcLoc::NONE,
        });
    })
}

/// End the current block with `$finish`.
pub fn fin(b: &mut BodyBuilder) {
    b.terminate(Terminator::Finish(FinishKind::Finish(1)));
}

/// End the current block with `$stop`.
pub fn stop(b: &mut BodyBuilder) {
    b.terminate(Terminator::Finish(FinishKind::Stop(1)));
}

pub fn show(b: &mut BodyBuilder, v: ValueId) {
    b.display(DisplayKind::Display, "%b", &[v]);
}

/// Interpreter run: (exit code, stdout), configured like `carcilator --interp`.
pub fn interp(d: &Design) -> (i32, String) {
    let opts = RtOptions {
        x_initial: XInitial::Zero,
        wake_verilator_order: true,
        max_activations: 200_000,
        ..RtOptions::default()
    };
    let mut i = Interp::new(d, opts, Context::for_test());
    let code = match i.run() {
        ExitStatus::Finish | ExitStatus::Quiescent => 0,
        _ => 1,
    };
    (code, String::from_utf8_lossy(i.ctx.captured()).into_owned())
}

pub fn rust_equals_interp(d: &Design, name: &str) {
    let want = interp(d);
    let got = run_generated(d, name);
    assert_eq!(want, got, "{name}: generated Rust differs from interpreter");
}

/// Generate, build and run `d`; (exit code, stdout). All designs of one test binary share one
/// cargo workspace and target directory; cargo invocations are serialised.
pub fn run_generated(d: &Design, name: &str) -> (i32, String) {
    use std::sync::Mutex;
    static CARGO: Mutex<()> = Mutex::new(());
    let bin = std::env::current_exe()
        .ok()
        .and_then(|p| p.file_stem().map(|s| s.to_string_lossy().into_owned()))
        .unwrap_or_default();
    let tmp = std::env::var_os("TMPDIR")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(std::env::temp_dir);
    let dir = tmp.join(format!("carc-cg-{bin}"));
    // The test binary's name is the same in every worktree that shares a target directory, so a
    // workspace left by another checkout lists member crates whose runtime paths no longer exist.
    static FRESH: std::sync::Once = std::sync::Once::new();
    FRESH.call_once(|| {
        let _ = std::fs::remove_dir_all(&dir);
    });
    let target = std::env::var_os("CARGO_TARGET_DIR")
        .map(|p| std::path::PathBuf::from(p).join("codegen-tests"))
        .unwrap_or_else(|| tmp.join("carc-cg-target"));
    let prefix: String = format!("t_{name}")
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
        .collect();
    let opts = carc_codegen_rust::GenOptions {
        crate_prefix: prefix,
        ..Default::default()
    };
    let exe = {
        let _g = CARGO.lock().unwrap_or_else(|e| e.into_inner());
        let rep = carc_codegen_rust::generate(d, &opts, &dir)
            .unwrap_or_else(|e| panic!("{name}: generate failed: {e}"));
        carc_codegen_rust::build(&rep, &target).unwrap_or_else(|e| panic!("{name}: {e}"))
    };
    let out = std::process::Command::new(&exe)
        .output()
        .unwrap_or_else(|e| panic!("{name}: run {}: {e}", exe.display()));
    // The end-of-run summary has wall-clock figures; the interpreter helper does not print it.
    let text: String = String::from_utf8_lossy(&out.stdout)
        .split_inclusive('\n')
        .filter(|l| !(l.starts_with("- S i m u l a t i o n") || l.starts_with("- Verilator: ")))
        .collect();
    (out.status.code().unwrap_or(-1), text)
}
