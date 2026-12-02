// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Write the descriptor ROM include files of the SV class devices: `cargo run -p usbclass --example dump_rom [dir]` (default
//! `rtl/usbclass_ref/rom` of the repository, found from the crate's manifest directory).

fn main() {
    let dir = std::env::args().nth(1).map(std::path::PathBuf::from).unwrap_or_else(|| std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../rtl/usbclass_ref/rom"));
    std::fs::create_dir_all(&dir).expect("create the ROM directory");
    for n in usbclass::rom::NAMES {
        let text = usbclass::rom::svh(n).expect("a known function");
        std::fs::write(dir.join(format!("uc_{n}_rom.svh")), text).expect("write the ROM file");
    }
}
