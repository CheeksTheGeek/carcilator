// SPDX-License-Identifier: GPL-3.0-or-later
//! Scenario `usercodeSiMargin`: `verilog/test/usercodeSiMargin/VUserMain0.cpp` (root complex, node 0) and `VUserMain1.c`
//! (endpoint, node 1). Gen6 x16 PAM4 link, SI mode, 60 mV noise; a baseline BER window and a margined window (live
//! lane-margining offsets) over the same burst are compared.

use crate::common::{configure_type0_pcie_cfg, register_reset_irq, Scoreboard, RST_DEASSERT_INT};
use crate::model::PcieModel;
use pcievhost::bus::addr;
use pcievhost::consts::*;
use pcievhost::exec::Port;
use pcievhost::types::{PktData, DLLP_SEQ_ID};
use pcievhost::vprint;
use std::cell::RefCell;
use std::rc::Rc;

/// `SEND` / `DIGEST` (pcie.h).
const SEND: bool = false;
const DIGEST: bool = true;

/// `post(&mut tag)`: C `tag++`.
fn post(t: &mut i32) -> i32 {
    let v = *t;
    *t += 1;
    v
}

/// C `printf("%.3e", v)`: three decimals, exponent of at least two digits with sign.
fn fmt_e3(v: f64) -> String {
    let s = format!("{:.3e}", v);
    match s.split_once('e') {
        Some((m, e)) => {
            let (sign, digits) = match e.strip_prefix('-') {
                Some(d) => ('-', d),
                None => ('+', e),
            };
            format!("{}e{}{:0>2}", m, sign, digits)
        }
        None => s,
    }
}

/// `marginBurst`: 4 passes of 3 x 256B posted writes of 0x1b into BAR1, then idle.
async fn margin_burst(pcie: &mut PcieModel, rid: u32, gen_ecrc: bool) {
    let buff: Vec<PktData> = vec![0x1b; 256];
    for _pass in 0..4 {
        for blk in 0..3u64 {
            pcie.mem_write(0xa000_0100 + blk * 256, &buff, 256, 0, rid, SEND, gen_ecrc).await;
        }
    }
    // Drain: corrupted TLPs get NAK'd and replayed here
    pcie.send_idle(100).await;
}

