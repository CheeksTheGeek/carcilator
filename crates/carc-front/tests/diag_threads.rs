// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Concurrent `compile` calls must not crash in slang's type-argument diagnostic formatter.
//!
//! slang registers ONE process-wide `TypeArgFormatter` (with mutable `seenTypes` /
//! `typesToDisambiguate` hash sets) as the default for every `DiagnosticEngine`; formatting
//! messages that carry `const Type*` arguments from two threads races on those sets and
//! aborts in boost `unchecked_rehash` (lane v8-idxsel; `docs/spikes/v8-idxsel.md`).

use carc_front::compile;
use carc_options::options::Options;
use carc_util::Diag;

/// A design whose diagnostics carry many type arguments, with same-named alias types so the
/// formatter's `typesToDisambiguate` set is filled as well.
fn source(n: usize) -> String {
    let mut s = String::from(
        "package p1; typedef logic [7:0] t_t; typedef struct packed {logic [3:0] a;} s_t; endpackage\n\
         package p2; typedef logic [3:0] t_t; typedef struct packed {logic [5:0] a;} s_t; endpackage\n\
         module top;\n  import p1::*;\n  p2::t_t x2; p1::t_t x1; p1::s_t s1; p2::s_t s2;\n  string str; real r;\n",
    );
    for i in 0..n {
        s.push_str(&format!(
            "  initial begin x1 = str; x2 = s1; s1 = x2; s2 = s1; s1 = r; str = x2; end // {i}\n"
        ));
    }
    s.push_str("endmodule\n");
    s
}

/// The formatter's hash sets only grow (rehash) while the process warms up, so the abort needs
/// several threads to format their FIRST type-carrying diagnostics at the same moment: the child
/// mode releases `threads` compiles from a barrier, the parent test starts many fresh children.
/// Formats the diagnostics of `threads` prepared designs at the same instant.
fn child_burst_raw(threads: usize) {
    let barrier = std::sync::Arc::new(std::sync::Barrier::new(threads));
    let hs: Vec<_> = (0..threads)
        .map(|_| {
            let barrier = barrier.clone();
            std::thread::spawn(move || {
                let session = sv_lang::Session::new();
                let mut comp = sv_lang::Compilation::new(&session).unwrap();
                comp.add_source(&source(3)).unwrap();
                let design = comp.compile().unwrap();
                barrier.wait();
                // CARC_DIAG_NOLOCK=1 bypasses the lock to show the unfixed behaviour.
                let d = if std::env::var_os("CARC_DIAG_NOLOCK").is_some() {
                    design.diagnostics()
                } else {
                    carc_front::with_diag_format_lock(|| design.diagnostics())
                };
                assert!(
                    d.items()
                        .iter()
                        .any(|i| i.message.contains("implicit conversion"))
                );
            })
        })
        .collect();
    for h in hs {
        h.join().unwrap();
    }
}

fn child_burst(threads: usize) {
    if std::env::var_os("CARC_DIAG_FULL").is_none() {
        return child_burst_raw(threads);
    }
    let dir = std::env::var_os("TMPDIR")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(std::env::temp_dir)
        .join(format!("carc-front-diag-burst-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let barrier = std::sync::Arc::new(std::sync::Barrier::new(threads));
    let hs: Vec<_> = (0..threads)
        .map(|t| {
            let (dir, barrier) = (dir.clone(), barrier.clone());
            std::thread::spawn(move || {
                let path = dir.join(format!("t{t}.sv"));
                std::fs::write(&path, source(3)).unwrap();
                let opts = Options::parse(&[
                    "--binary".to_string(),
                    "-Wno-fatal".to_string(),
                    path.display().to_string(),
                ])
                .unwrap();
                let mut diag = Diag::new_buffered();
                barrier.wait();
                let _ = compile(&opts, &mut diag);
                assert!(diag.take_output().contains("implicit conversion"));
            })
        })
        .collect();
    for h in hs {
        h.join().unwrap();
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn fresh_processes_bursting_type_diagnostics() {
    if std::env::var_os("CARC_DIAG_CHILD").is_some() {
        child_burst(16);
        return;
    }
    let runs: usize = std::env::var("CARC_DIAG_RUNS")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(40);
    let exe = std::env::current_exe().unwrap();
    let mut failed = Vec::new();
    for i in 0..runs {
        let out = std::process::Command::new(&exe)
            .args([
                "--exact",
                "fresh_processes_bursting_type_diagnostics",
                "--nocapture",
            ])
            .env("CARC_DIAG_CHILD", "1")
            .output()
            .unwrap();
        if !out.status.success() {
            let err = String::from_utf8_lossy(&out.stderr);
            failed.push(format!(
                "run {i}: {:?}: {}",
                out.status,
                &err[..err.len().min(300)]
            ));
        }
    }
    assert!(
        failed.is_empty(),
        "{}/{runs} children died:\n{}",
        failed.len(),
        failed.join("\n")
    );
}

#[test]
fn concurrent_compiles_with_type_diagnostics() {
    let dir = std::env::var_os("TMPDIR")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(std::env::temp_dir)
        .join("carc-front-diag-threads");
    std::fs::create_dir_all(&dir).unwrap();
    let threads: usize = std::env::var("CARC_DIAG_THREADS")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(16);
    let iters: usize = std::env::var("CARC_DIAG_ITERS")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(30);
    let hs: Vec<_> = (0..threads)
        .map(|t| {
            let dir = dir.clone();
            std::thread::spawn(move || {
                let path = dir.join(format!("t{t}.sv"));
                std::fs::write(
                    &path,
                    source(
                        std::env::var("CARC_DIAG_LINES")
                            .ok()
                            .and_then(|v| v.parse().ok())
                            .unwrap_or(8),
                    ),
                )
                .unwrap();
                let mut errors = 0usize;
                for _ in 0..iters {
                    let opts = Options::parse(&[
                        "--binary".to_string(),
                        "-Wno-fatal".to_string(),
                        path.display().to_string(),
                    ])
                    .unwrap();
                    let mut diag = Diag::new_buffered();
                    let _ = compile(&opts, &mut diag);
                    let out = diag.take_output();
                    assert!(out.contains("implicit conversion from 'real' to 's_t'"));
                    errors += 1;
                }
                errors
            })
        })
        .collect();
    for h in hs {
        assert_eq!(h.join().unwrap(), iters);
    }
}
