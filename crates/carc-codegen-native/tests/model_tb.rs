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

/// A split design builds the crate that holds the model class at opt-level 0 (start-up code), and the generic `Kernel<World>`
/// methods the class names are instantiated there, so every `eval()` of a Rust testbench ran the scheduler unoptimised
/// (lane v9-o0hot). The class has to reach the kernel only through out-of-line free functions, which the packer puts in a
/// hot crate: no method of the kernel is named inside `impl VerilatedModel`.
#[test]
fn the_model_class_reaches_the_kernel_through_hot_functions() {
    let path = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/sv/model_dut.sv");
    let opts = carc_options::options::Options::parse(&[
        "--binary".to_string(),
        path.display().to_string(),
    ])
    .expect("options");
    let mut diag = carc_util::Diag::new_buffered();
    let sd = carc_front::compile(&opts, &mut diag).expect("slang design");
    let mut d = carc_elab::elaborate(&sd, &mut diag);
    assert_eq!(diag.error_count(), 0, "{}", diag.take_output());
    carc_opt::optimize(&mut d, &carc_opt::Options::default());
    let (code, out) = common::run_generated_tb(&d, "model_tb_hot", TB);
    assert!(out.contains("TB DONE bad=0"), "testbench output: {out}");
    assert_eq!(code, 0);
    let src = common::last_source();
    assert!(
        src.contains("#[inline(never)]\nfn eval_kernel(k: &mut Kernel<World>, w: &mut World) {")
            || src.contains(
                "#[inline(never)]\npub fn eval_kernel(k: &mut Kernel<World>, w: &mut World) {"
            ),
        "no out-of-line eval_kernel"
    );
    let at = src
        .find("impl VerilatedModel for")
        .expect("the model class");
    let class = &src[at..];
    let end = class.find("\nimpl ").map_or(class.len(), |e| e + 1);
    let class = &class[..end.max(1)];
    assert!(
        class.contains("eval_kernel(&mut self.k, &mut self.w)"),
        "{class}"
    );
    for banned in [
        ".eval_timed(",
        ".run_preponed(",
        ".run_finals(",
        ".end_step(",
        ".next_time(",
        ".notify_u(",
    ] {
        assert!(
            !class.contains(banned),
            "the model class names the generic kernel method {banned}"
        );
    }
}
