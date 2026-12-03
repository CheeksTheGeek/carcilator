// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! d5mtool: the script generator and rule lister of the Carcilator runs (tools/ddr5mod/run_all.sh).
//!
//!   d5mtool rules rcd|db|spd5|hub|pmic|ts|sb       one line per rule: `<ID> <kind>,<kind>`
//!   d5mtool sb <key> <neg|clean>                   the expected outcome of a sideband scenario
//!   d5mtool rcd <RULE-ID> <kind> <gen 0..5> <tck ps> <ddr|sdr> <script out>
//!   d5mtool db <RULE-ID> <kind> <tck ps> <script out>
//!   d5mtool fault rcd|db <RULE-ID>                 the device defect name of an O* rule
//!   d5mtool image <rcd|...>                        (reserved)
//!
//! A script is a text file of `<t ps> <event> <args>` lines the testbench replays with `#` delays; it prints the expected outcome:
//! `EXPECT <rule id>` or `EXPECT PASS` and, for output rules, `FAULT <name>`.

use ddr5mod::db::{DbFault, DbRule};
use ddr5mod::db_tb::{self, DEv};
use ddr5mod::rcd::host::PinEv;
use ddr5mod::rcd::{Gen, RcdFault, RcdRule, scen};
use ddr5mod::spd5::SpdRule;
use std::fmt::Write;

/// One script line unless it repeats the value last driven on that signal (`key`).
fn emit(s: &mut String, last: &mut std::collections::HashMap<String, String>, t: i64, (key, line): (String, String)) {
    if last.get(&key) == Some(&line) {
        return;
    }
    last.insert(key, line.clone());
    writeln!(s, "{t} {line}").unwrap();
}

/// The clock segments: `<first rising edge ps> <cycles> <period ps>` per line (the testbench generates the clock).
fn write_segs(path: &str, segs: &[(i64, i64)], tck: i64) {
    let mut s = String::new();
    for (start, n) in segs {
        writeln!(s, "{start} {n} {tck}").unwrap();
    }
    std::fs::write(path, s).unwrap();
}

fn kinds_of(id: &str) -> &'static str {
    if id.contains("-O") { "fault,clean" } else { "neg,limit" }
}

fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    match a.first().map(String::as_str) {
        Some("rules") => match a[1].as_str() {
            "rcd" => RcdRule::ALL.iter().for_each(|r| println!("{} {}", r.id(), kinds_of(r.id()))),
            "db" => DbRule::ALL.iter().for_each(|r| println!("{} {}", r.id(), kinds_of(r.id()))),
            // the hub rules the I2C probe of the Carcilator host can judge (the CCC / I3C ones and NVM-corrupting defects are Rust level)
            "hub" => {
                for (_, name, r) in ddr5mod::spd5118::HubFault::ALL.iter() {
                    if ["SPD5118-O1", "SPD5118-O2", "SPD5118-O3", "SPD5118-O4", "SPD5118-O5", "SPD5118-O6", "SPD5118-O11"].contains(&r.id()) {
                        println!("{} {}", r.id(), name);
                    }
                }
            }
            // the sideband scenarios: `<key> <kind>,<kind>` (the clean base run has no violating form)
            "sb" => {
                for (k, r) in ddr5mod::i3c::scen::KEYS {
                    println!("{k} {}", if r.is_some() { "neg,clean" } else { "clean" });
                }
                for (k, _, _) in ddr5mod::i3c::scen::HUB_KEYS.iter().chain(ddr5mod::i3c::scen::DEV_KEYS.iter()) {
                    println!("{k} neg,clean");
                }
            }
            "ckd" => {
                for (k, _, _) in ddr5mod::ckd::KEYS {
                    println!("{k} neg,clean");
                }
            }
            "mr" => {
                for (k, _) in ddr5mod::mrdimm::KEYS {
                    println!("{k} neg,clean");
                }
            }
            "spd5" => SpdRule::ALL.iter().for_each(|r| println!("{} {}", r.id(), if *r == SpdRule::P1 { "wp" } else { "neg" })),
            x => panic!("rules {x}"),
        },
        // d5mtool sb <key> <neg|clean>: the expected outcome of a sideband scenario
        Some("sb") => {
            let (key, neg) = (a[1].as_str(), a[2] == "neg");
            let id = if !neg {
                None
            } else if let Some(k) = ddr5mod::i3c::scen::HUB_KEYS.iter().chain(ddr5mod::i3c::scen::DEV_KEYS.iter()).find(|k| k.0 == key) {
                Some(k.1.to_string())
            } else {
                ddr5mod::i3c::scen::KEYS.iter().find(|k| k.0 == key).and_then(|k| k.1).map(|r| r.id().to_string())
            };
            println!("EXPECT {}", id.unwrap_or_else(|| "PASS".to_string()));
        }
        // d5mtool ckd <key> <neg|clean> <script out>: the pin script, EXPECT and (output rules) FAULT
        Some("ckd") => {
            let neg = a[2] == "neg";
            let (_, id, f) = ddr5mod::ckd::KEYS.iter().find(|k| k.0 == a[1]).expect("ckd key");
            let mut s = String::new();
            for (t, e) in ddr5mod::ckd::script(&a[1], neg) {
                use ddr5mod::ckd::CkdEv;
                match e {
                    CkdEv::Dck(i, v) => writeln!(s, "{t} dck {i} {}", u8::from(v)).unwrap(),
                    CkdEv::Drst(v) => writeln!(s, "{t} drst {} 0", u8::from(v)).unwrap(),
                    CkdEv::Sb(rw, op) => writeln!(s, "{t} sb {rw} {op}").unwrap(),
                }
            }
            writeln!(s, "{} end 0 0", 8_000_000).unwrap();
            std::fs::write(&a[3], s).unwrap();
            println!("EXPECT {}", if neg { *id } else { "PASS" });
            if neg && !f.is_empty() {
                println!("FAULT {f}");
            }
        }
        // d5mtool mr <key> <neg|clean>: the testbench plusargs of a configuration scenario and EXPECT
        Some("mr") => {
            let neg = a[2] == "neg";
            let (_, id) = ddr5mod::mrdimm::KEYS.iter().find(|k| k.0 == a[1]).expect("mr key");
            let (g, m, hs, spd, per) = ddr5mod::mrdimm::scenario(&a[1], neg);
            println!("EXPECT {}", if neg { *id } else { "PASS" });
            println!("ARGS +MR_GEN={g} +MR_MODE={m} +MR_HS={} +MR_SPD={spd} +MR_PER={per}", u8::from(hs));
        }
        // d5mtool tpdm <gen 0..5> <tck ps>: the RCD model's output delay (tPDM) in ps
        Some("tpdm") => {
            let cfg = ddr5mod::rcd::RcdCfg::new(Gen::from_index(a[1].parse().unwrap()).unwrap(), a[2].parse().unwrap());
            let mut r = ddr5mod::rcd::Rcd::new(cfg);
            println!("{}", r.eval(0, &ddr5mod::rcd::RcdIn::RESET).dly_ps);
        }
        Some("fault") => {
            let id = &a[2];
            let n = match a[1].as_str() {
                "rcd" => RcdFault::ALL.iter().find(|f| f.2.id() == id).map(|f| f.1),
                "db" => DbFault::ALL.iter().find(|f| f.2.id() == id).map(|f| f.1),
                _ => None,
            };
            println!("{}", n.expect("no such defect"));
        }
        Some("rcd") => {
            let rule = RcdRule::from_id(&a[1]).expect("rule");
            let gen_i: i64 = a[3].parse().unwrap();
            let tck: i64 = a[4].parse().unwrap();
            let c = scen::build(rule, &a[2], Gen::from_index(gen_i).unwrap(), tck, a[5] == "ddr").expect("scenario");
            let mut s = String::new();
            let mut last: std::collections::HashMap<String, String> = std::collections::HashMap::new();
            for (t, e) in c.host.sorted() {
                let line = match e {
                    PinEv::Clk(_) => continue,
                    PinEv::Drst(b) => ("drst".to_string(), format!("drst {} 0 0", u8::from(b))),
                    PinEv::Cs { c, low } => (format!("cs{c}"), format!("cs {c} {} 0", !low & 3)),
                    PinEv::Dca { c, v } => (format!("dca{c}"), format!("dca {c} {} {}", v.val, v.unk)),
                    PinEv::Dpar { c, v } => (format!("dpar{c}"), format!("dpar {c} {} {}", v.val, v.unk)),
                    PinEv::DerrIn(b) => ("derr".to_string(), format!("derr {} 0 0", u8::from(!b))),
                    PinEv::Sb { c, rw, op } => (format!("sb{t}"), format!("sb {c} {rw} {op}")),
                };
                emit(&mut s, &mut last, t, line);
            }
            let end = c.host.next_rise + 20 * tck;
            writeln!(s, "{end} end 0 0 0").unwrap();
            std::fs::write(&a[6], s).unwrap();
            write_segs(&format!("{}.clk", a[6]), &c.host.segs, c.host.tck);
            match c.expect {
                Some(r) => println!("EXPECT {}", r.id()),
                None => println!("EXPECT PASS"),
            }
            if let Some(f) = c.cfg.fault {
                println!("FAULT {}", RcdFault::ALL.iter().find(|x| x.0 == f).unwrap().1);
            }
        }
        Some("db") => {
            let rule = DbRule::ALL.iter().copied().find(|r| r.id() == a[1]).expect("rule");
            let tck: i64 = a[3].parse().unwrap();
            let c = db_tb::build(rule, &a[2], tck).expect("scenario");
            let mut ev = c.host.script.clone();
            ev.sort_by_key(|e| e.0);
            let mut s = String::new();
            let mut last: std::collections::HashMap<String, String> = std::collections::HashMap::new();
            for (t, e) in ev {
                let line = match e {
                    DEv::Bck(_) => continue,
                    DEv::Brst(b) => ("brst".to_string(), format!("brst {} 0 0", u8::from(b))),
                    DEv::Bcs(b) => ("bcs".to_string(), format!("bcs {} 0 0", u8::from(b))),
                    DEv::Bcom(v) => ("bcom".to_string(), format!("bcom {v} 0 0")),
                    DEv::BcomX => ("bcom".to_string(), "bcomx 0 0 0".to_string()),
                };
                emit(&mut s, &mut last, t, line);
            }
            writeln!(s, "{} end 0 0 0", c.host.next_rise + 20 * tck).unwrap();
            std::fs::write(&a[4], s).unwrap();
            write_segs(&format!("{}.clk", a[4]), &c.host.segs, c.host.tck);
            match c.expect {
                Some(r) => println!("EXPECT {}", r.id()),
                None => println!("EXPECT PASS"),
            }
            if let Some(f) = c.cfg.fault {
                println!("FAULT {}", DbFault::ALL.iter().find(|x| x.0 == f).unwrap().1);
            }
        }
        _ => {
            eprintln!("usage: d5mtool rules|rcd|db|fault ...");
            std::process::exit(2);
        }
    }
}
