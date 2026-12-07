// SPDX-License-Identifier: GPL-3.0-or-later
//! A Retimer in Forwarding mode (PCI Express Base 6.0 4.3.6): the Ordered Set modification rules of 4.3.6.7 (pp.577-579) as a function on the logical
//! training set ([`forward_ts`]) and on the wire symbols of a 128b/130b TS1 ([`forward_wire_128`]), the SKP Ordered Set length rule ([`skp_len_after`]),
//! and a checker of what a forwarder did ([`check_ts`], rules `PHY-RTF-01..11`).
//!
//! Forwarding mode forwards everything unmodified except the fields the specification lists; Execution mode (the Retimer's Pseudo Ports acting as Ports:
//! `Cfg::pseudo_port`, `train.rs`) is what runs Recovery.Equalization, so in this model the Equalization Control 10b / 11b training sets (requests and their
//! reflection) are forwarded unmodified (defined here: 4.3.6.7 lists the Pre-Cursor / Cursor / Post-Cursor fields without naming the Equalization Control
//! value; they carry the transmitter setting when EC = 00b and a request / reflection when EC = 10b / 11b). With EC = 01b symbols 7 and 8 are FS / LF and
//! symbol 9 the post-cursor. TS0 (64.0 GT/s, `TsKind::Ts0`) is forwarded unmodified except for the rules that apply to every training set.
//!
//! Not modelled: Control SKP Ordered Set parity (First / Second Retimer Data Parity, needs the per-lane received parity of the Data Blocks), DC Balance
//! (the lane codec's), the Selectable De-emphasis value beyond an overwrite, 8b/10b decode error replacement (4.3.6.9), Enter Compliance rules.

use super::enc8::{k as k8, Decoder, Encoder, Rx as Dx};
use super::train::{adv_max, speeds_bits, Coef, RateIx, CTL_LOOPBACK, CTL_RETIMER_PRESENT, CTL_TWO_RETIMERS};
use super::tsx::{TsKind, TsMsg};

/// The direction a training set is forwarded in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Dir {
    /// From the Downstream Port side towards the Upstream Port ("Downstream direction").
    Down,
    /// From the Upstream Port side towards the Downstream Port.
    Up,
}

impl Dir {
    fn ix(self) -> usize {
        self as usize
    }
}

/// The datasheet of a Retimer as far as Forwarding mode needs it.
#[derive(Clone, Debug)]
pub struct FwdCfg {
    /// Highest data rate (the Retimer determines it once, after fundamental reset: 4.3.6.7 "The Data Rate Identifier").
    pub max_rate: RateIx,
    pub flit: bool,
    /// FS / LF the Retimer advertises in the TS1 it forwards (implementation specific values).
    pub fs: u8,
    pub lf: u8,
    /// The setting of the Transmitter of the Pseudo Port that sends in each direction (index [`Dir`]): the preset in use and the coefficients.
    pub preset: [u8; 2],
    pub coef: [Coef; 2],
    /// Enhanced Link Behavior Control capabilities (32.0 GT/s and above): Modified TS1/TS2, no equalization, Equalization Bypass to Highest NRZ Rate.
    pub modified_ts: bool,
    pub no_eq: bool,
    pub eq_bypass: bool,
    /// Follower Loopback in Execution mode is supported: the Loopback bit(s) are cleared in forwarded training sets.
    pub follower_loopback: bool,
}

impl FwdCfg {
    pub fn new(max_rate: RateIx, flit: bool) -> FwdCfg {
        let c = Coef { pre: 0, pre2: 0, cur: 24, post: 0 };
        FwdCfg { max_rate, flit, fs: 24, lf: 8, preset: [4, 4], coef: [c, c], modified_ts: false, no_eq: false, eq_bypass: false, follower_loopback: true }
    }
}

/// Table 4-25 symbol 4 bit 0.
const RID_FLIT: u8 = 0x01;
/// Training Control bits 7:6: Enhanced Link Behavior Control.
const CTL_ELBC: u8 = 0xC0;

/// The Retimer's rewrite of one training set (4.3.6.7) at data rate `rate`, forwarded in direction `dir`.
pub fn forward_ts(rx: &TsMsg, c: &FwdCfg, dir: Dir, rate: RateIx) -> TsMsg {
    let mut t = *rx;
    let d = dir.ix();
    // the Data Rate Identifier: the Supported Link Speeds are what was received and the Retimer supports; Flit Mode only if the Retimer supports it
    // (by rate, not bit by bit: the Supported Link Speeds code of 64.0 GT/s, 10111b, does not contain the 16.0 GT/s bit that the code of a 16.0 GT/s Port has)
    t.rate_id = (rx.rate_id & !0x3E) | (speeds_bits(adv_max(rx.rate_id).min(c.max_rate)) << 1);
    if !c.flit {
        t.rate_id &= !RID_FLIT;
    }
    if rate == 0 && rx.kind == TsKind::Ts2 {
        // 2.5 GT/s: Retimer Present in every forwarded OS with the bit (TS2); Two Retimers Present when one was seen and the Retimer supports 16.0 GT/s
        t.ctl |= CTL_RETIMER_PRESENT;
        if c.max_rate >= 3 && rx.ctl & CTL_RETIMER_PRESENT != 0 {
            t.ctl |= CTL_TWO_RETIMERS;
        }
    }
    if c.follower_loopback && matches!(rx.kind, TsKind::Ts1 | TsKind::Ts2) {
        t.ctl &= !CTL_LOOPBACK;
    }
    if rate == 0 && c.max_rate >= 4 {
        // Enhanced Link Behavior Control: what the Retimer supports and what was received
        let got = rx.ctl & CTL_ELBC;
        let ok = (got == 0xC0 && c.modified_ts) || (got == 0x80 && c.no_eq) || (got == 0x40 && c.eq_bypass);
        t.ctl = (t.ctl & !CTL_ELBC) | if ok { got } else { 0 };
    }
    if rx.kind == TsKind::Ts1 && rate >= 2 {
        match rx.ec & 3 {
            0 => {
                t.preset = c.preset[d];
                t.pre = c.coef[d].pre;
                t.pre2 = c.coef[d].pre2;
                t.cur = c.coef[d].cur;
                t.post = c.coef[d].post;
            }
            1 => {
                t.fs = c.fs;
                t.lf = c.lf;
                t.preset = c.preset[d];
                t.post = c.coef[d].post;
            }
            _ => {}
        }
    }
    t
}

/// The even parity bit of a 128b/130b TS1 (Table 4-25): symbols 6, 7, 8 and bits 6:0 of symbol 9 (the wire value, before scrambling).
pub fn parity_128(s: &[u8; 16]) -> bool {
    (s[6].count_ones() + s[7].count_ones() + s[8].count_ones() + (s[9] & 0x7F).count_ones()) % 2 == 1
}

/// Does symbol 9 bit 7 of a 128b/130b TS1 carry the even parity of the other bits.
pub fn parity_ok_128(s: &[u8; 16]) -> bool {
    (s[9] >> 7 == 1) == parity_128(s)
}

/// The wire form: the Retimer decodes a 128b/130b TS, rewrites it and encodes it again (the parity bit is recomputed: "the Retimer shall overwrite the
/// Parity bit"). `keep_parity` is a fault (a forwarder that rewrites fields in the symbols and copies the received parity: `PHY-RTF-09`).
pub fn forward_wire_128(rx: &[u8; 16], c: &FwdCfg, dir: Dir, rate: RateIx, keep_parity: bool) -> Option<[u8; 16]> {
    let m = TsMsg::from_syms_128(rx).ok()?;
    let mut out = forward_ts(&m, c, dir, rate).syms_128();
    if keep_parity && m.kind == TsKind::Ts1 {
        out[9] = (out[9] & 0x7F) | (rx[9] & 0x80);
    }
    Some(out)
}

