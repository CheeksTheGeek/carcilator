// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
#![allow(dead_code)]
//! Perturbation sweeps. A sweep takes a clean scenario (a configuration descriptor set, or a configuration and a sequence of transfers)
//! and re-runs the checker on every single-field variation of it: each byte of the descriptors, each field of each setup packet, each
//! data byte and length of each transfer, each way a transfer can end. The verdicts that differ from the clean run are written, one
//! line per variation, to a golden file under `tests/golden/`; the test compares against it (`USBCLASS_BLESS=1` rewrites it after a
//! reviewed change). A checker whose limit, comparison or guard moves by one changes some verdict of the sweep, so the sweeps kill the
//! boundary mutants that one negative per rule cannot; the explicit negatives in `negatives.rs` say what each verdict should be.

use usb::desc::Setup;
use usbclass::mon::Checker;
use usbclass::xfer::{Ev, XErr};

/// The values a byte is varied to.
pub fn variants(orig: u8) -> Vec<u8> {
    let mut v: Vec<u8> = vec![0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 0x0F, 0x10, 0x11, 0x20, 0x21, 0x40, 0x80, 0x81, 0xFE, 0xFF];
    for k in 0..8 {
        v.push(orig ^ (1 << k));
    }
    v.push(orig.wrapping_add(1));
    v.push(orig.wrapping_sub(1));
    v.sort_unstable();
    v.dedup();
    v.retain(|x| *x != orig);
    v
}

fn ids_cfg(cfg: &[u8]) -> String {
    Checker::for_config(cfg).ids().join(",")
}

fn ids_evs(cfg: &[u8], evs: &[Ev]) -> String {
    let mut c = Checker::for_config(cfg);
    for (k, e) in evs.iter().enumerate() {
        c.ev(1000 * (k as u64 + 1), e);
    }
    c.finish(1_000_000);
    c.ids().join(",")
}

/// Every single-byte variation of a device descriptor (the verdicts of the device-descriptor rules).
pub fn dev_sweep(d: &[u8]) -> Vec<String> {
    let ids = |x: &[u8]| {
        let mut c = Checker::new();
        c.ev(0, &Ev::Device(x.to_vec()));
        c.ids().join(",")
    };
    let base = ids(d);
    let mut out = vec![format!("base: {base}")];
    for off in 0..d.len() {
        for v in variants(d[off]) {
            let mut c = d.to_vec();
            c[off] = v;
            let r = ids(&c);
            if r != base {
                out.push(format!("{off}={v:02x}: {r}"));
            }
        }
    }
    out
}

/// Every single-byte variation of a payload (a report descriptor, a message) judged by `f`, which returns the verdict.
pub fn bytes_sweep(base: &[u8], f: impl Fn(&[u8]) -> String) -> Vec<String> {
    let b0 = f(base);
    let mut out = vec![format!("base: {b0}")];
    for off in 0..base.len() {
        for v in variants(base[off]) {
            let mut c = base.to_vec();
            c[off] = v;
            let r = f(&c);
            if r != b0 {
                out.push(format!("{off}={v:02x}: {r}"));
            }
        }
    }
    for cut in 1..=base.len().min(12) {
        let r = f(&base[..base.len() - cut]);
        if r != b0 {
            out.push(format!("cut{cut}: {r}"));
        }
    }
    let mut c = base.to_vec();
    c.push(0);
    let r = f(&c);
    if r != b0 {
        out.push(format!("pad0: {r}"));
    }
    out
}

