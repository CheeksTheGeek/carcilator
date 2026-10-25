// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Developer tool: elaborate a SystemVerilog file the way `carcilator --binary` does and print the
//! optimised CIR and the static schedule. `cargo run -p carc-codegen-native --example cirdump -- f.sv [top]`
use std::fmt::Write as _;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut a = vec!["--binary".to_string()];
    a.extend(args.iter().cloned());
    let opts = carc_options::options::Options::parse(&a).expect("options");
    let mut diag = carc_util::Diag::new_buffered();
    let sd = carc_front::compile(&opts, &mut diag).expect("slang design");
    assert_eq!(diag.error_count(), 0, "{}", diag.take_output());
    let mut d = carc_elab::elaborate(&sd, &mut diag);
    assert_eq!(diag.error_count(), 0, "{}", diag.take_output());
    carc_opt::optimize(&mut d, &carc_opt::Options::default());
    if std::env::var_os("NOIR").is_none() {
        println!("{}", carc_ir::print(&d));
    }
    let an = carc_analyze::analyze_design(&d, Default::default());
    let s = carc_schedule::schedule(&d, &an, &carc_schedule::SchedOptions::default());
    let mut o = String::new();
    let _ = writeln!(o, "initial: {:?}", s.initial);
    let _ = writeln!(o, "ico: {:?}", s.ico);
    let _ = writeln!(o, "comb: {:?}", s.comb);
    let _ = writeln!(o, "triggers: {:?}", s.triggers);
    let _ = writeln!(o, "clocked: {:?}", s.clocked);
    let _ = writeln!(o, "dynamic: {:?}", s.dynamic);
    println!("{o}");
}
