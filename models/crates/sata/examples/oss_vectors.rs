// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Prints what the sample programs of the open source LiteSATA print (`test/model/crc.c`, `test/model/scrambler.c`) from the models of this crate, for
//! `tools/oss/litesata.sh`: `oss_vectors crc` reads hex Dwords (`0xDEADBEEF`) from stdin and prints the final CRC (`%08x`), `oss_vectors scr` prints the 65 535 Dwords of the scrambler.

use sata::code::{crc_dword, Scrambler, CRC_INIT};
use std::io::Read;

fn main() {
    match std::env::args().nth(1).as_deref() {
        Some("crc") => {
            let mut s = String::new();
            std::io::stdin().read_to_string(&mut s).unwrap();
            let mut crc = CRC_INIT;
            for t in s.split_whitespace() {
                let w = u32::from_str_radix(t.trim_start_matches("0x"), 16).unwrap();
                crc = crc_dword(crc, w);
            }
            println!("{crc:08x}");
        }
        Some("scr") => {
            let mut s = Scrambler::default();
            for _ in 0..65535 {
                println!("{:08x}", s.next_dword());
            }
        }
        _ => {
            eprintln!("usage: oss_vectors crc|scr");
            std::process::exit(2);
        }
    }
}
