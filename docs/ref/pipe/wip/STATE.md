# PIPE 7.1 lane (pipe71): state, matrix, resume note

Spec: Intel PIPE Rev 7.1 (Sept 2025, ref 643108), `/root/hw-specs/phy-interfaces/Intel-PIPE-Spec-Rev7.1.pdf`, text at
`/mnt/ssd/carc-models-specs/pipe/pipe71.txt` (verified byte-identical to a fresh `pdftotext -layout`). Only Rev 7.1 is on disk:
there is no 5.x / 6.x file, so version history comes from the revision table inside 7.1 (`docs/ref/pipe/versions.md`).
The word "flit" occurs 0 times in 7.1: there are no Flit-mode PIPE pins; PCIe 64 / 128 GT/s exist as SerDes-architecture rows
(Table 3-2, Rate 5 / 6, 80/160-bit widths, TxElecIdle one bit per four symbols).

## Starting point (what existed at af201683)

| piece | revision | covers |
|---|---|---|
| `crates/pcie-pipe` (GPL, links pcieVhost) | 7.1 | PCIe mode, original PIPE, 8/16/32 bit, 2.5-32 GT/s (block mode 8/16/32), power P0..P2 + L1-substate PowerDown 4/5, detect, EB, loopback, beacon, message bus (EQ, margining regs), 42 checked rules `PIPE-*` |
| `crates/usb3-pipe` (proprietary) | 7.1 | USB mode, original PIPE, 8-bit, 5 and 10 GT/s, P0..P3, LFPS, detect, 13 rules `U3-PIPE-*` |
| `rtl/pipe_ref`, `rtl/usb3_ref/usb3_dev_pipe.sv` | 7.1 | SV MACs run under Carcilator against those PHYs |
| SerDes architecture, USB4, SATA, DisplayPort, MacCLK, DeepPM/Restore#, DNELB, Rx/Tx pair switching, per-mode tables | none | nothing |

## Matrix: scope topic x mode (today -> after this lane; `.` none, `p` partial, `Y` done)

Filled in as slices complete; see the log at the bottom for what each commit did.

| topic | PCIe orig | PCIe SerDes | USB3 orig | USB3 SerDes | USB4 | SATA | DP |
|---|---|---|---|---|---|---|---|
| architecture + widths (Tables 3-1..3-6, 6-1, 6-16) | p | . | p | . | . | . | . |
| message bus | p | . | . | . | . | . | . |
| PCLK / Max PCLK | p | . | p | . | . | . | . |
| rate / width change | p | . | p (see finding 1) | . | . | . | . |
| power states | p | . | p | . | . | . | . |
| receiver detect / LFPS / OOB | p | . | p | . | . | . | . |
| equalization / margining | p | . | . | . | . | n/a | . |
| elastic buffer | p | n/a | p | n/a | n/a | . | n/a |
| block alignment | p | . | p | . | . | n/a | n/a |
| low pin count / SerDes variants | . | . | . | . | . | . | . |

## Deliverables per family (rules, tests, isolation, SV, E2E, mutation, sweep, history)

Filled in at the end of each slice.

## Findings against the existing code (spec check, 2026-12-06)

1. `U3-PIPE-10` (usb3-pipe) cites section 8.4.1 (PCIe) as "defined here" and allows Rate changes in P0 or P1. Section 8.4.2
   (USB mode) says P0 or P2, TxElecIdle and RxStandby asserted, and never one of {Rate, Width, PCLK Rate} alone.
2. USB 10 GT/s: section 8.28 and Table 3-3 give 8-bit at 1250 MHz with a TxDataValid / RxDataValid gap every N = 2 blocks; the existing
   model runs PCLK = byte time (825 ps) with every byte valid (rule `U3-PIPE-11` demands RxDataValid on every byte).
3. `tools/pipe/run_faults.sh` accepts a fault when the wanted rule is among those reported (one row accepts two rules); the lane
   bar is exactly one rule.
4. Table 2-1 / section 2 note: PCLK as PHY output is not allowed for PCIe 5.0+ (and USB4, DP); legacy pin interface not allowed for 5.0+.

## Log

(commit-by-commit notes are appended here)
