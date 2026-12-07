// SPDX-License-Identifier: GPL-3.0-or-later
//! TL4 (docs/design/pcie-tl-shell.md): the transaction-layer pass-through mode, `send_raw_tlp` and credit return by
//! consumption, on two engines wired back to back with the b2b harness clocking (pcievhost-scenarios `bin/b2b.rs`).

use pcievhost::bus::{addr, Control, Params, PinsIn, PinsOut};
use pcievhost::consts::*;
use pcievhost::exec::{Port, Runner};
use pcievhost::node::Engine;
use pcievhost::tl::{tlp_fields, TlTlp, CONFIG_TL_FC_BY_CONSUMPTION, CONFIG_TL_PASSTHROUGH};
use pcievhost::types::DLLP_SEQ_ID;
use std::cell::{Cell, RefCell};
use std::future::Future;
use std::rc::Rc;

const RID: u32 = 0x0100;

/// Everything the two programs record or exchange.
#[derive(Default)]
struct Obs {
    /// TLPs node 1 received in its TL callback.
    rx1: Vec<TlTlp>,
    /// TLPs node 0 received in its TL callback (when node 0 is in pass-through mode).
    rx0_tl: Vec<TlTlp>,
    /// TLPs node 0 received through the old packet callback (hdr, payload, digest, status).
    rx0_pkt: Vec<TlTlp>,
    /// Node 0's view of the posted credits it may use: (header, data), sampled at each step of the credit test.
    credits: Vec<(u32, u32)>,
    /// Node 0 permits node 1 to consume credits.
    allow_consume: bool,
    done: bool,
}

type Shared = Rc<RefCell<Obs>>;

fn dw0(fmt: u32, ty: u32, tc: u32, len: u32) -> u32 {
    (fmt << 29) | (ty << 24) | (tc << 20) | len
}

const TD: u32 = 1 << 15;

/// Decode a frame given to the old packet callback: the same layout `TlTlp` documents.
fn decode_pkt(d: &[u16], status: i32) -> TlTlp {
    let by = |i: usize| u32::from(d[i] & 0xff);
    let dw = |o: usize| (by(o) << 24) | (by(o + 1) << 16) | (by(o + 2) << 8) | by(o + 3);
    let hdr_dws = if d[3] & 0x20 != 0 { 4 } else { 3 };
    let hdr: Vec<u32> = (0..hdr_dws).map(|i| dw(3 + 4 * i)).collect();
    let f = tlp_fields(&hdr);
    let mut o = 3 + 4 * hdr_dws;
    let mut payload = vec![];
    if f.fmt & 2 != 0 {
        for _ in 0..f.length_dw {
            payload.push(dw(o));
            o += 4;
        }
    }
    let digest = if f.td { Some(dw(o)) } else { None };
    TlTlp { hdr, payload, digest, status }
}

/// Bring the link up as `usercode` does, on an engine already registered with the callbacks it needs.
async fn link_up(e: &mut Engine, port: &Port, node: u32, cfg: impl FnOnce(&mut Engine)) {
    port.vwrite(addr::LINK_STATE, 0, false).await;
    let irq = Rc::new(Cell::new(0u32));
    let i2 = irq.clone();
    port.register_irq(Box::new(move |v| i2.set(i2.get() | (v & 4))));
    e.pcie_seed(node);
    cfg(e);
    loop {
        e.send_os(IDL as i32).await;
        if irq.get() != 0 {
            break;
        }
    }
    e.init_link_gen(16, TS_DATA_RATE_GEN1 as i32).await;
    e.init_fc().await;
}

