// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Defects of the channel on the clock, track and Valid pins of the Advanced Package (UCIe 4.0 4.3.4 .. 4.3.7, 4.5.3.3.3, 4.5.3.3.4): shared by the link harness, the Carcilator
//! environment and the checker (which applies the same declared defects to judge what a Receiver saw).

use crate::pins::{Dir, Level};

/// A clock, track or Valid pin of the Advanced Package.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum PinId {
    Ckp,
    Ckn,
    Rdck,
    Trk,
    Vld,
    Rdvld,
    /// Sideband pins of the Advanced Package (4.5.3.2): DATASB, CKSB, DATASBRD, CKSBRD (stuck levels only).
    Sbd,
    Sbck,
    Sbdrd,
    Sbckrd,
}

impl PinId {
    pub fn parse(s: &str) -> Option<PinId> {
        Some(match s {
            "ckp" => PinId::Ckp,
            "ckn" => PinId::Ckn,
            "rdck" => PinId::Rdck,
            "trk" => PinId::Trk,
            "vld" => PinId::Vld,
            "rdvld" => PinId::Rdvld,
            "sbd" => PinId::Sbd,
            "sbck" => PinId::Sbck,
            "sbdrd" => PinId::Sbdrd,
            "sbckrd" => PinId::Sbckrd,
            _ => return None,
        })
    }

    pub fn get(self, d: &Dir) -> Level {
        match self {
            PinId::Ckp => d.ckp,
            PinId::Ckn => d.ckn,
            PinId::Rdck => d.rdck,
            PinId::Trk => d.trk,
            PinId::Vld => d.vld,
            PinId::Rdvld => d.rdvld,
            PinId::Sbd => d.sb_d,
            PinId::Sbck => d.sb_ck,
            PinId::Sbdrd => d.sb_drd,
            PinId::Sbckrd => d.sb_ckrd,
        }
    }

    pub fn set(self, d: &mut Dir, l: Level) {
        match self {
            PinId::Ckp => d.ckp = l,
            PinId::Ckn => d.ckn = l,
            PinId::Rdck => d.rdck = l,
            PinId::Trk => d.trk = l,
            PinId::Vld => d.vld = l,
            PinId::Rdvld => d.rdvld = l,
            PinId::Sbd => d.sb_d = l,
            PinId::Sbck => d.sb_ck = l,
            PinId::Sbdrd => d.sb_drd = l,
            PinId::Sbckrd => d.sb_ckrd = l,
        }
    }
}

/// Defects of one direction of the channel: pins stuck at a level (an electrical open or a short to a rail) and pins shorted together (the level of the group is the one a
/// driver forces: the first known level among the shorted pins).
#[derive(Clone, Debug, Default)]
pub struct PinDefects {
    pub stuck: Vec<(PinId, Level)>,
    pub short: Vec<PinId>,
}

impl PinDefects {
    pub fn is_empty(&self) -> bool {
        self.stuck.is_empty() && self.short.is_empty()
    }

    /// The pins the Receiver sees for the Transmitter pins `d`.
    pub fn apply(&self, d: &mut Dir) {
        if self.short.len() > 1 {
            let lv = self.short.iter().map(|p| p.get(d)).find(|l| l.known()).unwrap_or(Level::Z);
            for p in &self.short {
                p.set(d, lv);
            }
        }
        for &(p, l) in &self.stuck {
            p.set(d, l);
        }
    }

    /// Parse `ckp:lo,trk:hi,short=ckp+ckn+rdck+trk` (the plusarg of the Carcilator environment).
    pub fn parse(s: &str) -> PinDefects {
        let mut o = PinDefects::default();
        for item in s.split(',').filter(|x| !x.is_empty()) {
            if let Some(g) = item.strip_prefix("short=") {
                // (the sideband pins take stuck defects only: they carry words of two kinds, a short between them has no defined outcome)
                o.short = g.split('+').filter_map(PinId::parse).filter(|p| !matches!(p, PinId::Sbd | PinId::Sbck | PinId::Sbdrd | PinId::Sbckrd)).collect();
            } else if let Some((p, l)) = item.split_once(':')
                && let Some(p) = PinId::parse(p)
            {
                o.stuck.push((p, if l == "hi" { Level::Hi } else { Level::Lo }));
            }
        }
        o
    }
}
