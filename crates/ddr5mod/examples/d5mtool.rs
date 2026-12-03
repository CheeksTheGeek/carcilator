// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! d5mtool: the script generator and rule lister of the Carcilator runs (tools/ddr5mod/run_all.sh).
//!
//!   d5mtool rules rcd|db|spd5|hub|pmic|ts          one line per rule: `<ID> <kind>,<kind>`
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

fn kinds_of(id: &str) -> &'static str {
    if id.contains("-O") { "fault,clean" } else { "neg,limit" }
}

fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    match a.first().map(String::as_str) {
        Some("rules") => match a[1].as_str() {
            "rcd" => RcdRule::ALL.iter().for_each(|r| println!("{} {}", r.id(), kinds_of(r.id()))),
            "db" => DbRule::ALL.iter().for_each(|r| println!("{} {}", r.id(), kinds_of(r.id()))),
            "spd5" => SpdRule::ALL.iter().for_each(|r| println!("{} {}", r.id(), if *r == SpdRule::P1 { "wp" } else { "neg" })),
            x => panic!("rules {x}"),
        },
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
            for (t, e) in c.host.sorted() {
                match e {
                    PinEv::Clk(b) => writeln!(s, "{t} clk {} 0 0", u8::from(b)),
                    PinEv::Drst(b) => writeln!(s, "{t} drst {} 0 0", u8::from(b)),
                    PinEv::Cs { c, low } => writeln!(s, "{t} cs {c} {} 0", !low & 3),
                    PinEv::Dca { c, v } => writeln!(s, "{t} dca {c} {} {}", v.val, v.unk),
                    PinEv::Dpar { c, v } => writeln!(s, "{t} dpar {c} {} {}", v.val, v.unk),
                    PinEv::DerrIn(b) => writeln!(s, "{t} derr {} 0 0", u8::from(!b)),
                    PinEv::Sb { c, rw, op } => writeln!(s, "{t} sb {c} {rw} {op}"),
                }
                .unwrap();
            }
            let end = c.host.next_rise + 20 * tck;
            writeln!(s, "{end} end 0 0 0").unwrap();
            std::fs::write(&a[6], s).unwrap();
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
            for (t, e) in ev {
                match e {
                    DEv::Bck(b) => writeln!(s, "{t} bck {} 0 0", u8::from(b)),
                    DEv::Brst(b) => writeln!(s, "{t} brst {} 0 0", u8::from(b)),
                    DEv::Bcs(b) => writeln!(s, "{t} bcs {} 0 0", u8::from(b)),
                    DEv::Bcom(v) => writeln!(s, "{t} bcom {v} 0 0"),
                    DEv::BcomX => writeln!(s, "{t} bcomx 0 0 0"),
                }
                .unwrap();
            }
            writeln!(s, "{} end 0 0 0", c.host.next_rise + 20 * tck).unwrap();
            std::fs::write(&a[4], s).unwrap();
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
