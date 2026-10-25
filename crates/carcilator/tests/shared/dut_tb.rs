// One testbench for both backends: it sees the design only through `VerilatedModel` +
// `PortAccess`, so it runs on the interpreter-backed `InterpModel` and the native `Vdut`.
// Design: crates/carc-codegen-native/tests/sv/model_dut.sv.
fn dut_tb<M: carcilator_rt::VerilatedModel + carcilator_rt::PortAccess>(top: &mut M) -> i32 {
    let mut r: u32 = 5;
    let mut acc: u32 = 0x1234_5678;
    let mut bad = 0;
    top.eval();
    for cyc in 0..500u32 {
        let sh = (cyc % 32) as u64;
        top.set_u64("acc", acc as u64);
        top.set_u64("sh", sh);
        top.set_bool("clk", false);
        top.eval();
        top.set_bool("clk", true);
        top.eval();
        r = r.wrapping_mul(3).wrapping_add(acc.wrapping_add(1));
        let want_o0 = r ^ acc.wrapping_shl(sh as u32);
        if top.get_u64("o0") != want_o0 as u64 {
            eprintln!("cycle {cyc}: o0 {:#x} want {:#x}", top.get_u64("o0"), want_o0);
            bad += 1;
        }
        if top.get_u128("wide") != r as u128 {
            eprintln!("cycle {cyc}: wide {:#x} want {:#x}", top.get_u128("wide"), r);
            bad += 1;
        }
        if top.get_bool("odd") != (r.count_ones() & 1 == 1) {
            eprintln!("cycle {cyc}: odd");
            bad += 1;
        }
        acc = acc.wrapping_mul(1664525).wrapping_add(1013904223);
    }
    assert_eq!(top.port_width("wide"), Some(70));
    println!("TB DONE bad={bad}");
    if bad == 0 { 0 } else { 1 }
}
