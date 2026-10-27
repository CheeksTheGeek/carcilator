// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! `wavediff FIRST SECOND [--epsilon E]`: logical comparison of two VCD or FST files, the
//! tool `test_regress/driver.py` `vcd_identical` runs (`$WAVEDIFF`, default `wavediff`).
//!
//! Both files are reduced to, per hierarchical variable name, its width and its value
//! timeline (a change that does not change the value is dropped, vectors are zero-extended to
//! their width). Header text, dates, identifier codes, aliases and variable type names do not
//! take part. Exit status 0: identical, 1: different (the first differences are printed).

use carcilator_trace::fst::reader::{FstFile, HierItem};
use std::collections::BTreeMap;

type Timeline = Vec<(u64, String)>;
/// name -> (width, is_event, timeline)
type Canon = BTreeMap<String, (u64, bool, Timeline)>;

fn extend(v: &str, width: u64) -> String {
    let v = v.to_ascii_lowercase();
    let w = width as usize;
    if v.len() >= w || v.is_empty() {
        return v;
    }
    let fill = match v.as_bytes()[0] {
        b'x' => 'x',
        b'z' => 'z',
        _ => '0',
    };
    let mut s = String::with_capacity(w);
    s.extend(std::iter::repeat_n(fill, w - v.len()));
    s.push_str(&v);
    s
}

fn push(c: &mut Canon, name: &str, t: u64, val: String) {
    let e = c.get_mut(name).expect("declared");
    let v = if e.1 || val.starts_with('r') {
        val
    } else {
        extend(&val, e.0)
    };
    if !e.1 && e.2.last().is_some_and(|(_, last)| *last == v) {
        return;
    }
    // Several values at one time: the last one wins.
    if let Some(last) = e.2.last_mut()
        && last.0 == t
    {
        last.1 = v;
        return;
    }
    e.2.push((t, v));
}

fn parse_vcd(text: &str) -> Result<Canon, String> {
    let mut canon = Canon::new();
    let mut scope: Vec<String> = Vec::new();
    let mut ids: BTreeMap<String, Vec<String>> = BTreeMap::new();
    let mut toks = text.split_ascii_whitespace().peekable();
    let mut time = 0u64;
    while let Some(t) = toks.next() {
        match t {
            "$scope" => {
                toks.next();
                scope.push(toks.next().ok_or("bad $scope")?.to_string());
                toks.next();
            }
            "$upscope" => {
                scope.pop();
                toks.next();
            }
            "$var" => {
                let ty = toks.next().ok_or("bad $var")?;
                let w: u64 = toks
                    .next()
                    .ok_or("bad $var")?
                    .parse()
                    .map_err(|_| "width")?;
                let id = toks.next().ok_or("bad $var")?.to_string();
                let name = toks.next().ok_or("bad $var")?;
                // Optional `[msb:lsb]` then `$end`.
                for x in toks.by_ref() {
                    if x == "$end" {
                        break;
                    }
                }
                let full = format!("{}.{}", scope.join("."), name);
                canon.insert(full.clone(), (w, ty == "event", Vec::new()));
                ids.entry(id).or_default().push(full);
            }
            "$date" | "$version" | "$timescale" | "$comment" | "$enddefinitions" | "$dumpvars"
            | "$dumpall" | "$dumpon" | "$dumpoff" | "$end" => {
                if matches!(t, "$date" | "$version" | "$timescale" | "$comment") {
                    for x in toks.by_ref() {
                        if x == "$end" {
                            break;
                        }
                    }
                }
            }
            _ if t.starts_with('#') => time = t[1..].parse().map_err(|_| "bad time")?,
            _ if t.starts_with('b') || t.starts_with('B') || t.starts_with('r') => {
                let Some(id) = toks.next() else { break };
                let val = if let Some(r) = t.strip_prefix('r') {
                    let f: f64 = r.parse().map_err(|_| "bad real")?;
                    format!("r{:016x}", f.to_bits())
                } else {
                    t[1..].to_string()
                };
                for n in ids.get(id).cloned().unwrap_or_default() {
                    push(&mut canon, &n, time, val.clone());
                }
            }
            _ if !t.starts_with('$') => {
                let (v, id) = t.split_at(1);
                for n in ids.get(id).cloned().unwrap_or_default() {
                    push(&mut canon, &n, time, v.to_string());
                }
            }
            _ => {}
        }
    }
    Ok(canon)
}

