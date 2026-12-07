<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. -->
# pcie-flit

PCIe 6.0 Flit Mode above the physical layer. Pure Rust, no dependencies. Source: PCI Express Base Specification Revision 6.0
(licensed; no spec text is committed beyond short citations; extracts are in `/mnt/ssd/carc-models-specs/pcie-base/flit/`; bit
positions of figures were read from the rendered PDF pages, not from the text extraction).

| module | content |
|--------|---------|
| `typetab` | Table 2-5: all 256 Type[7:0] values (FC type, data, Header Base size), OHC / trailer sizing, `tlp_len_dw` (TLP length from DW0 alone) |
| `ohc` | OHC-A1..A5, OHC-B, OHC-C, OHC-E |
| `tlp` | `FmTlp` encode / decode (prefixes, DW0, typed Header Base for Mem32/64, I/O, Cfg, Msg, Cpl, OHC in A-B-C-E order, payload, trailer, suffixes), builders, ECRC (2.7.1) |
| `xlate` | NFM <-> FM translation, End-End prefix <-> OHC-E replacement |
| `stream` | TLP placement in the 236 TLP bytes (NOP alignment, 8 TLPs per half, spanning): packer, deframer |
| `dlp` | DLP0..5, flit-mode DLLPs (InitFC, UpdateFC, Optimized_Update_FC, Flit_Marker, Data Link Feature, PM, L0p Link Management) |
| `dll` | sequence numbers, Ack / Standard + Selective Nak, replay, Nak Ignore Window, replay timeout / rollover, IDLE / sequence / normal phases, NOP and IDLE flits, all state variables of 4.2.3.4.2.1 |
| `fc` | shared + dedicated + merged credits, scaled FC, transmitter gating, receiver accounting, Optimized_Update_FC |
| `nego` | Flit_Mode_Enabled, DLCMSM, DL_Feature exchange, per-VC FC_INIT (six InitFC DLLPs) |
| `l0p` | L0p request / Ack / Nak, arbitration, timing, Hardware Autonomous Width Disable |
| `phy` | `FlitPhy` trait (242 flit body bytes + a valid flag), identity PHY with fault injection |
| `node`, `link` | a Flit Mode Port and two Ports back to back |
| `check` | the rule checker: 80 rules, catalogue `docs/ref/pcie-flit/rules.md` (TL 28, PL 4, DL 22, FC 10, LP 12, NG 4) |

`crates/pcie-flit-bind` (proprietary; over the GPL `pcie-flit-phy`, which links pcievhost) binds `FlitPhy` to the spec PHY lane's `specphy::flitio` (CRC, FEC, striping,
scrambler, Gray, precoding, PAM4) and implements the flit-port / Retimer node interface of `pcie-flit-phy` for `FlitNode`; the flit port, the Retimer data path and the scenarios are GPL code in `pcie-flit-phy`, generic over that interface (and run there with a GPL test double); `pcie-flit` itself never depends on it. A pin-level Carcilator binding (`pcie-flit-carc`) was not
built: the specification defines no pin interface for flits above the PHY (PIPE flit mode belongs to the PIPE layer / specphy), so
there is nothing to bind that is not the PHY lane's.

Tests: `tl_kat` (hand-written KATs, 5000 round trips, stream placement), `dl_kat` (DLP / DLLP bytes, FC, replay scenarios),
`l0p_kat`, `negatives` (one scenario per rule, exhaustive match), `catalogue` (gate), `check_clean` and `link_errors` (random
errors, selective and standard replay, 1023 -> 1 rollover, 0 violations), `pcie-flit-bind/tests/suite_with_pcie_flit.rs` (the 11 scenarios of `pcie_flit_phy::suite` over the spec PHY, with `pcie-flit`).

## KNOWN_GAPS

1. NFM <-> FM translation: TPH / PASID / IDE prefixes <-> OHC-B / A1 / C (sections 6.17, 6.20, 6.33 not modelled), MR-IOV prefix.
2. Shared Flow Control Usage Limit (Equation 2-9) and per-Function Rx_MPS_Limit sizing are not modelled; TC -> VC mapping is fixed to
   VC0 in the node (FC machinery supports 8 VCs and the checker tracks VC0).
3. IDE is recognised only structurally (OHC-C Sub-Stream != 0111b, trailer sizes); no MAC / PCRC.
4. Flit_Status extension across flits (4.2.3.4.1 bullet on spanning TLPs) is not checked.
5. The checker is conservative where it cannot see state: replay type / timeout resets (DL-10, DL-17, DL-18 are judged only for a
   replay following a Standard Nak), time-based rules use the monitor clock at the transmit pins plus `link_latency_ns`.
6. Times that the specification gives in ns / us (L0p 1 / 2 us, 10 / 34 us) are converted with `NodeConfig::flit_ns`; the Nak
   Ignore Window and DLLP repeat intervals are "defined here".
7. ECRC bit mapping was validated against the specification's bit-serial algorithm and zlib CRC-32 (little-endian), not silicon.
8. LTSSM, TS1/TS2 symbol encodings, EIOSQ / SKP timing of an L0p width change belong to the PHY lane.
