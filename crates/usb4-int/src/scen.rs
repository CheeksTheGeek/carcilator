// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The integration scenarios by number (the `SCEN` parameter of `usb4-int-carc`, `tools/usb4-int/run_all.sh`) and the outcome format of a run.
//!
//! * 0 the four Router scenario (enumeration, Time Posting, TMU, PCIe + DP + USB3 tunnels, DP BW allocation) over the Logical Layer,
//! * 1 the short chain (PCIe + USB3 tunnels), 2 the same with CLx and idle gaps (CL0s at Gen 4, CL1 / CL2, the Transport Layer wakes the Links),
//! * 3 the Inter-Domain handshake of two Host Routers over one Link: each Domain is one Host Router with its own Connection Manager (the second one scripted); the Connection
//!   Managers enumerate their Routers, unlock the Downstream Facing Ports, the Link trains, the Hot Plug Events are acknowledged, then each Connection Manager reads the other's
//!   UUID and Properties Block through the Inter-Domain Request / Response Control Packets (USB4 6.4.2.11, 6.4.2.12, Inter-Domain Service specification 2, 4) across the real Link,
//! * 4 Host Router Reset over a Link: the reset bit is set, the Router resets, the bit reads 0 again after the full tHRReset of 500 ms (the model's reset time is set to the
//!   specification maximum here, defined here), the Connection Manager enumerates the Domain again over the same Link,
//! * 5 Time Posting 10 s ahead of the Host Router Time over a Link that sleeps while it waits (CL1 / CL2): the Router applies the Post Time when the Host Router Time reaches it and
//!   the Connection Manager reads the new LocalTime (CTS Time Posting #5 scaled up to 10 s; the 2 s limit of U4-T10 and the 100 ms of U4-T9 are the checker's).

use crate::env::*;
use std::collections::BTreeSet;
use usb4::cm::{Cm, CmIo};
use usb4::router::{MS, Ps, US};

/// What a run reports.
#[derive(Clone, Debug, Default)]
pub struct Outcome {
    pub violations: Vec<String>,
    pub rules: Vec<String>,
    pub fail: Option<String>,
    pub counters: String,
}

const SEC: Ps = 1000 * MS;

/// Run scenario `scen` with `o` (and `devs` Device Routers where the scenario takes a count).
pub fn run(scen: i64, o: &Opts, devs: usize) -> Outcome {
    let mut o = o.clone();
    if scen == 4 || scen == 5 {
        // the Link sleeps while nothing happens (CL1 / CL2): what makes the 500 ms and 10 s runs affordable
        o.clx = true;
    }
    if scen == 3 {
        return inter_domain(&o);
    }
    let chain_devs = match scen {
        0 => 3,
        4 | 5 => 1,
        _ => devs,
    };
    let mut e = IntEnv::chain(chain_devs, &o.link(), &o);
    if !e.link_up(30 * MS) {
        return Outcome { fail: Some("the Links did not reach CL0".into()), ..Default::default() };
    }
    let mut cm = Cm::new(e);
    if scen == 4 {
        let (env, res, extra) = hrr(cm, &o);
        return finish(env, res, extra);
    }
    let (res, extra) = match scen {
        0 => (long_scenario(&mut cm, &o).map(|s| format!("routers={} tunnels={} dp_bw={}", s.routers, s.tunnels, s.dp_bw)), String::new()),
        1 | 2 => (short_scenario(&mut cm, &o, chain_devs).map(|s| format!("routers={} tunnels={}", s.routers, s.tunnels)), String::new()),
        5 => posting_10s(&mut cm, &o),
        _ => (Err(format!("no scenario {scen}")), String::new()),
    };
    let _ = US;
    finish(cm.io, res, extra)
}

/// Collect what both checkers and the traffic checkers found.
pub fn finish(mut e: IntEnv, res: Result<String, String>, extra: String) -> Outcome {
    let rep = e.report();
    let mut rules: BTreeSet<String> = rep.t_rules.clone();
    rules.extend(rep.ll_rules.iter().map(|(_, r)| r.clone()));
    let mut violations: Vec<String> = e.all_violations();
    violations.extend(e.net.h.ll_msgs(8));
    let links: Vec<String> = rep
        .links
        .iter()
        .enumerate()
        .map(|(i, l)| format!("L{i}={}{}x{}/rx{}+{}/lp{}+{}/wakes{}", if l.gen4 { "g4" } else { "g3" }, if l.rsfec { "fec" } else { "" }, l.lanes, l.a_rx, l.b_rx, l.lp_a, l.lp_b, l.wakes))
        .collect();
    let mut counters = format!("{} sim_us={} tunneled={} {} {}", res.as_deref().unwrap_or(""), rep.now / US, rep.tunneled, rep.traffic, links.join(" "));
    if !extra.is_empty() {
        counters = format!("{counters} {extra}");
    }
    let mut fail = None;
    if let Err(m) = &res {
        fail = Some(m.clone());
    } else if !rules.is_empty() {
        fail = Some(format!("{} rule(s) reported", rules.len()));
    } else if rep.bad > 0 {
        fail = Some(format!("{} tunneled packets wrong", rep.bad));
    }
    Outcome { violations, rules: rules.into_iter().collect(), fail, counters }
}

