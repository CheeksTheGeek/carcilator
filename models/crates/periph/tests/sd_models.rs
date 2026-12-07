// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! SD card model tests: the card, the host driver and the checker on one bus. Initialisation and data transfers in SD bus mode (1 and 4
//! bit) and in SPI mode, for the layer 1.01 card of the manual and the layer 2.00 high-capacity card; the logical card's error
//! reporting; the FAT reader through the whole stack.

use periph::sd::cmds::State;
use periph::sd::fat;
use periph::sd::host::{Host, HostCfg, Script};
use periph::sd::scripts::{Chain, FatReader, InitScript, Opts, RwScript};
use periph::sd::{Card, CardCfg, CardTiming, Checker, CheckerCfg, Core, Rig};

pub fn rig(card: CardCfg, script: Box<dyn Script>, hcfg: HostCfg) -> Rig {
    let host = Host::new(hcfg, script);
    let v2 = card.v2;
    let card = Card::new(Core::new(card), CardTiming::default());
    Rig::new(host, card, Checker::new(CheckerCfg { v2, ..CheckerCfg::default() }))
}

fn run(r: &mut Rig) {
    assert!(r.run_to_end(4_000_000_000_000), "the script did not finish (t = {} ps, outcomes {})", r.t, r.host.outcomes.len());
    let v: Vec<String> = r.violations.iter().take(8).map(|v| v.to_string()).collect();
    assert!(r.violations.is_empty(), "checker violations ({}): {v:#?}", r.violations.len());
}

/// Init, then the read / write test; the RW script is told what init will learn (RCA of the card config, CID).
fn init_rw(cfg: CardCfg, opts: Opts, base: u32) -> Rig {
    let init = InitScript::new(opts.clone());
    let mut learned = InitScript::new(opts.clone());
    learned.rca = cfg.rca_first;
    learned.cid = cfg.cid.encode();
    learned.high_capacity = cfg.high_capacity;
    let rw = RwScript::new(&learned, base, cfg.v2);
    let mut r = rig(cfg, Box::new(Chain::new(Box::new(init), Box::new(rw))), HostCfg::default());
    run(&mut r);
    r
}

fn dump(r: &Rig) -> String {
    r.host
        .outcomes
        .iter()
        .enumerate()
        .map(|(i, o)| format!("{i}: CMD{} timeout {} arg {:08x} spi {:02x?} data {} wr {:02x?}", o.idx, o.timeout, o.arg, o.spi, o.data.len(), o.wr_status))
        .collect::<Vec<_>>()
        .join("\n")
}

#[test]
fn init_sd_bus_v1() {
    let init = InitScript::new(Opts::default());
    let mut r = rig(CardCfg::sdsc(), Box::new(init), HostCfg::default());
    run(&mut r);
    assert!(!r.host.outcomes.last().unwrap().timeout);
    assert_eq!(r.card.core.st, State::Tran);
    assert_ne!(r.card.core.rca, 0);
    assert!(r.card.core.is_ready());
    let cmds: Vec<u8> = r.card.log.iter().map(|c| c.0).collect();
    assert_eq!(&cmds[..5], &[0, 55, 41, 55, 41]);
    assert!(cmds.contains(&7) && cmds.contains(&9));
    assert!(r.host.problems().is_empty());
}

#[test]
fn rw_sd_bus_1bit_and_4bit() {
    for bus4 in [false, true] {
        let r = init_rw(CardCfg::sdsc(), Opts { bus4, ..Opts::default() }, 100);
        assert!(r.host.problems().is_empty(), "bus4 = {bus4}: {:?}\n{}", r.host.problems(), dump(&r));
        assert_eq!(r.card.core.bus4, bus4);
    }
}

#[test]
fn rw_spi_mode() {
    for crc_on in [false, true] {
        let r = init_rw(CardCfg::sdsc(), Opts { spi: true, crc_on, ..Opts::default() }, 100);
        assert!(r.host.problems().is_empty(), "crc_on = {crc_on}: {:?}\n{}", r.host.problems(), dump(&r));
        assert_eq!(r.card.core.crc_on, crc_on);
    }
}

