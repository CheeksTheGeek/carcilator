<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. -->
# UCIe round 5: state at the end of the lane (RESUME note)

Items 1 .. 4 of round 5 are done (lane map judging, Force Link Reset in the module, source mutation, fresh full matrix and sweep: see `mutation-report.md`, README 5 / 7c).
Item 5 (review of the specification) is **partly implemented**: `spec-review.md` lists what was closed (UC-LN3 everywhere, Force Link Reset, RDI / FDI through LinkError, Adapter LSM
LinkReset / Disabled) and the rows below, which the text makes mandatory, are **not implemented**. Every row needs: model (Rust) + SV reference + checker rule with a clause citation
+ negative, at-limit and picosecond test + Carcilator run + fault run + a mutation pass (`tools/mutate/mutate.py`, `--region` for model files) + a README paragraph.

Left, in the order of value:

1. Adapter LSM power management negotiation ({LinkMgmt.Adapter0.Req / Rsp.L1 / L2}, PMNAK) before the RDI PM handshake (3.5, 3.6, 10.1.7). Start from `Adapter::pm` (`d2d.rs`) and
   `pm_step` (`ucie_die.sv`); the new Adapter handshake can reuse the LinkReset / Disabled machinery (`ld_step`, `ld_phase`) and the checker's `ld_msg` shape.
2. Sideband Receiver parity check -> UIE -> RDI LinkError (7.1.3.1, 7.1.3.2): `sb.rs` `Fault::ControlParity / DataParity` is generated for the checker only; `phy.rs` and the module
   accept a bad packet. Needs a transmitter defect hook (`flt_sb_parity`), the LinkError path (`force_link_error`), UC rule + fault run.
3. RDI / FDI stall handshake (10.3.2): `ifc::Sample` already carries `stallreq` / `stallack`; the Adapter has to raise `lp_stallack` and the PHY `pl_stallreq` on exits from Active.
4. Hardware-driven register bits (9.5.1.6 Link Status, 9.5.3.2 .. 9.5.3.8 error status / logs) and the Link Control flit-format enables gating {AdvCap.Adapter} (9.5.1.5 bits 13 .. 20).
5. Runtime Link Testing using Parity (3.9) and its registers (9.5.3.9 .. 9.5.3.13).
6. Management Transport Heartbeat / Init Done timeout flows and the sideband PM messages (8.2.5.1.3, 8.2.5.1.4, 8.2.4.4).
7. Runtime Recalibration responder (4.6, 5.5.1 Track pattern).
8. Advanced Package clock / track / Valid repair, sideband repair (4.3.4 .. 4.3.6, 9.5.3.39); Format 2 without Retry. For these the text read did not establish that a module must
   implement them: read 4.3.4 .. 4.3.6 and 4.5.3.3.3 again before starting.

Gates for the next round: `tools/ucie/test.sh`, `tools/ucie/run_all.sh` (a fresh `OUT_ROOT`, `UCIE_TAG`, `CARGO_TARGET_DIR`, `TMPDIR`; `SWEEP=1` for the 20 seeds), `tools/mutate/mutate.py`
(see `mutation-report.md` for the commands, regions and the survivor explanations; do not edit crates/ucie/src or rtl/ucie_ref while a matrix is building: it builds from the tree).