fn hrr(mut cm: Cm<IntEnv>, o: &Opts) -> (IntEnv, Result<String, String>, String) {
    use usb4::nhi_regs::{self as nr, NhiRegs};
    if let Err(e) = cm.enumerate_domain() {
        return (cm.io, Err(format!("enumeration: {e:?}")), String::new());
    }
    let mut regs = NhiRegs::new(8, true);
    regs.hrr_time = nr::T_HR_RESET;
    regs.fault = o.nfault;
    cm.io.chk.nhi_declare(8, true);
    let t0 = cm.io.now();
    cm.io.chk.nhi_bar(t0, true, nr::HRR, 1);
    regs.write(t0, nr::HRR, 1);
    cm.io.net.d.routers[0].disconnect_on_hrr = true;
    cm.io.net.d.routers[0].host_router_reset();
    let mut reads = 0;
    let mut ended = None;
    while cm.io.now() < t0 + nr::T_HR_RESET + 100 * MS {
        usb4::cm::CmIo::wait(&mut cm.io, MS);
        let now = cm.io.now();
        regs.tick(now);
        let v = regs.read(now, nr::HRR);
        reads += 1;
        cm.io.chk.nhi_bar(now, false, nr::HRR, v);
        if v & 1 == 0 {
            ended = Some(now - t0);
            break;
        }
    }
    let Some(took) = ended else { return (cm.io, Err("the Host Router Reset bit never read 0".into()), format!("hrr_reads={reads}")) };
    // the Router is Uninitialized Plugged again: a new Connection Manager enumerates the Domain over the same Link; the Transport Layer checker starts a new epoch (the Router forgot everything)
    // the Router is Uninitialized Plugged again (6.10: no TopologyID, no Paths, the Link speed settings kept) and the Transport Layer checker starts a new epoch (it forgot everything).
    // 6.10 also disconnects each Downstream Facing Port: the Port model has no reconnect, so the Link is not retrained and the Domain is not enumerated again (README usb4-int)
    // 6.10 also disconnected the Downstream Facing Port (SBTX low for tDisconnectTx): the Device Router behind it was reset with its Upstream Facing Port, both Ports ran Lane
    // Initialization and training again, and a new Connection Manager enumerates the Domain over the retrained Link
    let mut io = cm.io;
    if !io.link_up(100 * MS) {
        return (io, Err("the Link did not train again after the Host Router Reset".into()), format!("hrr_reads={reads}"));
    }
    io.new_epoch();
    let reconnects = io.net.h.with(|s| s.links.iter().map(|l| l.a.port.reconnects + l.b.port.reconnects).sum::<u32>());
    let mut cm2 = Cm::new(io);
    let state = match cm2.enumerate_domain() {
        Ok(_) if cm2.routers.len() == 2 && reconnects >= 2 => Ok(()),
        Ok(_) => Err(format!("{} routers enumerated, {reconnects} Port reconnects", cm2.routers.len())),
        Err(e) => Err(format!("enumeration after the reset: {e:?}")),
    };
    (cm2.io, state.map(|_| format!("hrr_ms={} reconnects={reconnects}", took / MS)), format!("hrr_reads={reads}"))
}

