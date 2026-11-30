// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The SD catalogue gate: `docs/ref/sd/rules.md` lists exactly the rules of `periph::sd::Rule` (ID, name, source, text) and
//! `docs/ref/sd/commands.md` is the command table `periph::sd::cmds::CMDS` plus the state transition table.
//! `PERIPH_WRITE_CATALOGUE=1 cargo test -p periph --test sd_catalogue` regenerates both files (review the diff).

use periph::sd::Rule;
use periph::sd::cmds::{CMDS, Resp, SpiResp, State, next_state};

fn rules_md() -> String {
    let mut s = String::from(
        "<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. -->\n# SD card rule catalogue\n\nGenerated from `periph::sd::Rule` by `crates/periph/tests/sd_catalogue.rs` (`PERIPH_WRITE_CATALOGUE=1`); the test fails if this file and the enum disagree.\n`SD-PM` is the SanDisk Secure Digital Card Product Manual rev. 1.9 (2003-12); `defined here` is explained in [README.md](README.md). Every rule has a negative test (`tests/sd_rules.rs`).\n",
    );
    for (title, intro, spi) in [
        ("SD bus mode", "Rules `SD-*`: the CMD line, the DAT lines, the clock (`periph::sd::Checker`).", false),
        ("SPI mode", "Rules `SDP-*`: the byte oriented SPI protocol (CS = DAT3, DI = CMD, DO = DAT0).", true),
    ] {
        s.push_str(&format!("\n## {title}\n\n{intro}\n\n| ID | Name | Source | Rule |\n|----|------|--------|------|\n"));
        for r in Rule::ALL.iter().filter(|r| r.is_spi() == spi) {
            s.push_str(&format!("| {} | {:?} | {} | {} |\n", r.id(), r, r.cite(), r.text()));
        }
    }
    s
}

fn resp(r: Resp) -> &'static str {
    match r {
        Resp::None => "-",
        Resp::R1 => "R1",
        Resp::R1b => "R1b",
        Resp::R2 => "R2",
        Resp::R3 => "R3",
        Resp::R6 => "R6",
        Resp::R7 => "R7",
    }
}

fn spi_resp(r: Option<SpiResp>) -> &'static str {
    match r {
        None => "not in SPI mode",
        Some(SpiResp::R1) => "R1",
        Some(SpiResp::R1b) => "R1b",
        Some(SpiResp::R2) => "R2",
        Some(SpiResp::R3) => "R3",
        Some(SpiResp::R7) => "R7",
    }
}

fn commands_md() -> String {
    let mut s = String::from(
        "<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. -->\n# SD commands and card state transitions\n\nGenerated from `periph::sd::cmds::CMDS` and `next_state` by `crates/periph/tests/sd_catalogue.rs` (`PERIPH_WRITE_CATALOGUE=1`).\nThe rows are transcribed from SD-PM Tables 4-3 to 4-10, 5-2 and 5-3; `ext` rows are not in the manual (defined here).\nReserved indices are not listed: a command that is not in the table is not defined and is illegal (SD-PM 4.7.1). `impl` = the card model\nimplements the command (`no`: listed in the manual without a usable definition, answered as an illegal command).\n\n| CMD | Name | Type | Argument | SD resp | SPI resp | Class | impl | ext | Source |\n|-----|------|------|----------|---------|----------|-------|------|-----|--------|\n",
    );
    for d in CMDS {
        let n = if d.app { format!("ACMD{}", d.idx) } else { format!("CMD{}", d.idx) };
        let class = if d.class < 0 { "-".to_string() } else { d.class.to_string() };
        s.push_str(&format!(
            "| {} | {} | {} | {} | {} | {} | {} | {} | {} | {} |\n",
            n,
            d.name,
            d.kind,
            d.arg,
            resp(d.resp),
            spi_resp(d.spi),
            class,
            if d.supported { "yes" } else { "no" },
            if d.ext { "ext" } else { "" },
            d.cite
        ));
    }
    s.push_str("\n## State transition table (SD-PM Table 4-11, SD bus mode)\n\nThe state a command that is legal in the column's state leads to; `-` = the command is illegal in that state (no response, ILLEGAL_COMMAND set).\nCMD7 is listed twice: the card is addressed (its RCA in the argument) or not. ACMD41's result (ready, still busy, voltage range not compatible) is decided by the card.\n\n| Command |");
    for st in State::ALL {
        s.push_str(&format!(" {st:?} |"));
    }
    s.push_str("\n|---------|");
    for _ in State::ALL {
        s.push_str("------|");
    }
    s.push('\n');
    let mut rows: Vec<(String, u8, bool, bool)> = Vec::new();
    for d in CMDS {
        if d.idx == 7 {
            continue;
        }
        let n = if d.app { format!("ACMD{}", d.idx) } else { format!("CMD{}", d.idx) };
        if !d.supported && d.idx != 42 {
            continue;
        }
        rows.push((n, d.idx, d.app, false));
    }
    rows.push(("CMD7 (card addressed)".into(), 7, false, true));
    rows.push(("CMD7 (card not addressed)".into(), 7, false, false));
    rows.sort_by_key(|r| (r.2, r.1, !r.3));
    for (n, idx, app, addr) in rows {
        s.push_str(&format!("| {n} |"));
        for st in State::ALL {
            match next_state(idx, app, st, addr) {
                Some(t) => s.push_str(&format!(" {t:?} |")),
                None => s.push_str(" - |"),
            }
        }
        s.push('\n');
    }
    s
}

