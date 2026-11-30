// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The host program of the macro-based example (`rtl/scemi/tb_macro.sv`): a software model that drives the transactor `tb.x` through
//! SCE-MI message ports and checks the controlled-time behaviour of the clocks. It runs on a host thread of the co-simulation and
//! uses the C++ API of 5.4 as Rust (`scemi::mi`).
//!
//! The transactor takes a message `{b, a}` (64 bits), runs a 3 cycle multiplier on the controlled clock `fast` (1/1) and returns
//! `{cnt_slow, cnt_fast, a*b}` (96 bits): the cclock cycles the DUT counted on `fast` and on `slow` (ratio 4/1, 50/50 duty cycle)
//! since Creset. ReadyForCclock is low while the transactor waits for software, so controlled time stops while the host thinks.
//!
//! Plusargs: `+SCEMI_N=<messages>` (default 24), `+SCEMI_SEED=<n>`, `+SCEMI_HOST_DELAY=<uclock cycles>` before each send (default 0),
//! `+SCEMI_NOREADY=1` binds the input port without an IsReady callback (the host sends whenever it likes), `+SCEMI_MISUSE=<name>` a software misuse the checker must report by its rule (the run is otherwise normal):
//! `inready` (SCEMI-M-IN-READY, after the run), `width` (SCEMI-M-MSG-WIDTH), `index` (SCEMI-M-MSG-INDEX), `bind` (SCEMI-M-BINDING),
//! `paramro` (SCEMI-M-PARAM-RO), `paramlate` (SCEMI-M-PARAM-LATE), `version` (SCEMI-M-VERSION), `sendrx` (SCEMI-M-SEND-RX).
//!
//! Output: `SCEMI MACRO E2E PASS n=<n> sig=<hex>` or `SCEMI MACRO E2E FAIL <why>`. The signature is a hash of what must not depend on
//! how long the host takes: the results, the cclock cycle counts between messages and the cycle stamps. Runs with different host
//! delays and clock stalls must print the same signature.

use crate::glue;
use scemi::host::{Cosim, HostCtx};
use scemi::mi::{InBinding, Infra, MessageData, OutBinding, SceMi, SceMiParameters};
use std::sync::{Arc, Mutex};

fn plusarg(name: &str) -> Option<String> {
    let key = format!("+{name}=");
    std::env::args().find_map(|a| a.strip_prefix(&key).map(str::to_string))
}

struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u32 {
        self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        (self.0 >> 33) as u32
    }
}

/// The messages `(a, b)` of the run.
pub fn operands(n: usize, seed: u64) -> Vec<(u32, u32)> {
    let mut r = Rng(seed);
    (0..n).map(|_| (r.next(), r.next())).collect()
}

/// FNV-1a over 64 bit values.
fn fnv(vals: &[u64]) -> u64 {
    let mut h = 0xcbf2_9ce4_8422_2325u64;
    for v in vals {
        for b in v.to_le_bytes() {
            h ^= u64::from(b);
            h = h.wrapping_mul(0x0000_0100_0000_01b3);
        }
    }
    h
}

/// A response: `(result, cnt_fast, cnt_slow, cycle stamp)`.
type Resp = (u32, u32, u32, u64);

/// Check the responses against the operands; returns the signature or the reason for the failure.
pub fn verify(ops: &[(u32, u32)], rx: &[Resp]) -> Result<u64, String> {
    if rx.len() != ops.len() {
        return Err(format!("{} responses for {} messages", rx.len(), ops.len()));
    }
    let mut sig = Vec::new();
    let (mut pf, mut ps) = (0u32, 0u32);
    let mut stamp_off: Option<i64> = None;
    for (k, ((a, b), (res, cf, cs, st))) in ops.iter().zip(rx).enumerate() {
        if *res != a.wrapping_mul(*b) {
            return Err(format!("message {k}: result {res:#x}, expected {:#x}", a.wrapping_mul(*b)));
        }
        // the slow clock (ratio 4/1) has one edge per four fast ones, whatever the controlled time was stopped for
        let skew = i64::from(*cs) * 4 - i64::from(*cf);
        if !(0..=3).contains(&skew) {
            return Err(format!("message {k}: slow count {cs} vs fast count {cf} (ratio 4/1 broken by clock control)"));
        }
        let off = *st as i64 - i64::from(*cf);
        match stamp_off {
            None => stamp_off = Some(off),
            Some(o) if o != off => return Err(format!("message {k}: stamp - cnt_fast = {off}, earlier {o}")),
            _ => {}
        }
        sig.extend([u64::from(*res), u64::from(cf.wrapping_sub(pf)), u64::from(cs.wrapping_sub(ps)), off as u64]);
        pf = *cf;
        ps = *cs;
    }
    Ok(fnv(&sig))
}

struct State {
    ready: u32,
    rx: Vec<Resp>,
}