/// Every single-byte variation of a descriptor set.
pub fn cfg_sweep(cfg: &[u8]) -> Vec<String> {
    let base = ids_cfg(cfg);
    let mut out = vec![format!("base: {base}")];
    for off in 0..cfg.len() {
        for v in variants(cfg[off]) {
            let mut c = cfg.to_vec();
            c[off] = v;
            let r = ids_cfg(&c);
            if r != base {
                out.push(format!("{off}={v:02x}: {r}"));
            }
        }
    }
    // a descriptor removed, a descriptor duplicated, the set cut short
    let mut i = 0;
    let mut n = 0;
    while i < cfg.len() {
        let l = usize::from(cfg[i]).max(2);
        let end = (i + l).min(cfg.len());
        let mut c = cfg[..i].to_vec();
        c.extend_from_slice(&cfg[end..]);
        let r = ids_cfg(&c);
        if r != base {
            out.push(format!("remove#{n}: {r}"));
        }
        let mut c = cfg[..end].to_vec();
        c.extend_from_slice(&cfg[i..end]);
        c.extend_from_slice(&cfg[end..]);
        let r = ids_cfg(&c);
        if r != base {
            out.push(format!("dup#{n}: {r}"));
        }
        i = end;
        n += 1;
    }
    for cut in [1usize, 2, 8, 9, 10, 17, 18, 19, 25] {
        if cut < cfg.len() {
            let r = ids_cfg(&cfg[..cfg.len() - cut]);
            if r != base {
                out.push(format!("cut{cut}: {r}"));
            }
        }
    }
    out
}

fn data_variants(d: &[u8]) -> Vec<(String, Vec<u8>)> {
    let mut v: Vec<(String, Vec<u8>)> = Vec::new();
    let n = d.len();
    let idx: Vec<usize> = if n <= 40 { (0..n).collect() } else { (0..20).chain(n - 20..n).collect() };
    for &i in &idx {
        for x in variants(d[i]) {
            let mut e = d.to_vec();
            e[i] = x;
            v.push((format!("[{i}]={x:02x}"), e));
        }
    }
    if n > 0 {
        let mut e = d.to_vec();
        e.pop();
        v.push(("len-1".into(), e));
        v.push(("empty".into(), Vec::new()));
        let mut e = d.to_vec();
        e.truncate(n / 2);
        v.push(("half".into(), e));
    }
    let mut e = d.to_vec();
    e.push(0);
    v.push(("len+1".into(), e));
    let mut e = d.to_vec();
    e.extend(std::iter::repeat_n(0, 8));
    v.push(("len+8".into(), e));
    v
}

fn setup_variants(s: &Setup) -> Vec<(String, Setup)> {
    let mut v = Vec::new();
    for x in variants(s.bm_request_type) {
        v.push((format!("bm={x:02x}"), Setup { bm_request_type: x, ..*s }));
    }
    for x in variants(s.b_request) {
        v.push((format!("req={x:02x}"), Setup { b_request: x, ..*s }));
    }
    for (k, n) in [("value", s.w_value), ("index", s.w_index), ("length", s.w_length)] {
        let mut vals: Vec<u16> = Vec::new();
        for x in variants(n as u8) {
            vals.push((n & 0xFF00) | u16::from(x));
        }
        for x in variants((n >> 8) as u8) {
            vals.push((n & 0x00FF) | (u16::from(x) << 8));
        }
        vals.push(n.wrapping_add(1));
        vals.push(n.wrapping_sub(1));
        vals.sort_unstable();
        vals.dedup();
        for x in vals {
            let mut t = *s;
            match k {
                "value" => t.w_value = x,
                "index" => t.w_index = x,
                _ => t.w_length = x,
            }
            v.push((format!("{k}={x:04x}"), t));
        }
    }
    v
}

fn res_variants<T: Clone>(ok: &T) -> Vec<(String, Result<T, XErr>)> {
    vec![("res=stall".into(), Err(XErr::Stall)), ("res=nak".into(), Err(XErr::Nak)), ("res=timeout".into(), Err(XErr::Timeout)), ("res=ok".into(), Ok(ok.clone()))]
}