fn parse_fst(data: &[u8]) -> Result<Canon, String> {
    let f = FstFile::parse(data)?;
    let mut canon = Canon::new();
    let mut scope: Vec<String> = Vec::new();
    let mut handle = 0u32;
    let mut names: BTreeMap<u32, Vec<String>> = BTreeMap::new();
    for it in &f.hier {
        match it {
            HierItem::Scope { name, .. } => scope.push(name.clone()),
            HierItem::Upscope => {
                scope.pop();
            }
            HierItem::Var {
                var_type,
                name,
                bitwidth,
                alias,
                ..
            } => {
                let h = if *alias == 0 {
                    handle += 1;
                    handle
                } else {
                    *alias as u32
                };
                let name = name.split(" [").next().unwrap_or(name);
                let full = format!("{}.{}", scope.join("."), name);
                // FST var type 0 is `event`; 3, 4 and 20 are the real types (stored 8 wide).
                let real = matches!(*var_type, 3 | 4 | 20);
                let width = if real { 64 } else { *bitwidth };
                canon.insert(full.clone(), (width, *var_type == 0, Vec::new()));
                names.entry(h).or_default().push(full);
            }
            HierItem::Attr { .. } => {}
        }
    }
    let fix = |v: &str, real: bool| {
        if real {
            let bits = u64::from_str_radix(v, 16).unwrap_or(0);
            format!("r{bits:016x}")
        } else {
            v.to_string()
        }
    };
    let real_of = |g: u32| g == 0;
    for (i, v) in f.initial.iter().enumerate() {
        let h = i as u32 + 1;
        for n in names.get(&h).cloned().unwrap_or_default() {
            let real = f.geometry.get(i).copied().is_some_and(real_of);
            push(&mut canon, &n, f.header.start_time, fix(v, real));
        }
    }
    for c in &f.changes {
        let real = f
            .geometry
            .get(c.handle as usize - 1)
            .copied()
            .is_some_and(real_of);
        for n in names.get(&c.handle).cloned().unwrap_or_default() {
            push(&mut canon, &n, c.time, fix(&c.value, real));
        }
    }
    Ok(canon)
}

fn load(path: &str) -> Result<Canon, String> {
    let data = std::fs::read(path).map_err(|e| format!("{path}: {e}"))?;
    if data.starts_with(&[0u8]) {
        parse_fst(&data).map_err(|e| format!("{path}: {e}"))
    } else {
        parse_vcd(&String::from_utf8_lossy(&data)).map_err(|e| format!("{path}: {e}"))
    }
}

/// Do two timeline entries match, real values within `eps`?
fn same(x: &(u64, String), y: &(u64, String), eps: f64) -> bool {
    if x == y {
        return true;
    }
    let real = |s: &str| {
        s.strip_prefix('r')
            .and_then(|h| u64::from_str_radix(h, 16).ok())
            .map(f64::from_bits)
    };
    x.0 == y.0
        && match (real(&x.1), real(&y.1)) {
            (Some(a), Some(b)) => (a - b).abs() <= eps * a.abs().max(b.abs()).max(1.0),
            _ => false,
        }
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut files = Vec::new();
    let mut eps = 0.0f64;
    let mut it = args.iter();
    while let Some(a) = it.next() {
        if a == "--epsilon" {
            eps = it.next().and_then(|v| v.parse().ok()).unwrap_or(0.0);
        } else {
            files.push(a.clone());
        }
    }
    if files.len() != 2 {
        eprintln!("usage: wavediff [--epsilon E] FIRST SECOND");
        std::process::exit(2);
    }
    let (a, b) = match (load(&files[0]), load(&files[1])) {
        (Ok(a), Ok(b)) => (a, b),
        (Err(e), _) | (_, Err(e)) => {
            eprintln!("{e}");
            std::process::exit(2);
        }
    };
    let mut diffs = 0;
    let mut report = |msg: String| {
        if diffs < 20 {
            println!("{msg}");
        }
        diffs += 1;
    };
    for (n, (w, ev, tl)) in &a {
        match b.get(n) {
            None => report(format!("only in first: {n}")),
            Some((w2, _, tl2)) => {
                if w != w2 {
                    report(format!("{n}: width {w} vs {w2}"));
                } else if tl.len() != tl2.len() || !tl.iter().zip(tl2).all(|(x, y)| same(x, y, eps))
                {
                    let i = tl
                        .iter()
                        .zip(tl2)
                        .position(|(x, y)| !same(x, y, eps))
                        .unwrap_or(tl.len().min(tl2.len()));
                    report(format!(
                        "{n}{}: timeline differs at entry {i}: {:?} vs {:?}",
                        if *ev { " (event)" } else { "" },
                        tl.get(i),
                        tl2.get(i)
                    ));
                }
            }
        }
    }
    for n in b.keys() {
        if !a.contains_key(n) {
            report(format!("only in second: {n}"));
        }
    }
    if diffs > 0 {
        println!("{diffs} difference(s)");
        std::process::exit(1);
    }
}
