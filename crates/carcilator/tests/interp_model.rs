// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! `InterpModel`: the interpreter behind `VerilatedModel` + `PortAccess`, driven by the same
//! testbench (`tests/shared/dut_tb.rs`) that `carc-codegen-native/tests/shared_tb.rs` runs on the
//! native `Vdut`.
use carc_interp::{RtOptions, model::InterpModel};
use carcilator_rt::{ContextRef, PortAccess, VerilatedModel};

include!("shared/dut_tb.rs");

fn compile(path: std::path::PathBuf) -> &'static carc_ir::Design {
    let opts = carc_options::options::Options::parse(&[
        "--interp".to_string(),
        path.display().to_string(),
    ])
    .expect("options");
    let mut diag = carc_util::Diag::new_buffered();
    let sd = carc_front::compile(&opts, &mut diag).expect("slang design");
    assert_eq!(diag.error_count(), 0, "{}", diag.take_output());
    let d = carc_elab::elaborate(&sd, &mut diag);
    assert_eq!(diag.error_count(), 0, "{}", diag.take_output());
    Box::leak(Box::new(d))
}

#[test]
fn shared_testbench_runs_on_interp_model() {
    let d = compile(
        std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../carc-codegen-native/tests/sv/model_dut.sv"),
    );
    let ctx = ContextRef::new();
    let mut top = InterpModel::create(&ctx, "top", d, RtOptions::default());
    assert_eq!(dut_tb(&mut top), 0);
    assert_eq!(<InterpModel as PortAccess>::ports().len(), 6);
    top.final_();
}

#[test]
fn model_time_finish_and_final_go_through_the_shared_context() {
    let d = compile(
        std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/sv/drive_counter.sv"),
    );
    let ctx = ContextRef::for_test();
    let mut top = InterpModel::create(&ctx, "top", d, RtOptions::default());
    top.eval();
    top.set_u64("inc", 3);
    let mut n = 0;
    while !ctx.got_finish() && n < 100 {
        top.set_bool("clk", true);
        top.eval();
        ctx.time_inc(5);
        top.set_bool("clk", false);
        top.eval();
        ctx.time_inc(5);
        n += 1;
    }
    assert!(ctx.got_finish());
    assert_eq!(top.get_u64("count"), 12);
    assert_eq!(ctx.time(), 40);
    top.final_();
    let out = String::from_utf8_lossy(&ctx.captured()).into_owned();
    assert!(out.contains("final count=12"), "{out}");
}