/// The variations of one event.
pub fn ev_variants(e: &Ev) -> Vec<(String, Ev)> {
    let mut v: Vec<(String, Ev)> = Vec::new();
    match e {
        Ev::Ctl { s, out, res } => {
            for (l, t) in setup_variants(s) {
                v.push((l, Ev::Ctl { s: t, out: out.clone(), res: res.clone() }));
            }
            for (l, d) in data_variants(out) {
                v.push((format!("out{l}"), Ev::Ctl { s: *s, out: d, res: res.clone() }));
            }
            match res {
                Ok(d) => {
                    for (l, x) in data_variants(d) {
                        v.push((format!("in{l}"), Ev::Ctl { s: *s, out: out.clone(), res: Ok(x) }));
                    }
                    for (l, r) in res_variants(d) {
                        v.push((l, Ev::Ctl { s: *s, out: out.clone(), res: r }));
                    }
                }
                Err(_) => {
                    for (l, r) in res_variants(&Vec::<u8>::new()) {
                        v.push((l, Ev::Ctl { s: *s, out: out.clone(), res: r }));
                    }
                }
            }
        }
        Ev::BulkOut { ep, sid, data, zlp, res } => {
            for x in variants(*ep) {
                v.push((format!("ep={x:02x}"), Ev::BulkOut { ep: x, sid: *sid, data: data.clone(), zlp: *zlp, res: res.clone() }));
            }
            for (l, d) in data_variants(data) {
                v.push((l, Ev::BulkOut { ep: *ep, sid: *sid, data: d, zlp: *zlp, res: res.clone() }));
            }
            for (l, r) in res_variants(&()) {
                v.push((l, Ev::BulkOut { ep: *ep, sid: *sid, data: data.clone(), zlp: *zlp, res: r }));
            }
            v.push(("sid=1".into(), Ev::BulkOut { ep: *ep, sid: 1, data: data.clone(), zlp: *zlp, res: res.clone() }));
        }
        Ev::BulkIn { ep, sid, max, res } => {
            for x in variants(*ep) {
                v.push((format!("ep={x:02x}"), Ev::BulkIn { ep: x, sid: *sid, max: *max, res: res.clone() }));
            }
            for m in [0usize, 1, 12, 13, 14, max.saturating_sub(1), *max + 1, 2 * *max] {
                v.push((format!("max={m}"), Ev::BulkIn { ep: *ep, sid: *sid, max: m, res: res.clone() }));
            }
            if let Ok(d) = res {
                for (l, x) in data_variants(d) {
                    v.push((l, Ev::BulkIn { ep: *ep, sid: *sid, max: *max, res: Ok(x) }));
                }
            }
            for (l, r) in res_variants(&Vec::<u8>::new()) {
                v.push((l, Ev::BulkIn { ep: *ep, sid: *sid, max: *max, res: r }));
            }
        }
        Ev::IntIn { ep, res } => {
            for x in variants(*ep) {
                v.push((format!("ep={x:02x}"), Ev::IntIn { ep: x, res: res.clone() }));
            }
            if let Ok(d) = res {
                for (l, x) in data_variants(d) {
                    v.push((l, Ev::IntIn { ep: *ep, res: Ok(x) }));
                }
            }
            for (l, r) in res_variants(&Vec::<u8>::new()) {
                v.push((l, Ev::IntIn { ep: *ep, res: r }));
            }
        }
        Ev::IsoOut { ep, data } => {
            for (l, d) in data_variants(data) {
                v.push((l, Ev::IsoOut { ep: *ep, data: d }));
            }
        }
        Ev::IsoIn { ep, res } => {
            v.push(("none".into(), Ev::IsoIn { ep: *ep, res: None }));
            if let Some(d) = res {
                for (l, x) in data_variants(d) {
                    v.push((l, Ev::IsoIn { ep: *ep, res: Some(x) }));
                }
            }
        }
        Ev::SetIf { iface, alt, res } => {
            for x in variants(*iface) {
                v.push((format!("iface={x}"), Ev::SetIf { iface: x, alt: *alt, res: res.clone() }));
            }
            for x in variants(*alt) {
                v.push((format!("alt={x}"), Ev::SetIf { iface: *iface, alt: x, res: res.clone() }));
            }
            for (l, r) in res_variants(&()) {
                v.push((l, Ev::SetIf { iface: *iface, alt: *alt, res: r }));
            }
        }
        Ev::ClearHalt { ep, res } => {
            for x in variants(*ep) {
                v.push((format!("ep={x:02x}"), Ev::ClearHalt { ep: x, res: res.clone() }));
            }
            for (l, r) in res_variants(&()) {
                v.push((l, Ev::ClearHalt { ep: *ep, res: r }));
            }
        }
        Ev::Wait { ps } => {
            v.push(("ps=0".into(), Ev::Wait { ps: 0 }));
            v.push(("ps*10".into(), Ev::Wait { ps: ps.saturating_mul(10) }));
            v.push(("ps*1000".into(), Ev::Wait { ps: ps.saturating_mul(1000) }));
        }
        Ev::Pkts(recs) => {
            for (i, r) in recs.iter().enumerate().take(8) {
                for len in [0usize, 1, r.len.saturating_sub(1), r.len + 1, 2 * r.len, 4096] {
                    let mut x = recs.clone();
                    x[i].len = len;
                    v.push((format!("pkt{i} len={len}"), Ev::Pkts(x)));
                }
                for end in [usb::xfer::PktEnd::Data, usb::xfer::PktEnd::Nak, usb::xfer::PktEnd::Stall, usb::xfer::PktEnd::Timeout, usb::xfer::PktEnd::Iso] {
                    let mut x = recs.clone();
                    x[i].end = end;
                    v.push((format!("pkt{i} end={end:?}"), Ev::Pkts(x)));
                }
            }
        }
        Ev::Config(_) | Ev::Device(_) | Ev::Rate(_) => {}
    }
    v
}

