# pcie-pipe (GPL-3.0-or-later)

The PIPE layer of the PCIe model stack: a PIPE (Intel Rev 7.1) PHY model whose line side is a pcieVhost node, a protocol checker with a rule
catalogue, and a reference MAC. Design, timing conventions and the gap list: `docs/design/pcie-pipe.md`. Rules: `docs/ref/pipe/rules.md`.

License: GPL-3.0-or-later because it links the GPL pcieVhost crates (`pcievhost`, `pcievhost-scenarios`); nothing here may be copied into a
proprietary crate.

* `phy::Phy`: `tick(&[MacSigs]) -> Vec<PhySigs>` once per PCLK; `PhyCfg` (lanes, PCLK, latencies, `pclk_input`, `skp_adjust`, `faults`).
* `rules::Checker`: `step(&MacSigs, &PhySigs)` once per PCLK per lane; `RULES` is the catalogue; `Violation` prints its rule ID, cycle and citation.
* `mac::RefMac`: PCIe LTSSM (Detect, Polling, Configuration, L0, Recovery with a speed change), data link layer (InitFC, Ack), a memory
  write + read; `MacFaults` are the MAC-side misuse cases.
* `harness::Bench`: MAC <-> PHY <-> partner with a checker per lane (`Bench::with_cfg` for another width / PCLK).

Tests: `cargo test -p pcie-pipe` (unit: 8b/10b, message bus, Table 3-1; `rules.rs`: a negative test per rule + the catalogue gate against
`docs/ref/pipe/rules.md`; `tests/link.rs`: Gen1/Gen2 x1/x4 link up and memory round trip against the pcieVhost; `tests/faults.rs`: clean runs (Gen1/Gen2,
x1/x4, elastic buffer add/remove, PCLK-as-input handshake) and the fault matrix, every fault caught by its own rule ID).
`tests/widths.rs`: the 8-, 16- and 32-bit data paths x PCLK x Gen1/Gen2 x x1/x4 (and x8) with symbols counted on every byte position; `tests/lanes.rs`: per-lane PowerDown, receiver detect, TxElecIdle, RxPolarity and per-lane message buses.
