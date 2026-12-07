// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Prints docs/ref/memshell/versal-ddr4-rules.md: `cargo run -p versal-ddr4 --example rules_md > docs/ref/memshell/versal-ddr4-rules.md`
use versal_ddr4::fault::Fault;
use versal_ddr4::Rule;

fn main() {
    println!("# Versal Soft DDR4 shell (PG353 v1.0, 2025-06-25): rule catalogue\n");
    println!("Generated from `crates/versal-ddr4/src/rules.rs` (the shell, `V4-*`; the ECC register file's `V4-ECC-*` are in `versal-ddr4-ecc-rules.md`). History: PG353's Revision History");
    println!("(2021-11-03, 2023-10-18, 2024-11-13, 2025-06-25) has no entry that names these clauses, so every rule is dated by the earliest revision on disk, 2021-11-03, unchanged since.");
    println!("\"defined here\" marks a limit the guide does not give. Each rule has the fault(s) listed; `tests/faults.rs` proves each is reported at the pins by exactly its rule.\n");
    println!("| ID | clause | limit | fault(s) | rule |\n|---|---|---|---|---|");
    for r in Rule::ALL {
        let i = r.info();
        let f: Vec<String> = Fault::ALL.iter().filter(|f| f.rule() == Some(*r)).map(|f| format!("{f:?}")).collect();
        println!("| {} | {} | {} | {} | {} |", i.id, i.clause, i.limit, f.join(", "), i.text);
    }
    println!("\nRegister file faults forwarded to the E2E bench (`+V4_FAULT=<n>`): {}.", Fault::ALL.iter().filter_map(|f| if let Fault::Ecc(e) = f { Some(format!("{e:?}")) } else { None }).collect::<Vec<_>>().join(", "));
    println!("\nAt the pins the monitor (`crates/versal-ddr4/src/chk.rs`) attributes a disagreement with its shadow to a rule by the hypothesis the observation fits (the burst type executed literally, the");
    println!("injection never cleared, the error in the second beat, the error lost before the encoding); once a fault is diagnosed the shadow adopts the shell's behaviour so that one fault is one report.");
}
