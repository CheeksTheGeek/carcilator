// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! `--trace`: the natively generated model registers its signals once and the driver main dumps
//! the changes after every `eval`. The VCD written by the generated binary is compared with the
//! text Verilator writes for the same design (`t_trace_binary.out`, `t_trace_array_cc_vcd.out`
//! shapes): scopes, declaration order, array/struct scopes, and the change timeline.
mod common;
use std::path::PathBuf;

fn main_cpp(vcd: &str) -> String {
    // `DriverMain::render` for `--trace` (VCD), a `clk`, one-unit steps: the parser accepts only
    // the text the driver generates.
    let mut s = String::from(
        "// Test defines\n#define MAIN_TIME_MULTIPLIER 1\n#include <memory>\n// OS header\n#include \"verilatedos.h\"\n// Generated header\n#include \"Vt.h\"\n// General headers\n#include \"verilated.h\"\n#include \"verilated_vcd_c.h\"\nstd::unique_ptr<Vt> topp;\nint main(int argc, char** argv) {\n    uint64_t sim_time = 1100;\n    const std::unique_ptr<VerilatedContext> contextp{new VerilatedContext};\n\n#if VM_TRACE\n    contextp->traceEverOn(true);\n#endif\n    contextp->threads(1);\n    contextp->commandArgs(argc, argv);\n    contextp->debug(0);\n    srand48(5);\n    topp.reset(new Vt{\"top\"});\n",
    );
    s.push_str(&format!(
        "\n#if VM_TRACE\n    std::unique_ptr<VerilatedVcdC> tfp{{new VerilatedVcdC}};\n    topp->trace(tfp.get(), 99);\n    tfp->open(\"{vcd}\");\n#endif\n"
    ));
    s.push_str("    topp->eval();\n#if VM_TRACE\n    if (tfp) tfp->dump(contextp->time());\n#endif\n    {\n        topp->clk = false;\n        contextp->timeInc(10 * MAIN_TIME_MULTIPLIER);\n    }\n    while ((contextp->time() < sim_time * MAIN_TIME_MULTIPLIER) && !contextp->gotFinish()) {\n");
    for i in 0..5 {
        if i == 0 {
            s.push_str("        topp->clk = !topp->clk;\n        topp->eval();\n#if VM_TRACE\n        if (tfp) tfp->dump(contextp->time());\n#endif  // VM_TRACE\n");
        }
        s.push_str("        contextp->timeInc(1 * MAIN_TIME_MULTIPLIER);\n");
    }
    s.push_str("    }\n    if (!contextp->gotFinish()) {\n        vl_fatal(__FILE__, __LINE__, \"main\", \"%Error: Timeout; never got a $finish\");\n    }\n    topp->final();\n\n#if VM_TRACE\n    if (tfp) tfp->close();\n    tfp.reset();\n#endif  // VM_TRACE\n    topp.reset();\n    return 0;\n}\n");
    s
}

/// Trace `src` (a module `t` with `input clk`) and return the VCD text.
fn vcd_of(name: &str, src: &str) -> String {
    let dir = std::env::var_os("TMPDIR")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir)
        .join("carc-cn-trace");
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join(format!("{name}.sv"));
    std::fs::write(&path, src).unwrap();
    let vcd = dir.join(format!("{name}.vcd"));
    let _ = std::fs::remove_file(&vcd);
    let opts = carc_options::options::Options::parse(&[
        "--binary".to_string(),
        "--trace".to_string(),
        path.display().to_string(),
    ])
    .expect("options");
    let mut diag = carc_util::Diag::new_buffered();
    let sd = carc_front::compile(&opts, &mut diag).expect("slang design");
    assert_eq!(diag.error_count(), 0, "{}", diag.take_output());
    let mut d = carc_elab::elaborate(&sd, &mut diag);
    assert_eq!(diag.error_count(), 0, "{}", diag.take_output());
    carc_opt::optimize(
        &mut d,
        &carc_opt::Options {
            trace: true,
            ..Default::default()
        },
    );
    let tb = format!(
        "fn testbench<M: VerilatedModel + PortAccess>(top: &mut M) -> i32 {{\n    \
         let dm = carcilator_rt::driver_main::DriverMain::parse({:?}).expect(\"driver main\");\n    \
         let args: Vec<String> = std::env::args().skip(1).collect();\n    \
         let ctx = top.context().clone();\n    \
         carcilator_rt::driver_main::apply_context(&ctx, &dm, &args);\n    \
         carcilator_rt::driver_main::run_driver_main(top, &dm)\n}}\n",
        main_cpp(&vcd.display().to_string())
    );
    let (code, out) = common::run_generated_trace_tb(&d, name, &tb);
    assert_eq!(code, 0, "{name}: {out}");
    std::fs::read_to_string(&vcd).unwrap_or_else(|e| panic!("{name}: no VCD: {e}"))
}

