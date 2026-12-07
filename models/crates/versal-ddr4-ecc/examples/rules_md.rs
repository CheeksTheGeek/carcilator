// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Prints docs/ref/memshell/versal-ddr4-ecc-rules.md (`cargo run -p versal-ddr4-ecc --example rules_md > docs/ref/memshell/versal-ddr4-ecc-rules.md`).
use versal_ddr4_ecc::{Fault, Rule};

fn main() {
    println!("# Versal Soft DDR4 (PG353 v1.0) ECC register file: rule catalogue\n");
    println!("Generated from `crates/versal-ddr4-ecc/src/lib.rs`. Clauses cite PG353 v1.0 (2025-06-25). History: PG353's Revision History (2021-11-03, 2023-10-18, 2024-11-13, 2025-06-25) has no entry that names the");
    println!("ECC register map, so every rule is dated by the earliest revision on disk, 2021-11-03, and unchanged since. Each rule has the fault(s) listed; `tests/rules.rs` proves each is reported by exactly its rule.\n");
    println!("| ID | clause | limit | fault(s) | rule |\n|---|---|---|---|---|");
    for r in Rule::ALL {
        let (id, clause, limit, text) = r.info();
        let faults: Vec<String> = Fault::ALL.iter().filter(|f| f.rule() == Some(*r)).map(|f| format!("{f:?}")).collect();
        println!("| {id} | {clause} | {limit} | {} | {text} |", faults.join(", "));
    }
}