/// Run two programs back to back until `done` or `max_edges`.
fn run<F0, Fu0, F1, Fu1>(obs: &Shared, p0: F0, p1: F1, max_edges: u64)
where
    F0: FnOnce(Port) -> Fu0,
    Fu0: Future<Output = ()> + 'static,
    F1: FnOnce(Port) -> Fu1,
    Fu1: Future<Output = ()> + 'static,
{
    let params = |node| Params { node, link_width: 16, endpoint: node, disable_scrambling: 0, disable_8b10b: 0 };
    let mut n = [Runner::new(params(0), p0), Runner::new(params(1), p1)];
    let mut last = [PinsOut::default(), PinsOut::default()];
    last[0].elec_idle_out = 0xffff;
    last[1].elec_idle_out = 0xffff;
    for e in 1..=max_edges {
        let not_reset = e > 3;
        let out0 = n[0].clock(PinsIn { link_in: last[1].link_out, elec_idle_in: last[1].elec_idle_out & 1, rx_detect: 0, not_reset });
        let out1 = n[1].clock(PinsIn { link_in: last[0].link_out, elec_idle_in: out0.elec_idle_out & 1, rx_detect: 0, not_reset });
        last = [out0, out1];
        if obs.borrow().done {
            return;
        }
        for o in &last {
            assert_eq!(o.control, Control::Run, "a node stopped the simulation at edge {e}");
        }
    }
    panic!("no completion within {max_edges} edges");
}

/// What node 0 sends: (header, payload, digest).
fn requests() -> Vec<(Vec<u32>, Vec<u32>, bool)> {
    vec![
        // MWr 32-bit, 4 DW, with ECRC
        (
            vec![dw0(2, 0, 0, 4) | TD, (RID << 16) | (1 << 8) | 0xff, 0x1000_0040],
            vec![0x1122_3344, 0x5566_7788, 0x99aa_bbcc, 0xddee_ff00],
            true,
        ),
        // MWr 64-bit, 2 DW, TC 1, no ECRC
        (vec![dw0(3, 0, 1, 2), (RID << 16) | (2 << 8) | 0xff, 0x0000_0001, 0x8000_0000], vec![0xcafe_f00d, 0x0bad_c0de], false),
        // IORd
        (vec![dw0(0, 2, 0, 1), (RID << 16) | (3 << 8) | 0x9, 0x0000_cf80], vec![], false),
        // IOWr
        (vec![dw0(2, 2, 0, 1), (RID << 16) | (4 << 8) | 0xf, 0x0000_cf84], vec![0xa5a5_a5a5], true),
        // Msg (vendor defined 0, routed locally, no data)
        (vec![dw0(1, 0b10100, 0, 0), (RID << 16) | (5 << 8) | 0x7e, 0, 0], vec![], false),
        // MsgD (vendor defined 1, one DW)
        (vec![dw0(3, 0b10100, 0, 1), (RID << 16) | (6 << 8) | 0x7f, 0x11, 0x22], vec![0x1234_5678], false),
        // CfgRd1, CfgWr1
        (vec![dw0(0, 5, 0, 1), (RID << 16) | (7 << 8) | 0xf, 0x0200_0040], vec![], false),
        (vec![dw0(2, 5, 0, 1), (RID << 16) | (8 << 8) | 0xf, 0x0200_0044], vec![0x0000_0001], false),
        // MRd 32-bit, 2 DW (the one node 1 completes)
        (vec![dw0(0, 0, 0, 2), (RID << 16) | (9 << 8) | 0xff, 0x2000_0100], vec![], false),
    ]
}

/// The expected delivery of a sent request (the TD bit follows `digest`).
fn expect(hdr: &[u32], payload: &[u32], digest: bool, ecrc: Option<u32>) -> TlTlp {
    let mut h = hdr.to_vec();
    h[0] = if digest { h[0] | TD } else { h[0] & !TD };
    TlTlp { hdr: h, payload: payload.to_vec(), digest: if digest { ecrc } else { None }, status: PKT_STATUS_GOOD as i32 }
}

