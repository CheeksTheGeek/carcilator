// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The back-to-back pcieVhost harness (`pcievhost_scenarios::b2b`, GPL) with the lane checkers at a Base Specification revision:
//! `b2b_rev --spec-rev 6.0 <scenario> --spec --check [--fault crc@K|seq0@K] ...`. The rule table of the revision is `pcie_rev::applies_index`
//! (this crate is proprietary and the GPL crates cannot depend on it: the filter is handed over as a function pointer).
//! Driven by tools/pcie-rev/run_flit_rev.sh.

use pcievhost::specrev::{RevFilter, SpecRev};

fn main() {
    let mut args: Vec<String> = std::env::args().skip(1).collect();
    let mut rev = SpecRev::V6_0;
    if let Some(i) = args.iter().position(|a| a == "--spec-rev") {
        let v = args.get(i + 1).cloned().expect("--spec-rev needs a revision");
        rev = SpecRev::parse(&v).unwrap_or_else(|| panic!("unknown revision {v} (1.0 .. 6.0)"));
        args.drain(i..i + 2);
    }
    pcievhost_scenarios::b2b::run(args, Some(RevFilter { rev, applies: pcie_rev::applies_index }));
}