/// `VUserMain0`: the root complex.
pub async fn host(port: Port, node: u32) {
    let mut buff: Vec<PktData> = vec![0; 4096];
    let rid = node + 1;
    let mut tag = 0i32;
    let gen_ecrc = DIGEST;
    let sb = Rc::new(RefCell::new(Scoreboard::default()));

    let mut pcie = PcieModel::new(port.clone());
    let sb_cb = sb.clone();
    pcie.initialise_pcie(Some(Box::new(move |pkt, status| {
        if pkt.seq != DLLP_SEQ_ID {
            sb_cb.borrow_mut().completion(&pkt, status);
        }
    })));
    let mut sbuf = String::new();
    pcie.get_pcie_version_str(&mut sbuf, 128);
    vprint!("  {}\n", sbuf);

    port.vwrite(addr::LINK_STATE, 0, false).await;

    pcie.configure_pcie(CONFIG_ENABLE_SKIPS as i32, 20000);
    pcie.enable_si_mode();
    pcie.configure_pcie(CONFIG_DATA_RATE_GEN6 as i32, 0);

    let interrupt = register_reset_irq(&port);
    pcie.pcie_seed(node);

    loop {
        pcie.send_os(IDL as i32).await;
        if interrupt.get() != 0 {
            break;
        }
    }
    interrupt.set(interrupt.get() & !RST_DEASSERT_INT);

    pcie.init_link(16, TS_DATA_RATE_GEN6 as i32).await;
    pcie.init_fc().await;

    pcie.set_si_noise_rms_uv(60000);
    pcie.set_si_rand_jitter_m_ui(0);
    pcie.set_si_det_jitter_m_ui(0);

    vprint!("---> SI-MARGIN link up: Gen6 PAM4 + 60 mV RMS noise\n");

    buff[..4].copy_from_slice(&[0x78, 0x56, 0x34, 0x12]);
    pcie.cfg_write(CFG_BAR_HDR_OFFSET as u64, &buff, 4, post(&mut tag), rid, SEND, gen_ecrc).await;
    buff[..4].copy_from_slice(&[0x00, 0x00, 0x00, 0xa0]);
    pcie.cfg_write(CFG_BAR_HDR_OFFSET as u64 + 4, &buff, 4, post(&mut tag), rid, SEND, gen_ecrc).await;

    // Scoreboarded round-trip before any margining
    let addr_ = 0x1234_5679u64;
    buff[..3].copy_from_slice(&[0x76, 0xa5, 0x70]);
    pcie.mem_write(addr_, &buff, 3, 0, rid, SEND, gen_ecrc).await;
    sb.borrow_mut().expect_read(tag, addr_, &buff, 1);
    pcie.mem_read(addr_, 1, post(&mut tag), rid, SEND, gen_ecrc, false).await;

    // Warm-up burst
    margin_burst(&mut pcie, rid, gen_ecrc).await;

    // BASELINE window
    pcie.reset_si_ber(0);
    margin_burst(&mut pcie, rid, gen_ecrc).await;
    let (base_ber, _base_bits, base_errs) = pcie.get_si_ber(0);
    let p4 = pcie.get_si_pam4_eye(0);
    vprint!(
        "---> SI-MARGIN baseline (offset 0 mUI / 0 mV): BER={} bits={} errors={} pam4Eye={:.4} V\n",
        fmt_e3(base_ber),
        _base_bits,
        base_errs,
        p4
    );

    // MARGINED window
    pcie.set_si_margin_time_m_ui(300);
    pcie.set_si_margin_volt_mv(200);
    pcie.reset_si_ber(0);
    margin_burst(&mut pcie, rid, gen_ecrc).await;
    let (mg_ber, mg_bits, mg_errs) = pcie.get_si_ber(0);
    let p4 = pcie.get_si_pam4_eye(0);
    vprint!(
        "---> SI-MARGIN margined (offset +300 mUI / +200 mV): BER={} bits={} errors={} pam4Eye={:.4} V\n",
        fmt_e3(mg_ber),
        mg_bits,
        mg_errs,
        p4
    );

    pcie.set_si_margin_time_m_ui(0);
    pcie.set_si_margin_volt_mv(0);
    pcie.send_idle(300).await;

    sb.borrow_mut().summary("usercodeSiMargin");

    if mg_bits > 1000 && mg_errs >= base_errs + 10 && mg_ber > 5.0 * base_ber {
        vprint!(
            "SI-MARGIN: PASS (margin offset degraded the live measurement: errors {} -> {}, BER {} -> {})\n",
            base_errs,
            mg_errs,
            fmt_e3(base_ber),
            fmt_e3(mg_ber)
        );
    } else {
        vprint!(
            "SI-MARGIN: FAIL (no measurable degradation: baseline errors={} BER={} vs margined errors={} BER={} over {} bits -- refutes 94ee0fc's 'live margining possible' claim for this configuration)\n",
            base_errs,
            fmt_e3(base_ber),
            mg_errs,
            fmt_e3(mg_ber),
            mg_bits
        );
    }

    port.stop(addr::PVH_FINISH);
}

/// `VUserMain1`: the endpoint.
pub async fn endpoint(port: Port, node: u32) {
    let mut pcie = PcieModel::new(port.clone());
    // VUserInput_1: every packet freed
    pcie.initialise_pcie(Some(Box::new(|_pkt, _status| {})));
    // Make sure the link is out of electrical idle
    port.vwrite(addr::LINK_STATE, 0, false).await;
    let interrupt = register_reset_irq(&port);
    pcie.pcie_seed(node);
    configure_type0_pcie_cfg(&mut pcie.e);

    pcie.configure_pcie(CONFIG_ENABLE_SI as i32, 1);
    pcie.configure_pcie(CONFIG_DATA_RATE_GEN6 as i32, 0);

    loop {
        pcie.send_os(IDL as i32).await;
        if interrupt.get() != 0 {
            break;
        }
    }
    interrupt.set(interrupt.get() & !RST_DEASSERT_INT);

    pcie.init_link(16, TS_DATA_RATE_GEN6 as i32).await;
    pcie.init_fc().await;
    loop {
        pcie.send_idle(100).await;
    }
}
