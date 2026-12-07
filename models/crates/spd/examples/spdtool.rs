// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Command line access to the SPD model (`tools/spd` uses it).
//!
//! ```text
//! spdtool ref <camm2|socamm2|solder> <out.bin>        the reference image of a module kind (1024 bytes)
//! spdtool neg <RULE-ID> <camm2|socamm2|solder> <out>   the image that breaks exactly that rule
//! spdtool hex <in.bin> <out.hex>                       one byte per line, for $readmemh
//! spdtool check <in.bin>                               print every finding (exit 1 when there is one)
//! spdtool dump <in.bin>                                the decoded base fields
//! spdtool rules                                        every rule ID with the module kinds it has a negative for
//! ```

use spd::part::reference;
use spd::{ModuleKind, Rule, Spd, check, negative};
use std::process::exit;

fn kind(s: &str) -> ModuleKind {
    match s {
        "camm2" => ModuleKind::Camm2,
        "socamm2" => ModuleKind::Socamm2,
        "solder" => ModuleKind::SolderDown,
        o => {
            eprintln!("kind must be camm2, socamm2 or solder, not `{o}`");
            exit(2)
        }
    }
}

fn read(p: &str) -> Vec<u8> {
    std::fs::read(p).unwrap_or_else(|e| {
        eprintln!("{p}: {e}");
        exit(2)
    })
}

fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let a: Vec<&str> = a.iter().map(String::as_str).collect();
    match a.as_slice() {
        ["ref", k, out] => std::fs::write(out, reference(kind(k)).to_bytes()).expect("write"),
        ["neg", id, k, out] => {
            let Some(rule) = Rule::from_id(id) else {
                eprintln!("no rule {id}");
                exit(2)
            };
            let Some(img) = negative(rule, kind(k)) else {
                eprintln!("{id} has no negative on {k}");
                exit(3)
            };
            std::fs::write(out, img).expect("write");
        }
        ["hex", inp, out] => {
            let t: String = read(inp).iter().map(|b| format!("{b:02x}\n")).collect();
            std::fs::write(out, t).expect("write");
        }
        ["check", inp] => {
            let f = check(&read(inp)).unwrap_or_else(|e| {
                eprintln!("length {}", e.0);
                exit(2)
            });
            for x in &f {
                println!("{x}");
            }
            println!("{} findings", f.len());
            exit(i32::from(!f.is_empty()));
        }
        ["dump", inp] => {
            let s = Spd::from_bytes(&read(inp)).unwrap_or_else(|e| {
                eprintln!("length {}", e.0);
                exit(2)
            });
            println!("kind {:?}", s.kind());
            println!("{:#?}", s.base);
            println!("tCKAVGmin {} ps, tAAmin {} ps, tRCDmin {} ps, tRPab {} ps, tRPpb {} ps, tRFCab {} ps, tRFCpb {} ps", s.base.tck_min_ps(), s.base.taa_ps(), s.base.trcd_ps(), s.base.trpab_ps(), s.base.trppb_ps(), s.base.trfcab_ps(), s.base.trfcpb_ps());
            println!("capacity {:?} bytes, CRC stored {:#06x} computed {:#06x}", s.capacity_bytes(), s.stored_crc(), s.computed_crc());
        }
        ["rules"] => {
            for r in Rule::ALL {
                let k: Vec<&str> = r
                    .neg_kinds()
                    .iter()
                    .map(|k| match k {
                        ModuleKind::Camm2 => "camm2",
                        ModuleKind::Socamm2 => "socamm2",
                        _ => "solder",
                    })
                    .collect();
                println!("{} {}", r.id(), k.join(","));
            }
        }
        _ => {
            eprintln!("usage: see the header of crates/spd/examples/spdtool.rs");
            exit(2)
        }
    }
}
