// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The descriptor ROMs of the SV class devices are the bytes the Rust device models answer: a committed `rtl/usbclass_ref/rom/*.svh`
//! that differs from what `usbclass::rom` generates now fails here (regenerate: `cargo run -p usbclass --example dump_rom`).

#[test]
fn the_committed_roms_are_the_models_descriptors() {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../rtl/usbclass_ref/rom");
    for n in usbclass::rom::NAMES {
        let want = usbclass::rom::svh(n).expect("a known function");
        let got = std::fs::read_to_string(dir.join(format!("uc_{n}_rom.svh"))).unwrap_or_else(|e| panic!("uc_{n}_rom.svh: {e}"));
        assert!(got == want, "rtl/usbclass_ref/rom/uc_{n}_rom.svh is stale: run `cargo run -p usbclass --example dump_rom`");
    }
}