/// Every single-event variation of a transfer sequence on a configuration, plus each event dropped, duplicated and swapped with its
/// successor.
pub fn ev_sweep(cfg: &[u8], evs: &[Ev]) -> Vec<String> {
    let base = ids_evs(cfg, evs);
    let mut out = vec![format!("base: {base}")];
    for (i, e) in evs.iter().enumerate() {
        for (l, x) in ev_variants(e) {
            let mut s = evs.to_vec();
            s[i] = x;
            let r = ids_evs(cfg, &s);
            if r != base {
                out.push(format!("e{i} {l}: {r}"));
            }
        }
        let mut s = evs.to_vec();
        s.remove(i);
        let r = ids_evs(cfg, &s);
        if r != base {
            out.push(format!("e{i} drop: {r}"));
        }
        let mut s = evs.to_vec();
        s.insert(i, e.clone());
        let r = ids_evs(cfg, &s);
        if r != base {
            out.push(format!("e{i} dup: {r}"));
        }
        if i + 1 < evs.len() {
            let mut s = evs.to_vec();
            s.swap(i, i + 1);
            let r = ids_evs(cfg, &s);
            if r != base {
                out.push(format!("e{i} swap: {r}"));
            }
        }
    }
    out
}

/// Compare `lines` with the golden file `tests/golden/<name>.txt` (rewritten when `USBCLASS_BLESS` is set).
pub fn golden(name: &str, lines: &[String]) {
    let path = format!("{}/tests/golden/{name}.txt", env!("CARGO_MANIFEST_DIR"));
    let text = lines.join("\n") + "\n";
    if std::env::var_os("USBCLASS_BLESS").is_some() {
        std::fs::create_dir_all(format!("{}/tests/golden", env!("CARGO_MANIFEST_DIR"))).unwrap();
        std::fs::write(&path, &text).unwrap();
    }
    let have = std::fs::read_to_string(&path).unwrap_or_else(|_| panic!("{path} missing (run with USBCLASS_BLESS=1)"));
    if have != text {
        let h: Vec<&str> = have.lines().collect();
        let w: Vec<&str> = text.lines().collect();
        let mut d = Vec::new();
        for l in &w {
            if !h.contains(l) {
                d.push(format!("+ {l}"));
            }
        }
        for l in &h {
            if !w.contains(l) {
                d.push(format!("- {l}"));
            }
        }
        d.truncate(30);
        panic!("golden {name} differs ({} lines now, {} golden):\n{}", w.len(), h.len(), d.join("\n"));
    }
}
