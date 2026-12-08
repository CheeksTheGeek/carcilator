<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. -->
# OpenCAPI reference notes

Extraction of the numbers the `opencapi` crate uses; short quotes and numbers only, no spec text. Sources (licensed, never committed): OpenCAPI Data Link Layer (DL 3.0 / 3.1 / 4.0) Architecture
Specification version 2.0 (9 July 2020, "DL 2.0" below); OpenCAPI 3.0 TL v1.0 and 3.1 TL v1.0 (28 January 2020); OpenCAPI 4.0 TL v1.0 (16 June 2020). Text extracts live in
`/mnt/ssd/carc-models-specs/opencapi`; figures (CRC, template tables, credit return layout) were read from the PDFs.

## Data link layer

- Flit: 64 bytes. A control flit (56 bytes TL content + 8 bytes DL content) is followed by 0 .. 8 data flits (DL 2.0 3, 4.10); idle flits (run length x'F') and replay flits (x'A') are DL-to-DL flits; DL 3.1 adds 16-byte short idle flits (4.7.1).
- DL content bits (Tables 4-1, 4-2, 5-1, 5-2): CRC 63:28, ACK count 27:23, Recal Info 22:21 (3.1), data stalled 19, short flit next 18, TL template 17:12, bad data flit 11:4, power management message 11:8 (3.1 idle), stalled data run length 7:4, data run length 3:0. Replay flit (Tables 5-4, 5-5): NACK bit 20, link errors 15:8, previous command run length 7:4, starting sequence number and acknowledge sequence number in bytes 55:52 (16 bit; 12 bit in DL 3.1), DL link information in bytes 51:44.
- CRC (4.1, Figure 4-1): generator x^36 + x^34 + x^31 + x^30 + x^27 + x^24 + x^19 + x^18 + x^17 + x^15 + x^14 + x^12 + x^5 + x^2 + x + 1; register initialised to zero, bits processed LSB of byte 0 of the oldest flit first, the register ends at zero over good flits; a control flit's CRC covers the data flits since the last control flit and itself, a DL-to-DL flit's only itself. The 15 XOR positions of the figure (35, 34, 33, 30, 23, 21, 20, 18, 17, 16, 11, 8, 5, 4, 1) are a unit test of `crc.rs`.
- Training (2): A pattern x'FF00' for a programmable 1 us .. 16 ms of received A, B pattern (x'FFFF0000' after 30 .. 48 x'FF00'), sync x'FF0000FF', TS1 / TS2 / TS3 / deskew blocks (Table 2-2: byte 0 = x'4B', fill x'4A' / x'45' / x'41' / x'1E'), deskew marker every 32nd block with eight identical markers needed, eight TS2 or TS3, eight TS3, then at least nine replay flits. Wire order of TS1 is a unit test (`train.rs`).
- Replay (5.2, 9): at least nine replay flits per sequence; a NACK sequence after the next control or DL-to-DL flit reports a receiver CRC error; the remote answers with a replay sequence without NACK starting at its acknowledge pointer; replay buffer of at least 128 flits (Table 9-1); forward progress timeout is programmable, then the link retrains.
- Bad flit while replay is pending (DL 2.0 Figure 6-1, section 6.1; the figure is in the DL 3.0 / 3.1 / 4.0 text, one document for all three): the receive flow tests "Ninth consecutive replay flit with good CRC ... ?" first, then "Replay pending? Yes: Discard Flit", and only below that "CRC bad? Yes: Set Replay Pending, TX: Replay with NACK". A flit that arrives while replay is pending is discarded before its CRC is judged, so no new NACK is sent; "consecutive" makes a bad flit restart the count, so a sequence that lost a flit never ends the pending state and recovery is the forward progress retrain (section 9 "If forward progress is not made within a programmable amount of time, the link is retrained"; OC-DL-18). Rust `Ep` and the SV device already did exactly this: confirmed by the spec, no model change, pinned by `tests/replay_pending.rs` (3 revisions).
- Versions (Table 8-1, 8-2): 0 .. 6 and 8 .. 10; interoperability matrix in `train::interop`.
- Time model: 66 UI at 25.78125 Gbps = 2560 ps per x8 block / flit slot (exact); short idle = 640 ps.

## Transaction layer

See the TL section of `rules.md` / `history.md` and `crates/opencapi/src/tl*.rs`.

## End-to-end reference (lane ocapi2)

`rtl/opencapi_ref` is an independent SystemVerilog device (DLX `oc_dlx.sv`: training, 64-byte flit framing, the Figure 4-1 CRC shift register, ACK counts, replay buffer, NACK / replay sequences, forward progress retrain, version
check; TLX `oc_afu.sv`: template slot parsing, credits, a 64 KiB memory and a configuration space executing rd_mem / write_mem / pr_rd_mem / pr_wr_mem / config_read / config_write, split read responses) written from the DL and TL specifications
and the rule catalogue, not from the Rust. `crates/opencapi-carc` runs the Rust host DL + TL (`Ep`, `Host`) and both checkers (`OC-DL-*` on both directions at the pins, `OC-TL-*` on the first transmission of every host frame and
the first reception of every device frame) as a Carcilator foreign module, one clock per 2560 ps flit slot, and corrupts flits on the wire on request. `tools/opencapi/run_all.sh` (63 runs: 12 PASS, 51 fault runs judged by the
exact rule set of `tools/opencapi/faults.tsv`; the testbench watchdog never counts), `tools/opencapi/sweep.sh` (20 seeds x 3 revisions with random wire errors). Limits of the reference: no short idle flits, no 64/66 encoding, no
lane or width handling, no power management messages; SV field layouts of the TL packets were taken from the same figures the Rust codecs use (the E2E data checks cross-validate them, they are not a second reading of the PDFs).
