// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Shell behaviours found by running verilog-pcie's Alveo example (docs/ref/oss-verilog-pcie.md): `cfg_fc_*` with
//! `cfg_fc_sel` = transmit credits available, and the sequence-number echo of non-posted requests.

use pcie4_axis::{rq_descriptor_from_tlp, Beat, RqItem, RqPacker, Width};
use pcie4_carc::cfg::CoreCfg;
use pcie4_carc::core::{Core, Inputs, StreamIn};
use pcie4_axis::Interface;
use std::collections::VecDeque;

fn stream(b: Option<&Beat>, words: usize) -> StreamIn {
    match b {
        Some(b) => StreamIn { tvalid: true, tdata: b.tdata.clone(), tkeep: b.tkeep, tlast: b.tlast, tuser: b.tuser.clone() },
        None => StreamIn { tvalid: false, tdata: vec![0; words], tkeep: 0, tlast: false, tuser: vec![0; 3] },
    }
}

/// Two reads, one with sequence number 0 ("not tracked") and one with 33 (verilog-pcie's `32 | n`): only the second is echoed; and
/// once the link is up the transmit credits available are reported (finite header credits, infinite = 8'h80 / 12'h800 where the
/// link partner advertised infinity).
#[test]
fn nonposted_seq_echo_and_tx_credits() {
    let width = Width::W256;
    let cfg = CoreCfg { width, link_width: 8, client_tag: false, ..Default::default() };
    let rqa = cfg.axi(Interface::Rq);
    let mut core = Core::new_path(cfg, "rq_echo", pcie4_carc::core::Path::Composed).unwrap();
    let rqp = RqPacker::new(rqa).unwrap();
    let words = width.bits() / 64;
    let mut out = core.tick(&Inputs::default());
    let mut rq: VecDeque<Beat> = VecDeque::new();
    let (mut sent, mut seqs, mut credits) = (false, Vec::<u8>::new(), None);
    for cyc in 0..60_000u64 {
        let inp = Inputs { sys_reset_n: cyc > 2, cq_tready: true, rc_tready: true, cq_np_req: 3, rq: stream(rq.front(), words), cc: stream(None, words), ..Default::default() };
        if inp.rq.tvalid && out.rq_tready {
            rq.pop_front();
        }
        if let Some(s) = out.rq_seq0 {
            seqs.push(s);
        }
        if out.lnk_up && credits.is_none() {
            credits = Some(out.fc_tx_avail);
        }
        if !sent && out.function_status & 4 != 0 {
            sent = true;
            for (k, seq) in [0u8, 33].into_iter().enumerate() {
                let h = [1, 0x0f, 0x1000_0000 + 0x40 * k as u32];
                let desc = rq_descriptor_from_tlp(&h, false, false).unwrap();
                rq.extend(rqp.pack(&RqItem { desc, first_be: 0xf, last_be: 0, seq_num: seq, ..Default::default() }).unwrap());
            }
        }
        out = core.tick(&inp);
        if sent && !seqs.is_empty() && cyc > 20_000 {
            break;
        }
    }
    assert!(sent, "the host never enabled bus mastering");
    assert_eq!(seqs, vec![33], "echoed sequence numbers (a non-posted read with seq_num 0 is not tracked, with 33 it is)");
    let c = credits.expect("link never came up");
    assert!(c.iter().any(|&(h, d)| h != 0 || d != 0), "no transmit credits reported after link-up: {c:?}");
}