/// Symbols of a SKP Ordered Set after the Retimer adjusted its length by `delta` steps (4.3.6.7 "SKP Ordered Set"): one SKP Symbol per step at 8b/10b,
/// four at 128b/130b, eight bytes at 1b/1b (only Control SKP Ordered Sets). `None` when the step is not one of the permitted adjustments (one step of the
/// coding's size in either direction) or would leave the Ordered Set outside the legal lengths.
pub fn skp_len_after(len: usize, coding: Coding, delta: i32) -> Option<usize> {
    let step = coding.step();
    let n = len as i32 + delta * step as i32;
    let (lo, hi) = coding.range();
    (delta.abs() <= 1 && n >= lo as i32 && n <= hi as i32).then_some(n as usize)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Coding {
    B8b10b,
    B128,
    B1b1b,
}

impl Coding {
    fn step(self) -> usize {
        match self {
            Coding::B8b10b => 1,
            Coding::B128 => 4,
            Coding::B1b1b => 8,
        }
    }

    /// Legal SKP OS lengths in symbols (Tables 4-52, 4-53, 4-55): COM + 2..5 SKP at 8b/10b (3..6), 8..24 at 128b/130b ("a SKP OS 8..24"), 24..56 bytes
    /// at 1b/1b (4.3.3.1.5: 24, 32, 40, 48, 56 are received).
    fn range(self) -> (usize, usize) {
        match self {
            Coding::B8b10b => (3, 6),
            Coding::B128 => (8, 24),
            Coding::B1b1b => (24, 56),
        }
    }
}

/// What a Retimer in Forwarding mode does with an EIOS (4.3.6.5, pp.573-574): the lanes that send an EIOSQ now and the lanes that are in electrical
/// idle afterwards. `eios[l]`: an EIOS was received on lane `l`; `active[l]`: lane `l` is forwarding symbols; `training`: the Retimer is forwarding
/// training sets; `l0p_slot`: the lanes that did not receive the EIOS received a SKP Ordered Set in the same slot, which is how an L0p down-size shows
/// (4.2.6.7 p.447: the lanes being turned off send an EIOSQ in place of the SKP OS; 4.2.2.3.3: "a combination of EIEOS/EIOS and SKP OS for L0p").
/// Training sets: only the lane that received the EIOS forwards it and goes idle. Non-training sets: an EIOS on any lane is forwarded on every lane that is
/// forwarding symbols and all of them go idle, except in an L0p slot, where only the lanes that received it do (the others keep forwarding the flit stream).
pub fn forward_eios(eios: &[bool], active: &[bool], training: bool, l0p_slot: bool) -> (Vec<bool>, Vec<bool>) {
    let any = eios.iter().zip(active).any(|(&e, &a)| e && a);
    let sent: Vec<bool> = (0..eios.len())
        .map(|l| {
            if !active[l] || !any {
                false
            } else if training || l0p_slot {
                eios[l]
            } else {
                true
            }
        })
        .collect();
    (sent.clone(), sent)
}

/// The rules of the forwarding checker; every rule has a negative test in this file.
pub struct FwdRule {
    pub id: &'static str,
    pub cite: &'static str,
    pub text: &'static str,
}

pub const RULES: &[FwdRule] = &[
    FwdRule { id: "PHY-RTF-01", cite: "4.3.6.7 p.577", text: "a forwarded training set differs from the received one only in the fields 4.3.6.7 lists" },
    FwdRule { id: "PHY-RTF-02", cite: "4.3.6.7 p.577", text: "FS and LF of a forwarded TS1 (EC 01b) are the Retimer's" },
    FwdRule { id: "PHY-RTF-03", cite: "4.3.6.7 p.577", text: "Transmitter Preset and Pre-Cursor / Cursor / Post-Cursor of a forwarded TS1 (EC 00b) are the Retimer Transmitter's current setting" },
    FwdRule { id: "PHY-RTF-04", cite: "4.3.6.7 p.578", text: "the Data Rate Identifier of a forwarded set names only rates received and supported; Flit Mode only if supported" },
    FwdRule { id: "PHY-RTF-05", cite: "4.3.6.7 p.578", text: "at 2.5 GT/s the Retimer sets Retimer Present in every forwarded TS2" },
    FwdRule { id: "PHY-RTF-06", cite: "4.3.6.7 p.578", text: "a Retimer that supports 16.0 GT/s sets Two Retimers Present when the received TS2 had Retimer Present set" },
    FwdRule { id: "PHY-RTF-07", cite: "4.3.6.7 p.578-579", text: "the Loopback bit of a forwarded training set is clear (Follower Loopback in Execution mode)" },
    FwdRule { id: "PHY-RTF-08", cite: "4.3.6.7 p.579", text: "Enhanced Link Behavior Control of a forwarded set at 2.5 GT/s is what the Retimer supports and the set requested (32.0 GT/s and above)" },
    FwdRule { id: "PHY-RTF-09", cite: "4.3.6.7 p.577, Table 4-25", text: "the Parity bit of a forwarded 128b/130b TS1 is the even parity of its own symbols 6..9" },
    FwdRule { id: "PHY-RTF-10", cite: "4.3.6.7 p.578", text: "a SKP Ordered Set is lengthened or shortened by one step of its coding (one SKP Symbol, four, eight bytes) and by the same on all Lanes" },
    FwdRule { id: "PHY-RTF-11", cite: "4.3.6.7 p.577", text: "the Transmitter Preset of an EQ TS2 is not modified in the Upstream direction" },
    FwdRule { id: "PHY-RTF-12", cite: "4.3.6.5 pp.573-574, 4.2.6.7 p.447", text: "an EIOS is forwarded on the lanes the rules name: its own lane (training sets, and the L0p slot of a down-size), every forwarding lane (other non-training sets)" },
    FwdRule { id: "PHY-RTF-13", cite: "4.3.6.7 p.578, 4.2.8.2 p.534", text: "a Retimer forwarding a Control SKP OS at 16.0 GT/s or above overwrites the First (Retimer Present was clear in the 2.5 GT/s TS2) or Second Retimer Data Parity bit with the even parity of the Data Block payload bits it received since the last Control SKP OS, and no other bit" },
    FwdRule { id: "PHY-RTF-15", cite: "4.3.8.1 p.592, 4.3.8.2 p.592 Table 4-66", text: "Forwarding mode latency (last bit of a Symbol at the input pins of one Pseudo Port to the equivalent bit on the output pins of the other, Link in L0) is less than 32, 32, 64, 128, 256, 512 Symbol Times at 2.5 .. 64.0 GT/s when the Link is not in SRIS (`latency_limit`, `measure_latency`, `check_latency`)" },
    FwdRule { id: "PHY-RTF-16", cite: "4.3.8.2 p.593 Table 4-67", text: "With SRIS the latency is less than the Table 4-67 limit of the Max_Payload_Size the Retimer is programmed to (34 .. 86 Symbol Times at 2.5 GT/s for 128 .. 4096 bytes, up to 310 at 32.0 / 64.0 GT/s)" },
    FwdRule { id: "PHY-RTF-14", cite: "4.3.1 p.565, 4.3.6.5 p.573, 4.2.5.12 pp.441-442", text: "the symbols a Retimer forwards are de-skewed when more than one Lane forwards: the markers of 4.2.5.12 (COM at 8b/10b; EIEOS, SDS, SKP block at 128b/130b; EIEOS, SDS, Control SKP OS at 1b/1b) leave every forwarding Lane in the same Symbol Time, the input skew up to LRX-SKEW of Table 8-11 (`Deskew`, `check_deskew`)" },
];

/// What `check_ts` found: rule ids with a detail.
pub type Found = Vec<(&'static str, String)>;

/// Compare what a Retimer received with what it forwarded (`tx`): the rules of 4.3.6.7 for the Retimer described by `c`.
pub fn check_ts(rx: &TsMsg, tx: &TsMsg, c: &FwdCfg, dir: Dir, rate: RateIx) -> Found {
    let mut f: Found = Vec::new();
    let d = dir.ix();
    // 01: everything but the listed fields is as received
    let mut norm = *tx;
    let listed = |n: &mut TsMsg| {
        n.rate_id = rx.rate_id;
        n.ctl = rx.ctl;
        n.fs = rx.fs;
        n.lf = rx.lf;
        n.pre = rx.pre;
        n.pre2 = rx.pre2;
        n.cur = rx.cur;
        n.post = rx.post;
        n.preset = rx.preset;
        // the EQ TS2 Transmitter Preset and Receiver Preset Hint fields (a change in the Upstream direction is rule 11, not rule 01)
        n.ts2_preset = rx.ts2_preset;
        n.ts2_hint = rx.ts2_hint;
    };
    listed(&mut norm);
    if norm != *rx {
        f.push(("PHY-RTF-01", format!("a field outside the permitted list changed: {rx:?} -> {tx:?}")));
    }
    // 04: Data Rate Identifier
    if adv_max(tx.rate_id) > adv_max(rx.rate_id).min(c.max_rate) || (!c.flit && tx.rate_id & RID_FLIT != 0) {
        f.push(("PHY-RTF-04", format!("Data Rate Identifier {:#04x} -> {:#04x}", rx.rate_id, tx.rate_id)));
    }
    if rate == 0 && rx.kind == TsKind::Ts2 {
        if tx.ctl & CTL_RETIMER_PRESENT == 0 {
            f.push(("PHY-RTF-05", "Retimer Present not set at 2.5 GT/s".into()));
        }
        if c.max_rate >= 3 && rx.ctl & CTL_RETIMER_PRESENT != 0 && tx.ctl & CTL_TWO_RETIMERS == 0 {
            f.push(("PHY-RTF-06", "Two Retimers Present not set".into()));
        }
    }
    if c.follower_loopback && matches!(tx.kind, TsKind::Ts1 | TsKind::Ts2) && tx.ctl & CTL_LOOPBACK != 0 {
        f.push(("PHY-RTF-07", "Loopback bit still set".into()));
    }
    if rate == 0 && c.max_rate >= 4 {
        let got = rx.ctl & CTL_ELBC;
        let ok = (got == 0xC0 && c.modified_ts) || (got == 0x80 && c.no_eq) || (got == 0x40 && c.eq_bypass);
        if tx.ctl & CTL_ELBC != if ok { got } else { 0 } {
            f.push(("PHY-RTF-08", format!("Enhanced Link Behavior Control {:#04x} -> {:#04x}", got, tx.ctl & CTL_ELBC)));
        }
    }
    if rx.kind == TsKind::Ts1 && rate >= 2 {
        match rx.ec & 3 {
            0 => {
                if tx.preset != c.preset[d] || tx.pre != c.coef[d].pre || tx.cur != c.coef[d].cur || tx.post != c.coef[d].post || tx.pre2 != c.coef[d].pre2 {
                    f.push(("PHY-RTF-03", "setting is not the Transmitter's".into()));
                }
            }
            1 if tx.fs != c.fs || tx.lf != c.lf => {
                f.push(("PHY-RTF-02", format!("FS / LF {} / {} are not the Retimer's {} / {}", tx.fs, tx.lf, c.fs, c.lf)));
            }
            _ => {}
        }
    }
    // 11: the EQ TS2 preset (8.0 GT/s Transmitter Preset, 128b/130b Transmitter Preset) only changes Downstream
    if rx.kind == TsKind::Ts2 && dir == Dir::Up && (tx.ts2_preset != rx.ts2_preset || tx.eq_ts != rx.eq_ts) {
        f.push(("PHY-RTF-11", "EQ TS2 Transmitter Preset modified in the Upstream direction".into()));
    }
    f
}

/// Rule 12: did the Retimer send the EIOSQ on the lanes `forward_eios` names (and no others)?
pub fn check_eios(eios: &[bool], active: &[bool], training: bool, l0p_slot: bool, sent: &[bool]) -> Found {
    let (want, _) = forward_eios(eios, active, training, l0p_slot);
    if want != sent {
        vec![("PHY-RTF-12", format!("EIOSQ sent on {sent:?}, expected {want:?} (received {eios:?}, training {training}, L0p slot {l0p_slot})"))]
    } else {
        vec![]
    }
}

/// Parity of a forwarded wire-format TS1 (rule 09).
pub fn check_wire_parity_128(tx: &[u8; 16]) -> Found {
    // symbol 0 of a 128b/130b TS1 is 1Eh (a TS2: 2Dh); a TS with a bad parity does not decode, so the identifier is read directly
    if tx[0] == 0x1E && !parity_ok_128(tx) {
        vec![("PHY-RTF-09", "the Parity bit does not match symbols 6..9".into())]
    } else {
        vec![]
    }
}

/// The SKP Ordered Set length change on every lane (rule 10): `before` and `after` per lane.
pub fn check_skp(before: &[usize], after: &[usize], coding: Coding) -> Found {
    let mut f = Found::new();
    let delta = |b: usize, a: usize| (a as i32 - b as i32) / coding.step() as i32;
    let step_ok = |b: usize, a: usize| (a as i32 - b as i32) % coding.step() as i32 == 0 && delta(b, a).abs() <= 1;
    if before.iter().zip(after).any(|(&b, &a)| !step_ok(b, a)) {
        f.push(("PHY-RTF-10", format!("SKP OS length {before:?} -> {after:?}: not one step of the coding")));
    } else if before.iter().zip(after).map(|(&b, &a)| delta(b, a)).collect::<std::collections::HashSet<_>>().len() > 1 {
        f.push(("PHY-RTF-10", format!("SKP OS lengths {before:?} -> {after:?} differ between Lanes")));
    }
    f
}

/// Which Retimer Data Parity bit of a Control SKP OS a Pseudo Port overwrites (4.3.6.7 p.578): the First when the Retimer Present bit was clear in the most recently
/// received two consecutive TS2 at 2.5 GT/s, else the Second.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RtParity {
    First,
    Second,
}

impl RtParity {
    pub fn of(retimer_present_rx: bool) -> RtParity {
        if retimer_present_rx { RtParity::Second } else { RtParity::First }
    }

    /// The bit in symbol 4N+1 of a 128b/130b Control SKP OS (Table 4-53): bit 6 First Retimer Data Parity, bit 5 Second.
    fn mask(self) -> u8 {
        match self {
            RtParity::First => 0x40,
            RtParity::Second => 0x20,
        }
    }
}

/// The parity a Retimer's Receiver computes per Lane (4.3.6.7 p.578): even parity of the payload bits of the Data Blocks received since the last Control SKP OS,
/// before de-scrambling; initialised by a data rate change, an SDS and a Control SKP OS (not by a Standard SKP OS).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RxParity {
    par: u8,
}

impl RxParity {
    pub fn data_block(&mut self, payload: &[u8]) {
        self.par ^= payload.iter().fold(0u8, |a, &b| a ^ (b.count_ones() & 1) as u8);
    }

    pub fn sds(&mut self) {
        self.par = 0;
    }

    pub fn rate_change(&mut self) {
        self.par = 0;
    }

    pub fn current(&self) -> u8 {
        self.par
    }

    /// A Control SKP OS was received: its parity, and the parity starts over.
    pub fn control_skp(&mut self) -> u8 {
        std::mem::take(&mut self.par)
    }
}

/// The symbols of a 128b/130b Control SKP OS (SKP symbols, SKP_END_CTL 78h, three symbols) as a Retimer forwards them: the bit of `which` of symbol 4N+1 is the
/// parity it received, everything else is as received. `None` when `skp` is not a Control SKP OS.
pub fn forward_ctl_skp_128(skp: &[u8], rx_parity: u8, which: RtParity) -> Option<Vec<u8>> {
    let n = skp.len();
    if n < 8 || !(n - 4).is_multiple_of(4) || skp[n - 4] != 0x78 {
        return None;
    }
    let mut v = skp.to_vec();
    v[n - 3] = (v[n - 3] & !which.mask()) | if rx_parity & 1 != 0 { which.mask() } else { 0 };
    Some(v)
}

/// Rule 13: compare a forwarded Control SKP OS with the one received.
pub fn check_ctl_skp(rx: &[u8], tx: &[u8], rx_parity: u8, which: RtParity) -> Found {
    let want = forward_ctl_skp_128(rx, rx_parity, which);
    if want.as_deref() != Some(tx) {
        vec![("PHY-RTF-13", format!("Control SKP OS {rx:02x?} forwarded as {tx:02x?} with received parity {rx_parity} ({which:?})"))]
    } else {
        vec![]
    }
}

/// One direction of a Retimer in Forwarding mode on the lane pins of a 128b/130b Flit Mode Link (4.3.6): every lane's symbols go to the other side after
/// `delay` symbol times, together with the lane's electrical idle. An EIOS received on a lane is forwarded on that lane (4.3.6.5: in an L0p slot only the
/// lanes that received it, 4.2.6.7 p.447); the lanes that received the SKP OS keep forwarding the flit stream. Training sets go through unmodified at this
/// level (defined here: their field rewriting is [`forward_ts`] at the Ordered Set level and Retimer Present needs the 8b/10b rewriting of the 2.5 GT/s
/// sets, which is not done on the pins). `fault`: a Retimer that does not know L0p, it forwards the EIOS of an L0p slot on every lane (`PHY-RTF-12`).
pub struct FwdLanes {
    delay: usize,
    q: std::collections::VecDeque<([u16; 16], u16)>,
    pub fault: bool,
    w: usize,
    /// The EIOS a fault sends on a lane: symbols still to send, and the lane is idle when they are done.
    ovr: [u8; 16],
    dead: u16,
    /// L0p slots forwarded.
    pub l0p_slots: u64,
    /// Control SKP OS parity rewrite (16.0 GT/s and above, `PHY-RTF-13`): the Retimer Data Parity bit this Pseudo Port overwrites, the SKP symbol of the rate, the Receiver's parity
    /// per lane, where each lane is in a Control SKP OS (0: not in one, 1: SKP symbols, 2: the symbol 4N+1 is next) and the number of Control SKP OS rewritten. `parity_fault`:
    /// a Retimer that writes the inverse of what it received.
    parity: Option<(RtParity, u8)>,
    rxp: [RxParity; 16],
    skp_stage: [u8; 16],
    in_data: [u8; 16],
    pub ctl_skp_rewritten: u64,
    pub parity_fault: bool,
    /// The Lane-to-Lane de-skew stage ([`FwdLanes::with_deskew`]).
    dsk: Option<Deskew>,
    /// 1b/1b (64.0 GT/s, `FwdLanes::new_1b`): the Retimer's Receiver per lane (the rows are four packed PAM4 levels, a plain symbol is its own byte, a scrambled one is Gray coded;
    /// defined here: a Link without precoding). The Control SKP OS (Table 4-54) is found by its first eight symbols, its PHY Payload carries the parity bits of Table 4-55.
    one_b: bool,
    b1: [OneB; 16],
    /// 2.5 GT/s (8b/10b, `FwdLanes::with_retimer_present`): the lanes are decoded, the Retimer Present / Two Retimers Present bits of the TS2 that pass are set (4.3.6.7 p.578)
    /// and the symbols are encoded again with the Retimer's own running disparity; `rtp_fault`: a Retimer that leaves the bits as they were (`PHY-RT-03`).
    rtp: Option<Rtp8>,
    pub rtp_fault: bool,
}

