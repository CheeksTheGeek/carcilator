// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Prints docs/ref/axipcie3/rules.md (`cargo run -p axipcie3 --example rules_md > docs/ref/axipcie3/rules.md`).
use axipcie3::fault::Fault;
use axipcie3::rules::Rule;

fn main() {
    println!("# AXI Bridge for PCI Express Gen3 (PG194 v3.0) rule catalogue\n");
    println!("Generated from `crates/axipcie3/src/rules.rs`. Clauses cite PG194 v3.0 (2025-11-20); the history column is the guide's own Revision History.");
    println!("Kind: `pin` = checked at the IP's ports by `chk::Monitor`, `model` = checked on the behaviour model, `config` = static configuration check.");
    println!("Every rule has a fault (`fault.rs`) that breaks exactly it (`tests/faults.rs`).\n");
    println!("| ID | kind | clause | limit | history | fault(s) | rule |\n|---|---|---|---|---|---|---|");
    for r in Rule::ALL {
        let i = r.info();
        let faults: Vec<String> = Fault::ALL.iter().filter(|f| f.rule() == Some(*r)).map(|f| format!("{f:?}")).collect();
        println!("| {} | {:?} | {} | {} | {} | {} | {} |", i.id, i.kind, i.clause, i.limit, i.history, faults.join(", "), i.text);
    }
}
