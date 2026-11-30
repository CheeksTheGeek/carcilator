// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! `scemi-lint`: the function-based interface rules (SCE-MI 2.4 5.6) on SystemVerilog source.
//!
//! ```text
//! scemi-lint FILE.sv...                         DPI declarations: Table 5.3 types and strings on imports only (SCEMI-F-TYPE, SCEMI-F-STR-DIR)
//! scemi-lint --pair HDL.sv HVL.sv [--prefix P]  the SV-Connect pairing of 5.6.3.1: names, return types, arguments, functions only
//! ```
//!
//! Output: one `SCEMI VIOLATION <ID> [<declaration>] <message>` line per finding and a final `SCEMI LINT: <n> declarations, <v>
//! violations` line. The exit code is 0 unless the command line is wrong or a file cannot be read.

use scemi::func::{ArgDir, DpiType, Side, Signature, check_pair, check_signature, parse_sv_decls};
use scemi::rules::FuncRule;

fn read(path: &str) -> String {
    std::fs::read_to_string(path).unwrap_or_else(|e| {
        eprintln!("scemi-lint: cannot read {path}: {e}");
        std::process::exit(2);
    })
}

fn report(who: &str, rule: FuncRule, msg: &str, count: &mut usize) {
    println!("SCEMI VIOLATION {} [{who}] {msg}", rule.id());
    *count += 1;
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut prefix = "svc_".to_string();
    let mut pair: Option<(String, String)> = None;
    let mut files = Vec::new();
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--prefix" if i + 1 < args.len() => {
                prefix = args[i + 1].clone();
                i += 2;
            }
            "--pair" if i + 2 < args.len() => {
                pair = Some((args[i + 1].clone(), args[i + 2].clone()));
                i += 3;
            }
            f if !f.starts_with("--") => {
                files.push(f.to_string());
                i += 1;
            }
            _ => {
                eprintln!("usage: scemi-lint [--prefix P] [--pair HDL.sv HVL.sv] FILE.sv...");
                std::process::exit(2);
            }
        }
    }
    let (mut decls, mut viol) = (0usize, 0usize);
    for f in &files {
        for s in parse_sv_decls(&read(f)) {
            decls += 1;
            for (r, m) in check_signature(&s) {
                report(&s.name, r, &m, &mut viol);
            }
        }
    }
    if let Some((hdl_path, hvl_path)) = pair {
        let hdl = parse_sv_decls(&read(&hdl_path));
        let hvl_all = parse_sv_decls(&read(&hvl_path));
        // the HDL side obeys Table 5.3 as it is; the HVL side has the extra leading chandle (5.6.3.1.3)
        for s in &hdl {
            decls += 1;
            for (r, m) in check_signature(s) {
                report(&s.name, r, &m, &mut viol);
            }
        }
        for s in &hvl_all {
            decls += 1;
            let mut t: Signature = s.clone();
            if t.args.first().is_some_and(|a| a.ty == DpiType::Chandle && a.dir == ArgDir::Input) {
                t.args.remove(0);
            }
            for (r, m) in check_signature(&t) {
                report(&s.name, r, &m, &mut viol);
            }
        }
        // pairs: an HDL import is paired with an HVL export and the other way round
        for h in &hdl {
            if h.name.starts_with(&prefix) {
                // the infrastructure's own functions (registration, poll) are not part of a pair
                continue;
            }
            let want = format!("{prefix}{}", h.name);
            let other_side = if h.side == Side::Import { Side::Export } else { Side::Import };
            match hvl_all.iter().find(|v| v.name == want && v.side == other_side) {
                Some(v) => {
                    for (r, m) in check_pair(h, v, &prefix) {
                        report(&h.name, r, &m, &mut viol);
                    }
                }
                None => match hvl_all.iter().find(|v| v.name.ends_with(&h.name) && v.side == other_side) {
                    Some(v) => {
                        for (r, m) in check_pair(h, v, &prefix) {
                            report(&h.name, r, &m, &mut viol);
                        }
                    }
                    None => report(&h.name, FuncRule::PairName, &format!("no HVL side function `{want}` for the HDL function `{}`", h.name), &mut viol),
                },
            }
        }
    }
    println!("SCEMI LINT: {decls} declarations, {viol} violations");
}
