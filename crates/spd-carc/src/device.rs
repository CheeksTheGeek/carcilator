// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! [`SpdDevice`]: the SPD memory as a foreign module.
//!
//! Ports: inputs `wake`, `scl`, `sda` (the resolved bus); outputs `scl_lo`, `sda_lo`. Parameters: `KIND` (0 CAMM2, 1 SOCAMM2, 2 solder down: the
//! reference image), `ADDR` (7-bit address, default 0x50), `PROTECT` (block-protect mask, default 0x1FF = blocks 0~8), `TWC_PS` (write cycle),
//! `SDA_DELAY_PS`, `WAKE_PS`, `TIME_UNIT_FS`. Plusargs: `+SPD_IMAGE=<file>` (1024 raw bytes, or hex text, one byte per token) replaces the
//! image; `+SPD_FAULT=<rule id>` loads the image that breaks exactly that rule (`spd::negative`); `+SPD_PROTECT=<mask>` (decimal or 0x) overrides
//! `PROTECT`; `+SPD_KIND=<n>` overrides `KIND`; `+SPD_DEVFAULT=glitch:<addr>` makes the byte at `addr` read with bit 0 inverted on every
//! second read (a device defect only the host's two-pattern read comparison can see).

use carcilator_rt::foreign::{Foreign, Init, Io};
use periph::Ps;
use periph::i2c::controller::Bus;
use periph::i2c::target::Target;
use periph_carc::common::{TimeBase, bit, idx_in, idx_out, param};
use spd::hub::{SpdHub, target};
use spd::part::reference;
use spd::{IMAGE_LEN, ModuleKind, Rule, negative};

pub fn kind_of(k: i64) -> ModuleKind {
    match k {
        0 => ModuleKind::Camm2,
        1 => ModuleKind::Socamm2,
        2 => ModuleKind::SolderDown,
        _ => panic!("spd: KIND {k} (want 0 CAMM2, 1 SOCAMM2, 2 solder down)"),
    }
}

/// Parse `0x..` or decimal.
pub fn parse_num(s: &str) -> Option<u64> {
    match s.strip_prefix("0x").or_else(|| s.strip_prefix("0X")) {
        Some(h) => u64::from_str_radix(h, 16).ok(),
        None => s.parse().ok(),
    }
}

/// An image file: 1024 raw bytes, or text of hex bytes (whitespace separated, `//` comments allowed).
pub fn load_image(path: &str) -> Result<[u8; IMAGE_LEN], String> {
    let raw = std::fs::read(path).map_err(|e| format!("{path}: {e}"))?;
    let bytes: Vec<u8> = if raw.len() == IMAGE_LEN {
        raw
    } else {
        let text = String::from_utf8(raw).map_err(|_| format!("{path}: neither 1024 raw bytes nor hex text"))?;
        let mut v = Vec::new();
        for line in text.lines() {
            let line = line.split("//").next().unwrap_or("");
            for tok in line.split_whitespace() {
                v.push(u8::from_str_radix(tok, 16).map_err(|_| format!("{path}: bad hex byte `{tok}`"))?);
            }
        }
        v
    };
    bytes.try_into().map_err(|v: Vec<u8>| format!("{path}: {} bytes, want {IMAGE_LEN}", v.len()))
}

pub struct SpdDevice {
    t: Target<SpdHub>,
    tb: TimeBase,
    wake: usize,
    scl: usize,
    sda: usize,
    o_scl: usize,
    o_sda: usize,
    banner: Option<String>,
}

impl Foreign for SpdDevice {
    const CLOCKED: bool = false;

    fn new(init: &Init<'_>) -> Self {
        let kind = kind_of(init.plusarg("SPD_KIND=").and_then(parse_num).map_or(param(init, "KIND", 0), |v| v as i64));
        let (img, what) = if let Some(p) = init.plusarg("SPD_IMAGE=") {
            (load_image(p).unwrap_or_else(|e| panic!("spd_dev {}: {e}", init.instance)), format!("file {p}"))
        } else if let Some(id) = init.plusarg("SPD_FAULT=") {
            let rule = Rule::from_id(id).unwrap_or_else(|| panic!("spd_dev {}: +SPD_FAULT={id}: no such rule", init.instance));
            let img = negative(rule, kind).unwrap_or_else(|| panic!("spd_dev {}: +SPD_FAULT={id} has no negative on {kind:?}", init.instance));
            (img, format!("fault {id}"))
        } else {
            (reference(kind).to_bytes(), "reference".to_string())
        };
        let protect = init.plusarg("SPD_PROTECT=").and_then(parse_num).map_or(param(init, "PROTECT", 0x1FF) as u16, |v| v as u16);
        let addr = param(init, "ADDR", 0x50) as u8;
        let mut t = target(&img, protect, addr);
        t.cfg.sda_delay = param(init, "SDA_DELAY_PS", 0) as Ps;
        t.beh.eeprom.twc = param(init, "TWC_PS", 200_000_000) as Ps;
        if let Some(g) = init.plusarg("SPD_DEVFAULT=") {
            let a = g.strip_prefix("glitch:").and_then(parse_num).unwrap_or_else(|| panic!("spd_dev {}: +SPD_DEVFAULT={g} (want glitch:<addr>)", init.instance));
            t.beh.glitch = Some(a as usize);
        }
        SpdDevice {
            t,
            tb: TimeBase::new(init),
            wake: idx_in(init, "wake"),
            scl: idx_in(init, "scl"),
            sda: idx_in(init, "sda"),
            o_scl: idx_out(init, "scl_lo"),
            o_sda: idx_out(init, "sda_lo"),
            banner: Some(format!("SPD DEVICE [{}] kind={kind:?} addr={addr:#04x} image={what} protect={protect:#06x}\n", init.instance)),
        }
    }

    fn reset(&mut self, io: &mut Io<'_>) {
        io.set_output(self.o_scl, 0);
        io.set_output(self.o_sda, 0);
    }

    fn eval(&mut self, io: &mut Io<'_>) {
        if let Some(b) = self.banner.take() {
            io.print(&b);
        }
        let w = bit(io, self.wake, false);
        self.tb.guard(io, "SPD device", w);
        let t = self.tb.ps(io);
        let bus = Bus { scl: bit(io, self.scl, true), sda: bit(io, self.sda, true) };
        let d = self.t.eval(t, bus);
        io.set_output(self.o_scl, u64::from(d.scl_lo));
        io.set_output(self.o_sda, u64::from(d.sda_lo));
    }
}