fn host_main(ctx: &HostCtx) {
    let infra = Infra::global();
    let n = plusarg("SCEMI_N").and_then(|v| v.parse().ok()).unwrap_or(24usize);
    let seed = plusarg("SCEMI_SEED").and_then(|v| v.parse().ok()).unwrap_or(1u64);
    let delay = plusarg("SCEMI_HOST_DELAY").and_then(|v| v.parse().ok()).unwrap_or(0u64);
    let misuse = plusarg("SCEMI_MISUSE").unwrap_or_default();
    // no input-ready callback: the host sends whenever it likes and a message waits for ReceiveReady (5.2.2.1)
    let noready = plusarg("SCEMI_NOREADY").is_some();
    let period = 10_000u64;
    let ops = operands(n, seed);

    // 5.4.3.1 / 5.4.3.2: mutual discovery, parameters, initialisation
    if misuse == "version" {
        let mut p = SceMiParameters::new(&infra, "");
        let _ = SceMi::init(&infra, -1, &mut p);
    }
    let mut params = SceMiParameters::new(&infra, "");
    if misuse == "paramro" {
        // a predefined attribute (Table 5.1) is read-only
        let _ = params.override_attribute_integer_value("MessageInPort", 0, "PortWidth", 8);
    }
    let version = SceMi::version("2.4.0");
    assert!(version > 0, "SceMi::version");
    let sm = SceMi::init(&infra, version, &mut params).expect("SceMi::Init");
    if misuse == "paramlate" {
        let _ = params.override_attribute_integer_value("Infrastructure", 0, "OutputQueueDepth", 9);
    }
    // the parameters describe what the hardware registered (Table 5.1)
    let nin = params.number_of_objects("MessageInPort").unwrap();
    let nout = params.number_of_objects("MessageOutPort").unwrap();
    let nclk = params.number_of_objects("Clock").unwrap();
    assert!(nin == 1 && nout == 1 && nclk >= 2, "parameters: {nin} in, {nout} out, {nclk} clocks");
    let tx = params.attribute_string_value("MessageInPort", 0, "TransactorName").unwrap();
    let port_in = params.attribute_string_value("MessageInPort", 0, "PortName").unwrap();
    let port_out = params.attribute_string_value("MessageOutPort", 0, "PortName").unwrap();
    if misuse == "bind" {
        let _ = sm.bind_message_in_port(&tx, "no_such_port", None);
    }

    let st = Arc::new(Mutex::new(State { ready: 0, rx: Vec::new() }));
    let st_r = Arc::clone(&st);
    let inp = sm
        .bind_message_in_port(&tx, &port_in, Some(InBinding { is_ready: if noready { None } else { Some(Box::new(move || st_r.lock().unwrap().ready += 1)) }, close: None }))
        .expect("bind in");
    let st_o = Arc::clone(&st);
    let got_first: Arc<Mutex<Option<MessageData>>> = Arc::new(Mutex::new(None));
    let gf = Arc::clone(&got_first);
    let _outp = sm
        .bind_message_out_port(
            &tx,
            &port_out,
            Some(OutBinding {
                receive: Some(Box::new(move |d: &MessageData| {
                    let mut s = st_o.lock().unwrap();
                    s.rx.push((d.get(0).unwrap(), d.get(1).unwrap(), d.get(2).unwrap(), d.cycle_stamp()));
                    let mut f = gf.lock().unwrap();
                    if f.is_none() {
                        *f = Some(d.clone());
                    }
                })),
                close: None,
            }),
        )
        .expect("bind out");
    assert_eq!(inp.port_width(), 64);

    // misuse that needs no message in flight
    if misuse == "width" {
        let _ = inp.send(&MessageData::new(33));
    }
    if misuse == "index" {
        let mut m = inp.new_message();
        let _ = m.set(9, 1);
    }

    let mut sent = 0usize;
    let mut next_send_ps = 0u64;
    let mut misuse_sendrx_done = misuse != "sendrx";
    let mut guard = 0u64;
    loop {
        // dispatch what is pending (input-ready notifications, arrived messages) without blocking
        sm.service_loop(None);
        let now = ctx.time_ps();
        let (ready, nrx) = {
            let s = st.lock().unwrap();
            (s.ready, s.rx.len())
        };
        if (ready > 0 || noready) && sent < n {
            if now < next_send_ps {
                // the host is "thinking": wait for simulation time, not for a service request
                ctx.wait_until_ps(next_send_ps);
                continue;
            }
            let (a, b) = ops[sent];
            let mut m = inp.new_message();
            m.set(0, a).unwrap();
            m.set(1, b).unwrap();
            if !noready {
                st.lock().unwrap().ready -= 1;
            }
            inp.send(&m).expect("send");
            sent += 1;
            next_send_ps = now + delay * period;
            continue;
        }
        if !misuse_sendrx_done && let Some(m) = got_first.lock().unwrap().clone() {
            // a received message object must not be passed to Send (5.4.7.1)
            let _ = inp.send(&m);
            misuse_sendrx_done = true;
        }
        if nrx >= n && sent >= n && misuse_sendrx_done {
            break;
        }
        // nothing to do: block until at least one service request was processed (5.4.3.7.3)
        let mut seen = false;
        sm.service_loop(Some(&mut |pending| {
            if pending {
                seen = true;
                1
            } else if seen {
                0
            } else {
                1
            }
        }));
        guard += 1;
        assert!(guard < 5_000_000, "host loop did not finish");
    }
    if misuse == "inready" {
        // two sends on one notification: the second has no input-ready notification outstanding (5.2.2.2)
        while st.lock().unwrap().ready == 0 {
            sm.service_loop(None);
            ctx.sleep_ps(1);
        }
        let m = inp.new_message();
        inp.send(&m).expect("send");
        let _ = inp.send(&m);
    }
    let rx = st.lock().unwrap().rx.clone();
    match verify(&ops, &rx) {
        Ok(sig) => println!("SCEMI MACRO E2E PASS n={n} sig={sig:016x}"),
        Err(why) => println!("SCEMI MACRO E2E FAIL {why}"),
    }
    sm.shutdown();
    glue::host_done();
}

/// The setup function of the macro example testbench (`scemi_carc::scemi_dpi_core!(scemi_carc::mi_hosts::setup)`).
pub fn setup(cosim: &mut Cosim) {
    glue::expect_hosts(1);
    cosim.spawn("macro", host_main);
}
