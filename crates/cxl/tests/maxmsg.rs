// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The per-flit (68B, CXL-FL6) and per-128B-group (256B, CXL-XF7) message maxima as pairs for every message kind: a flit with exactly the maximum passes, one message more
//! reports the rule's own ID. The flits are built by a generator that packs a kind densely (full slots first, a partial slot last) from the format tables, so the test follows
//! the tables the model uses. A data header is followed by its data slots (four per header), so the headers of one kind are at least 4n + 1 slots apart: the generator chains
//! them and the test asserts which maxima that makes unreachable (the maximum + 1 cannot occur: the mutant of the table entry is equivalent, and the assertion proves it).

mod common;

use common::linkneg::*;
use cxl::chk256::*;
use cxl::flex::Dir;
use cxl::flit256 as f2;
use cxl::flit68::*;
use cxl::ll::Ll;
use cxl::msg::{Kind, Msg};

fn dir_of(k: Kind) -> Dir {
    if k.upstream() { Dir::Up } else { Dir::Dn }
}

fn mk(k: Kind, i: u16) -> Option<Msg> {
    Some(Msg { id: i, ..Msg::new(k) })
}

/// Valid prefix of `fmt` that carries `want` messages of `k` at most (other kinds in it must not be data headers unless `k` is one): (valid length, messages of `k` in it).
fn plan(fmt: &[Kind], k: Kind, want: usize) -> (usize, usize) {
    let (mut len, mut got) = (0, 0);
    for (p, x) in fmt.iter().enumerate() {
        if got == want {
            break;
        }
        if *x == k {
            got += 1;
            len = p + 1;
        } else if x.is_dh() && !k.is_dh() || k.is_dh() && *x != k {
            break;
        } else if got == 0 && p > 0 {
            // other kinds before the first message of `k` are valid messages as well
        }
    }
    (len, got)
}

fn fill(fmt: &[Kind], valid: usize, id: &mut u16) -> Vec<Option<Msg>> {
    (0..fmt.len())
        .map(|p| {
            if p < valid {
                *id += 1;
                mk(fmt[p], *id)
            } else {
                None
            }
        })
        .collect()
}

