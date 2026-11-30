// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The rule catalogue gate: `docs/ref/pcie-flit/rules.md` lists exactly the rules of `pcie_flit::check::Rule` (ID, name, citation,
//! text). `negatives.rs` has an exhaustive `match` over the same enum, so a rule without a negative scenario cannot exist.
//! `PFLIT_WRITE_CATALOGUE=1 cargo test -p pcie-flit --test catalogue` regenerates the file.

use pcie_flit::check::Rule;

fn render() -> String {
    let mut s = String::from(
        "<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. -->\n# PCIe 6.0 Flit Mode rule catalogue\n\nGenerated from `pcie_flit::check::Rule` by `crates/pcie-flit/tests/catalogue.rs` (`PFLIT_WRITE_CATALOGUE=1`); the test fails if this file and\nthe enum disagree. `ID` is stable. `Source` cites the PCI Express Base Specification Revision 6.0 (section, table, page); `defined here`\nmarks a number or a reading the specification leaves open. Every row has a negative scenario in `crates/pcie-flit/tests/negatives.rs`\nthat must report exactly that ID. Families: TL = Transaction Layer TLP grammar and header content, PL = TLP placement in flits,\nDL = Data Link Layer flits / sequence numbers / replay, FC = flow control, LP = L0p, NG = Flit Mode bring-up.\n\n| ID | Name | Source | Rule |\n|----|------|--------|------|\n",
    );
    for r in Rule::ALL {
        s.push_str(&format!("| {} | {:?} | {} | {} |\n", r.id(), r, r.cite(), r.text()));
    }
    s
}

#[test]
fn catalogue_matches_the_rule_enum() {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../docs/ref/pcie-flit/rules.md");
    let want = render();
    if std::env::var_os("PFLIT_WRITE_CATALOGUE").is_some() {
        std::fs::write(path, &want).expect("write docs/ref/pcie-flit/rules.md");
    }
    let have = std::fs::read_to_string(path).expect("docs/ref/pcie-flit/rules.md (run with PFLIT_WRITE_CATALOGUE=1)");
    assert_eq!(have, want, "docs/ref/pcie-flit/rules.md is out of date with the Rule enum");
    let mut fam: std::collections::BTreeMap<&str, usize> = Default::default();
    for r in Rule::ALL {
        *fam.entry(&r.id()[..2]).or_default() += 1;
    }
    eprintln!("catalogue: {} rules {:?}", Rule::ALL.len(), fam);
    // IDs are PREFIX-NN with consecutive numbers inside a family, so a deletion shows up as a gap
    let mut last: std::collections::HashMap<&str, u32> = Default::default();
    for r in Rule::ALL {
        let (p, n) = r.id().split_once('-').unwrap();
        let n: u32 = n.parse().unwrap();
        let prev = last.insert(p, n).unwrap_or(0);
        assert_eq!(n, prev + 1, "{} is not the next number of family {p}", r.id());
    }
}
