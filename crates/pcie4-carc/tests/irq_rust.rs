// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! MSI-X, legacy INTx, the extended configuration space and the function-level reset, with a Rust model of the application's
//! side of the ports (no RTL, no QEMU) against the `irq_check` host program: the application raises one MSI-X message as soon
//! as the host enabled MSI-X (`cfg_interrupt_msix_*`), asserts and deasserts INTA (`cfg_interrupt_int`), and answers the FLR
//! (`cfg_flr_in_process` -> `cfg_flr_done` after 8 cycles). The host program checks the message landed in its memory, the two INTx
//! messages arrived, and that after the FLR the writable config words are back at their seeded values (with the DSN capability
//! re-applied from `cfg_dsn`).

use pcie4_axis::Width;
use pcie4_carc::cfg::CoreCfg;
use pcie4_carc::core::{Core, Inputs, Path, StreamIn};
use pcie4_carc::host::{MSIX_ADDR, MSIX_DATA};

const DSN: u64 = 0x1122_3344_5566_7788;

fn cfg() -> CoreCfg {
    let mut c = CoreCfg { width: Width::W64, link_width: 1, client_tag: true, msix_enabled: true, msix_table_size: 4, ..Default::default() };
    c.bars[0].size = 0x10000;
    c.msix_table_off = 0xe000;
    c.msix_pba_off = 0xf800;
    c.intx_pin = 1;
    c.dsn_enabled = true;
    c
}

/// The transport under test: composed by default, the fast path with `PCIE4_TEST_PATH=fast` (tools/pcie4/test.sh runs both).
fn path_under_test() -> Path {
    match std::env::var("PCIE4_TEST_PATH").as_deref() {
        Ok("fast") => Path::Fast(pcie4_carc::fast::FastCfg::default()),
        _ => Path::Composed,
    }
}

#[test]
fn msix_intx_flr_extended_config() {
    let mut core = Core::new_path(cfg(), "irq_check", path_under_test()).unwrap();
    core.enable_check().unwrap();
    let mut out = core.tick(&Inputs::default());
    let idle = StreamIn { tvalid: false, tdata: vec![0; 1], tkeep: 0, tlast: false, tuser: vec![0; 3] };
    // the application: step 0 waits for MSI-X enable, 1 the MSI-X write's `sent`, 2/3 the Assert/Deassert_INTx `sent`
    let (mut step, mut flr_cycles, mut msix_pulse) = (0, 0u32, false);
    let (mut sent_msix, mut sent_intx) = (0, 0);
    let mut lines = Vec::new();
    for cyc in 0..3_000_000u64 {
        let mut inp = Inputs {
            sys_reset_n: cyc > 2,
            cq_tready: true,
            rc_tready: true,
            cq_np_req: 3,
            cc: idle.clone(),
            rq: idle.clone(),
            dsn: DSN,
            ..Default::default()
        };
        msix_pulse = match (step, msix_pulse) {
            (0, false) if out.msix_enable && !out.msix_mask => {
                step = 1;
                true
            }
            (1, true) => false,
            _ => msix_pulse,
        };
        inp.msix_int = msix_pulse;
        inp.msix_addr = MSIX_ADDR + 0x10;
        inp.msix_data = MSIX_DATA | 7;
        // INTA: asserted after the MSI-X message went out, deasserted after its message was sent
        inp.intx_int = u8::from(step == 2);
        if out.flr_in_process {
            flr_cycles += 1;
            inp.flr_done = u8::from(flr_cycles == 8);
        } else {
            flr_cycles = 0;
        }
        sent_msix += u32::from(out.msi_sent);
        sent_intx += u32::from(out.intx_sent);
        assert!(!out.msi_fail, "an interrupt failed");
        step = match step {
            1 if sent_msix == 1 => 2,
            2 if sent_intx == 1 => 3,
            3 if sent_intx == 2 => 4,
            s => s,
        };
        out = core.tick(&inp);
        for l in &out.log {
            println!("{l}");
            lines.push(l.clone());
        }
        assert!(out.fatal.is_none(), "fatal: {:?}", out.fatal);
        if let Some(p) = out.done {
            assert!(p, "host program failed: {lines:?}");
            assert!(lines.iter().any(|l| l.starts_with("PCIE4: PASS (irq_check:")), "{lines:?}");
            assert_eq!((sent_msix, sent_intx), (1, 2), "one MSI-X message, an Assert and a Deassert");
            assert!(!out.msix_enable, "the FLR cleared MSI-X enable");
            assert_eq!(core.violations(), 0);
            return;
        }
    }
    panic!("no result (step {step}): {lines:?}");
}

