// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Rust-level end-to-end tests of the xdma shell (no simulator): host programs drive the DMA engine through the real endpoint
//! core (two pcieVhost engines), the user side is the Rust model in `model/` (AXI4 memory, AXI4-Lite registers, stream loopback)
//! with jittered ready/valid. Descriptor chains, both directions, all four AXI widths, interrupts.

mod model;

use model::*;

fn check(program: &str, bits: usize, st: bool, jitter: bool, cycles: u64) -> Run {
    let cfg = mk_cfg(bits, st, 1, 1, 1);
    let r = run_program(cfg, program, jitter, cycles);
    let errs: Vec<&String> = r.lines.iter().filter(|l| l.contains("***Error") || l.contains("ERROR")).collect();
    assert!(errs.is_empty(), "{program} @{bits}: {errs:#?}");
    assert_eq!(r.done, Some(true), "{program} @{bits}: the host program did not finish");
    assert!(r.lines.iter().any(|l| l.contains("PCIE4: PASS")), "{program} @{bits}: no PASS line: {:#?}", r.lines);
    r
}

#[test]
fn regs() {
    check("xdma_regs", 64, false, false, 3_000_000);
}

#[test]
fn mm_64() {
    check("xdma_mm", 64, false, false, 40_000_000);
}

#[test]
fn mm_128_jitter() {
    check("xdma_mm", 128, false, true, 40_000_000);
}

#[test]
fn mm_256() {
    check("xdma_mm", 256, false, false, 40_000_000);
}

#[test]
fn mm_512_jitter() {
    check("xdma_mm", 512, false, true, 40_000_000);
}

#[test]
fn st_64() {
    check("xdma_st", 64, true, false, 40_000_000);
}

#[test]
fn st_128_jitter() {
    check("xdma_st", 128, true, true, 40_000_000);
}

#[test]
fn st_256() {
    check("xdma_st", 256, true, false, 40_000_000);
}

#[test]
fn st_512_jitter() {
    check("xdma_st", 512, true, true, 40_000_000);
}

#[test]
fn irq_and_lite_64() {
    check("xdma_irq", 64, false, false, 10_000_000);
}

#[test]
fn irq_and_lite_256_jitter() {
    check("xdma_irq", 256, false, true, 10_000_000);
}

#[test]
fn poll_mode_128_jitter() {
    check("xdma_poll", 128, false, true, 10_000_000);
}

fn check_cfg(cfg: xdma_carc::cfg::XdmaCfg, program: &str, jitter: bool, cycles: u64) -> Run {
    let r = run_program(cfg, program, jitter, cycles);
    let errs: Vec<&String> = r.lines.iter().filter(|l| l.contains("***Error") || l.contains("ERROR")).collect();
    assert!(errs.is_empty(), "{program}: {errs:#?}");
    assert_eq!(r.done, Some(true), "{program}: the host program did not finish");
    assert!(r.lines.iter().any(|l| l.contains("PCIE4: PASS")), "{program}: no PASS line: {:#?}", r.lines);
    r
}

#[test]
fn bridge_128_jitter() {
    check_cfg(mk_bridge_cfg(128), "xdma_bridge", true, 60_000_000);
}

#[test]
fn bridge_slave_errors_128() {
    check_cfg(mk_bridge_cfg(128), "a3_slave_errors", false, 60_000_000);
}

#[test]
fn bridge_slave_errors_64_jitter() {
    check_cfg(mk_bridge_cfg(64), "a3_slave_errors", true, 60_000_000);
}

#[test]
fn bridge_master_errors_128() {
    check_cfg(mk_bridge_cfg(128), "a3_master_errors", false, 60_000_000);
}

#[test]
fn bridge_master_errors_512_jitter() {
    check_cfg(mk_bridge_cfg(512), "a3_master_errors", true, 60_000_000);
}

#[test]
fn bridge_64() {
    check_cfg(mk_bridge_cfg(64), "xdma_bridge", false, 60_000_000);
}

#[test]
fn bridge_512_jitter() {
    check_cfg(mk_bridge_cfg(512), "xdma_bridge", true, 60_000_000);
}

#[test]
fn multi_channel_mm_4x4_jitter() {
    check_cfg(mk_cfg(128, false, 4, 4, 1), "xdma_multi", true, 80_000_000);
}

#[test]
fn multi_channel_mm_2x3_64() {
    check_cfg(mk_cfg(64, false, 2, 3, 1), "xdma_multi", false, 80_000_000);
}

#[test]
fn multi_channel_st_4x4_jitter() {
    check_cfg(mk_cfg(128, true, 4, 4, 1), "xdma_multi", true, 80_000_000);
}

#[test]
fn perf_halt_credits_128() {
    check_cfg(mk_cfg(128, false, 1, 1, 1), "xdma_perf", false, 80_000_000);
}

#[test]
fn perf_halt_credits_512_jitter() {
    check_cfg(mk_cfg(512, false, 1, 1, 1), "xdma_perf", true, 80_000_000);
}

#[test]
fn cfg_mgmt_64() {
    check_cfg(mk_cfg(64, false, 1, 1, 1), "xdma_mgmt", false, 20_000_000);
}

#[test]
fn cfg_mgmt_256_jitter() {
    check_cfg(mk_cfg(256, false, 1, 1, 1), "xdma_mgmt", true, 20_000_000);
}

#[test]
fn non_inc_mode_64() {
    check_cfg(mk_cfg(64, false, 1, 1, 1), "xdma_noninc", false, 20_000_000);
}

#[test]
fn non_inc_mode_512_jitter() {
    check_cfg(mk_cfg(512, false, 1, 1, 1), "xdma_noninc", true, 20_000_000);
}

fn dsc(mut cfg: xdma_carc::cfg::XdmaCfg) -> xdma_carc::cfg::XdmaCfg {
    cfg.dsc_byp_h2c = 1;
    cfg.dsc_byp_c2h = 1;
    cfg
}

#[test]
fn dsc_bypass_mm_128_jitter() {
    check_cfg(dsc(mk_cfg(128, false, 1, 1, 1)), "xdma_dsc_mm", true, 40_000_000);
}

#[test]
fn dsc_bypass_mm_512() {
    check_cfg(dsc(mk_cfg(512, false, 1, 1, 1)), "xdma_dsc_mm", false, 40_000_000);
}

#[test]
fn dsc_bypass_st_64_jitter() {
    check_cfg(dsc(mk_cfg(64, true, 1, 1, 1)), "xdma_dsc_st", true, 40_000_000);
}

#[test]
fn dsc_bypass_st_256() {
    check_cfg(dsc(mk_cfg(256, true, 1, 1, 1)), "xdma_dsc_st", false, 40_000_000);
}

/// MSI-X delivery: the host enables MSI-X (not MSI), programs the table and checks messages, masks, the Function Mask and the PBA.
#[test]
fn msix_delivery_128_jitter() {
    let mut c = mk_cfg(128, false, 1, 1, 4);
    c.core.msix_enabled = true;
    c.normalise();
    check_cfg(c, "xdma_msix", true, 20_000_000);
}
