# OpenCAPI family state (lane ocapi, 2026-12-07)

Specs (licensed, never committed): /root/hw-specs/memory-legacy/OpenCAPI-*.pdf; text extracts in /mnt/ssd/carc-models-specs/opencapi (all present).
Crate: crates/opencapi (workspace member). Scratch: /mnt/bulk/carc-scratch-models/ocapi, targets /mnt/bulk/carc-target/ocapi*.
Template families: crates/cxl, crates/hmc (on branch worktree-agent-a8a9ab666587a400c; `git archive` it into scratch to read).

## Scope of this lane (items 1 and 2)
1. DL 2.0 (covers DL 3.0 / 3.1 / 4.0): CRC-36 (Figure 4-1 bit-serial golden model, read from the PDF figure), flit codec (control / idle / replay, DL content fields, short idle), training patterns (A / B / sync, TS1 / TS2 / TS3, deskew markers), training state machine, replay buffer, ACK counts, NACK replay, retrain on lack of forward progress, host DL and device DLX endpoint models, checker `OC-DL-*` with per-rule negative / at-limit / ps-exact tests, fault knobs each caught by exactly one rule.
2. TL 3.0 / 3.1 / 4.0: opcode tables (4 groups x 3 revisions, extracted from the specs), VC / DCP assignment, slot counts, template tables x00 .. x0B, credit return packets, field codecs for the host-to-AFU subset, checker `OC-TL-*` with version history, host to AFU exchange over the two DL endpoints.

## Decisions (defined here, see rules.md)
- Time model: one beat slot = one 64/66 block per lane of a x8 link = 66 UI = 2560 ps at 25.78125 Gbps (exact); a 16-byte short idle = 640 ps. Pattern A / B / sync are modelled as one event per slot, B carries its FF00 repeat count.
- Reserved fields: the models drive zeros, the checker does not examine them (DL 2.0 Terms: receivers ignore reserved fields except the CRC).
- Acknowledge sequence number: DL 3.0 / 4.0 text says "last received" (16 bit), DL 3.1 says "next required" (12 bit): taken at face value per category.
- Starting sequence number (5.2.12 is garbled, 5.2.15 readable): only the penultimate and last replay flit of a sequence must carry the same value.
- Only NACK=0 replay flits count towards the nine consecutive replay flits that clear "replay pending" (the figure does not say; defined here).

## NOT modelled (later lanes)
- Lane multiplexing tables 2-9 .. 2-20, lane reversal (Table 2-21), 64/66 encoding and PRBS23 scrambler, per-lane parity headers, degraded modes, speed discovery (2.6), alternative training step (2.5).
- Dynamic lane power down procedures (section 7) beyond the PM message / Recal Info code sequences checked at the stream level; recalibration timers.
- Invalid-run-length "link down" reaction of the receiver (the model drops a reserved-run-length flit).
- PHY signalling specs (25G / 32G), mechanical specs, DSC-CFG v2.01 (config space of the device), Overview.
- TL: field codecs of the cache-coherent (v4.0) commands, atomics, translation, interrupts; write_mem.be byte-enable slots; error table 7-1; operation ordering rules; Table 8 profiles.
- SV reference (rtl/opencapi_ref*), crates/opencapi-carc, tools/opencapi/{build,run_all,sweep}.sh, 20-seed sweeps, mutation (mutation hooks exist; no mutate.sh yet), compliance map (no official OpenCAPI compliance spec on disk: say so in the map).

## Next lane
1. `tools/opencapi/cargo.sh`-style wrapper, mutate.sh and mutation report (survivors killed or argued).
2. crates/opencapi-carc foreign module (two endpoints + checker as Carcilator module), rtl/opencapi_ref/ (DL + TL SV reference), tools/opencapi/run_all.sh, 20-seed sweep.
3. Remaining TL field codecs, Table 7-1 errors, Table 8 profiles, then PHY / DSC-CFG.
