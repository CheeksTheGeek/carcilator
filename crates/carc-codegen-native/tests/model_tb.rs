// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! `V<top>` (VerilatedModel + PortAccess + typed port fields) driven by a Rust testbench: no
//! `$display` and no timing in the design; the testbench toggles `clk`, calls `eval` and checks
//! the outputs against a Rust model of the design.
mod common;

const TB: &str = r#"
fn testbench(top: &mut Vdut) -> i32 {
    let mut r: u32 = 5;
    let mut acc: u32 = 0x1234_5678;
    let mut bad = 0;
    for cyc in 0..2000u32 {
        let sh = (cyc % 32) as u8;
        top.acc = acc;
        // Half the cycles go through the limb interface, half through the typed fields.
        if cyc % 2 == 0 {
            top.sh = sh;
        } else {
            top.set_u64("sh", sh as u64);
        }
        top.clk = 0;
        top.eval();
        top.clk = 1;
        top.eval();
        r = r.wrapping_mul(3).wrapping_add(acc.wrapping_add(1));
        let want_o0 = r ^ acc.wrapping_shl(sh as u32);
        if top.o0 != want_o0 || top.get_u64("o0") != want_o0 as u64 {
            eprintln!("cycle {cyc}: o0 {:#x} want {:#x}", top.o0, want_o0);
            bad += 1;
        }
        if top.wide != r as u128 || top.get_u128("wide") != r as u128 {
            eprintln!("cycle {cyc}: wide {:#x} want {:#x}", top.wide, r);
            bad += 1;
        }
        if top.odd != (r.count_ones() & 1) as u8 || top.get_bool("odd") != (r.count_ones() & 1 == 1) {
            eprintln!("cycle {cyc}: odd");
            bad += 1;
        }
        acc = acc.wrapping_mul(1664525).wrapping_add(1013904223);
    }
    assert_eq!(top.port_width("wide"), Some(70));
    assert_eq!(<Vdut as PortAccess>::ports().len(), 6);
    println!("TB DONE bad={bad}");
    if bad == 0 { 0 } else { 1 }
}
"#;

#[test]
fn rust_testbench_drives_static_model() {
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
    let (code, out) = common::run_generated_tb(&d, "model_tb", TB);
    assert!(common::last_static_units() > 0, "static path not taken");
    assert!(out.contains("TB DONE bad=0"), "testbench output: {out}");
    assert_eq!(code, 0);
}
