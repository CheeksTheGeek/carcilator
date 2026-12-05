<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. -->
# CXL reference documents

Generated and maintained next to `crates/cxl`; the specification text itself is licensed and is not committed.

| file | what | produced by |
|------|------|-------------|
| `rules.md` | the rule catalogue: ID, citation, text, introduction revision | `CXL_WRITE_CATALOGUE=1 tools/cxl/cargo.sh test -p cxl --test catalogue` |
| `history.md` | per rule: the clause in each of the seven revisions (1.0, 1.1, 2.0, 3.0, 3.1, 3.2, 4.0) in which the anchor phrase is found; for the PCIe-sourced rules (citation `PCIe 6.0 ...`: Type 1 windows, ISA / VGA Enable, Bus Master Enable, ACS, AER: CXL-SW7..SW12, SW17, SW18 and CXL-AC1..AC21) a second table over the PCIe Base revisions 1.0, 2.0, 3.0, 4.0, 5.0, 6.0 (`/mnt/ssd/carc-models-specs/pcie-base`) | `python3 -I tools/cxl/hist.py` |
| `compliance.md`, `compliance.tsv` | every heading of chapter 14 (Compliance Testing) of the 4.0 text mapped to rules, evidence or a reason | `python3 -I tools/cxl/compliance.py --out-dir docs/ref/cxl --check` |
| `mutation.md` | the mutation run of the rule checkers: 690 mutants (round 6), every survivor explained | `tools/cxl/mutate.sh` |

Gates: `tools/cxl/test.sh` (cargo test + clippy of `crates/cxl` and `crates/cxl-carc`, the generated tables re-checked against the specification texts) and
`tools/cxl/run_all.sh` (the Carcilator runs: PASS runs, with a seed sweep via `SEEDS`, and fault runs, each caught by exactly its rule; `run_all.sh sw` is the switch run with the SystemVerilog decode `rtl/cxl_ref/cxl_swdec.sv`). See `crates/cxl/README.md` for the
architecture, the run configurations and the KNOWN_GAPS.