fn host_requests(obs: Shared, rc_passthrough: bool) -> impl FnOnce(Port) -> std::pin::Pin<Box<dyn Future<Output = ()>>> {
    move |port: Port| -> std::pin::Pin<Box<dyn Future<Output = ()>>> {
        Box::pin(async move {
            let mut e = Engine::new(port.clone());
            let (o_pkt, o_tl) = (obs.clone(), obs.clone());
            e.initialise_pcie(Some(Box::new(move |pkt, status| {
                if pkt.seq != DLLP_SEQ_ID {
                    o_pkt.borrow_mut().rx0_pkt.push(decode_pkt(&pkt.data, status));
                }
            })));
            e.register_tl_callback(Box::new(move |t| o_tl.borrow_mut().rx0_tl.push(t)));
            link_up(&mut e, &port, 0, |e| {
                if rc_passthrough {
                    e.configure_pcie(CONFIG_TL_PASSTHROUGH, 1);
                }
            })
            .await;
            for (h, p, d) in requests() {
                e.send_raw_tlp(&h, &p, d, false).await;
            }
            // endpoint Type-0 config read: serviced by the model's config space even in pass-through mode
            e.send_raw_tlp(&[dw0(0, 4, 0, 1), (RID << 16) | (10 << 8) | 0xf, 0x0108_0000], &[], false, false).await;
            loop {
                e.send_idle(10).await;
                let o = obs.borrow();
                let n = if rc_passthrough { o.rx0_tl.len() } else { o.rx0_pkt.len() };
                if n >= 2 {
                    break;
                }
            }
            e.send_idle(3000).await;
            obs.borrow_mut().done = true;
            loop {
                e.send_idle(100).await;
            }
        })
    }
}

fn endpoint_program(obs: Shared, by_consumption: bool) -> impl FnOnce(Port) -> std::pin::Pin<Box<dyn Future<Output = ()>>> {
    move |port: Port| -> std::pin::Pin<Box<dyn Future<Output = ()>>> {
        Box::pin(async move {
            let mut e = Engine::new(port.clone());
            e.initialise_pcie(Some(Box::new(|_, _| panic!("the old packet callback must not see pass-through TLPs"))));
            let o = obs.clone();
            e.register_tl_callback(Box::new(move |t| o.borrow_mut().rx1.push(t)));
            e.write_config_space(0, 0x1234_5678);
            link_up(&mut e, &port, 1, |e| {
                e.configure_pcie(CONFIG_TL_PASSTHROUGH, 1);
                if by_consumption {
                    e.configure_pcie(CONFIG_TL_FC_BY_CONSUMPTION, 1);
                }
            })
            .await;
            let mut handled = 0;
            let mut consumed = false;
            loop {
                e.send_idle(10).await;
                let pending: Vec<TlTlp> = obs.borrow().rx1[handled..].to_vec();
                handled += pending.len();
                for t in pending {
                    let f = tlp_fields(&t.hdr);
                    if f.fmt == 0 && f.type_ == 0 {
                        // answer the MRd with a CplD: completer 0x0200, SC, byte count 8, lower address from the request
                        let h = [
                            dw0(2, 0b01010, 0, 2),
                            (0x0200 << 16) | 8,
                            (u32::from(f.requester_id) << 16) | (u32::from(f.tag) << 8) | (f.address as u32 & 0x7f),
                        ];
                        e.send_raw_tlp(&h, &[0xdead_beef, 0x0123_4567], false, false).await;
                    }
                }
                if by_consumption && !consumed && obs.borrow().allow_consume {
                    consumed = true;
                    // the posted write of the credit test: one header credit, one data credit (4 DW)
                    e.consume_credits(FC_POST as usize, 1, 1);
                }
            }
        })
    }
}

fn check_requests(obs: &Shared, rc_passthrough: bool) {
    let o = obs.borrow();
    let reqs = requests();
    // every request except the config read arrives at node 1 in its TL callback, exactly as sent, in order
    assert_eq!(o.rx1.len(), reqs.len(), "node 1 TL callback count");
    for (got, (h, p, d)) in o.rx1.iter().zip(&reqs) {
        let want = expect(h, p, *d, got.digest);
        assert_eq!(got, &want);
        if *d {
            assert!(got.digest.is_some());
        }
    }
    // node 1 never serviced RAM or sent a UR: the only completions node 0 saw are the CplD for the MRd and the config read
    let cpls = if rc_passthrough { &o.rx0_tl } else { &o.rx0_pkt };
    assert_eq!(cpls.len(), 2, "completions at node 0: {cpls:?}");
    let cpl_mrd = cpls.iter().find(|t| tlp_fields(&t.hdr).tag == 9).expect("CplD for the MRd");
    assert_eq!(cpl_mrd.hdr[0] & !(1 << 15), dw0(2, 0b01010, 0, 2));
    assert_eq!(cpl_mrd.hdr[1], (0x0200 << 16) | 8);
    assert_eq!(cpl_mrd.hdr[2], (RID << 16) | (9 << 8) /* | lower address: 0x2000_0100 & 0x7f == 0 */);
    assert_eq!(cpl_mrd.payload, vec![0xdead_beef, 0x0123_4567]);
    let cpl_cfg = cpls.iter().find(|t| tlp_fields(&t.hdr).tag == 10).expect("CplD for the config read");
    let f = tlp_fields(&cpl_cfg.hdr);
    assert_eq!((f.fmt, f.type_, f.cpl_status), (2, 0b01010, 0));
    assert_eq!(cpl_cfg.payload.len(), 1);
    // the model's config space still answers: vendor/device ID dword 0x12345678 (little-endian bytes in the payload)
    assert_eq!(cpl_cfg.payload[0].swap_bytes(), 0x1234_5678);
    // the other side of the split: with pass-through off at node 0 the TL callback saw nothing
    if rc_passthrough {
        assert!(o.rx0_pkt.is_empty(), "old callback must not see pass-through TLPs: {:?}", o.rx0_pkt);
    } else {
        assert!(o.rx0_tl.is_empty());
    }
}

