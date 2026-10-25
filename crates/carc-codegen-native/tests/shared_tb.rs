// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! The testbench `crates/carcilator/tests/shared/dut_tb.rs` (also run on the interpreter-backed
//! model by `carcilator/tests/interp_model.rs`) against the generated native `Vdut`.
mod common;

#[test]
fn shared_testbench_runs_on_native_model() {
    let tb = format!(
        "{}\nfn testbench(top: &mut Vdut) -> i32 {{ dut_tb(top) }}\n",
        include_str!("../../carcilator/tests/shared/dut_tb.rs")
    );
    let path = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/sv/model_dut.sv");
    let opts = carc_options::options::Options::parse(&[
        "--binary".to_string(),
        path.display().to_string(),
    ])
    .expect("options");
    let mut diag = carc_util::Diag::new_buffered();
    let sd = carc_front::compile(&opts, &mut diag).expect("slang design");
    assert_eq!(diag.error_count(), 0, "{}", diag.take_output());
    let mut d = carc_elab::elaborate(&sd, &mut diag);
    assert_eq!(diag.error_count(), 0, "{}", diag.take_output());
    carc_opt::optimize(&mut d, &carc_opt::Options::default());
    let (code, out) = common::run_generated_tb(&d, "shared_tb", &tb);
    assert!(out.contains("TB DONE bad=0"), "testbench output: {out}");
    assert_eq!(code, 0);
}