/// 68B: slots holding exactly `target` valid messages of kind `k` (None: not reachable in one flit).
fn pack68(k: Kind, target: usize) -> Option<[Slot; 4]> {
    let dir = dir_of(k);
    let mut slots = empty_slots(dir);
    let fmts = |s: usize| -> Vec<(u8, &'static [Kind])> { (0..8u8).filter_map(|f| (if s == 0 { h_format(dir, f) } else { g_format(dir, f) }).map(|x| (f, x))).collect() };
    let mut left = target;
    let mut id = 0u16;
    if k.is_dh() {
        // a data header is followed by its data slots: one slot holds the headers, data fills the slots after it, earlier slots stay empty
        let (s, f, fm, (len, got)) = (0..4).flat_map(|s| fmts(s).into_iter().map(move |(f, fm)| (s, f, fm, plan(fm, k, target)))).max_by_key(|x| (x.3.1, x.0))?;
        if got < target {
            return None;
        }
        for (t, sl) in slots.iter_mut().enumerate() {
            if t == s {
                *sl = Slot::Msgs(f, fill(fm, len, &mut id));
            } else if t > s {
                *sl = Slot::Data([t as u8; 16]);
            } else if let Some((f, _)) = fmts(t).into_iter().find(|(_, fm)| fm.iter().all(|x| x.cache() != k.cache())) {
                *sl = Slot::Msgs(f, vec![]);
            }
        }
        return Some(slots);
    }
    for (s, slot) in slots.iter_mut().enumerate() {
        if left == 0 {
            break;
        }
        let (f, fm, (len, got)) = fmts(s).into_iter().map(|(f, fm)| (f, fm, plan(fm, k, left))).max_by_key(|x| (x.2.1, std::cmp::Reverse(x.2.0)))?;
        if got == 0 {
            // an empty slot uses a format of the other protocol (an earlier free position would make later messages of `k` badly packed)
            if let Some((f, _)) = fmts(s).into_iter().find(|(_, fm)| fm.iter().all(|x| x.cache() != k.cache())) {
                *slot = Slot::Msgs(f, vec![]);
            }
            continue;
        }
        *slot = Slot::Msgs(f, fill(fm, len, &mut id));
        left -= got;
    }
    (left == 0).then_some(slots)
}

#[test]
fn max_messages_per_68b_flit_pairs() {
    let mut unreachable = vec![];
    for k in Kind::ALL {
        let mx = Ll::max_per_flit(k);
        if mx == 0 {
            continue;
        }
        let dir = dir_of(k);
        let h = Hdr { sz: true, ..Hdr::default() };
        let at = pack68(k, mx).unwrap_or_else(|| panic!("{mx} messages of {k:?} are not reachable in one flit"));
        let mut c = init_checker(cxl::llchk::LlChkCfg { mdh: true, ..Default::default() }, 31).0;
        tx(&mut c, dir, proto(dir, h, at));
        assert!(c.r.is_clean(), "{k:?} x{mx}: {:?}", c.r.v);
        match pack68(k, mx + 1) {
            Some(over) => {
                let mut c = init_checker(cxl::llchk::LlChkCfg { mdh: true, ..Default::default() }, 31).0;
                tx(&mut c, dir, proto(dir, h, over));
                assert_eq!(c.r.ids(), vec!["CXL-FL6"], "{k:?} x{}", mx + 1);
            }
            None => unreachable.push(k),
        }
    }
    // the maximum + 1 cannot be packed into one flit for the data headers (data slots follow the header) and for D2H Req (four slots hold one request each: the maximum is the
    // geometric capacity of the flit): the mutants of those table entries that raise the maximum are equivalent
    assert_eq!(unreachable, vec![Kind::D2hReq, Kind::D2hDh, Kind::H2dDh, Kind::M2sRwd, Kind::S2mDrs]);
}

/// 256B: slots holding `target` valid messages of kind `k`, packed densely from slot 0. A data header is followed by 4n data slots, the next header of the kind goes after
/// them. Returns the slots and the largest count of `k` in any 8-slot window (the 128B groups).
fn pack256(k: Kind, target: usize, start: usize) -> Option<(Vec<f2::Slot>, usize)> {
    let dir = dir_of(k);
    let mut slots = x2slots(dir);
    let mut left = target;
    let mut id = 0u16;
    let mut s = start;
    let mut per_slot = [0usize; 15];
    while left > 0 {
        if s >= 15 {
            return None;
        }
        let h = s == 0;
        let (f, fm, (len, got)) = (0..16u8).filter_map(|f| f2::format(dir, f, h).map(|x| (f, x))).map(|(f, fm)| (f, fm, plan(fm, k, left))).max_by_key(|x| (x.2.1, std::cmp::Reverse(x.2.0)))?;
        if got == 0 {
            return None;
        }
        slots[s] = f2::Slot::Msgs(f, fill(fm, len, &mut id));
        per_slot[s] = got;
        left -= got;
        if k.is_dh() {
            for t in 1..=4 * got {
                if s + t < 15 {
                    slots[s + t] = f2::Slot::Data([7; 16]);
                }
            }
            s += 4 * got;
        }
        s += 1;
    }
    // a data header chain leaves data slots after it: fill the rest of the flit with data when a header was placed
    let win = |a: usize| -> usize {
        let hi = (a + 8).min(15);
        per_slot[a..hi].iter().sum()
    };
    let w = [0, 4, 8].into_iter().map(win).max().unwrap_or(0);
    Some((slots, w))
}

#[test]
fn max_messages_per_128b_group_pairs() {
    let mut equivalent = vec![];
    for k in Kind::ALL {
        let mx = f2::max_group(k);
        let dir = dir_of(k);
        let feed = |slots: Vec<f2::Slot>| {
            let mut c = x2_init();
            // the peer returns credits of the channel of `k`
            if let Some((class, idx)) = f2::crd_class(k) {
                let enc = f2::crd_enc(idx, 16).expect("crd") as u16;
                c.feed(X2Ev::Flit(dir.other(), Src::CacheMem, x2flit(dir.other(), f2::FlitType::CacheMem, true, x2slots(dir.other()), enc << (5 * class))));
            }
            c.feed(X2Ev::Flit(dir, Src::CacheMem, x2flit(dir, f2::FlitType::CacheMem, true, slots, 0)));
            c.r.ids()
        };
        // exactly the maximum in the fullest window: some start slot gives it
        let at = (0..4).filter_map(|st| pack256(k, mx, st)).find(|(_, w)| *w == mx).unwrap_or_else(|| panic!("{mx} x {k:?} not reachable"));
        assert_eq!(feed(at.0), Vec::<&str>::new(), "{k:?} x{mx}");
        // one more in a window: reaches the rule, unless the headers are too far apart (data headers)
        match (0..4).filter_map(|st| pack256(k, mx + 1, st)).find(|(_, w)| *w > mx) {
            Some((over, w)) => {
                assert_eq!(w, mx + 1);
                assert_eq!(feed(over), vec!["CXL-XF7"], "{k:?} x{}", mx + 1);
            }
            None => equivalent.push(k),
        }
    }
    // data headers: the headers of one kind are 4n + 1 slots apart, so no 8-slot window holds more than the maximum (M2S RwD: two, five slots apart)
    assert!(equivalent.iter().all(|k| k.is_dh()), "{equivalent:?}");
    assert_eq!(equivalent.len(), 4, "{equivalent:?}");
}
