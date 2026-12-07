// SPDX-License-Identifier: GPL-3.0-or-later
//! Scenario `usercodeSiNoise`: `verilog/test/usercodeSiNoise/VUserMain0.cpp` (root complex, node 0) and `VUserMain1.c`
//! (endpoint, node 1). Gen6 x16 link with SI mode on both ends, live PAM4 noise (60 mV RMS) applied after link-up, traffic
//! checked by the scoreboard, then the live BER / eye read-backs are scored.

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

/// `VUserMain0`: the root complex.
pub async fn host(port: Port, node: u32) {
    let mut buff: Vec<PktData> = vec![0; 4096];
    let rid = node + 1;
    let mut tag = 0i32;
    let gen_ecrc = DIGEST;
    let sb = Rc::new(RefCell::new(Scoreboard::default()));

    let mut pcie = PcieModel::new(port.clone());
    // VUserInput_0: completions to the scoreboard (payload dump is a VPrint in C), every packet freed
    let sb_cb = sb.clone();
    pcie.initialise_pcie(Some(Box::new(move |pkt, status| {
        if pkt.seq != DLLP_SEQ_ID {
            sb_cb.borrow_mut().completion(&pkt, status);
            if pkt.byte_count != 0 {
                let p = crate::common::tlp_payload_idx(&pkt.data);
                vprint!("---> GEN6 completion payload ({} bytes):\n---> ", pkt.byte_count);
                let mut idx = 0u32;
                while idx < pkt.byte_count {
                    vprint!("{:02x} ", pkt.at(p + idx as usize) & 0xff);
                    if idx % 16 == 15 {
                        vprint!("\n---> ");
                    }
                    idx += 1;
                }
                if idx % 16 != 0 {
                    vprint!("\n");
                }
            }
        }
    })));
    let mut sbuf = String::new();
    pcie.get_pcie_version_str(&mut sbuf, 128);
    vprint!("  {}\n", sbuf);

    // Make sure the link is out of electrical idle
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

    // Real noise + jitter onto the live PAM4 wire
    pcie.set_si_noise_rms_uv(60000);
    pcie.set_si_rand_jitter_m_ui(0);
    pcie.set_si_det_jitter_m_ui(0);

    vprint!("---> GEN6 link up: starting transactions (128b/130b + precoding)\n");

    // Initialise BAR0/BAR1 so the endpoint decodes the memory regions
    buff[..4].copy_from_slice(&[0x78, 0x56, 0x34, 0x12]);
    pcie.cfg_write(CFG_BAR_HDR_OFFSET as u64, &buff, 4, post(&mut tag), rid, SEND, gen_ecrc).await;
    buff[..4].copy_from_slice(&[0x00, 0x00, 0x00, 0xa0]);
    pcie.cfg_write(CFG_BAR_HDR_OFFSET as u64 + 4, &buff, 4, post(&mut tag), rid, SEND, gen_ecrc).await;

    // Headline round-trip: memory write then memory read to the SAME address.
    let addr_ = 0x1234_5679u64;
    buff[..3].copy_from_slice(&[0x76, 0xa5, 0x70]);
    pcie.mem_write(addr_, &buff, 3, 0, rid, SEND, gen_ecrc).await;
    vprint!("---> GEN6 sent mem write {{76 a5 70}} to 0x{:08x}\n", addr_);

    sb.borrow_mut().expect_read(tag, addr_, &buff, 1);
    pcie.mem_read(addr_, 1, post(&mut tag), rid, SEND, gen_ecrc, false).await;
    vprint!("---> GEN6 sent mem read of 0x{:08x} (expect completion {{76}})\n", addr_);

    // A larger block write/read round-trip into the BAR1 region.
    for idx in 0..64 {
        buff[idx] = (0x40 + idx) as PktData;
    }
    pcie.mem_write(0xa000_0001, &buff, 64, 0, rid, SEND, gen_ecrc).await;
    pcie.mem_read(0xa000_0001, 16, post(&mut tag), rid, SEND, gen_ecrc, false).await;

    // Level-exercising traffic for the PAM4 eye measurement.
    for b in buff.iter_mut().take(256) {
        *b = 0x1b;
    }
    for blk in 0..3u64 {
        pcie.mem_write(0xa000_0100 + blk * 256, &buff, 256, 0, rid, SEND, gen_ecrc).await;
    }

    // Config write/read round-trip.
    buff[..4].copy_from_slice(&[0x00, 0xf0, 0xaa, 0x55]);
    pcie.cfg_write(0x30, &buff, 4, post(&mut tag), rid, SEND, gen_ecrc).await;
    pcie.cfg_read(0x30, 4, post(&mut tag), rid, SEND, gen_ecrc).await;

    // Go quiet for a while so completions drain, before finishing
    pcie.send_idle(200).await;

    sb.borrow_mut().summary("usercodeSiNoise");

    let (ber, bits, errs) = pcie.get_si_ber(0);
    let (eyeh, _eyew) = pcie.get_si_eye(0);
    let p4 = pcie.get_si_pam4_eye(0);
    vprint!(
        "---> SI LIVE MEASURE: BER={} bits={} errors={} eyeH={:.4} V pam4Eye={:.4} V\n",
        fmt_e3(ber),
        bits,
        errs,
        eyeh,
        p4
    );
    if p4 > 0.0 && p4 < 0.60 {
        vprint!("SI-NOISE: PASS (applied noise measurably closed the live PAM4 eye: {:.4} V < 0.60 V)\n", p4);
    } else {
        vprint!(
            "SI-NOISE: FAIL (PAM4 eye reads {:.4} V; 0.0000 means the live path never ran the PAM4 roundtrip for this lane/node)\n",
            p4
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