/// One symbol time of one lane in the 8b/10b forwarder's buffer.
#[derive(Clone, Copy, Debug)]
enum Item8 {
    Sym(u8, bool),
    Idle,
    Raw(u16),
}

/// The 8b/10b Retimer Present rewrite: a 16 symbol time buffer per lane, so that a whole TS2 is known when its COM leaves.
struct Rtp8 {
    max_rate: RateIx,
    dec: Vec<Decoder>,
    enc: Vec<Encoder>,
    buf: Vec<std::collections::VecDeque<Item8>>,
    /// Symbols until the Training Control symbol of the TS2 that is leaving (0: not in one).
    mod_at: Vec<u8>,
    fresh: Vec<bool>,
    rewritten: u64,
}

impl Rtp8 {
    fn new(w: usize, max_rate: RateIx) -> Rtp8 {
        Rtp8 { max_rate, dec: (0..w).map(|_| Decoder::default()).collect(), enc: (0..w).map(Encoder::new).collect(), buf: vec![Default::default(); w], mod_at: vec![0; w], fresh: vec![true; w], rewritten: 0 }
    }

    fn row(&mut self, w: usize, row: &[u16; 16], mask: u16, fault: bool) -> ([u16; 16], u16) {
        let (mut out, mut m) = ([0u16; 16], 0u16);
        for l in 0..w {
            let it = if (mask >> l) & 1 != 0 {
                self.dec[l].reset();
                Item8::Idle
            } else {
                match self.dec[l].decode(row[l]) {
                    Dx::Sym { byte, k } | Dx::DispErr { byte, k } => Item8::Sym(byte, k),
                    Dx::DecodeErr => Item8::Raw(row[l]),
                }
            };
            self.buf[l].push_back(it);
            if self.buf[l].len() <= 16 {
                m |= 1 << l;
                continue;
            }
            match self.buf[l].pop_front().unwrap() {
                Item8::Idle => {
                    m |= 1 << l;
                    self.mod_at[l] = 0;
                    self.fresh[l] = true;
                }
                Item8::Raw(c) => {
                    out[l] = c;
                    self.mod_at[l] = 0;
                }
                Item8::Sym(mut b, kk) => {
                    if self.fresh[l] {
                        // the Retimer's Transmitter starts again after an electrical idle
                        self.enc[l].reset();
                        self.fresh[l] = false;
                    }
                    if kk && b == k8::COM {
                        // a TS2: COM, link, lane, N_FTS, data rate, training control, ten times D5.2 (45h)
                        let ts2 = self.buf[l].len() >= 15 && self.buf[l].iter().skip(5).take(10).all(|i| matches!(i, Item8::Sym(0x45, false)));
                        self.mod_at[l] = if ts2 && !fault { 5 } else { 0 };
                    } else if self.mod_at[l] > 0 {
                        self.mod_at[l] -= 1;
                        if self.mod_at[l] == 0 && !kk {
                            let had = b & 0x10 != 0;
                            b |= 0x10;
                            if had && self.max_rate >= 3 {
                                b |= 0x20;
                            }
                            self.rewritten += 1;
                        }
                    }
                    out[l] = self.enc[l].encode(b, kk);
                }
            }
        }
        (out, m)
    }
}

/// The per-lane receive state of the 1b/1b forwarder.
#[derive(Clone, Copy, Debug, Default)]
struct OneB {
    win: [u8; 8],
    n: u32,
    par: u8,
    /// Parity before each of the last eight symbols (the first eight symbols of a Control SKP OS were counted before it was known to be one).
    hist: [u8; 8],
    /// Symbols of the Control SKP OS consumed (0 = not in one) and the parity the Receiver had when it started.
    skp: u8,
    skp_par: u8,
    /// Symbols of an SDS still to skip.
    sds: u8,
    /// EIOS fault: symbols of the EIOS still to send on this lane.
    eios: u8,
}

/// The first eight symbols of a Control SKP OS (F0h 0Fh ...), of an EIOS (0Fh F0h ...) and of an SDS (B1h C6h C6h C6h, twice) as plain 1b/1b symbols.
const SKP8_1B: [u8; 8] = [0xF0, 0x0F, 0xF0, 0x0F, 0xF0, 0x0F, 0xF0, 0x0F];
const EIOS8_1B: [u8; 8] = [0x0F, 0xF0, 0x0F, 0xF0, 0x0F, 0xF0, 0x0F, 0xF0];
const SDS8_1B: [u8; 8] = [0xB1, 0xC6, 0xC6, 0xC6, 0xB1, 0xC6, 0xC6, 0xC6];

/// The scrambled symbol of a pin byte of a data symbol (four Gray coded levels, no precoding).
fn ungray_byte(pin: u8) -> u8 {
    (0..4).fold(0u8, |a, k| a | super::pam4::ungray((pin >> (2 * k)) & 3) << (2 * k))
}

/// The nibble of PHY Payload byte `k` (0..8) that holds the Retimer parity bits of Table 4-55 (bits 3:0, 23:20, 43:40, 63:60 of the payload) and the
/// mask of the bit of `which` in the byte (bit 2 of the nibble: Retimer 1 Parity, bit 3: Retimer 2 Parity).
fn payload_bit_1b(k: usize, which: RtParity) -> Option<u8> {
    let sh = match k {
        0 | 5 => 0,
        2 | 7 => 4,
        _ => return None,
    };
    Some((match which {
        RtParity::First => 0x4u8,
        RtParity::Second => 0x8,
    }) << sh)
}

/// The Control SKP OS parity bits of a lane's 1b/1b symbol stream: for every Control SKP OS the Port Parity, Retimer 1 Parity and Retimer 2 Parity bit of its PHY Payload
/// and the even parity of the scrambled symbols since the previous Control SKP OS / SDS (computed here from the stream, `PHY-RTF-13`'s observation at 1b/1b).
pub fn ctl_skp_parity_1b(lane: &[u8]) -> Vec<(usize, u8, u8, u8, u8)> {
    let mut v = vec![];
    let (mut par, mut i) = (0u8, 0usize);
    while i < lane.len() {
        if i + 8 <= lane.len() && lane[i..i + 8] == SDS8_1B {
            par = 0;
            i += 8;
            continue;
        }
        if i + 40 <= lane.len() && lane[i..i + 8] == SKP8_1B {
            let pl = &lane[i + 32..i + 40];
            let bit = |k: usize, sh: u32, m: u8| (pl[k] >> sh) & m & 1;
            // (symbol index of the Control SKP OS, Port Parity, Retimer 1 Parity, Retimer 2 Parity, the parity the stream had)
            v.push((i, bit(0, 1, 1), bit(0, 2, 1), bit(0, 3, 1), par));
            par = 0;
            i += 40;
            continue;
        }
        par ^= (ungray_byte(lane[i]).count_ones() & 1) as u8;
        i += 1;
    }
    v
}

/// Rule 13 at 1b/1b: the Retimer bit `which` of every Control SKP OS a Retimer forwarded is the parity the Retimer's Receiver computed from the Data it received
/// (`rx_lane`: the lane's symbols into the Retimer; `tx_lane`: out of it), and no other bit of the PHY Payload changed.
pub fn check_ctl_skp_1b(rx_lane: &[u8], tx_lane: &[u8], which: RtParity) -> Found {
    let (rx, tx) = (ctl_skp_parity_1b(rx_lane), ctl_skp_parity_1b(tx_lane));
    let mut f = Found::new();
    if rx.len() != tx.len() {
        f.push(("PHY-RTF-13", format!("{} Control SKP OS in, {} out", rx.len(), tx.len())));
        return f;
    }
    for (a, b) in rx.iter().zip(&tx) {
        let (_, port_rx, r1_rx, r2_rx, par_rx) = *a;
        let (_, port_tx, r1_tx, r2_tx, _) = *b;
        let (r_own, r_other, r_own_tx, r_other_tx) = match which {
            RtParity::First => (r1_rx, r2_rx, r1_tx, r2_tx),
            RtParity::Second => (r2_rx, r1_rx, r2_tx, r1_tx),
        };
        let _ = r_own;
        if r_own_tx != par_rx || r_other_tx != r_other || port_tx != port_rx {
            f.push(("PHY-RTF-13", format!("Control SKP OS at symbol {}: Retimer bit {r_own_tx} (Receiver parity {par_rx}), other Retimer bit {r_other_tx} (was {r_other}), Port Parity {port_tx} (was {port_rx})", a.0)));
        }
    }
    f
}

/// The lanes of a 1b/1b L0p slot (4.2.6.7 p.447, 4.2.3.4.5 p.391): at a row where some lanes start an EIOS (16 symbols) the others start the Control SKP OS (40 symbols).
/// Returns `(row, eios lanes, skp lanes)` of every such slot of one direction's rows (`rows`: pin row and electrical idle mask per symbol time).
pub fn eios_slots_1b(rows: &[([u16; 16], u16)], w: usize) -> Vec<(usize, Vec<bool>, Vec<bool>)> {
    let mut v = vec![];
    let lane = |l: usize| -> Vec<Option<u8>> { rows.iter().map(|(r, m)| ((m >> l) & 1 == 0).then_some(r[l] as u8)).collect() };
    let lanes: Vec<Vec<Option<u8>>> = (0..w).map(lane).collect();
    let mut i = 0;
    while i + 8 <= rows.len() {
        let is = |l: usize, pat: &[u8; 8]| (0..8).all(|k| lanes[l][i + k] == Some(pat[k]));
        let eios: Vec<bool> = (0..w).map(|l| is(l, &EIOS8_1B)).collect();
        let skp: Vec<bool> = (0..w).map(|l| is(l, &SKP8_1B)).collect();
        if eios.iter().any(|&e| e) && skp.iter().any(|&k| k) {
            v.push((i, eios, skp));
            i += 16;
        } else {
            i += 1;
        }
    }
    v
}

/// The largest Lane-to-Lane skew a Receiver must de-skew, LRX-SKEW of Table 8-11 (20, 8, 6, 5, 5, 5 ns at 2.5 .. 64.0 GT/s), in Symbol Times of the rate
/// (4 ns, 2 ns, 1 ns, 0.5 ns, 0.25 ns, 0.125 ns per Symbol): 5, 4, 6, 10, 20, 40.
pub fn lrx_skew_symbols(rate: RateIx) -> usize {
    [5, 4, 6, 10, 20, 40][usize::from(rate).min(5)]
}

/// The Lane-to-Lane de-skew of a Retimer's Receivers (4.3.1 p.565 "Forwarded Symbols must always be de-skewed when more than one Lane is forwarding Symbols
/// (including upconfigure cases)", 4.3.6.5 p.573 forwarding starts when "Lane De-skew is achieved on all Lanes that received two consecutive TS1 or two
/// consecutive TS2 Ordered Sets", 4.2.5.12 pp.441-442): each Lane has a delay line of its own; the markers of 4.2.5.12 (the COM of an Ordered Set at 8b/10b;
/// an EIEOS, SDS or SKP Ordered Set block at 128b/130b; an EIEOS, SDS or Control SKP Ordered Set at 1b/1b) found on each Lane set its delay so that the same marker leaves
/// every Lane in the same Symbol Time. The first marker of a group of Lanes opens a window of `max` Symbol Times (LRX-SKEW, [`lrx_skew_symbols`]); the Lanes whose marker
/// came inside it form the group and forward from their marker; a Lane that comes later (an upconfigure Lane, an L0p up-size) is aligned on the marker the forwarding
/// Lanes show nearest to its own, and not forwarded when that is more than `max` Symbol Times away (a Lane De-skew error, counted in `errors`). Every Lane has at least `max`
/// Symbol Times of delay (the decision comes `max` Symbol Times after the marker). Defined here: the delay lines (`hist`) hold what the Lane received, newest last.
pub struct Deskew {
    coding: Coding,
    max: usize,
    t: u64,
    hist: Vec<std::collections::VecDeque<(u16, bool)>>,
    /// The delay of an aligned Lane and the Symbol Time its forwarding starts (its first marker leaves then).
    d: Vec<Option<(usize, u64)>>,
    /// A Lane that went to electrical idle keeps its delay for that many Symbol Times, so that what it received before (an EIOS) leaves it.
    tail: Vec<Option<(usize, u64, usize)>>,
    /// The Symbol Times of the last markers of a Lane and the one waiting for its decision.
    mk: Vec<std::collections::VecDeque<u64>>,
    pend: Vec<Option<u64>>,
    dec: Vec<Decoder>,
    win: Vec<[u8; 16]>,
    nwin: Vec<usize>,
    /// 1b/1b: the Symbol Time up to which a lane's detections are those of the marker found already (the patterns repeat inside an SDS and a Control SKP OS).
    quiet: Vec<u64>,
    /// Lanes that were not aligned within the window of the marker they showed.
    pub errors: u64,
    /// Lanes aligned (a group counts each of its Lanes; a Lane aligned again after an electrical idle counts again).
    pub aligned: u64,
}

