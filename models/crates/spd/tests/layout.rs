// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The layout gates: every bit of the 1024 bytes belongs to exactly one field row per module kind; the typed model has one member per row
//! and decodes / encodes losslessly any bytes; every defined bit changes the decoded image.

use periph::Rng;
use spd::image::{Base, Camm2Annex, Common, OtherAnnex, SolderAnnex, Socamm2Annex, Tail};
use spd::layout::{Applies, FIELDS, Kind, ModuleKind};
use spd::part::reference;
use spd::{IMAGE_LEN, Spd};
use std::collections::BTreeSet;

fn kinds() -> Vec<ModuleKind> {
    vec![ModuleKind::SolderDown, ModuleKind::Camm2, ModuleKind::Socamm2, ModuleKind::Other(1)]
}

#[test]
fn every_bit_belongs_to_exactly_one_row_per_module_kind() {
    for kind in kinds() {
        let mut owner: Vec<Vec<&str>> = vec![vec![]; IMAGE_LEN * 8];
        for f in FIELDS.iter().filter(|f| kind.has(f.applies)) {
            assert!(f.first <= f.last && usize::from(f.last) < IMAGE_LEN, "{}", f.id);
            assert!(f.hi >= f.lo && f.hi <= 7, "{}", f.id);
            for b in f.first..=f.last {
                for bit in f.lo..=f.hi {
                    owner[usize::from(b) * 8 + usize::from(bit)].push(f.id);
                }
            }
        }
        for (i, o) in owner.iter().enumerate() {
            assert_eq!(o.len(), 1, "{kind:?}: byte {} bit {} is owned by {o:?}", i / 8, i % 8);
        }
    }
}

#[test]
fn field_ids_are_unique_and_the_table_is_ordered_by_first_byte_within_a_module_kind() {
    let ids: BTreeSet<&str> = FIELDS.iter().map(|f| f.id).collect();
    assert_eq!(ids.len(), FIELDS.len(), "duplicate field id");
    for kind in kinds() {
        let rows: Vec<_> = FIELDS.iter().filter(|f| kind.has(f.applies)).collect();
        for w in rows.windows(2) {
            assert!(w[0].first <= w[1].first, "{kind:?}: {} before {}", w[0].id, w[1].id);
        }
    }
}

#[test]
fn the_typed_model_has_one_member_per_applicable_row() {
    let base: Vec<&str> = [Base::IDS, Common::IDS, Tail::IDS].concat();
    let annex = |k: ModuleKind| -> Vec<&'static str> {
        match k {
            ModuleKind::SolderDown => SolderAnnex::IDS.to_vec(),
            ModuleKind::Camm2 => Camm2Annex::IDS.to_vec(),
            ModuleKind::Socamm2 => Socamm2Annex::IDS.to_vec(),
            ModuleKind::Other(_) => OtherAnnex::IDS.to_vec(),
        }
    };
    for kind in kinds() {
        let mut have: Vec<&str> = base.clone();
        have.extend(annex(kind));
        have.sort_unstable();
        let mut want: Vec<&str> = FIELDS.iter().filter(|f| kind.has(f.applies)).map(|f| f.id).collect();
        want.sort_unstable();
        assert_eq!(have, want, "{kind:?}");
    }
    // a row exists for every module kind: Applies::A rows are in all, the annex rows in exactly one
    for f in FIELDS.iter().filter(|f| f.applies != Applies::A) {
        assert!(f.first >= 240 && f.last <= 447, "{}: annex rows live in 240~447", f.id);
    }
}

#[test]
fn decode_then_encode_is_the_identity_on_any_bytes() {
    let mut rng = Rng::new(0x5bd1);
    for _ in 0..200 {
        let mut b = [0u8; IMAGE_LEN];
        b.iter_mut().for_each(|x| *x = rng.byte());
        // spread over every overlay
        b[3] = (b[3] & 0xF0) | [0xB, 0x8, 0x9, 0x1, 0xA, 0x0][rng.below(6) as usize];
        let s = Spd::from_bytes(&b).unwrap();
        assert_eq!(s.to_bytes(), b);
        assert_eq!(Spd::from_bytes(&s.to_bytes()).unwrap(), s);
    }
}

#[test]
fn every_byte_value_at_every_position_round_trips() {
    for kind in ModuleKind::DEFINED {
        let base = reference(kind).to_bytes();
        for i in 0..IMAGE_LEN {
            for v in 0..=255u8 {
                let mut b = base;
                b[i] = v;
                assert_eq!(Spd::from_bytes(&b).unwrap().to_bytes(), b, "{kind:?} byte {i} = {v:#04x}");
            }
        }
    }
}

#[test]
fn every_bit_of_the_image_is_visible_in_the_decoded_model() {
    // the model has no hidden state: flipping any single bit changes the decoded image (so no row is dropped by decode)
    for kind in ModuleKind::DEFINED {
        let base = reference(kind).to_bytes();
        let want = Spd::from_bytes(&base).unwrap();
        for i in 0..IMAGE_LEN {
            for bit in 0..8 {
                let mut b = base;
                b[i] ^= 1 << bit;
                assert_ne!(Spd::from_bytes(&b).unwrap(), want, "{kind:?}: bit {bit} of byte {i} is not decoded");
            }
        }
    }
}

#[test]
fn wrong_lengths_are_errors_not_panics() {
    for n in [0usize, 1, 511, 1023, 1025, 2048] {
        assert!(Spd::from_bytes(&vec![0u8; n]).is_err(), "{n}");
    }
}

#[test]
fn kinds_follow_key_byte_3() {
    assert_eq!(ModuleKind::from_code(0x0B), ModuleKind::SolderDown);
    assert_eq!(ModuleKind::from_code(0x8), ModuleKind::Camm2);
    assert_eq!(ModuleKind::from_code(0x9), ModuleKind::Socamm2);
    // hybrid bits do not change the annex (Annex A.1: "0xHB")
    assert_eq!(ModuleKind::from_code(0x9B), ModuleKind::SolderDown);
    assert_eq!(ModuleKind::from_code(0x1), ModuleKind::Other(1));
    for k in ModuleKind::DEFINED {
        assert_eq!(ModuleKind::from_code(k.code()), k);
    }
    assert!(FIELDS.iter().any(|f| f.kind == Kind::F));
}
