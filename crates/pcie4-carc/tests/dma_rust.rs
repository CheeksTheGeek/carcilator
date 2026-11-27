// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! RQ/RC, tag management (core and client tags), sequence-number echo, MSI and cfg_mgmt, driven by a Rust requester model
//! against the `rq_echo` host program: read 256 bytes of host memory over RQ/RC, write them back with a sequence number,
//! wait for its echo, raise MSI vector 0. The CHK-TL checker is on.

use pcie4_axis::{
    rq_descriptor_from_tlp, Alignment, AxiConfig, Beat, RcDesc, RcUnpacker, RqItem, RqPacker, Width,
};
use pcie4_carc::cfg::CoreCfg;
use pcie4_carc::core::{Core, Inputs, StreamIn};
use pcie4_carc::programs::pattern;
use std::collections::VecDeque;

fn stream(b: Option<&Beat>, words: usize) -> StreamIn {
    match b {
        Some(b) => StreamIn { tvalid: true, tdata: b.tdata.clone(), tkeep: b.tkeep, tlast: b.tlast, tuser: b.tuser.clone() },
        None => StreamIn { tvalid: false, tdata: vec![0; words], tkeep: 0, tlast: false, tuser: vec![0; 3] },
    }
}

fn run(width: Width, link_width: u32, client_tag: bool) {
    let cfg = CoreCfg { width, link_width, client_tag, ..Default::default() };
    let (vid, did) = (cfg.vendor_id, cfg.device_id);
    let mut core = Core::new(cfg, "rq_echo").unwrap();
    core.enable_check().unwrap();
    let ax = AxiConfig::new(width, Alignment::DwordAligned);
    let rqp = RqPacker::new(ax).unwrap();
    let mut rcu = RcUnpacker::new(ax).unwrap();
    let words = width.bits() / 64;
    let mut out = core.tick(&Inputs::default());
    let mut rq: VecDeque<Beat> = VecDeque::new();
    let mut step = 0;
    let (mut tag, mut data, mut mgmt_ok, mut msi_int) = (None::<u8>, Vec::<u8>::new(), false, 0u32);
    let want = pattern(77, 256);
    let mut lines = Vec::new();
    for cyc in 0..10_000_000u64 {
        let mut inp = Inputs {
            sys_reset_n: cyc > 2,
            cq_tready: true,
            rc_tready: true,
            cq_np_req: 3,
            cc: stream(None, words),
            rq: stream(rq.front(), words),
            msi_int,
            ..Default::default()
        };
        // the edge
        if inp.rq.tvalid && out.rq_tready {
            rq.pop_front();
        }
        if let Some(t) = out.rq_tag0 {
            assert!(!client_tag, "pcie_rq_tag_vld0 in client-tag mode");
            tag = Some(t);
        }
        if let Some(b) = out.rc.clone() {
            if let Some(it) = rcu.push(&b).unwrap() {
                let d = RcDesc::unpack(&it.desc);
                assert_eq!(d.error_code, 0, "RC error code {d:?}");
                assert_eq!(Some(d.tag), tag, "RC tag");
                let bytes: Vec<u8> = it.payload.iter().flat_map(|w| w.to_le_bytes()).collect();
                data.extend_from_slice(&bytes[..usize::from(d.dword_count) * 4]);
                if d.request_completed {
                    assert_eq!(step, 2);
                    step = 3;
                }
            }
        }
        if let Some(v) = out.mgmt_done {
            assert_eq!(v, u32::from(did) << 16 | u32::from(vid), "cfg_mgmt read of DW 0");
            mgmt_ok = true;
        }
        match step {
            0 if out.lnk_up => {
                inp.mgmt_read = true; // held until done
                if mgmt_ok {
                    step = 1;
                }
            }
            1 if out.function_status & 4 != 0 && out.msi_enable => {
                let t = if client_tag { 0x11 } else { 0 };
                let h = [0x0000_0040, 0x0000_00ff | u32::from(t) << 8, 0x1000_0000];
                let desc = rq_descriptor_from_tlp(&h, false, false).unwrap();
                if client_tag {
                    tag = Some(t);
                }
                rq.extend(rqp.pack(&RqItem { desc, first_be: 0xf, last_be: 0xf, ..Default::default() }).unwrap());
                step = 2;
            }
            3 => {
                assert_eq!(data, want, "RC payload = host memory");
                let h = [0x4000_0040, 0x0000_00ff, 0x1000_2000];
                let desc = rq_descriptor_from_tlp(&h, false, false).unwrap();
                let payload = data.chunks(4).map(|c| u32::from_le_bytes([c[0], c[1], c[2], c[3]])).collect();
                rq.extend(rqp.pack(&RqItem { desc, payload, first_be: 0xf, last_be: 0xf, seq_num: 5, ..Default::default() }).unwrap());
                step = 4;
            }
            4 if out.rq_seq0 == Some(5) => {
                msi_int = 1;
                step = 5;
            }
            5 => {
                msi_int = 0;
                if out.msi_sent {
                    step = 6;
                }
                assert!(!out.msi_fail, "MSI failed");
            }
            _ => {}
        }
        inp.msi_int = msi_int;
        if step >= 1 {
            inp.mgmt_read = false;
        }
        out = core.tick(&inp);
        for l in &out.log {
            println!("{l}");
            lines.push(l.clone());
        }
        assert!(out.fatal.is_none(), "fatal: {:?}", out.fatal);
        if let Some(p) = out.done {
            assert!(p && step == 6, "host program result {p}, requester step {step}");
            assert!(lines.iter().any(|l| l.starts_with("PCIE4: PASS (rq_echo:")));
            assert_eq!(core.violations(), 0);
            return;
        }
    }
    panic!("no result (step {step})");
}

#[test]
fn rq_core_tags_64() {
    run(Width::W64, 1, false);
}

#[test]
fn rq_client_tags_128() {
    run(Width::W128, 4, true);
}

#[test]
fn rq_core_tags_256() {
    run(Width::W256, 8, false);
}