fn check(path: &str, want: String) {
    let full = format!("{}/../../docs/ref/sd/{path}", env!("CARGO_MANIFEST_DIR"));
    if std::env::var_os("PERIPH_WRITE_CATALOGUE").is_some() {
        std::fs::create_dir_all(format!("{}/../../docs/ref/sd", env!("CARGO_MANIFEST_DIR"))).unwrap();
        std::fs::write(&full, &want).expect("write docs/ref/sd");
    }
    let have = std::fs::read_to_string(&full).unwrap_or_else(|_| panic!("docs/ref/sd/{path} (run with PERIPH_WRITE_CATALOGUE=1)"));
    assert_eq!(have, want, "docs/ref/sd/{path} is out of date");
}

#[test]
fn catalogue_matches_the_rule_enum() {
    check("rules.md", rules_md());
    let mut ids: Vec<&str> = Rule::ALL.iter().map(|r| r.id()).collect();
    for r in Rule::ALL {
        assert!(!r.cite().is_empty() && !r.text().is_empty());
    }
    let n = ids.len();
    ids.sort_unstable();
    ids.dedup();
    assert_eq!(ids.len(), n, "duplicate rule ids");
    eprintln!("sd catalogue: {n} rules");
}

#[test]
fn command_table_matches_the_document_rows() {
    check("commands.md", commands_md());
    // a few rows of the manual that every reader checks first
    let find = |i: u8, app: bool| CMDS.iter().find(|d| d.idx == i && d.app == app && !d.ext).unwrap();
    assert_eq!(find(2, false).resp, Resp::R2);
    assert_eq!(find(3, false).resp, Resp::R6);
    assert_eq!(find(12, false).resp, Resp::R1b);
    assert_eq!(find(38, false).resp, Resp::R1b);
    assert_eq!(find(41, true).resp, Resp::R3);
    assert_eq!(find(41, true).spi, Some(SpiResp::R1));
    assert_eq!(find(13, false).spi, Some(SpiResp::R2));
    assert_eq!(find(2, false).spi, None);
    // Table 4-11 spot checks
    assert_eq!(next_state(7, false, State::Stby, true), Some(State::Tran));
    assert_eq!(next_state(7, false, State::Prg, false), Some(State::Dis));
    assert_eq!(next_state(7, false, State::Dis, true), Some(State::Prg));
    assert_eq!(next_state(12, false, State::Rcv, false), Some(State::Prg));
    assert_eq!(next_state(24, false, State::Tran, false), Some(State::Rcv));
    assert_eq!(next_state(24, false, State::Stby, false), None);
    assert_eq!(next_state(9, false, State::Tran, false), None, "CMD9 in the transfer state is the manual's own example of an illegal command");
    assert_eq!(next_state(0, false, State::Ina, false), None);
    assert_eq!(next_state(0, false, State::Prg, false), Some(State::Idle));
}
