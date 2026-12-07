// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Prints tools/memshell/versal_faults.txt: `<n> <rule id> <fault>` for `+V4_FAULT=<n>`. `cargo run -p versal-ddr4 --example fault_index --features fault`
use versal_ddr4::fault::Fault;

fn main() {
    for (i, f) in Fault::ALL.iter().enumerate() {
        println!("{} {} {:?}", i + 1, f.rule_id(), f);
    }
}
