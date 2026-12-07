// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! RQ/RC, tag management (core and client tags), sequence-number echo, MSI and cfg_mgmt, driven by a Rust requester model
//! against the `rq_echo` host program: read 256 bytes of host memory over RQ/RC, write them back with a sequence number,
//! wait for its echo, raise MSI vector 0. The CHK-TL checker is on.

use pcie4_axis::{
    rq_descriptor_from_tlp, Beat, Interface, RcDesc, RcUnpacker, RqItem, RqPacker, Width,
};
use pcie4_carc::cfg::CoreCfg;
use pcie4_carc::core::{Core, Inputs, Path, StreamIn};
use pcie4_carc::programs::pattern;
use std::collections::VecDeque;

fn stream(b: Option<&Beat>, words: usize) -> StreamIn {
    match b {
        Some(b) => StreamIn { tvalid: true, tdata: b.tdata.clone(), tkeep: b.tkeep, tlast: b.tlast, tuser: b.tuser.clone() },
        None => StreamIn { tvalid: false, tdata: vec![0; words], tkeep: 0, tlast: false, tuser: vec![0; 3] },
    }
}

/// The transport under test: composed by default, the fast path with `PCIE4_TEST_PATH=fast` (tools/pcie4/test.sh runs both).
fn path_under_test() -> Path {
    match std::env::var("PCIE4_TEST_PATH").as_deref() {
        Ok("fast") => Path::Fast(pcie4_carc::fast::FastCfg::default()),
        _ => Path::Composed,
    }
}

fn run(width: Width, link_width: u32, client_tag: bool) {
    run_st(width, link_width, client_tag, 0);
}

fn run_st(width: Width, link_width: u32, client_tag: bool, straddle: u8) {
    run_gen(width, link_width, client_tag, straddle, CoreCfg::default().link_gen);
}

/// [`run_st`] at link speed generation `link_gen` (1..=8).
fn run_gen(width: Width, link_width: u32, client_tag: bool, straddle: u8, link_gen: u32) {
    let cfg = CoreCfg { width, link_width, client_tag, straddle, link_gen, ..Default::default() };
    let (rqa, rca) = (cfg.axi(Interface::Rq), cfg.axi(Interface::Rc));
    let (vid, did) = (cfg.vendor_id, cfg.device_id);
    let mut core = Core::new_path(cfg, "rq_echo", path_under_test()).unwrap();
    core.enable_check().unwrap();
    let rqp = RqPacker::new(rqa).unwrap();
    let mut rcu = RcUnpacker::new(rca).unwrap();
    let words = width.bits() / 64;
    let mut out = core.tick(&Inputs::default());
    let mut rq: VecDeque<Beat> = VecDeque::new();
    let mut step = 0;
    // reads back to back (their completions arrive together: RC straddle), tags in request order
    let (mut tags, mut chunks, mut done_n, mut mgmt_ok, mut msi_int) =
        (Vec::<u8>::new(), std::collections::HashMap::<u8, Vec<u8>>::new(), 0, false, 0u32);
    let mut data = Vec::<u8>::new();
    // with RC straddle, 1-DW reads: 4-DW completions, two of which fit one 256-bit beat
    let (nreads, rdw) = if straddle & (pcie4_carc::cfg::STRADDLE_RC | pcie4_carc::cfg::STRADDLE_RC4) != 0 { (64u32, 1u32) } else { (8, 8) };
    // m_axis_rc_tready held low for a while after the reads go out, so the completions queue up in the core
    let mut rc_hold_until = 0u64;
    let want = pattern(77, 256);
    let mut lines = Vec::new();
    for cyc in 0..10_000_000u64 {
        let mut inp = Inputs {
            sys_reset_n: cyc > 2,
            cq_tready: true,
            rc_tready: cyc >= rc_hold_until,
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
            tags.push(t);
        }
        if let Some(b) = out.rc.clone().filter(|_| inp.rc_tready) {
            for it in rcu.push_all(&b).unwrap() {
                let d = RcDesc::unpack(&it.desc);
                assert_eq!(d.error_code, 0, "RC error code {d:?}");
                assert!(tags.contains(&d.tag), "RC tag {:#x} not requested ({tags:x?})", d.tag);
                let bytes: Vec<u8> = it.payload.iter().flat_map(|w| w.to_le_bytes()).collect();
                chunks.entry(d.tag).or_default().extend_from_slice(&bytes[..usize::from(d.dword_count) * 4]);
                if d.request_completed {
                    assert_eq!(step, 2);
                    done_n += 1;
                    if done_n == nreads {
                        data = tags.iter().flat_map(|t| chunks[t].clone()).collect();
                        step = 3;
                    }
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
                let mut items = Vec::new();
                for k in 0..nreads {
                    let t = if client_tag { 0x11 + k as u8 } else { 0 };
                    let be = if rdw == 1 { 0x0f } else { 0xff };
                    let h = [rdw, be | u32::from(t) << 8, 0x1000_0000 + 4 * rdw * k];
                    let desc = rq_descriptor_from_tlp(&h, false, false).unwrap();
                    if client_tag {
                        tags.push(t);
                    }
                    items.push(RqItem { desc, first_be: 0xf, last_be: if rdw == 1 { 0 } else { 0xf }, ..Default::default() });
                }
                rq.extend(rqp.pack_stream(&items).unwrap());
                rc_hold_until = cyc + 400;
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
            println!("multi-TLP-end beats CQ/RC {:?}", core.multi_end_beats);
            if straddle & (pcie4_carc::cfg::STRADDLE_RC | pcie4_carc::cfg::STRADDLE_RC4) != 0 {
                assert!(core.multi_end_beats[1] > 0, "RC straddle never put two TLP ends in a beat");
            }
            return;
        }
    }
    panic!("no result (step {step})");
}

/// Gen8 (256 GT/s): the requester path (RQ, RC, MSI) at the narrowest and the widest link.
#[test]
fn rq_gen8_x1_and_x16() {
    run_gen(Width::W64, 1, false, 0, 8);
    run_gen(Width::W512, 16, true, 0, 8);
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

#[test]
fn rq_rc_straddle_256() {
    run_st(Width::W256, 8, false, pcie4_carc::cfg::STRADDLE_RC);
}

#[test]
fn rq_all_straddle_512_rc4() {
    use pcie4_carc::cfg::*;
    run_st(Width::W512, 16, true, STRADDLE_CQ | STRADDLE_CC | STRADDLE_RQ | STRADDLE_RC | STRADDLE_RC4);
}