impl Deskew {
    pub fn new(w: usize, coding: Coding, max: usize) -> Deskew {
        Deskew { coding, max, t: 0, hist: vec![Default::default(); w], d: vec![None; w], tail: vec![None; w], mk: vec![Default::default(); w], pend: vec![None; w], dec: (0..w).map(|_| Decoder::default()).collect(), win: vec![[0; 16]; w], nwin: vec![0; w], quiet: vec![0; w], errors: 0, aligned: 0 }
    }

    /// Does this lane's row start a marker? (`pin`: the lane's row, the 1b/1b detector needs eight rows: it reports the marker at its first row's time `t - 7`).
    fn marker(&mut self, l: usize, pin: u16) -> Option<u64> {
        match self.coding {
            Coding::B8b10b => match self.dec[l].decode(pin) {
                Dx::Sym { byte, k } | Dx::DispErr { byte, k } if k && byte == k8::COM => Some(self.t),
                _ => None,
            },
            Coding::B128 => (((pin >> 8) & 3) == 1 && matches!(pin as u8, 0x00 | 0xE1 | 0xAA | 0x99)).then_some(self.t),
            Coding::B1b1b => {
                self.win[l].rotate_left(1);
                self.win[l][15] = pin as u8;
                self.nwin[l] += 1;
                let w = self.win[l];
                let eieos = super::flit::eieos_1b();
                let tail = &w[8..];
                let hit = self.nwin[l] >= 16 && self.t >= self.quiet[l] && (tail == SDS8_1B || tail == SKP8_1B || w == eieos);
                hit.then(|| {
                    self.quiet[l] = self.t + 40;
                    if w == eieos { self.t - 15 } else { self.t - 7 }
                })
            }
        }
    }

    /// One symbol time in (the rows of `row`, `mask`: electrical idle per lane), one out (the lanes de-skewed: electrical idle on a lane that is not forwarding).
    pub fn clock(&mut self, row: &[u16; 16], mask: u16) -> ([u16; 16], u16) {
        let w = self.hist.len();
        self.t += 1;
        let t = self.t;
        let cap = 4 * self.max + 4;
        for l in 0..w {
            let idle = (mask >> l) & 1 != 0;
            if idle {
                if let Some((dl, st)) = self.d[l].take() {
                    self.tail[l] = Some((dl, st, dl + 1));
                }
                self.pend[l] = None;
                self.mk[l].clear();
                self.dec[l].reset();
                self.nwin[l] = 0;
                self.quiet[l] = 0;
            } else if let Some(m) = self.marker(l, row[l]) {
                if self.mk[l].len() >= 6 {
                    self.mk[l].pop_front();
                }
                self.mk[l].push_back(m);
                if self.d[l].is_none() && self.pend[l].is_none() {
                    self.pend[l] = Some(m);
                }
            }
            self.hist[l].push_back((row[l], idle));
            if self.hist[l].len() > cap {
                self.hist[l].pop_front();
            }
        }
        // a Lane whose marker is `max` Symbol Times old is decided: against the forwarding Lanes if there are any, else as the first of a group
        let base = 2 * self.max;
        let due = |p: Option<u64>| p.is_some_and(|a| t >= a + self.max as u64);
        if self.d.iter().all(|d| d.is_none()) {
            let first = (0..w).filter(|&l| due(self.pend[l])).filter_map(|l| self.pend[l]).min();
            if let Some(f) = first {
                let group: Vec<usize> = (0..w).filter(|&l| self.pend[l].is_some_and(|a| a <= f + self.max as u64)).collect();
                let last = group.iter().filter_map(|&l| self.pend[l]).max().unwrap();
                for &l in &group {
                    let a = self.pend[l].unwrap();
                    self.d[l] = Some((base + (last - a) as usize, last + base as u64));
                    self.pend[l] = None;
                    self.aligned += 1;
                }
            }
        }
        for l in 0..w {
            if !due(self.pend[l]) || self.d[l].is_some() {
                continue;
            }
            let a = self.pend[l].take().unwrap();
            // the nearest marker of the forwarding Lanes (the Lane with it, its delay and the marker's time)
            let mut pick: Option<(u64, usize, u64)> = None;
            for r in 0..w {
                if self.d[r].is_none() {
                    continue;
                }
                for &m in &self.mk[r] {
                    let dist = a.abs_diff(m);
                    if dist <= self.max as u64 && pick.is_none_or(|(bd, _, _)| dist < bd) {
                        pick = Some((dist, r, m));
                    }
                }
            }
            match pick {
                Some((_, r, m)) => {
                    let dr = self.d[r].unwrap().0 as i64;
                    let dl = dr + m as i64 - a as i64;
                    if dl >= self.max as i64 && (dl as usize) < cap - 1 {
                        self.d[l] = Some((dl as usize, m + dr as u64));
                        self.aligned += 1;
                    } else {
                        self.errors += 1;
                    }
                }
                None => self.errors += 1,
            }
        }
        let (mut out, mut m) = ([0u16; 16], 0xffffu16);
        for l in 0..w {
            if let Some((dl, start, left)) = self.tail[l] {
                self.tail[l] = (left > 1).then_some((dl, start, left - 1));
            }
            let cur = self.d[l].or(self.tail[l].map(|(dl, st, _)| (dl, st)));
            if let Some((dl, start)) = cur {
                let n = self.hist[l].len();
                if t >= start && n > dl {
                    let (r, idle) = self.hist[l][n - 1 - dl];
                    if !idle {
                        out[l] = r;
                        m &= !(1 << l);
                    }
                }
            }
        }
        (out, m)
    }
}

/// Table 4-66 (4.3.8.2 p.592): the Retimer latency limit when the Link is not in SRIS, in Symbol Times, at 2.5, 5.0, 8.0, 16.0, 32.0 and 64.0 GT/s.
pub const LATENCY_LIMIT: [usize; 6] = [32, 32, 64, 128, 256, 512];

/// Table 4-67 (4.3.8.2 p.593): the limit with SRIS for the Max_Payload_Size the Retimer is programmed to (128 .. 4096 bytes), per data rate.
pub const LATENCY_LIMIT_SRIS: [(u32, [usize; 6]); 6] = [
    (128, [34, 34, 66, 130, 258, 258]),
    (256, [36, 36, 68, 132, 260, 260]),
    (512, [39, 39, 71, 135, 263, 263]),
    (1024, [46, 46, 78, 142, 270, 270]),
    (2048, [59, 59, 91, 155, 283, 283]),
    (4096, [86, 86, 118, 182, 310, 310]),
];

/// The Retimer latency limit of the rate in Symbol Times: Table 4-66, or with SRIS (`sris_mps`: the Max_Payload_Size) Table 4-67; `None` for an MPS the table does not have.
pub fn latency_limit(rate: RateIx, sris_mps: Option<u32>) -> Option<usize> {
    let r = usize::from(rate).min(5);
    match sris_mps {
        None => Some(LATENCY_LIMIT[r]),
        Some(m) => LATENCY_LIMIT_SRIS.iter().find(|(mps, _)| *mps == m).map(|(_, l)| l[r]),
    }
}

/// The latency of one Lane of a forwarder (4.3.8.1 p.592: "the time from when the last bit of a Symbol is received at the input pins of one Pseudo Port to when the equivalent bit
/// is transmitted on the output pins of the other Pseudo Port"), in Symbol Times: the smallest lag at which every Symbol the Lane received (a live row of `rows_in`, the first quarter left out) comes out
/// again, identical, on the same Lane (`rows_out`). `None` when no lag up to 4096 does it, or fewer than 64 Symbols went through.
pub fn measure_latency(rows_in: &[([u16; 16], u16)], rows_out: &[([u16; 16], u16)], lane: usize) -> Option<usize> {
    let all: Vec<usize> = (0..rows_in.len()).filter(|&t| (rows_in[t].1 >> lane) & 1 == 0).collect();
    // (a de-skewing forwarder starts at the first marker: the first quarter of what went in is left out of the comparison)
    let live = &all[all.len() / 4..];
    if live.len() < 64 {
        return None;
    }
    (0..4096usize).find(|&lag| {
        let mut n = 0;
        for &t in live {
            let Some(o) = rows_out.get(t + lag) else { break };
            if (o.1 >> lane) & 1 != 0 || o.0[lane] != rows_in[t].0[lane] {
                return false;
            }
            n += 1;
        }
        n >= 64
    })
}

/// `PHY-RTF-15` / `PHY-RTF-16` (4.3.8.2 pp.592-593): "Retimer latency shall be less than the following limit" (Table 4-66), and with SRIS "less than the following limit for the current
/// supported Max_Payload_Size" (Table 4-67, `sris_mps`). `lags`: the latency of each Lane ([`measure_latency`]), in Symbol Times of `rate`.
pub fn check_latency(lags: &[Option<usize>], rate: RateIx, sris_mps: Option<u32>) -> Found {
    let id = if sris_mps.is_some() { "PHY-RTF-16" } else { "PHY-RTF-15" };
    let Some(limit) = latency_limit(rate, sris_mps) else {
        return vec![(id, format!("Max_Payload_Size {sris_mps:?} is not in Table 4-67"))];
    };
    let mut f = Found::new();
    for (l, lag) in lags.iter().enumerate() {
        match lag {
            Some(n) if *n >= limit => f.push((id, format!("lane {l}: latency {n} Symbol Times at rate {rate}, the limit is less than {limit} (SRIS Max_Payload_Size {sris_mps:?})"))),
            None => f.push((id, format!("lane {l}: no latency found: the symbols that went in did not come out"))),
            _ => {}
        }
    }
    f
}

/// `PHY-RTF-14` (4.3.1 p.565, 4.3.6.5 p.573): on the pins a Retimer forwards, the markers of 4.2.5.12 leave every forwarding Lane in the same Symbol Time. `rows`: the pin row
/// and electrical idle mask of every Symbol Time of one direction. Its own detector (the COM of an Ordered Set at 8b/10b; an EIEOS, SDS or SKP block start at 128b/130b; an SDS,
/// Control SKP OS or EIEOS at 1b/1b), not [`Deskew`]'s; a Lane that sends an EIOS in the Symbol Time (an L0p slot) is not asked for a marker.
pub fn check_deskew(rows: &[([u16; 16], u16)], w: usize, coding: Coding) -> Found {
    let n = rows.len();
    let live = |l: usize, t: usize| (rows[t].1 >> l) & 1 == 0;
    let mut mk = vec![vec![false; n]; w];
    let mut eios = vec![vec![false; n]; w];
    for l in 0..w {
        match coding {
            Coding::B8b10b => {
                let mut d = Decoder::default();
                for t in 0..n {
                    if !live(l, t) {
                        d.reset();
                        continue;
                    }
                    if let Dx::Sym { byte, k } | Dx::DispErr { byte, k } = d.decode(rows[t].0[l]) {
                        mk[l][t] = k && byte == k8::COM;
                    }
                }
            }
            Coding::B128 => {
                for t in 0..n {
                    if live(l, t) && (rows[t].0[l] >> 8) & 3 == 1 {
                        let b = rows[t].0[l] as u8;
                        mk[l][t] = matches!(b, 0x00 | 0xE1 | 0xAA | 0x99);
                        eios[l][t] = b == 0x66;
                    }
                }
            }
            Coding::B1b1b => {
                let eieos = super::flit::eieos_1b();
                let mut quiet = 0;
                for t in 0..n {
                    let sym = |k: usize| (t + k < n && live(l, t + k)).then(|| rows[t + k].0[l] as u8);
                    let at = |pat: &[u8]| pat.iter().enumerate().all(|(k, &p)| sym(k) == Some(p));
                    if t >= quiet && (at(&SDS8_1B) || at(&SKP8_1B) || at(&eieos)) {
                        mk[l][t] = true;
                        quiet = t + 40;
                    }
                    eios[l][t] = at(&EIOS8_1B);
                }
            }
        }
    }
    let mut f = Found::new();
    for t in 0..n {
        let part: Vec<usize> = (0..w).filter(|&l| live(l, t)).collect();
        if part.len() < 2 || !part.iter().any(|&l| mk[l][t]) {
            continue;
        }
        let missing: Vec<usize> = part.iter().copied().filter(|&l| !mk[l][t] && !eios[l][t]).collect();
        if !missing.is_empty() {
            f.push(("PHY-RTF-14", format!("symbol time {t}: a marker on lanes {:?} but not on {missing:?}", part.iter().filter(|&&l| mk[l][t]).collect::<Vec<_>>())));
            break;
        }
    }
    f
}

