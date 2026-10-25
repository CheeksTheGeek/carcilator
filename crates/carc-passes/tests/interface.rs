//! V3Interface equivalence against reference Verilator 5.053 dumps (`unknown` -> `interface`).
//! The pass only runs with `--trace` or `--vpi` (Verilator.cpp), so the fixtures use `--trace`.
mod common;

use carc_passes::v3_interface::interface_all;

#[test]
fn iface() {
    common::equiv(
        "interface",
        "iface-trace",
        |_| {},
        |ast, root, ctx| interface_all(ast, root, ctx),
    );
}