#[test]
fn rw_high_capacity_sd_and_spi() {
    for spi in [false, true] {
        let r = init_rw(CardCfg::sdhc(1 << 20), Opts { spi, v2: true, bus4: !spi, ..Opts::default() }, 4000);
        assert!(r.host.problems().is_empty(), "spi = {spi}: {:?}\n{}", r.host.problems(), dump(&r));
        assert!(r.card.core.ccs, "spi = {spi}\n{}", dump(&r));
    }
}

fn fat_run(kind: fat::Kind, blocks: u32, spi: bool, hc: bool) {
    let files = vec![
        fat::File { name: "HELLO.TXT".into(), data: fat::pattern(1, 3000) },
        fat::File { name: "DATA.BIN".into(), data: fat::pattern(7, 9000) },
    ];
    let img = fat::build(kind, blocks, &files);
    let mut cfg = if hc { CardCfg::sdhc(blocks.next_multiple_of(1024)) } else { CardCfg::sdsc() };
    cfg.blocks = blocks.next_multiple_of(if hc { 1024 } else { 4 });
    let mut core = Core::new(cfg.clone());
    core.load_image(&img);
    let init = InitScript::new(Opts { spi, v2: hc, bus4: !spi, ..Opts::default() });
    let fr = FatReader::new(hc, "DATA.BIN", files[1].data.clone());
    let host = Host::new(HostCfg::default(), Box::new(Chain::new(Box::new(init), Box::new(fr))));
    let mut r = Rig::new(host, Card::new(core, CardTiming::default()), Checker::new(CheckerCfg { v2: hc, ..CheckerCfg::default() }));
    run(&mut r);
    assert!(r.host.problems().is_empty(), "{:?}\n{}", r.host.problems(), dump(&r));
}

#[test]
fn fat16_file_read_all_modes() {
    fat_run(fat::Kind::Fat16, 20480, false, false);
    fat_run(fat::Kind::Fat16, 20480, true, false);
}

#[test]
fn fat32_file_read_all_modes() {
    fat_run(fat::Kind::Fat32, 69632, false, true);
    fat_run(fat::Kind::Fat32, 69632, true, true);
}

/// The Carcilator foreign modules evaluate the models on every input change and at least every wake edge (1 ns): the same scenarios on a
/// bench that evaluates only at multiples of 1 ns end with the same outcomes and a clean checker (the time contract of `periph-carc`).
#[test]
fn cadence_independence_and_scenarios() {
    use periph::sd::fault::Fault;
    use periph::sd::scenario::{Sc, build};
    let mut cases = Vec::new();
    for (spi, bus4, hc, fat) in [(false, false, false, 0), (false, true, false, 0), (true, false, false, 0), (false, true, true, 0), (true, false, true, 0), (false, true, false, 16), (true, false, true, 32)] {
        cases.push(Sc { spi, bus4, hc, crc_on: spi, fat, ..Sc::new() });
    }
    for sc in cases {
        let mut ends = Vec::new();
        for q in [0u64, 1000] {
            let mut r = build(&sc, Fault::None);
            r.quantum = q;
            assert!(r.run_to_end(4_000_000_000_000), "no end: spi {} bus4 {} hc {} fat {} q {q}", sc.spi, sc.bus4, sc.hc, sc.fat);
            assert!(r.violations.is_empty(), "violations {:?}", r.violations.iter().take(4).map(|v| v.to_string()).collect::<Vec<_>>());
            assert!(r.host.problems().is_empty(), "{:?}", r.host.problems());
            ends.push((r.host.outcomes.len(), r.t));
            eprintln!("spi {} bus4 {} hc {} fat {} q {q}: outcomes {} t {} ps", sc.spi, sc.bus4, sc.hc, sc.fat, r.host.outcomes.len(), r.t);
        }
        assert_eq!(ends[0].0, ends[1].0);
    }
}