impl FwdLanes {
    /// De-skew the lanes (4.3.1, 4.3.6.5) with the markers of `coding` and `max` Symbol Times of allowed skew ([`lrx_skew_symbols`]) before anything else is done to them.
    pub fn with_deskew(mut self, coding: Coding, max: usize) -> FwdLanes {
        // the de-skew delay lines add 2 x LRX-SKEW .. 3 x LRX-SKEW Symbol Times to a Lane: the forwarder's own delay line is what is left of the latency it was given
        self.delay = self.delay.saturating_sub(3 * max);
        self.dsk = Some(Deskew::new(self.w, coding, max));
        self
    }

    /// The de-skew stage, if any (`errors`, `aligned`).
    pub fn deskew(&self) -> Option<&Deskew> {
        self.dsk.as_ref()
    }

    pub fn new_1b(w: usize, delay: usize) -> FwdLanes {
        let mut f = FwdLanes::new(w, delay);
        f.one_b = true;
        f
    }

    pub fn new(w: usize, delay: usize) -> FwdLanes {
        FwdLanes { delay, q: std::collections::VecDeque::new(), fault: false, w, ovr: [0; 16], dead: 0, l0p_slots: 0, parity: None, rxp: [RxParity::default(); 16], skp_stage: [0; 16], in_data: [0; 16], ctl_skp_rewritten: 0, parity_fault: false, dsk: None, one_b: false, b1: [OneB::default(); 16], rtp: None, rtp_fault: false }
    }

    /// 2.5 GT/s: set Retimer Present (and, when it was set already and the Retimer supports 16.0 GT/s or more, Two Retimers Present) in the Training Control symbol of every TS2
    /// that passes, on the pins (4.3.6.7 p.578). The lanes go through a decoder and an encoder, 16 symbol times of buffer.
    pub fn with_retimer_present(mut self, max_rate: RateIx) -> FwdLanes {
        self.rtp = Some(Rtp8::new(self.w, max_rate));
        self
    }

    /// TS2 whose Training Control symbol the 8b/10b forwarder rewrote.
    pub fn ts2_rewritten(&self) -> u64 {
        self.rtp.as_ref().map_or(0, |r| r.rewritten)
    }

    /// Overwrite the Retimer Data Parity bit `which` of the Control SKP OS this forwarder passes on (`skp`: the SKP symbol of the data rate, AAh at 8.0 / 16.0 GT/s, 99h above).
    pub fn with_ctl_skp_parity(mut self, which: RtParity, skp: u8) -> FwdLanes {
        self.parity = Some((which, skp));
        self
    }

    /// The Receiver side of the parity rewrite: one row of `lane` in; the row that goes on (the bit of symbol 4N+1 rewritten).
    fn parity_row(&mut self, l: usize, pin: u16) -> u16 {
        let Some((which, skp)) = self.parity else { return pin };
        let (hdr, b) = ((pin >> 8) & 3, pin as u8);
        // Data Block payload: 16 symbols after a sync header 10b
        if hdr == 2 {
            self.in_data[l] = 15;
            self.rxp[l].data_block(&[b]);
            return pin;
        }
        if self.in_data[l] > 0 && hdr == 0 {
            self.in_data[l] -= 1;
            self.rxp[l].data_block(&[b]);
            return pin;
        }
        if hdr == 1 {
            self.skp_stage[l] = if b == skp { 1 } else { 0 };
            if b == 0xE1 {
                self.rxp[l].sds();
            }
            return pin;
        }
        match self.skp_stage[l] {
            1 => {
                if b == 0x78 {
                    self.skp_stage[l] = 2;
                } else if b != skp {
                    self.skp_stage[l] = 0;
                }
                pin
            }
            2 => {
                self.skp_stage[l] = 0;
                let p = self.rxp[l].control_skp() ^ u8::from(self.parity_fault);
                self.ctl_skp_rewritten += 1;
                let nb = (b & !which.mask()) | if p & 1 != 0 { which.mask() } else { 0 };
                (pin & 0xFF00) | u16::from(nb)
            }
            _ => pin,
        }
    }

    /// One symbol time in, one out (electrical idle until the delay line is full).
    /// One symbol time of the 1b/1b forwarder: the Receiver per lane follows the stream (data parity, SDS, Control SKP OS), the Retimer bit of the Control SKP OS payload
    /// is overwritten as the symbols pass, the L0p slot passes unchanged unless `fault` (the EIOS is then sent on the lanes that received the SKP OS).
    #[allow(clippy::collapsible_if)]
    fn clock_1b(&mut self, row: &[u16; 16], mask: u16) -> ([u16; 16], u16) {
        let (mut r, mut m) = (*row, mask);
        let live: Vec<usize> = (0..self.w).filter(|&l| (mask >> l) & 1 == 0).collect();
        // symbols of a lane that is in electrical idle restart its Receiver
        for l in 0..self.w {
            if (mask >> l) & 1 != 0 {
                self.b1[l] = OneB::default();
            }
        }
        let (par_cfg, par_fault) = (self.parity, self.parity_fault);
        for &l in &live {
            let pin = row[l] as u8;
            let mut st = self.b1[l];
            if st.eios > 0 {
                // the faulty Retimer's EIOS on a lane that received the SKP OS
                let k = 16 - st.eios as usize;
                r[l] = u16::from(EIOS8_1B[k % 2]);
                st.eios -= 1;
                if st.eios == 0 {
                    self.dead |= 1 << l;
                }
                self.b1[l] = st;
                continue;
            }
            if st.skp > 0 {
                let idx = st.skp as usize;
                let mut out = pin;
                if idx >= 32 {
                    if let Some((which, _)) = par_cfg {
                        if let Some(bit) = payload_bit_1b(idx - 32, which) {
                            let p = st.skp_par ^ u8::from(par_fault);
                            out = (pin & !bit) | if p & 1 != 0 { bit } else { 0 };
                        }
                        if idx == 39 {
                            self.ctl_skp_rewritten += 1;
                        }
                    }
                }
                st.skp += 1;
                if st.skp == 40 {
                    st.skp = 0;
                    st.par = 0;
                    st.hist = [0; 8];
                }
                r[l] = (r[l] & 0xFF00) | u16::from(out);
                self.b1[l] = st;
                continue;
            }
            st.win.rotate_left(1);
            st.win[7] = pin;
            st.hist.rotate_left(1);
            st.hist[7] = st.par;
            st.n += 1;
            if st.sds > 0 {
                st.sds -= 1;
            } else {
                st.par ^= (ungray_byte(pin).count_ones() & 1) as u8;
            }
            if st.n >= 8 && st.win == SDS8_1B && st.sds == 0 {
                st.par = 0;
                st.sds = 8;
            } else if st.n >= 8 && st.win == SKP8_1B {
                st.skp_par = st.hist[0];
                st.skp = 8;
                st.par = st.hist[0];
            }
            self.b1[l] = st;
        }
        // an L0p slot: the lanes starting an EIOS and the lanes starting the SKP OS in the same symbol time; a faulty Retimer puts the EIOS on every lane
        let hit: Vec<(usize, bool)> = live.iter().filter(|&&l| self.b1[l].n >= 8 && self.b1[l].skp == 8 || self.b1[l].win == EIOS8_1B && self.b1[l].sds == 0 && self.b1[l].n >= 8).map(|&l| (l, self.b1[l].win == EIOS8_1B)).collect();
        if hit.iter().any(|h| h.1) && hit.iter().any(|h| !h.1) {
            self.l0p_slots += 1;
            if self.fault {
                for &(l, e) in &hit {
                    if !e {
                        // the symbols of the SKP OS already queued become EIOS symbols, the rest follow
                        let n = self.q.len();
                        for k in 0..7.min(n) {
                            let idx = n - 1 - k;
                            self.q[idx].0[l] = u16::from(EIOS8_1B[(7 - k) % 2]);
                        }
                        r[l] = u16::from(EIOS8_1B[7 % 2]);
                        self.b1[l].skp = 0;
                        self.b1[l].eios = 8;
                    }
                }
            }
        }
        for l in 0..self.w {
            if self.dead >> l & 1 != 0 {
                r[l] = 0;
                m |= 1 << l;
            }
        }
        self.q.push_back((r, m));
        if self.q.len() > self.delay {
            self.q.pop_front().unwrap()
        } else {
            ([0; 16], 0xffff)
        }
    }

    pub fn clock(&mut self, row: &[u16; 16], mask: u16) -> ([u16; 16], u16) {
        let (row_d, mask_d);
        let (row, mask) = if let Some(d) = self.dsk.as_mut() {
            (row_d, mask_d) = d.clock(row, mask);
            (&row_d, mask_d)
        } else {
            (row, mask)
        };
        if self.one_b {
            return self.clock_1b(row, mask);
        }
        if let Some(rt) = self.rtp.as_mut() {
            let (r, m) = rt.row(self.w, row, mask, self.rtp_fault);
            self.q.push_back((r, m));
            return if self.q.len() > self.delay { self.q.pop_front().unwrap() } else { ([0; 16], 0xffff) };
        }
        let (mut r, mut m) = (*row, mask);
        if self.parity.is_some() {
            for l in 0..self.w {
                if (mask >> l) & 1 == 0 {
                    r[l] = self.parity_row(l, r[l]);
                }
            }
        }
        // an L0p slot starts in this row: an Ordered Set block (sync 01b) on the lanes, EIOS (66h) on some and a SKP OS (not 66h) on the others
        let hdr = |l: usize| (row[l] >> 8) & 3;
        let live: Vec<usize> = (0..self.w).filter(|&l| (mask >> l) & 1 == 0).collect();
        if live.len() > 1 && live.iter().all(|&l| hdr(l) == 1) {
            let eios: Vec<bool> = live.iter().map(|&l| row[l] as u8 == 0x66).collect();
            let n = eios.iter().filter(|&&e| e).count();
            if n > 0 && n < live.len() {
                self.l0p_slots += 1;
                if self.fault {
                    for (k, &l) in live.iter().enumerate() {
                        if !eios[k] {
                            self.ovr[l] = 16;
                        }
                    }
                }
            }
        }
        for l in 0..self.w {
            if self.ovr[l] > 0 {
                r[l] = if self.ovr[l] == 16 { super::pins::pack(1, 0x66) } else { 0x66 };
                self.ovr[l] -= 1;
                if self.ovr[l] == 0 {
                    self.dead |= 1 << l;
                }
            } else if self.dead >> l & 1 != 0 {
                r[l] = 0;
                m |= 1 << l;
            }
        }
        self.q.push_back((r, m));
        if self.q.len() > self.delay {
            self.q.pop_front().unwrap()
        } else {
            ([0; 16], 0xffff)
        }
    }
}

