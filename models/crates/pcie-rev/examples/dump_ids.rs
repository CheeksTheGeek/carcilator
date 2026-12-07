//! Prints `catalogue|id|cite|text` of every rule of every PCIe rule catalogue (the input of tools/pcie-rev).
fn main() {
    for r in pcie_pipe::rules::RULES {
        println!("pipe|{}|{}|{}", r.id, r.cite, r.text);
    }
    for r in pcie_pipe::regrules::REG_RULES {
        println!("pipe-reg|{}|{}|{}", r.id, r.cite, r.text);
    }
    for r in pcie_flit::check::Rule::ALL {
        println!("flit|{}|{}|{}", r.id(), r.cite(), r.text());
    }
    for r in pcievhost::specphy::checker::RULES {
        println!("specphy|{}|{}|{}", r.id, r.cite, r.text);
    }
    for r in pcievhost::specphy::l0plink::RULES {
        println!("l0plink|{}|{}|{}", r.id, r.cite, r.text);
    }
    for r in pcievhost::specphy::retltssm::RULES {
        println!("retltssm|{}|{}|", r.id, r.cite);
    }
    for r in pcievhost::specphy::retfwd::RULES {
        println!("retfwd|{}|{}|{}", r.id, r.cite, r.text);
    }
    for r in ptile_axis::check::RULES {
        println!("ptile|{}||{}", r.0, r.1);
    }
    for r in rtile_axis::check::RULES {
        println!("rtile|{}||{}", r.0, r.1);
    }
    for r in pcie4_axis::check::Rule::ALL {
        println!("chk-tl|CHK-TL:{r:?}||");
    }
}