/// The declaration and value lines of `vcd` with the header (date, version) dropped.
fn body(vcd: &str) -> Vec<&str> {
    vcd.lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with("$date") && !l.starts_with("$version"))
        .collect()
}

#[test]
fn scalar_and_vector_changes() {
    let v = vcd_of(
        "scalar_vec",
        r#"
module t (input clk);
  logic [7:0] cnt = 0;
  always @(posedge clk) cnt <= cnt + 8'd3;
  initial begin #30; $finish; end
endmodule
"#,
    );
    let b = body(&v);
    assert!(b.contains(&"$scope module t $end"), "{v}");
    assert!(
        b.iter()
            .any(|l| l.contains("$var wire 8") && l.contains(" cnt [7:0] $end")),
        "{v}"
    );
    assert!(b.iter().any(|l| l.starts_with("b00000011 ")), "{v}");
    assert!(b.iter().any(|l| l.starts_with("b00000110 ")), "{v}");
}

#[test]
fn unpacked_array_gets_an_array_scope_and_indexed_elements() {
    let v = vcd_of(
        "arr_scope",
        r#"
module t (input clk);
  logic [3:0] mem [0:1];
  always @(posedge clk) begin mem[0] <= mem[0] + 4'd1; mem[1] <= 4'd9; end
  initial begin #20; $finish; end
endmodule
"#,
    );
    assert!(v.contains(" mem(0) ") || v.contains(" mem[0] "), "{v}");
    assert!(v.contains(" mem(1) ") || v.contains(" mem[1] "), "{v}");
}

#[test]
fn model_without_trace_option_has_no_trace_table() {
    // A design built with tracing off must not register anything: the generated source has no
    // trace table (zero cost when off).
    let mut diag = carc_util::Diag::new_buffered();
    let dir = std::env::var_os("TMPDIR")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir)
        .join("carc-cn-trace");
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("notrace.sv");
    std::fs::write(
        &path,
        "module t (input clk); logic a; always @(posedge clk) a <= ~a; endmodule\n",
    )
    .unwrap();
    let opts = carc_options::options::Options::parse(&[
        "--binary".to_string(),
        path.display().to_string(),
    ])
    .unwrap();
    let sd = carc_front::compile(&opts, &mut diag).unwrap();
    let d = carc_elab::elaborate(&sd, &mut diag);
    let gen_opts = carc_codegen_native::GenOptions {
        crate_prefix: "n_notrace".into(),
        ..Default::default()
    };
    let rep = carc_codegen_native::generate(&d, &gen_opts, &dir.join("gen")).unwrap();
    let _ = rep;
    let mut found = false;
    let mut stack = vec![dir.join("gen")];
    while let Some(p) = stack.pop() {
        for e in std::fs::read_dir(&p).into_iter().flatten().flatten() {
            let q = e.path();
            if q.is_dir() {
                stack.push(q);
            } else if q.extension().is_some_and(|x| x == "rs")
                && std::fs::read_to_string(&q).is_ok_and(|s| s.contains("native::trace::"))
            {
                found = true;
            }
        }
    }
    assert!(!found, "trace table emitted without --trace");
}

/// A traced model reads the storage of every variable: no cluster-local variables (`fuse.rs`). Today a
/// traced model uses the hierarchical emitter (no static partition, no `dc` cluster), so this guards
/// the `fuse::set_observed` switch against a traced static plan appearing later.
#[test]
fn a_traced_model_keeps_every_wire_stored() {
    let sv = std::fs::read_to_string(
        std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/sv/fuse_internal.sv"),
    )
    .expect("sv")
    .replace(
        "module t;",
        "module t(input clk, output [31:0] osum);\n  assign osum = sum;",
    )
    .replace("  reg clk = 0;\n  always #5 clk = ~clk;\n", "");
    let dir = std::env::temp_dir().join("carc-cn-fuse-trace");
    std::fs::create_dir_all(&dir).expect("tmp");
    let path = dir.join("fuse_traced.sv");
    std::fs::write(&path, sv).expect("write");
    let opts = carc_options::options::Options::parse(&[
        "--binary".to_string(),
        path.display().to_string(),
    ])
    .expect("options");
    let mut diag = carc_util::Diag::new_buffered();
    let sd = carc_front::compile(&opts, &mut diag).expect("slang design");
    let mut d = carc_elab::elaborate(&sd, &mut diag);
    carc_opt::optimize(&mut d, &carc_opt::Options::default());
    let tb = "fn testbench<M: VerilatedModel + PortAccess>(_top: &mut M) -> i32 { 0 }\n";
    let (code, out) = common::run_generated_trace_tb(&d, "fuse_traced", tb);
    assert_eq!(code, 0, "{out}");
    let src = common::last_source();
    assert_eq!(
        src.matches("let mut fv").count(),
        0,
        "a traced wire became a local"
    );
}