/// The lanes that carry an EIOS and the lanes that carry a SKP OS in every Ordered Set block time of one direction's pins (128b/130b): the observation
/// `PHY-RTF-12` is checked on, in and out of a forwarder. Returns `(row, eios per lane, skp per lane)` for each block time with at least one EIOS lane.
pub fn eios_slots(rows: &[([u16; 16], u16)], w: usize) -> Vec<(usize, Vec<bool>, Vec<bool>)> {
    let mut v = vec![];
    for (i, (r, m)) in rows.iter().enumerate() {
        let hdr = |l: usize| (r[l] >> 8) & 3;
        let live: Vec<usize> = (0..w).filter(|&l| (m >> l) & 1 == 0 && hdr(l) == 1).collect();
        if live.is_empty() {
            continue;
        }
        let eios: Vec<bool> = (0..w).map(|l| live.contains(&l) && r[l] as u8 == 0x66).collect();
        let skp: Vec<bool> = (0..w).map(|l| live.contains(&l) && matches!(r[l] as u8, 0x99 | 0xAA)).collect();
        if eios.iter().any(|&e| e) {
            v.push((i, eios, skp));
        }
    }
    v
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::specphy::train::tests::to_rx;
    use crate::specphy::train::{Cfg, Ltssm, Role, RxOs, TxOs};

    fn ts1(ec: u8) -> TsMsg {
        let mut t = TsMsg::new(TsKind::Ts1);
        t.link = 0;
        t.lane = 0;
        t.rate_id = 0x3F | 0x80;
        t.ec = ec;
        t.preset = 7;
        t.pre = 3;
        t.cur = 18;
        t.post = 3;
        t.fs = 24;
        t.lf = 8;
        t
    }

    fn cfg() -> FwdCfg {
        let mut c = FwdCfg::new(3, false);
        c.fs = 22;
        c.lf = 7;
        c.preset = [5, 6];
        c.coef = [Coef { pre: 2, pre2: 0, cur: 21, post: 1 }, Coef { pre: 0, pre2: 0, cur: 20, post: 4 }];
        c
    }

    #[test]
    fn rewrites_follow_4_3_6_7() {
        let c = cfg();
        // EC 00b: the Transmitter's preset and coefficients of the direction it is forwarded in
        let t = forward_ts(&ts1(0), &c, Dir::Down, 2);
        assert_eq!((t.preset, t.pre, t.cur, t.post), (5, 2, 21, 1));
        let t = forward_ts(&ts1(0), &c, Dir::Up, 2);
        assert_eq!((t.preset, t.pre, t.cur, t.post), (6, 0, 20, 4));
        // EC 01b: FS and LF
        let t = forward_ts(&ts1(1), &c, Dir::Down, 2);
        assert_eq!((t.fs, t.lf), (22, 7));
        // EC 10b / 11b (requests and reflections): untouched
        let mut r = ts1(2);
        r.rate_id = 0x9E; // what this Retimer lets through of the Data Rate Identifier
        assert_eq!(forward_ts(&r, &c, Dir::Down, 2), r);
        // Data Rate Identifier: 32.0 GT/s and Flit Mode removed (this Retimer supports 16.0 GT/s, no Flit Mode); speed_change stays
        let t = forward_ts(&ts1(0), &c, Dir::Down, 2);
        assert_eq!(t.rate_id, 0x80 | 0x1E);
        // 2.5 GT/s TS2: Retimer Present, and Two Retimers Present when it came in set
        let mut t2 = TsMsg::new(TsKind::Ts2);
        t2.rate_id = 0x1E;
        let f = forward_ts(&t2, &c, Dir::Down, 0);
        assert_eq!(f.ctl & (CTL_RETIMER_PRESENT | CTL_TWO_RETIMERS), CTL_RETIMER_PRESENT);
        let f2 = forward_ts(&f, &c, Dir::Down, 0);
        assert_eq!(f2.ctl & (CTL_RETIMER_PRESENT | CTL_TWO_RETIMERS), CTL_RETIMER_PRESENT | CTL_TWO_RETIMERS);
        // Loopback cleared
        let mut lb = ts1(0);
        lb.ctl = CTL_LOOPBACK;
        assert_eq!(forward_ts(&lb, &c, Dir::Down, 0).ctl & CTL_LOOPBACK, 0);
        // a Retimer without Follower Loopback in Execution mode leaves it
        let mut c2 = c.clone();
        c2.follower_loopback = false;
        assert_eq!(forward_ts(&lb, &c2, Dir::Down, 0).ctl & CTL_LOOPBACK, CTL_LOOPBACK);
    }

    #[test]
    fn enhanced_link_behavior_control_at_2_5_gt_s() {
        let mut c = FwdCfg::new(4, false);
        c.eq_bypass = true;
        for (got, want) in [(0x40u8, 0x40u8), (0x80, 0), (0xC0, 0), (0, 0)] {
            let mut t = TsMsg::new(TsKind::Ts1);
            t.ctl = got;
            assert_eq!(forward_ts(&t, &c, Dir::Down, 0).ctl & CTL_ELBC, want, "{got:#x}");
        }
    }

    #[test]
    fn the_wire_parity_is_recomputed() {
        let c = cfg();
        let rx = ts1(0).syms_128();
        assert!(parity_ok_128(&rx));
        let ok = forward_wire_128(&rx, &c, Dir::Down, 2, false).unwrap();
        assert!(parity_ok_128(&ok));
        assert_ne!(ok[6..9], rx[6..9], "the setting was rewritten");
        assert!(check_wire_parity_128(&ok).is_empty());
        // a forwarder that copies the received parity is caught whenever the rewrite flips it (the new setting has the other parity)
        let mut caught = 0;
        for preset in 0..11u8 {
            let mut t = ts1(0);
            t.preset = preset;
            let rx = t.syms_128();
            let bad = forward_wire_128(&rx, &c, Dir::Down, 2, true).unwrap();
            if !check_wire_parity_128(&bad).is_empty() {
                caught += 1;
                assert_eq!(check_wire_parity_128(&bad)[0].0, "PHY-RTF-09");
            }
            assert!(check_wire_parity_128(&forward_wire_128(&rx, &c, Dir::Down, 2, false).unwrap()).is_empty());
        }
        assert!(caught > 0, "no received parity differed from the rewritten one");
    }

    #[test]
    fn skp_length_changes_by_one_step() {
        assert_eq!(skp_len_after(4, Coding::B8b10b, 1), Some(5));
        assert_eq!(skp_len_after(16, Coding::B128, -1), Some(12));
        assert_eq!(skp_len_after(40, Coding::B1b1b, 1), Some(48));
        assert_eq!(skp_len_after(40, Coding::B1b1b, 2), None, "one step at a time");
        assert_eq!(skp_len_after(24, Coding::B1b1b, -1), None, "below the shortest");
        assert_eq!(skp_len_after(16, Coding::B128, 0), Some(16));
    }

    // ---- the negative tests: each commits one defect and must raise exactly its rule

    fn only(f: Found, id: &str) {
        let ids: Vec<&str> = f.iter().map(|x| x.0).collect();
        assert_eq!(ids, vec![id], "{f:?}");
        let f_all = f;
        // every Base revision: the rule is reported where it exists and not where it does not
        for rev in crate::specrev::SpecRev::ALL {
            let f = crate::specrev::RevFilter { rev, applies: crate::specrev::test_applies };
            let kept = f.keep_found(f_all.clone());
            let want = rev == crate::specrev::SpecRev::V6_0 || crate::specrev::test_applies(id, rev.index());
            assert_eq!(!kept.is_empty(), want, "{id} at spec_rev {}", rev.label());
        }
    }

    #[test]
    fn a_correct_forward_raises_nothing() {
        let c = cfg();
        for (rx, dir, rate) in [(ts1(0), Dir::Down, 2), (ts1(1), Dir::Up, 3), (ts1(2), Dir::Down, 2), (TsMsg::new(TsKind::Ts2), Dir::Down, 0), (TsMsg::new(TsKind::Ts2), Dir::Up, 0)] {
            let tx = forward_ts(&rx, &c, dir, rate);
            assert!(check_ts(&rx, &tx, &c, dir, rate).is_empty(), "{:?}", check_ts(&rx, &tx, &c, dir, rate));
        }
    }

    #[test]
    fn negative_phy_rtf_01() {
        let c = cfg();
        let rx = ts1(0);
        let mut tx = forward_ts(&rx, &c, Dir::Down, 2);
        tx.lane = 3;
        only(check_ts(&rx, &tx, &c, Dir::Down, 2), "PHY-RTF-01");
    }
    #[test]
    fn negative_phy_rtf_02() {
        let c = cfg();
        let rx = ts1(1);
        let mut tx = forward_ts(&rx, &c, Dir::Down, 2);
        tx.fs = rx.fs;
        only(check_ts(&rx, &tx, &c, Dir::Down, 2), "PHY-RTF-02");
    }
    #[test]
    fn negative_phy_rtf_03() {
        let c = cfg();
        let rx = ts1(0);
        let mut tx = forward_ts(&rx, &c, Dir::Down, 2);
        tx.cur = rx.cur;
        only(check_ts(&rx, &tx, &c, Dir::Down, 2), "PHY-RTF-03");
    }
    #[test]
    fn negative_phy_rtf_04() {
        let c = cfg();
        let rx = ts1(0);
        let mut tx = forward_ts(&rx, &c, Dir::Down, 2);
        tx.rate_id |= 0x20; // 32.0 GT/s, which this Retimer does not support
        only(check_ts(&rx, &tx, &c, Dir::Down, 2), "PHY-RTF-04");
    }
    #[test]
    fn negative_phy_rtf_05() {
        let c = cfg();
        let mut rx = TsMsg::new(TsKind::Ts2);
        rx.rate_id = 0x1E;
        let mut tx = forward_ts(&rx, &c, Dir::Down, 0);
        tx.ctl &= !CTL_RETIMER_PRESENT;
        only(check_ts(&rx, &tx, &c, Dir::Down, 0), "PHY-RTF-05");
    }
    #[test]
    fn negative_phy_rtf_06() {
        let c = cfg();
        let mut rx = TsMsg::new(TsKind::Ts2);
        rx.rate_id = 0x1E;
        rx.ctl = CTL_RETIMER_PRESENT;
        let mut tx = forward_ts(&rx, &c, Dir::Down, 0);
        tx.ctl &= !CTL_TWO_RETIMERS;
        only(check_ts(&rx, &tx, &c, Dir::Down, 0), "PHY-RTF-06");
    }
    #[test]
    fn negative_phy_rtf_07() {
        let c = cfg();
        let mut rx = ts1(0);
        rx.ctl = CTL_LOOPBACK;
        let mut tx = forward_ts(&rx, &c, Dir::Down, 2);
        tx.ctl |= CTL_LOOPBACK;
        only(check_ts(&rx, &tx, &c, Dir::Down, 2), "PHY-RTF-07");
    }
    #[test]
    fn negative_phy_rtf_08() {
        let mut c = FwdCfg::new(4, false);
        c.follower_loopback = false;
        let mut rx = TsMsg::new(TsKind::Ts1);
        rx.ctl = 0xC0; // Modified TS requested, which this Retimer does not support
        let mut tx = forward_ts(&rx, &c, Dir::Down, 0);
        tx.ctl |= 0xC0;
        only(check_ts(&rx, &tx, &c, Dir::Down, 0), "PHY-RTF-08");
    }
    #[test]
    fn negative_phy_rtf_09() {
        let c = cfg();
        let mut found = false;
        for preset in 0..11u8 {
            let mut t = ts1(0);
            t.preset = preset;
            let bad = forward_wire_128(&t.syms_128(), &c, Dir::Down, 2, true).unwrap();
            let f = check_wire_parity_128(&bad);
            if !f.is_empty() {
                only(f, "PHY-RTF-09");
                found = true;
                break;
            }
        }
        assert!(found);
    }
    #[test]
    fn negative_phy_rtf_10() {
        only(check_skp(&[16, 16], &[12, 16], Coding::B128), "PHY-RTF-10");
        only(check_skp(&[16, 16], &[14, 14], Coding::B128), "PHY-RTF-10");
        assert!(check_skp(&[16, 16], &[12, 12], Coding::B128).is_empty());
        assert!(check_skp(&[40], &[48], Coding::B1b1b).is_empty());
    }
    #[test]
    fn negative_phy_rtf_11() {
        let c = cfg();
        let mut rx = TsMsg::new(TsKind::Ts2);
        rx.eq_ts = true;
        rx.ts2_preset = 7;
        let mut tx = forward_ts(&rx, &c, Dir::Up, 2);
        tx.ts2_preset = 4;
        only(check_ts(&rx, &tx, &c, Dir::Up, 2), "PHY-RTF-11");
        // Downstream it is permitted
        let mut tx = forward_ts(&rx, &c, Dir::Down, 2);
        tx.ts2_preset = 4;
        assert!(check_ts(&rx, &tx, &c, Dir::Down, 2).is_empty());
    }

    #[test]
    fn eios_forwarding_follows_4_3_6_5() {
        let act = [true, true, true, true];
        // training sets: only the lane that received it
        assert_eq!(forward_eios(&[false, true, false, false], &act, true, false).0, vec![false, true, false, false]);
        // data: an EIOS on any lane goes out on every forwarding lane, all of them idle
        assert_eq!(forward_eios(&[false, true, false, false], &act, false, false).0, vec![true; 4]);
        // an L0p down-size slot of a x4 link to x2: the two top lanes carry the EIOS, the others a SKP OS
        let (s, idle) = forward_eios(&[false, false, true, true], &act, false, true);
        assert_eq!((s, idle), (vec![false, false, true, true], vec![false, false, true, true]));
        // lanes that were not forwarding are not touched
        assert_eq!(forward_eios(&[true, true, false, false], &[true, true, false, false], false, false).0, vec![true, true, false, false]);
        // no EIOS, nothing
        assert_eq!(forward_eios(&[false; 4], &act, false, false).0, vec![false; 4]);
    }

    #[test]
    fn negative_phy_rtf_12() {
        let act = [true; 4];
        let eios = [false, false, true, true];
        // a forwarder that treats the L0p slot like any data EIOS idles the whole Link
        only(check_eios(&eios, &act, false, true, &[true; 4]), "PHY-RTF-12");
        // one that forwards only the lane that received it in a plain data stream leaves the others running
        only(check_eios(&[false, true, false, false], &act, false, false, &[false, true, false, false]), "PHY-RTF-12");
        assert!(check_eios(&eios, &act, false, true, &[false, false, true, true]).is_empty());
    }

    #[test]
    fn the_rx_parity_follows_4_3_6_7() {
        let mut p = RxParity::default();
        p.data_block(&[0x01, 0x03]);
        assert_eq!(p.current(), 1);
        p.data_block(&[0x07]);
        assert_eq!(p.current(), 0);
        p.data_block(&[0x80]);
        assert_eq!(p.control_skp(), 1);
        assert_eq!(p.current(), 0, "a Control SKP OS initialises the parity");
        p.data_block(&[0x01]);
        p.rate_change();
        assert_eq!(p.current(), 0);
        p.data_block(&[0x01]);
        p.sds();
        assert_eq!(p.current(), 0);
        assert_eq!(RtParity::of(false), RtParity::First);
        assert_eq!(RtParity::of(true), RtParity::Second);
    }

    fn ctl_skp(par: u8, r1: u8, r2: u8) -> Vec<u8> {
        let mut v = vec![0x99u8; 12];
        v.push(0x78);
        v.push((par << 7) | (r1 << 6) | (r2 << 5) | 0x0b);
        v.push(0x00);
        v.push(0x00);
        v
    }

    /// The pin rows of one lane of a 128b/130b stream: EIEOS, TS1 x3, SDS, data blocks, a SKP OS, data blocks, repeated `rep` times (the Ordered Set blocks of the markers of 4.2.5.12 and
    /// the TS1 between them), `pre` rows of the tail of a data block in front (what the lane carried before the stream).
    fn stream_128(rep: usize, pre: usize) -> Vec<u16> {
        let mut v: Vec<u16> = (0..pre).map(|i| (i as u16 * 37 + 11) & 0xFF).collect();
        let mut seed = 0x1234_5678u32;
        let mut rnd = move || {
            seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
            (seed >> 24) as u8
        };
        let block = |v: &mut Vec<u16>, sync: u8, first: u8, rest: &mut dyn FnMut() -> u8| {
            v.push(super::super::pins::pack(sync, first));
            for _ in 1..16 {
                v.push(u16::from(rest()));
            }
        };
        for _ in 0..rep {
            let mut ei = || 0xFF;
            block(&mut v, 1, 0x00, &mut ei);
            for _ in 0..3 {
                block(&mut v, 1, 0x1E, &mut rnd);
            }
            let mut sds = || 0x55;
            block(&mut v, 1, 0xE1, &mut sds);
            for _ in 0..10 {
                block(&mut v, 2, 0x31, &mut rnd);
            }
            let mut skp = || 0xAA;
            block(&mut v, 1, 0xAA, &mut skp);
            for _ in 0..10 {
                block(&mut v, 2, 0x47, &mut rnd);
            }
        }
        v
    }

    /// One lane of an 8b/10b stream: 200 TS1-like sets (COM, 15 data symbols), a SKP OS and 12 data symbols each, through the encoder (what the other tests of this file build inline).
    fn stream_8b(rep: usize) -> Vec<u16> {
        let mut enc = Encoder::new(0);
        let mut s: Vec<u16> = vec![];
        for i in 0..rep {
            let mut syms: Vec<(u8, bool)> = vec![(k8::COM, true)];
            syms.extend((1..16).map(|j| ((j * 7 + i) as u8, false)));
            syms.extend([(k8::COM, true), (k8::SKP, true), (k8::SKP, true), (k8::SKP, true)]);
            syms.extend((0..12).map(|j| ((j * 3 + i) as u8, false)));
            for (b, k) in syms {
                s.push(enc.encode(b, k));
            }
        }
        s
    }

    /// The same for 1b/1b: plain bytes, SDS (B1 C6 C6 C6 x4), a Control SKP OS (F0 0F x12, then 16 bytes of payload) and an EIEOS between random symbols.
    fn stream_1b(rep: usize, pre: usize) -> Vec<u16> {
        let mut seed = 0x9e37_79b9u32;
        let mut rnd = move || {
            seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
            u16::from((seed >> 24) as u8 | 1)
        };
        let mut v: Vec<u16> = (0..pre).map(|_| rnd() | 0x20).collect();
        for _ in 0..rep {
            v.extend(super::super::flit::eieos_1b().iter().map(|&b| u16::from(b)));
            v.extend(super::super::flit::sds_1b().iter().map(|&b| u16::from(b)));
            for _ in 0..90 {
                v.push(rnd());
            }
            for i in 0..24 {
                v.push(if i % 2 == 0 { 0xF0 } else { 0x0F });
            }
            for _ in 0..16 {
                v.push(rnd());
            }
            for _ in 0..90 {
                v.push(rnd());
            }
        }
        v
    }

    /// Four lanes of `stream` skewed by `skew[l]` Symbol Times (lane `l` at row `t` shows the stream at `t - skew[l]`; a lane in `late` carries its stream from row `from` on, electrical
    /// idle before) through `f`; returns the rows out (and the pin rows in, for the comparison).
    fn skewed(f: &mut FwdLanes, stream: &[u16], skew: [usize; 4], late: Option<(usize, usize)>, rows: usize) -> Vec<([u16; 16], u16)> {
        let mut out = vec![];
        for t in 0..rows {
            let (mut r, mut m) = ([0u16; 16], 0u16);
            for l in 0..4 {
                let off = t as i64 - skew[l] as i64;
                if off < 0 || off as usize >= stream.len() || late.is_some_and(|(ll, from)| ll == l && t < from) {
                    m |= 1 << l;
                } else {
                    r[l] = stream[off as usize];
                }
            }
            out.push(f.clock(&r, m));
        }
        out
    }

    /// The forwarder output of every lane must be the stream shifted by one constant common to the lanes (the de-skew), and the markers must leave together.
    fn aligned_stream(out: &[([u16; 16], u16)], stream: &[u16], lanes: &[usize], from: usize) -> bool {
        // the constant: lane 0's output at row t is stream[t - k]
        let k = (0..200usize).find(|&k| (from..from + 64).all(|t| t >= k && t - k < stream.len() && out[t].1 & 1 == 0 && out[t].0[lanes[0]] == stream[t - k]));
        let Some(k) = k else {
            eprintln!("no k: lane {} out[400..420] = {:03x?} mask {:x?} stream[300..320]={:03x?}", lanes[0], (from..from + 20).map(|t| out[t].0[lanes[0]]).collect::<Vec<_>>(), (from..from + 20).map(|t| out[t].1).collect::<Vec<_>>(), &stream[300..320]);
            return false;
        };
        for &l in lanes {
            for t in from..out.len().min(stream.len() + k) {
                if !(out[t].1 >> l & 1 == 0 && out[t].0[l] == stream[t - k]) {
                    eprintln!("k {k} lane {l} row {t}: out {:03x} mask {:x} want {:03x}", out[t].0[l], out[t].1, stream[t - k]);
                    return false;
                }
            }
        }
        true
    }

    #[test]
    fn negative_phy_rtf_14() {
        let rows = 3000;
        for (coding, stream, max) in [(Coding::B128, stream_128(4, 20), 6usize), (Coding::B1b1b, stream_1b(8, 20), 20)] {
            let skew = [0, max - 1, 2, max];
            // a Retimer that de-skews: the markers leave together and the lanes carry the same stream shifted by one constant
            let mut good = FwdLanes::new(4, 24).with_deskew(coding, max);
            let out = skewed(&mut good, &stream, skew, None, rows);
            assert_eq!(good.deskew().unwrap().errors, 0);
            assert_eq!(good.deskew().unwrap().aligned, 4);
            let f = check_deskew(&out, 4, coding);
            assert!(f.is_empty(), "{coding:?} {f:?}");
            assert!(aligned_stream(&out, &stream, &[0, 1, 2, 3], 400), "{coding:?}: the forwarded lanes are not the stream with one common delay");
            // a Retimer that does not (a plain delay line): the skew comes out as it came in
            let mut bad = FwdLanes::new(4, 24);
            let out = skewed(&mut bad, &stream, skew, None, rows);
            let f = check_deskew(&out, 4, coding);
            assert_eq!(f.iter().map(|x| x.0).collect::<Vec<_>>(), vec!["PHY-RTF-14"], "{coding:?} {f:?}");
        }
        // 8b/10b: the lanes through the encoder, the COM of the Ordered Sets
        {
            let mut enc: Vec<Encoder> = (0..4).map(Encoder::new).collect();
            let mut s: Vec<u16> = vec![];
            for i in 0..200 {
                // TS1-like sets (COM, 15 symbols), a SKP OS and idle data between
                let mut syms: Vec<(u8, bool)> = vec![(k8::COM, true)];
                syms.extend((1..16).map(|j| ((j * 7 + i) as u8, false)));
                syms.extend([(k8::COM, true), (k8::SKP, true), (k8::SKP, true), (k8::SKP, true)]);
                syms.extend((0..12).map(|j| ((j * 3 + i) as u8, false)));
                for (b, k) in syms {
                    s.push(enc[0].encode(b, k));
                }
            }
            let mut good = FwdLanes::new(4, 24).with_deskew(Coding::B8b10b, 5);
            let out = skewed(&mut good, &s, [0, 4, 1, 5], None, 2500);
            assert_eq!(good.deskew().unwrap().errors, 0);
            assert!(check_deskew(&out, 4, Coding::B8b10b).is_empty());
            let mut bad = FwdLanes::new(4, 24);
            let out = skewed(&mut bad, &s, [0, 4, 1, 5], None, 2500);
            assert_eq!(check_deskew(&out, 4, Coding::B8b10b).iter().map(|x| x.0).collect::<Vec<_>>(), vec!["PHY-RTF-14"]);
        }
    }

    /// Upconfigure (4.3.1 "including upconfigure cases"): a Lane that starts forwarding while the others do is aligned on their markers and joins the stream with the same delay; a
    /// Lane with more skew than LRX-SKEW is not forwarded (a Lane De-skew error).
    #[test]
    fn a_lane_that_joins_later_is_aligned_with_the_forwarding_lanes() {
        let stream = stream_128(6, 20);
        let mut f = FwdLanes::new(4, 24).with_deskew(Coding::B128, 6);
        let out = skewed(&mut f, &stream, [0, 3, 1, 5], Some((3, 700)), 4000);
        assert_eq!((f.deskew().unwrap().errors, f.deskew().unwrap().aligned), (0, 4));
        assert!(check_deskew(&out, 4, Coding::B128).is_empty());
        assert!(aligned_stream(&out, &stream, &[0, 1, 2], 400), "the three lanes");
        // the joiner shows the same stream with the same delay from its first marker on
        assert!(aligned_stream(&out, &stream, &[0, 1, 2, 3], 1500), "the four lanes after the joiner");
        assert!(out[1500].1 & 0xf == 0, "all four forward");
        // 5 symbol times more skew than the Receivers must handle: not aligned, not forwarded, the others unharmed
        let mut f = FwdLanes::new(4, 24).with_deskew(Coding::B128, 6);
        let out = skewed(&mut f, &stream, [0, 3, 1, 14], Some((3, 700)), 4000);
        assert!(f.deskew().unwrap().errors >= 1, "no de-skew error");
        assert!(out[3500].1 >> 3 & 1 == 1, "the lane that cannot be de-skewed is forwarded");
        assert!(check_deskew(&out, 4, Coding::B128).is_empty());
        assert!(aligned_stream(&out, &stream, &[0, 1, 2], 400));
    }

    /// The rows a forwarder was given (`skew` 0: the stream on every lane) and the rows it gave back.
    type Rows = Vec<([u16; 16], u16)>;

    fn through_forwarder(f: &mut FwdLanes, stream: &[u16], rows: usize) -> (Rows, Rows) {
        let mut rin = vec![];
        let mut rout = vec![];
        for t in 0..rows {
            let (mut r, mut m) = ([0u16; 16], 0xfff0u16);
            for l in 0..4 {
                if t < stream.len() {
                    r[l] = stream[t];
                    m &= !(1 << l);
                } else {
                    m |= 1 << l;
                }
            }
            rin.push((r, m));
            rout.push(f.clock(&r, m));
        }
        (rin, rout)
    }

    #[test]
    fn the_forwarders_latency_is_below_table_4_66_at_every_rate() {
        // the pins forwarder as the other tests build it (24 Symbol Times of delay), with and without the de-skew stage, at each coding
        for rate in 0u8..=5 {
            let (coding, stream) = match rate {
                0 | 1 => (Coding::B8b10b, stream_8b(60)),
                2..=4 => (Coding::B128, stream_128(2, 20)),
                _ => (Coding::B1b1b, stream_1b(4, 20)),
            };
            for deskew in [false, true] {
                let mut f = FwdLanes::new(4, 24);
                if deskew {
                    f = f.with_deskew(coding, lrx_skew_symbols(rate));
                }
                let (rin, rout) = through_forwarder(&mut f, &stream, stream.len() + 400);
                let lags: Vec<Option<usize>> = (0..4).map(|l| measure_latency(&rin, &rout, l)).collect();
                assert!(lags.iter().all(|l| l.is_some()), "rate {rate} deskew {deskew}: {lags:?}");
                let f = check_latency(&lags, rate, None);
                assert!(f.is_empty(), "rate {rate} deskew {deskew}: {lags:?} {f:?}");
                // the same with SRIS at every Max_Payload_Size
                for (mps, _) in LATENCY_LIMIT_SRIS {
                    let f = check_latency(&lags, rate, Some(mps));
                    assert!(f.is_empty(), "rate {rate} SRIS {mps}: {lags:?} {f:?}");
                }
                let bound = if deskew { 24.max(3 * lrx_skew_symbols(rate)) } else { 24 };
                assert!(lags.iter().all(|l| l.unwrap() <= bound), "{lags:?}");
            }
        }
    }

    #[test]
    fn negative_phy_rtf_15() {
        // 40 Symbol Times at 2.5 GT/s (limit: less than 32) and exactly the limit (not less)
        let stream = stream_8b(60);
        for (delay, rate, bad) in [(40usize, 0u8, true), (32, 0, true), (31, 0, false), (127, 3, false), (128, 3, true), (24, 5, false)] {
            let mut f = FwdLanes::new(4, delay);
            let (rin, rout) = through_forwarder(&mut f, &stream, stream.len() + 600);
            let lags: Vec<Option<usize>> = (0..4).map(|l| measure_latency(&rin, &rout, l)).collect();
            assert_eq!(lags[0], Some(delay));
            let found = check_latency(&lags, rate, None);
            assert_eq!(!found.is_empty(), bad, "delay {delay} rate {rate}: {found:?}");
            assert!(found.iter().all(|x| x.0 == "PHY-RTF-15"));
        }
        // a lane that never comes out: no latency
        assert_eq!(check_latency(&[None], 0, None)[0].0, "PHY-RTF-15");
    }

    #[test]
    fn negative_phy_rtf_16() {
        // with SRIS Table 4-67 applies: at 16.0 GT/s 130 Symbol Times are fine for 128 bytes? no: less than 130; and 4096 bytes allow up to 181
        let stream = stream_128(2, 20);
        for (delay, mps, bad) in [(129usize, 128u32, false), (130, 128, true), (181, 4096, false), (182, 4096, true), (140, 256, true), (140, 512, true), (140, 1024, false)] {
            let mut f = FwdLanes::new(4, delay);
            let (rin, rout) = through_forwarder(&mut f, &stream, stream.len() + 600);
            let lags: Vec<Option<usize>> = (0..4).map(|l| measure_latency(&rin, &rout, l)).collect();
            let found = check_latency(&lags, 3, Some(mps));
            assert_eq!(!found.is_empty(), bad, "delay {delay} MPS {mps}: {found:?}");
            assert!(found.iter().all(|x| x.0 == "PHY-RTF-16"));
        }
        // Table 4-67 is Table 4-66 plus 2 x (MPS + 28) / 154 (Equation 4-3, x1) rounded to the nearest, 256 at 32.0 GT/s
        for (mps, add) in [(128u32, 2usize), (256, 4), (512, 7), (1024, 14), (2048, 27), (4096, 54)] {
            assert_eq!(latency_limit(4, Some(mps)), Some(256 + add), "{mps}");
            assert_eq!(add, (2 * (mps as usize + 28) + 77) / 154, "{mps}");
        }
        assert_eq!(latency_limit(3, Some(100)), None);
    }

    #[test]
    fn negative_phy_rtf_13() {
        let rx = ctl_skp(1, 1, 1);
        // the First Retimer rewrites bit 6 with the parity it received (0) and nothing else
        let ok = forward_ctl_skp_128(&rx, 0, RtParity::First).unwrap();
        assert_eq!(ok[13], (1 << 7) | (1 << 5) | 0x0b);
        assert!(check_ctl_skp(&rx, &ok, 0, RtParity::First).is_empty());
        let second = forward_ctl_skp_128(&rx, 0, RtParity::Second).unwrap();
        assert_eq!(second[13], (1 << 7) | (1 << 6) | 0x0b);
        assert!(check_ctl_skp(&rx, &second, 0, RtParity::Second).is_empty());
        // forwarded unmodified (a Retimer that copies the Port parity) / wrong value / the other Retimer's bit / the Port's own Data Parity bit / the Margin CRC
        assert_eq!(check_ctl_skp(&rx, &rx, 0, RtParity::First).len(), 1);
        let mut bad = ok.clone();
        bad[13] ^= 0x40;
        assert_eq!(check_ctl_skp(&rx, &bad, 0, RtParity::First).len(), 1);
        let mut bad = ok.clone();
        bad[13] ^= 0x20;
        assert_eq!(check_ctl_skp(&rx, &bad, 0, RtParity::First).len(), 1);
        let mut bad = ok.clone();
        bad[13] ^= 0x80;
        assert_eq!(check_ctl_skp(&rx, &bad, 0, RtParity::First)[0].0, "PHY-RTF-13");
        let mut bad = ok;
        bad[13] ^= 0x01;
        assert_eq!(check_ctl_skp(&rx, &bad, 0, RtParity::First).len(), 1);
        // a Standard SKP OS (SKP_END 66h) is not a Control SKP OS
        assert!(forward_ctl_skp_128(&[0x99, 0x99, 0x99, 0x99, 0x78 ^ 0x1e, 0, 0, 0], 0, RtParity::First).is_none());
    }

    /// A Control SKP OS forwarded on the pins (`FwdLanes::with_ctl_skp_parity`): SDS, Data Blocks on a lane, the Control SKP OS the Port sent with its own parity in all three
    /// bits (4.2.8.2 p.534): the Retimer's bit leaves with the parity of the Data Block bits it received since the SDS, the other bits as they were; a Retimer that writes the inverse
    /// is caught by `PHY-RTF-13`.
    #[test]
    fn the_pins_forwarder_rewrites_the_retimer_parity_of_a_control_skp_os() {
        use crate::specphy::pins;
        for (fault, which) in [(false, RtParity::First), (false, RtParity::Second), (true, RtParity::First)] {
            let mut rows: Vec<[u16; 16]> = vec![];
            let mut push = |sync: u8, bytes: &[u8], off: bool| {
                for (i, &b) in bytes.iter().enumerate() {
                    let mut r = [0u16; 16];
                    for l in 0..2 {
                        r[l] = pins::pack(if i == 0 { sync } else { 0 }, if off { b.wrapping_add(l as u8) } else { b });
                    }
                    rows.push(r);
                }
            };
            let mut sds = vec![0xE1];
            sds.extend([0x55u8; 15]);
            push(1, &sds, false);
            // three Data Blocks: lane 0 carries bytes b, lane 1 b + 1
            let blocks: Vec<Vec<u8>> = (0..3u8).map(|k| (0..16u8).map(|i| 0x10 * k + i + 1).collect()).collect();
            for b in &blocks {
                push(2, b, true);
            }
            // the Control SKP OS the Port sent: Data Parity, First and Second Retimer Data Parity all set to the Port's own parity (here 1)
            let skp = ctl_skp(1, 1, 1);
            push(1, &skp, false);
            for _ in 0..40 {
                rows.push([0; 16]);
            }
            let mut fl = FwdLanes::new(2, 24).with_ctl_skp_parity(which, 0x99);
            fl.parity_fault = fault;
            let out: Vec<[u16; 16]> = rows.iter().map(|r| fl.clock(r, 0).0).collect();
            assert_eq!(fl.ctl_skp_rewritten, 2, "one Control SKP OS on each of the two lanes");
            // find the forwarded symbol 4N+1 of each lane: 24 rows later than it came in
            let at = rows.iter().position(|r| r[0] as u8 == 0x78).unwrap() + 1;
            for l in 0..2usize {
                // the parity the Retimer received on this lane: even parity of the payload bits since the SDS
                let par = blocks.iter().flatten().fold(0u8, |a, &b| a ^ (b.wrapping_add(l as u8).count_ones() & 1) as u8);
                let sent = out[at + 24][l] as u8;
                let rx_sym = rows[at][l] as u8;
                let want_bit = par ^ u8::from(fault);
                let (m_which, m_other) = match which {
                    RtParity::First => (0x40u8, 0x20u8),
                    RtParity::Second => (0x20u8, 0x40u8),
                };
                assert_eq!(u8::from(sent & m_which != 0), want_bit, "lane {l} {which:?} fault {fault}");
                assert_eq!(sent & !m_which, rx_sym & !m_which, "lane {l}: every other bit (the Port's Data Parity, the other Retimer's, the Margin CRC) is as received");
                assert_eq!(sent & m_other, rx_sym & m_other);
                let mut rxs = rows.iter().skip(at - 13).take(16).map(|r| r[l] as u8).collect::<Vec<_>>();
                let mut txs = out.iter().skip(at - 13 + 24).take(16).map(|r| r[l] as u8).collect::<Vec<_>>();
                rxs.truncate(16);
                txs.truncate(16);
                let f = check_ctl_skp(&rxs, &txs, par, which);
                assert_eq!(f.is_empty(), !fault, "lane {l} fault {fault}: {f:?}");
            }
        }
    }

    #[test]
    fn every_rule_has_a_named_negative_test() {
        let src = include_str!("retfwd.rs");
        let md = include_str!("../../../../docs/ref/pcie-phy/rules.md");
        for r in RULES {
            assert!(md.contains(r.id), "{} missing from rules.md", r.id);
            let f = format!("fn negative_{}()", r.id.to_lowercase().replace('-', "_"));
            assert!(src.contains(&f), "{}: no test {f}", r.id);
            assert!(!r.cite.is_empty());
        }
    }

    // ---- two cores through a Retimer in Forwarding mode, one slot of latency per hop

    /// DSP - n Retimers (Forwarding mode) - USP at the OS level; every training set a Retimer forwards is checked against its rules.
    fn through(retimers: usize, target: RateIx, rcfg: &FwdCfg) -> (Ltssm, Ltssm, Vec<(&'static str, String)>) {
        let mut cd = Cfg::new(Role::Dsp, 1, 4);
        let mut cu = Cfg::new(Role::Usp, 1, 4);
        cd.retimer_detect = true;
        cu.retimer_detect = true;
        cd.two_retimers_detect = true;
        cu.two_retimers_detect = true;
        cd.target = target;
        let (mut d, mut u) = (Ltssm::new(cd), Ltssm::new(cu));
        d.request_speed(target);
        let mut found = Vec::new();
        let mut dtx = vec![TxOs::Quiet];
        let mut utx = vec![TxOs::Quiet];
        // one pipeline stage per Retimer in each direction
        let mut down: Vec<Vec<RxOs>> = vec![vec![RxOs::Quiet]; retimers];
        let mut up: Vec<Vec<RxOs>> = vec![vec![RxOs::Quiet]; retimers];
        let fwd = |o: &RxOs, dir: Dir, rate: RateIx, found: &mut Vec<(&'static str, String)>| -> RxOs {
            match o {
                RxOs::Ts(m) => {
                    let t = forward_ts(m, rcfg, dir, rate);
                    found.extend(check_ts(m, &t, rcfg, dir, rate));
                    RxOs::Ts(t)
                }
                x => x.clone(),
            }
        };
        for _ in 0..400_000u64 {
            let rate = d.rate().min(u.rate());
            // what each end receives: the last Retimer's output towards it
            let drx = if retimers == 0 { to_rx(&utx[0]) } else { up[0][0].clone() };
            let urx = if retimers == 0 { to_rx(&dtx[0]) } else { down[retimers - 1][0].clone() };
            dtx = d.step(&[Some(drx)], true);
            utx = u.step(&[Some(urx)], true);
            // the pipelines move: Down: DSP -> R0 -> R1 ... -> USP; Up: USP -> R(n-1) -> ... -> R0 -> DSP
            for r in (0..retimers).rev() {
                let input_down = if r == 0 { to_rx(&dtx[0]) } else { down[r - 1][0].clone() };
                down[r][0] = fwd(&input_down, Dir::Down, rate, &mut found);
                let input_up = if r == retimers - 1 { to_rx(&utx[0]) } else { up[r + 1][0].clone() };
                up[r][0] = fwd(&input_up, Dir::Up, rate, &mut found);
            }
            if d.is_l0() && u.is_l0() && d.rate() == target && u.rate() == target {
                break;
            }
        }
        (d, u, found)
    }

    #[test]
    fn a_link_through_a_forwarding_retimer_trains_and_both_ports_see_the_retimer() {
        let c = FwdCfg::new(4, false);
        for target in [0u8, 2, 3, 4] {
            let (d, u, found) = through(1, target, &c);
            assert!(d.is_l0() && u.is_l0() && d.rate() == target, "target {target}: {:?} {:?} rate {} {}", d.state(), u.state(), d.rate(), u.rate());
            assert!(found.is_empty(), "target {target}: {found:?}");
            assert!(d.retimer_present_detected && u.retimer_present_detected, "target {target}: both Ports saw Retimer Present");
            assert!(!d.two_retimers_detected && !u.two_retimers_detected, "target {target}: one Retimer");
        }
    }

    #[test]
    fn two_forwarding_retimers_set_two_retimers_present() {
        let c = FwdCfg::new(4, false);
        let (d, u, found) = through(2, 3, &c);
        assert!(d.is_l0() && u.is_l0() && d.rate() == 3, "{:?} {:?}", d.state(), u.state());
        assert!(found.is_empty(), "{found:?}");
        assert!(d.two_retimers_detected && u.two_retimers_detected);
    }
}
