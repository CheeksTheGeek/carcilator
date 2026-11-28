# qdma-shaped queue DMA shell (PLAN.md section 5.2, following `xdma-shell.md` and `pcie-tl-shell.md`)

Proprietary (owner rule: everything from public documents; Vivado only for port lists). Reimplements the *behaviour* of AMD's QDMA Subsystem
for PCI Express (PG302 v5.1) so that a user design that instantiates `qdma` runs under Carcilator with no vendor model.

## Ground truth
* `docs/ref/qdma_ports.md`: Vivado 2025.2 port lists of the `qdma` v5.1 IP (xcu250), 7 variants: AXI-MM + AXI-ST (512 / 256 / 128 bit),
  AXI-MM only, AXI-ST only, SR-IOV (adds the four `usr_flr_*` ports), descriptor bypass (adds 71 `*_byp_*` ports). `tools/qdma/ports.sh`.
* `docs/ref/qdma-pg302.md`: queue model, descriptors, contexts, indirect programming, FMAP, mailbox, interrupts, CSR / queue registers, C2H
  completion entries, bypass and `tm_dsc_sts`, every PG302 citation and every open detail marked **[I]**. Downloaded PG302 and the AMD register
  map zip are in `/mnt/ssd/carc-models-specs/pg302/`.
* The acceptance test for the register behaviour is the unmodified `dma_ip_drivers` QDMA Linux driver (commit `a918c5196a09`); its context
  word layouts were cross-checked against PG302 (`crates/qdma-carc/src/ctx.rs`, test `matches_the_driver_word_layout`).

## Layering (what exists, what is planned)

**Q1. Engines (`crates/qdma-carc`, done, simulator independent).** `qdma_carc::Qdma` is the device: the CSR file, the indirect context interface
(SW / HW / credit / prefetch / completion / interrupt-aggregation / FMAP / host-profile / function-status contexts as bit vectors with the PG302
field positions), the function map, the PF direct queue registers (`0x18000`) and VF ones (`0x3000`), per-function MSI-X tables with
pending bits, the mailbox (PF and VF), FLR, and the engines in `engine.rs`: descriptor engine (internal and bypass modes, fetch credits,
fetch bursts), MM H2C/C2H, H2C stream (internal packets with metadata, bypass multi-descriptor packets), C2H stream (per-queue buffer sizes,
descriptors from the ring or from the user's bypass list, packet drop when the descriptors run out, packet IDs), the completion engine (ring
with color, `desc_size`, wait-for-payload types, immediate data, markers with cookies, ring-full invalidation, the five trigger modes with the
count and timer thresholds, one interrupt outstanding per queue), interrupts (direct MSI-X, interrupt aggregation rings with color and
INT_CIDX, user interrupts with ack / fail, masked vectors into the PBA), `tm_dsc_sts`, `qsts_out`, `axis_c2h_status`, bus-master-enable gating,
error handling (queue invalidation with one error status). `driver.rs` holds the register sequences of the Linux driver, shared with the
tests. `env.rs` is the boundary: `Host` (PCIe memory, MSI-X), `User` (AXI-MM slave, H2C stream sink) and plain-value user interfaces.
Transaction level: an access completes within the call.

**Q2. Shell (planned, not built in this pass).** `QdmaCore` as a Carcilator foreign module over `pcie4_carc::core::Core`, with the Vivado port
names of `qdma_ports.md`, requires (a) `Host` implemented over the RQ / RC interfaces (the engines of Q1 re-entered per completion, a request
FIFO like `xdma-carc/src/req.rs`), (b) CQ BAR decode routing PF BAR0 / BAR2 and VF BARs to `Qdma::mmio_*` with the function number from the CQ
descriptor, (c) the user ports of Q1's `env.rs` as AXI4 / AXI4-Stream wiring (`xdma-carc/src/lib.rs` shows the pattern).

**Q3. Multi-function core (the blocking item).** `pcie4_carc::core::Core` models one PCIe function (one configuration space, one set of BARs).
QDMA needs 4 PFs with ARI and SR-IOV VFs: per-function configuration space with the SR-IOV extended capability (`NumVFs`, `First VF Offset`,
`VF Stride`, VF BARs sized by the PF's SR-IOV BAR registers), ARI routing IDs, per-function MSI-X capability state (`Qdma::set_msix_state`,
`set_bme` are the hooks), FLR per function (`Qdma::flr`), the CQ descriptor's function field, and the vfio-user / QEMU side exposing PFs and VFs
as separate devices. None of this exists in the core; it is a change to `crates/pcie4-carc` and `crates/vfio-user`, not to the QDMA engines.
The function numbering of the engines (PF 0..3, VFs after, `QdmaCfg::vf_func`) maps onto routing IDs there.

## Decisions (engines)
* **D1** Function-relative queue numbers in VF space, absolute in PF space, both checked against the FMAP entry; a violating access is dropped and
  logged (`QDMA_GLBL_TRQ_ERR_STS` bit 1).
* **D2** Ring index space is `ring_size - 1` (the last entry is the status entry), `pidx` beyond that is an error (`tm_dsc_sts_error`).
* **D3** Status writeback (MM / H2C ST): after each descriptor when `wbi_chk` and the ring is drained, or every `4 << wb_acc_int` descriptors with
  `wbi_intvl_en`; the interrupt needs `irq_en` and `irq_arm` (held in `irq_req` until armed). Bypass queues: only on `sdi`.
* **D4** C2H stream, internal mode: descriptors are fetched when a packet arrives (the prefetch engine's observable behaviour); a packet that
  needs more descriptors than are posted is dropped and reported on `axis_c2h_status` (PG302 says both "stall" and "drop"; [I] drop).
* **D5** The completion engine's interrupt state machine: the first CIDX update arms it (`int_st` TRIG), firing moves it to ISR, every CIDX update
  re-arms and re-evaluates (unread entries, pending user trigger); one interrupt outstanding per queue (p. 65).
* **D6** MM engine 1 is accepted but the model runs MM0 only; queues run only while the engine's `run` bit is set.

## Tests (engines)
`cargo test -p qdma-carc` (CARGO_TARGET_DIR=/mnt/bulk/carc-target/qdma, `taskset -c 1`): 25 tests: MM H2C/C2H with writeback, ring wrap over 200
rounds, writeback interval + armed interrupt, H2C stream with metadata and zero-length, C2H stream with color / multi-buffer / drop / ring-full
invalidation, five trigger modes, wait-for-payload and markers, interrupt aggregation order, MSI-X masking + PBA + user interrupts, FMAP isolation
between VFs and PFs, mailbox VF<->PF with interrupts and acknowledgement bits, fetch credits and `qinv`, error invalidation, descriptor-fetch
error, bus-master-enable, MM / H2C-ST / C2H-ST descriptor bypass, context read-back and FLR, engine not running.