#[test]
fn passthrough_requests_and_completion_old_callback() {
    let obs: Shared = Default::default();
    run(&obs, host_requests(obs.clone(), false), endpoint_program(obs.clone(), false), 3_000_000);
    check_requests(&obs, false);
}

#[test]
fn passthrough_requests_and_completion_tl_callback() {
    let obs: Shared = Default::default();
    run(&obs, host_requests(obs.clone(), true), endpoint_program(obs.clone(), false), 3_000_000);
    check_requests(&obs, true);
}

/// Node 0 sends one posted write, then samples the credits it holds: before any consumption, after the wait, and after
/// node 1 consumes.
fn credit_host(obs: Shared) -> impl FnOnce(Port) -> std::pin::Pin<Box<dyn Future<Output = ()>>> {
    move |port: Port| -> std::pin::Pin<Box<dyn Future<Output = ()>>> {
        Box::pin(async move {
            let mut e = Engine::new(port.clone());
            e.initialise_pcie(Some(Box::new(|_, _| {})));
            link_up(&mut e, &port, 0, |_| {}).await;
            let sample = |e: &Engine| (e.flwcntl.flow_cntl_hdr_credits[0][FC_POST as usize], e.flwcntl.flow_cntl_data_credits[0][FC_POST as usize]);
            e.send_idle(200).await;
            obs.borrow_mut().credits.push(sample(&e)); // [0] baseline
            let h = [dw0(2, 0, 0, 4), (RID << 16) | 0xff, 0x1000_0040];
            e.send_raw_tlp(&h, &[1, 2, 3, 4], false, false).await;
            e.send_idle(4000).await;
            obs.borrow_mut().credits.push(sample(&e)); // [1] node 1 has received it but not consumed it
            obs.borrow_mut().allow_consume = true;
            e.send_idle(4000).await;
            obs.borrow_mut().credits.push(sample(&e)); // [2] after consumption
            obs.borrow_mut().done = true;
            loop {
                e.send_idle(100).await;
            }
        })
    }
}

#[test]
fn consume_credits_drives_updatefc() {
    let obs: Shared = Default::default();
    run(&obs, credit_host(obs.clone()), endpoint_program(obs.clone(), true), 3_000_000);
    let c = obs.borrow().credits.clone();
    assert_eq!(obs.borrow().rx1.len(), 1, "the write reached node 1's TL callback");
    assert_eq!(c.len(), 3);
    assert_eq!(c[1], c[0], "no credits come back before node 1 consumes: {c:?}");
    assert_eq!(c[2].0, (c[0].0 + 1) & 0xff, "one header credit after consumption: {c:?}");
    assert_eq!(c[2].1, (c[0].1 + 1) & 0xfff, "one data credit after consumption: {c:?}");
}

/// Control: with the option off (the default) the periodic timer returns the credits on its own.
#[test]
fn periodic_credit_return_is_the_default() {
    let obs: Shared = Default::default();
    run(&obs, credit_host(obs.clone()), endpoint_program(obs.clone(), false), 3_000_000);
    let c = obs.borrow().credits.clone();
    assert!(c[1] != c[0], "the timer returns credits without consume_credits: {c:?}");
}
