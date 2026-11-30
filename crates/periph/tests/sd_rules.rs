// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! One negative test per checker rule: every rule has at least one injectable one-step fault (`periph::sd::Fault`) in the host driver or
//! the card model, a clean twin of the same scenario gives no violation, and the faulty run reports the rule of the fault and nothing
//! else (the few cascades that cannot be avoided are listed per fault in `also`).

use periph::sd::fault::Fault;
use periph::sd::host::{Host, HostCfg};
use periph::sd::scripts::{Chain, InitScript, Opts, RwScript};
use periph::sd::{Card, CardCfg, CardTiming, Checker, CheckerCfg, Core, Rig, Rule};
use std::collections::BTreeSet;

/// The scenario a fault is injected into.
#[derive(Clone)]
pub struct Sc {
    pub spi: bool,
    pub bus4: bool,
    pub hc: bool,
    pub crc_on: bool,
    pub bad_crc_cmd: Option<u8>,
    pub scaled: bool,
    pub ncc: Option<u32>,
    pub also: Vec<Rule>,
}

impl Sc {
    fn new() -> Sc {
        Sc { spi: false, bus4: false, hc: false, crc_on: false, bad_crc_cmd: None, scaled: false, ncc: None, also: vec![] }
    }
}

pub fn scenario(f: Fault) -> Sc {
    let mut s = Sc::new();
    if f.is_spi() {
        s.spi = true;
        s.crc_on = true;
    }
    use Fault::*;
    match f {
        HostDatStartSkew | CardDatStartSkew | CardDatEndBit0 | CardDatBadCrc | HostDatEndBit0 | HostDatBadCrc => s.bus4 = true,
        ReadNoData | BusyForever | SpiReadNoToken | SpiBusyForever => s.scaled = true,
        RespToCmd0 => s.ncc = Some(100),
        // the stimulus is a CMD13 with a wrong CRC7: the host rule SD-C3 reports it in every one of these runs
        RespOnBadCrc => {
            s.bad_crc_cmd = Some(13);
            s.also = vec![Rule::CmdCrc7, Rule::CrcErrorBit];
        }
        CrcErrBitMissing => {
            s.bad_crc_cmd = Some(13);
            s.also = vec![Rule::CmdCrc7];
        }
        SpiExecBadCrc => {
            s.bad_crc_cmd = Some(13);
            s.also = vec![Rule::SpiCmdCrc];
        }
        // the host starts its second block while DAT0 is held low by the card: the card's busy signal corrupts the host's data (wired AND)
        WriteWhileBusy => s.also = vec![Rule::DatCrc16, Rule::Contention],
        _ => {}
    }
    s
}

pub fn build(sc: &Sc, fault: Fault) -> Rig {
    let cfg = if sc.hc { CardCfg::sdhc(1 << 20) } else { CardCfg::sdsc() };
    let opts = Opts { spi: sc.spi, bus4: sc.bus4, crc_on: sc.crc_on, v2: sc.hc };
    let init = InitScript::new(opts.clone());
    let mut learned = InitScript::new(opts);
    learned.rca = cfg.rca_first;
    learned.cid = cfg.cid.encode();
    learned.high_capacity = cfg.high_capacity;
    let rw = RwScript::new(&learned, 100, cfg.v2);
    let bad_crc_at = sc.bad_crc_cmd.map(|i| {
        // the number of the first command with this index after the initialisation, found with a clean run
        let mut clean = Sc { bad_crc_cmd: None, ..sc.clone() };
        clean.scaled = false;
        let r = run(Fault::None, &clean);
        r.card.log.iter().enumerate().skip(10).find(|(_, c)| c.0 == i).map(|(n, _)| n as u32).expect("command not found")
    });
    let mut hcfg = HostCfg { bad_crc_at, ..HostCfg::default() };
    if let Some(n) = sc.ncc {
        hcfg.ncc = n;
    }
    let mut ccfg = CheckerCfg { v2: cfg.v2, ..CheckerCfg::default() };
    if sc.scaled {
        // a hang is caught after 100 us instead of 100 / 250 ms: the limits are scaled, the rules are not
        hcfg.data_timeout = 6_000;
        hcfg.busy_timeout = 6_000;
        ccfg.read_timeout_ps = 100_000_000;
        ccfg.write_timeout_ps = 100_000_000;
    }
    let mut host = Host::new(hcfg, Box::new(Chain::new(Box::new(init), Box::new(rw))));
    let mut card = Card::new(Core::new(cfg), CardTiming::default());
    if fault.side() == "host" {
        host.set_fault(fault);
    } else if fault.side() == "card" {
        card.set_fault(fault);
    }
    Rig::new(host, card, Checker::new(ccfg))
}

pub fn rules_of(r: &Rig) -> BTreeSet<Rule> {
    r.violations.iter().map(|v| v.rule).collect()
}

fn run(f: Fault, sc: &Sc) -> Rig {
    let mut r = build(sc, f);
    r.run_to_end(4_000_000_000_000);
    r
}

#[test]
fn every_rule_has_a_fault() {
    for r in Rule::ALL {
        assert!(Fault::ALL.iter().any(|f| f.rule() == Some(*r)), "{} has no injectable fault", r.id());
    }
}

#[test]
fn clean_twins_have_no_violation() {
    let mut seen: Vec<(bool, bool, bool, bool)> = Vec::new();
    for f in Fault::ALL {
        let sc = scenario(*f);
        let key = (sc.spi, sc.bus4, sc.crc_on, sc.scaled);
        if sc.bad_crc_cmd.is_some() || seen.contains(&key) {
            continue;
        }
        seen.push(key);
        let r = run(Fault::None, &sc);
        assert!(r.host.finished, "{}: the clean twin did not finish", f.name());
        let v: Vec<String> = r.violations.iter().take(5).map(|v| v.to_string()).collect();
        assert!(r.violations.is_empty(), "clean twin of {}: {v:#?}", f.name());
        assert!(r.host.problems().is_empty(), "clean twin of {}: {:?}", f.name(), r.host.problems());
    }
}

#[test]
fn every_fault_is_caught_by_its_rule_and_only_that_rule() {
    let mut bad = Vec::new();
    for f in Fault::ALL {
        let sc = scenario(*f);
        let r = run(*f, &sc);
        let got = rules_of(&r);
        let want = f.rule().unwrap();
        let extra: Vec<Rule> = got.iter().copied().filter(|g| *g != want && !sc.also.contains(g)).collect();
        if !got.contains(&want) || !extra.is_empty() {
            bad.push(format!("{} ({}): want {} got {:?}", f.name(), f.side(), want.id(), got.iter().map(|g| g.id()).collect::<Vec<_>>()));
        }
    }
    assert!(bad.is_empty(), "faults not caught exactly:\n{}", bad.join("\n"));
}

/// `SD_SHOW=<fault name> cargo test --test sd_rules show -- --ignored --nocapture`: print the violations of one fault run.
#[test]
#[ignore]
fn show() {
    let Ok(name) = std::env::var("SD_SHOW") else { return };
    let f = Fault::parse(&name).expect("fault name");
    let sc = scenario(f);
    let r = run(f, &sc);
    for v in r.violations.iter().take(40) {
        println!("{v}");
    }
    println!("host finished {} problems {:?}", r.host.finished, r.host.problems());
    for (i, o) in r.host.outcomes.iter().enumerate() {
        println!("{i}: CMD{} timeout {} arg {:08x} spi {:02x?} data {} wr {:02x?}", o.idx, o.timeout, o.arg, o.spi, o.data.len(), o.wr_status);
    }
}
