// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The scenario a fault is injected into (and the clean twins of the negative tests, and the end-to-end runs of `tools/periph`): which
//! mode, bus width and card type, and the host / card / checker configuration built from it. `tests/sd_rules.rs` and the Carcilator
//! foreign modules (`periph-carc`, `+SD_FAULT=<name>`) use the same scenario, so a unit-test negative and its end-to-end run are the
//! same fault in the same traffic.

use super::fat;
use super::fault::Fault;
use super::host::{Host, HostCfg};
use super::scripts::{Chain, FatReader, InitScript, Opts, RwScript};
use super::{Card, CardCfg, CardTiming, Checker, CheckerCfg, Core, Rig, Rule};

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
    /// Replace the read / write test by reading a file from a generated FAT image of this kind (0 none, 16, 32).
    pub fat: u32,
    pub also: Vec<Rule>,
}

impl Default for Sc {
    fn default() -> Sc {
        Sc::new()
    }
}

impl Sc {
    pub fn new() -> Sc {
        Sc { spi: false, bus4: false, hc: false, crc_on: false, bad_crc_cmd: None, scaled: false, ncc: None, fat: 0, also: vec![] }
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
    let (host, card, ccfg) = parts(sc, fault);
    Rig::new(host, card, Checker::new(ccfg))
}

/// The file the FAT scenarios read.
pub const FAT_FILE: &str = "DATA.BIN";

fn fat_file() -> (String, Vec<u8>) {
    (FAT_FILE.into(), fat::pattern(7, 9000))
}

/// Run a scenario to the end of the host script.
pub fn run(f: Fault, sc: &Sc) -> Rig {
    let mut r = build(sc, f);
    r.run_to_end(4_000_000_000_000);
    r
}

/// The host, the card and the checker configuration of a scenario.
pub fn parts(sc: &Sc, fault: Fault) -> (Host, Card, CheckerCfg) {
    let (blocks, kind) = match sc.fat {
        16 => (20480u32, Some(fat::Kind::Fat16)),
        32 => (69632, Some(fat::Kind::Fat32)),
        _ => (0, None),
    };
    let mut cfg = if sc.hc { CardCfg::sdhc(if kind.is_some() { blocks.next_multiple_of(1024) } else { 1 << 20 }) } else { CardCfg::sdsc() };
    if kind.is_some() {
        cfg.blocks = blocks.next_multiple_of(if sc.hc { 1024 } else { 4 });
    }
    let opts = Opts { spi: sc.spi, bus4: sc.bus4, crc_on: sc.crc_on, v2: sc.hc };
    let init = InitScript::new(opts.clone());
    let mut learned = InitScript::new(opts);
    learned.rca = cfg.rca_first;
    learned.cid = cfg.cid.encode();
    learned.high_capacity = cfg.high_capacity;
    let mut core = Core::new(cfg.clone());
    let second: Box<dyn super::host::Script> = if let Some(kind) = kind {
        let (name, data) = fat_file();
        let files = vec![fat::File { name: "HELLO.TXT".into(), data: fat::pattern(1, 3000) }, fat::File { name, data: data.clone() }];
        core.load_image(&fat::build(kind, blocks, &files));
        Box::new(FatReader::new(cfg.high_capacity, FAT_FILE, data))
    } else {
        Box::new(RwScript::new(&learned, 100, cfg.v2))
    };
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
    let mut host = Host::new(hcfg, Box::new(Chain::new(Box::new(init), second)));
    let mut card = Card::new(core, CardTiming::default());
    if fault.side() == "host" {
        host.set_fault(fault);
    } else if fault.side() == "card" {
        card.set_fault(fault);
    }
    (host, card, ccfg)
}