fn posting_10s(cm: &mut Cm<IntEnv>, o: &Opts) -> (Result<String, String>, String) {
    use usb4::cfg::{rtr, tmur};
    use usb4::ctrl::Cs;
    if let Err(e) = cm.enumerate_domain() {
        return (Err(format!("enumeration: {e:?}")), String::new());
    }
    cm.io.net.d.routers[1].post_never = o.rfault == 1;
    // let the Links go to sleep first (nothing is pending), then Time Posting 10 s ahead
    usb4::cm::CmIo::wait(&mut cm.io, 2 * MS);
    let hr = match cm.read_local_time(0) {
        Ok(v) => v,
        Err(e) => return (Err(format!("{e:?}")), String::new()),
    };
    let post_ns = hr + 10_000_000_000;
    let path = cm.routers[1].path.clone();
    let b = rtr::TMU_CAP;
    let step = |cm: &mut Cm<IntEnv>| -> Result<(), String> {
        let cs0 = cm.read(&path, Cs::Router, 0, (b + tmur::CS_0) as u16, 1).map_err(|e| format!("{e:?}"))?[0];
        cm.write(&path, Cs::Router, 0, (b + tmur::CS_0) as u16, &[cs0 | tmur::TD]).map_err(|e| format!("{e:?}"))?;
        cm.write(&path, Cs::Router, 0, (b + tmur::POST_LOCAL_LOW) as u16, &[1_000_000, 0]).map_err(|e| format!("{e:?}"))?;
        cm.write(&path, Cs::Router, 0, (b + tmur::POST_TIME_LOW) as u16 + 1, &[u32::MAX]).map_err(|e| format!("{e:?}"))?;
        cm.write(&path, Cs::Router, 0, (b + tmur::POST_TIME_LOW) as u16, &[post_ns as u32]).map_err(|e| format!("{e:?}"))?;
        cm.write(&path, Cs::Router, 0, (b + tmur::POST_TIME_LOW) as u16 + 1, &[(post_ns >> 32) as u32]).map_err(|e| format!("{e:?}"))
    };
    if let Err(e) = step(cm) {
        return (Err(e), String::new());
    }
    let start = cm.io.now();
    // the Router must clear Post Time when the Host Router Time reaches it (10 s) and certainly within 2 s after; polling every 500 ms keeps the Link asleep in between
    let mut polls = 0;
    loop {
        usb4::cm::CmIo::wait(&mut cm.io, 500 * MS);
        let d = match cm.read(&path, Cs::Router, 0, (b + tmur::POST_TIME_LOW) as u16, 2) {
            Ok(d) => d,
            Err(e) => return (Err(format!("{e:?}")), String::new()),
        };
        polls += 1;
        if d[0] == 0 && d[1] == 0 {
            break;
        }
        if cm.io.now() - start > 14 * SEC {
            return (Err("Time Posting did not complete within 14 s".into()), format!("polls={polls}"));
        }
    }
    let lt = cm.read_local_time(1);
    let took = cm.io.now() - start;
    match lt {
        Ok(lt) if lt >= 1_000_000 => (Ok(format!("posted_after_ms={} local_time_ns={lt}", took / MS)), format!("polls={polls}")),
        Ok(lt) => (Err(format!("LocalTime {lt} below the Post Local Time")), String::new()),
        Err(e) => (Err(format!("{e:?}")), String::new()),
    }
}

/// A `CmIo` of one Host Router of a shared environment (the two Connection Managers of an Inter-Domain run take turns).
struct HostIo {
    env: std::rc::Rc<std::cell::RefCell<IntEnv>>,
    host: usize,
}

impl CmIo for HostIo {
    fn send(&mut self, c: &usb4::ctrl::Ctrl) {
        self.env.borrow_mut().send_host(self.host, c)
    }

    fn recv(&mut self, timeout: Ps) -> Option<usb4::ctrl::Ctrl> {
        self.env.borrow_mut().recv_host(self.host, timeout)
    }

    fn now(&self) -> Ps {
        self.env.borrow().net.d.now
    }

    fn wait(&mut self, d: Ps) {
        CmIo::wait(&mut *self.env.borrow_mut(), d)
    }
}

/// One Inter-Domain exchange: `from`'s Connection Manager sends a request to the other Domain across the Link and `to` answers it (the answering side is scripted).
#[allow(clippy::too_many_arguments)]
fn exchange(a: &mut Cm<HostIo>, b: &mut Cm<HostIo>, from: usize, ptype: u32, req_data: Vec<u32>, resp_type: u32, resp_data: Vec<u32>, sn: u8, bad_sn: bool) -> Result<(), String> {
    use usb4::ctrl::Route;
    use usb4::ids::IdPacket;
    let (src, dst) = if from == 0 { (&mut *a, &mut *b) } else { (&mut *b, &mut *a) };
    let dfp = src.routers[0].lane0_dfps()[0];
    // the Route String reaches the Router across the Inter-Domain Link: the Adapter Number of the Downstream Facing Port at level 0
    let route = Route::to_router(&[dfp]);
    src.io.send(&IdPacket::new(false, route, sn, ptype, req_data).to_ctrl());
    // the other Connection Manager gets the request with the Route String replaced by its Router's (6.4.3.2) and answers it with the same Route String, cm bit cleared
    let got = dst.io.recv(20 * MS).ok_or_else(|| format!("request {ptype} did not reach the other Connection Manager"))?;
    let rq = IdPacket::from_ctrl(&got).ok_or("not an Inter-Domain packet")?;
    if rq.ptype != ptype || rq.sn != sn || rq.response || !got.route.cm {
        return Err(format!("the request arrived as type {} sn {} response {} cm {}", rq.ptype, rq.sn, rq.response, got.route.cm));
    }
    dst.io.send(&IdPacket::new(true, got.route.request(), if bad_sn { sn ^ 1 } else { sn }, resp_type, resp_data).to_ctrl());
    let back = src.io.recv(20 * MS).ok_or_else(|| format!("response to {ptype} did not come back"))?;
    let rp = IdPacket::from_ctrl(&back).ok_or("not an Inter-Domain packet")?;
    if !rp.response || rp.ptype != resp_type || rp.sn != sn {
        return Err(format!("the response is type {} sn {} response {}", rp.ptype, rp.sn, rp.response));
    }
    Ok(())
}

