// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! The split of `static_eval` for a design with thousands of clocked groups (lane v8-cal4). NVDLA
//! (16 000 groups) uses the dispatching form: group masks in `fw`, `crunN`/`ccmN` calls between
//! the `if gN` blocks. `evalsplit.rs` only knew the plain form, refused this one and left a 9 MB
//! `static_eval` (rustc needed more than 11 GB for that one function). The threshold is lowered
//! with `CARC_EVALSPLIT_MIN` so a small design reaches the shape.
mod common;
use common::*;
use std::path::PathBuf;

fn env_lock() -> std::sync::MutexGuard<'static, ()> {
    static LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
    LOCK.lock().unwrap_or_else(|e| e.into_inner())
}

fn elaborate_src(name: &str, src: &str) -> carc_ir::Design {
    let dir = std::env::var_os("TMPDIR")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir)
        .join("carc-cn-evalsplit");
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join(format!("{name}.sv"));
    std::fs::write(&path, src).unwrap();
    let opts = carc_options::options::Options::parse(&[
        "--binary".to_string(),
        "-Wno-fatal".to_string(),
        "--timing".to_string(),
        path.display().to_string(),
    ])
    .expect("options");
    let mut diag = carc_util::Diag::new_buffered();
    let sd = carc_front::compile(&opts, &mut diag).expect("slang design");
    assert_eq!(diag.error_count(), 0, "{}", diag.take_output());
    let mut d = carc_elab::elaborate(&sd, &mut diag);
    assert_eq!(diag.error_count(), 0, "{}", diag.take_output());
    carc_opt::optimize(&mut d, &carc_opt::Options::default());
    carc_ir::verify(&d).expect("verifies");
    d
}

/// Many gated clocks, so the clocked groups dispatch through `fw` words.
fn design(n: usize) -> String {
    let mut s = String::from(
        "module top;\n  logic clk = 0; always #5 clk = ~clk;\n  logic [7:0] cnt = 0;\n",
    );
    s.push_str("  always @(posedge clk) cnt <= cnt + 1;\n");
    s.push_str(&format!(
        "  logic [{}:0] gclk; logic [{}:0][3:0] q; logic [{}:0][3:0] r;\n",
        n - 1,
        n - 1,
        n - 1
    ));
    for i in 0..n {
        s.push_str(&format!(
            "  assign gclk[{i}] = clk & cnt[{}];\n  always @(posedge gclk[{i}]) q[{i}] <= q[{i}] + 4'd{};\n  always @(negedge gclk[{i}]) r[{i}] <= q[{i}] ^ r[{i}];\n",
            i % 4,
            1 + i % 7
        ));
    }
    s.push_str("  logic [31:0] sum; always_comb begin sum = 0; for (int i = 0; i < ");
    s.push_str(&format!("{n}; i++) sum += 32'(q[i]) + 32'(r[i]); end\n"));
    s.push_str("  initial begin #2000 $display(\"sum=%0d\", sum); $finish; end\nendmodule\n");
    s
}

#[test]
fn dispatching_groups_are_split_into_functions() {
    let _env = env_lock();
    unsafe { std::env::set_var("CARC_EVALSPLIT_MIN", "1") };
    let d = elaborate_src("es_disp", &design(70));
    let want = interp(&d);
    let got = run_generated(&d, "es_disp");
    unsafe { std::env::remove_var("CARC_EVALSPLIT_MIN") };
    assert_eq!(
        want, got,
        "native differs from the interpreter\n{}\n{}",
        want.1, got.1
    );
    let src = last_source();
    assert!(
        src.contains("fn crun0("),
        "the design does not dispatch through fw words"
    );
    assert!(
        src.contains("fn evr_0("),
        "static_eval was not split (the run section was refused)"
    );
}

/// The first-evaluation sampling of the triggers (`trig_pre` / `trig_post`) is cut into functions of
/// 500 statements once a design has thousands of triggers (NVDLA: one 1.4 MB function, 8 GB).
#[test]
fn trigger_priming_is_chunked() {
    let _env = env_lock();
    let d = elaborate_src("es_trig", &design(600));
    let want = interp(&d);
    let got = run_generated(&d, "es_trig");
    assert_eq!(
        want, got,
        "native differs from the interpreter\n{}\n{}",
        want.1, got.1
    );
    let src = last_source();
    assert!(
        src.contains("fn trig_pre_1(") || src.contains("fn trig_post_1("),
        "trig_pre/trig_post were not chunked"
    );
}