/// Drive `prog` with an application model that holds `cfg_interrupt_int[0]` high from the start (`intx_hold`) and answers an FLR
/// after 8 cycles unless `answer_flr` is false. Returns (log lines, fatal error, host program result).
fn run_app(cfg: CoreCfg, prog: &str, intx_hold: bool, answer_flr: bool, max_cycles: u64) -> (Vec<String>, Option<String>, Option<bool>) {
    let mut core = Core::new_path(cfg, prog, path_under_test()).unwrap();
    core.enable_check().unwrap();
    let mut out = core.tick(&Inputs::default());
    let idle = StreamIn { tvalid: false, tdata: vec![0; 1], tkeep: 0, tlast: false, tuser: vec![0; 3] };
    let (mut flr_cycles, mut lines) = (0u32, Vec::new());
    for cyc in 0..max_cycles {
        let mut inp = Inputs {
            sys_reset_n: cyc > 2,
            cq_tready: true,
            rc_tready: true,
            cq_np_req: 3,
            cc: idle.clone(),
            rq: idle.clone(),
            dsn: DSN,
            intx_int: u8::from(intx_hold),
            ..Default::default()
        };
        if out.flr_in_process {
            flr_cycles += 1;
            inp.flr_done = u8::from(answer_flr && flr_cycles == 8);
        } else {
            flr_cycles = 0;
        }
        out = core.tick(&inp);
        lines.extend(out.log.iter().cloned());
        if out.fatal.is_some() || out.done.is_some() {
            return (lines, out.fatal.clone(), out.done);
        }
    }
    (lines, None, None)
}

/// The Command register's Interrupt Disable bit gates `cfg_interrupt_int`: the host program `intx_disable` sets and clears it
/// while the application holds INTA asserted and counts the Assert/Deassert_INTx messages that reach it.
#[test]
fn intx_disable_gates_cfg_interrupt_int() {
    let (lines, fatal, done) = run_app(cfg(), "intx_disable", true, true, 3_000_000);
    assert!(fatal.is_none(), "fatal: {fatal:?}");
    assert_eq!(done, Some(true), "host program failed: {lines:?}");
    assert!(lines.iter().any(|l| l.starts_with("PCIE4: PASS (intx_disable:")), "{lines:?}");
}

/// FLR guard: an application that never pulses `cfg_flr_done` ends the run with a reason instead of hanging.
#[test]
fn flr_without_done_times_out_with_a_reason() {
    let c = CoreCfg { flr_timeout: 2000, ..cfg() };
    let (lines, fatal, done) = run_app(c, "flr_only", false, false, 3_000_000);
    let f = fatal.unwrap_or_else(|| panic!("no failure: done {done:?}, lines {lines:?}"));
    assert!(f.contains("cfg_flr_done") && f.contains("2000"), "{f}");
    // the same bound with an application that answers (8 cycles of FLR): the run passes
    let c = CoreCfg { flr_timeout: 2000, ..cfg() };
    let (lines, fatal, done) = run_app(c, "flr_only", false, true, 3_000_000);
    assert!(fatal.is_none(), "{fatal:?}");
    assert_eq!(done, Some(true), "{lines:?}");
}