fn inter_domain(o: &Opts) -> Outcome {
    use std::cell::RefCell;
    use std::rc::Rc;
    use usb4::ids;
    let mut e = IntEnv::chain(0, &o.link(), o);
    e.add_host_b();
    let env = Rc::new(RefCell::new(e));
    let mut a = Cm::new(HostIo { env: env.clone(), host: 0 });
    let mut b = Cm::new(HostIo { env: env.clone(), host: 1 });
    let res = (|| -> Result<String, String> {
        // each Domain is enumerated on its own (the Host Router alone), the Downstream Facing Port is unlocked, then the Link is plugged
        a.enumerate_domain().map_err(|e| format!("Domain A: {e:?}"))?;
        b.enumerate_domain().map_err(|e| format!("Domain B: {e:?}"))?;
        for cm in [&mut a, &mut b] {
            let dfp = cm.routers[0].lane0_dfps()[0];
            let off = usb4::cfg::adp::CS_4 as u16;
            let v = cm.read(&[], usb4::ctrl::Cs::Adapter, dfp, off, 1).map_err(|e| format!("{e:?}"))?[0];
            cm.write(&[], usb4::ctrl::Cs::Adapter, dfp, off, &[v & !usb4::cfg::adp::LOCK]).map_err(|e| format!("{e:?}"))?;
        }
        env.borrow_mut().link_hosts(o.link());
        let t0 = env.borrow().net.d.now;
        loop {
            CmIo::wait(&mut *env.borrow_mut(), MS);
            if env.borrow().net.h.all_up() {
                break;
            }
            if env.borrow().net.d.now > t0 + 30 * MS {
                return Err("the Inter-Domain Link did not train".into());
            }
        }
        // both Connection Managers acknowledge the Hot Plug Events of their Downstream Facing Ports
        a.pump(2 * MS);
        b.pump(2 * MS);
        env.borrow_mut().log_b = false;
        // Domain A asks Domain B: UUID, then the Properties Block
        let blk = ids::sample_block();
        let mut prop = vec![0u32; 8];
        prop.push((blk.len() as u32) << 16);
        prop.push(1);
        prop.extend_from_slice(&blk);
        exchange(&mut a, &mut b, 0, ids::ty::UUID_REQ, vec![], ids::ty::UUID_RESP, vec![0xb0f7_5b6a, 0x3a6c_4d5c, 0x8e0b_4f18, 0x1a7b_5a3e], 1, o.rfault == 2)?;
        exchange(&mut a, &mut b, 0, ids::ty::PROP_READ_REQ, vec![0; 9], ids::ty::PROP_READ_RESP, prop.clone(), 2, false)?;
        // Domain B asks Domain A (the checker of Domain A does not judge what its Connection Manager only answers)
        env.borrow_mut().hi_skip = true;
        env.borrow_mut().log_b = true;
        exchange(&mut a, &mut b, 1, ids::ty::UUID_REQ, vec![], ids::ty::UUID_RESP, vec![0xb0f7_5b6a, 0x3a6c_4d5c, 0x8e0b_4f18, 0x1a7b_5a3e], 1, false)?;
        exchange(&mut a, &mut b, 1, ids::ty::PROP_READ_REQ, vec![0; 9], ids::ty::PROP_READ_RESP, prop, 2, false)?;
        Ok("inter_domain_exchanges=4".to_string())
    })();
    drop(a);
    drop(b);
    let e = Rc::try_unwrap(env).map_err(|_| ()).expect("the Connection Managers are gone").into_inner();
    finish(e, res, String::new())
}
