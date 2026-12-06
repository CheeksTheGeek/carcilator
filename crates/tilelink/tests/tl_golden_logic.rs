// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The golden memory and invariant checker of the TL-C systems (`cache.rs`: [`Golden`]) and the block helpers: the data-value invariant ("every valid
//! copy equals the golden line") and the single-writer / multiple-reader invariant (TL 8.2: at most one Trunk copy, and no Branch copy next to it),
//! the learning of write-backs of agents that report nothing, and the end-of-run check against the hub's memory and directory.

#![allow(clippy::needless_range_loop)]
use tilelink::Perm;
use tilelink::cache::*;

#[test]
fn block_helpers_follow_their_definitions() {
    assert_eq!((LINE_BYTES, WORDS), (64, 8));
    // init_word(line, w) = line * 0x9E3779B97F4A7C15 ^ w << 56 ^ 0x12345678
    assert_eq!(init_word(0, 0), 0x1234_5678);
    assert_eq!(init_word(0, 3), 0x1234_5678 ^ (3u64 << 56));
    assert_eq!(init_word(2, 5), 2u64.wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ (5u64 << 56) ^ 0x1234_5678);
    let l = init_line(3);
    for w in 0..WORDS {
        assert_eq!(l[w], init_word(3, w));
    }
    // line <-> bytes: little endian, word 0 first
    let b = line_bytes(&l);
    assert_eq!(b.len(), 64);
    assert_eq!(&b[..8], &l[0].to_le_bytes());
    assert_eq!(&b[56..], &l[7].to_le_bytes());
    assert_eq!(line_from_bytes(&b), l);
    let mut b2 = [0u8; 64];
    for (i, x) in b2.iter_mut().enumerate() {
        *x = i as u8;
    }
    let l2 = line_from_bytes(&b2);
    assert_eq!(l2[0], 0x0706_0504_0302_0100);
    assert_eq!(l2[7], 0x3f3e_3d3c_3b3a_3938);
    // init_byte: byte `addr - base` of the initial memory
    let base = 0x4000_0000u64;
    for off in [0u64, 1, 7, 8, 63, 64, 65, 130, 200] {
        let line = (off / 64) as usize;
        let want = line_bytes(&init_line(line))[(off % 64) as usize];
        assert_eq!(init_byte(base, base + off), want, "offset {off}");
    }
}

#[test]
fn the_golden_starts_as_the_initial_memory_and_follows_stores() {
    let g = Golden::new(3, 2);
    for l in 0..3 {
        assert_eq!(g.line(l), init_line(l));
        for w in 0..WORDS {
            assert_eq!(g.word(l, w), init_word(l, w));
        }
        assert_eq!(g.perms(l), vec![Perm::N, Perm::N]);
    }
    assert_eq!(g.stores(), 0);
    g.store(1, 4, 77);
    assert_eq!((g.word(1, 4), g.stores()), (77, 1));
    g.store(1, 4, 78);
    g.store(2, 0, 5);
    assert_eq!((g.word(1, 4), g.word(2, 0), g.stores()), (78, 5, 3));
    assert_eq!(g.line(0), init_line(0));
    // bytes: read_bytes / write_bytes
    assert_eq!(g.read_bytes(1, 32, 8), 78u64.to_le_bytes().to_vec());
    g.write_bytes(1, &[(32, 0xaa), (39, 0xbb)]);
    let mut want = 78u64.to_le_bytes();
    want[0] = 0xaa;
    want[7] = 0xbb;
    assert_eq!(g.read_bytes(1, 32, 8), want.to_vec());
    assert_eq!(g.stores(), 4, "a byte write is a store");
    assert_eq!(g.word(1, 3), init_word(1, 3), "the neighbouring words are untouched");
    g.write_bytes(1, &[]);
    assert_eq!(g.stores(), 5);
}

#[test]
fn a_report_checks_the_copy_against_the_golden_and_the_single_writer_invariant() {
    let g = Golden::new(2, 3);
    let l0 = init_line(0);
    // clean reports: a Branch copy equal to the golden, a second one, no copy at all (its data is not compared)
    assert!(g.report(0, 0, Perm::B, &l0, false).is_empty());
    assert!(g.report(1, 0, Perm::B, &l0, false).is_empty());
    assert!(g.report(2, 0, Perm::N, &[0; WORDS], false).is_empty());
    // a Branch copy with a wrong word
    let mut bad = l0;
    bad[3] ^= 0x10;
    let e = g.report(0, 0, Perm::B, &bad, false);
    assert_eq!(e, vec![format!("client 0 holds line 0 as B with word 3 = {:#x}, golden {:#x}", bad[3], l0[3])]);
    // the first differing word is the one named
    bad[1] ^= 1;
    assert!(g.report(0, 0, Perm::B, &bad, false)[0].contains("word 1 ="));
    assert!(g.report(0, 0, Perm::B, &l0, false).is_empty());
    // a Trunk copy next to a Branch copy: single-writer violated; Trunk next to Trunk likewise; Trunk alone is fine
    let e = g.report(2, 0, Perm::T, &l0, false);
    assert_eq!(e.len(), 1);
    assert!(e[0].starts_with("single-writer / multiple-reader violated on line 0: holders ["), "{e:?}");
    assert!(e[0].contains("(2, T)") && e[0].contains("(0, B)"), "{e:?}");
    assert!(!g.report(0, 0, Perm::N, &[0; WORDS], false).is_empty(), "client 1 still holds Branch next to the Trunk of client 2");
    assert!(g.report(1, 0, Perm::N, &[0; WORDS], false).is_empty(), "now client 2 is the only holder");
    assert_eq!(g.perms(0), vec![Perm::N, Perm::N, Perm::T]);
    // two Trunk copies (no Branch involved)
    let e = g.report(0, 0, Perm::T, &l0, true);
    assert_eq!(e.len(), 1, "{e:?}");
    assert!(g.report(0, 0, Perm::N, &[0; WORDS], false).is_empty());
    // another line is independent
    assert!(g.report(0, 1, Perm::T, &init_line(1), true).is_empty());
    assert!(g.report(1, 1, Perm::B, &init_line(1), false).len() == 1);
    // only words 0..n_cmp are compared when the golden has fewer
    let g2 = Golden::with_words(1, 1, 4);
    let mut l = init_line(0);
    l[6] ^= 1;
    assert!(g2.report(0, 0, Perm::B, &l, false).is_empty(), "word 6 belongs to an agent that does not report");
    l[3] ^= 1;
    assert_eq!(g2.report(0, 0, Perm::B, &l, false).len(), 1);
}

#[test]
fn report_perm_is_the_single_writer_check_alone() {
    let g = Golden::new(1, 3);
    assert!(g.report_perm(0, 0, Perm::B).is_empty());
    assert!(g.report_perm(1, 0, Perm::B).is_empty());
    assert!(g.report_perm(2, 0, Perm::B).is_empty());
    let e = g.report_perm(2, 0, Perm::T);
    assert_eq!(e.len(), 1);
    assert!(e[0].starts_with("single-writer / multiple-reader violated on line 0: holders ["));
    assert!(g.report_perm(0, 0, Perm::N).len() == 1 && g.report_perm(1, 0, Perm::N).is_empty());
    assert_eq!(g.perms(0), vec![Perm::N, Perm::N, Perm::T]);
    let e = g.report_perm(0, 0, Perm::T);
    assert_eq!(e.len(), 1, "two Trunk holders");
    assert!(g.report_perm(0, 0, Perm::N).is_empty());
    // data is not recorded or compared
    assert!(g.report_perm(1, 0, Perm::B).len() == 1);
}

#[test]
fn write_backs_of_an_agent_that_reports_nothing_are_learned_or_compared() {
    let g = Golden::new(2, 1);
    let mut l = init_line(0);
    // learning: the words in `own` that differ are adopted (one store each time the line changes), the others are compared
    assert!(g.observe_writeback(0, &l, 2..4, true).is_empty());
    assert_eq!(g.stores(), 0, "nothing changed");
    l[2] = 11;
    l[3] = 12;
    assert!(g.observe_writeback(0, &l, 2..4, true).is_empty());
    assert_eq!((g.word(0, 2), g.word(0, 3), g.stores()), (11, 12, 2));
    l[3] = 12;
    assert!(g.observe_writeback(0, &l, 2..4, true).is_empty());
    assert_eq!(g.stores(), 2, "an unchanged word is not a store");
    l[0] ^= 1;
    l[5] ^= 1;
    assert_eq!(g.observe_writeback(0, &l, 2..4, true), vec![0, 5], "words outside `own` must equal the golden");
    assert_eq!(g.word(0, 0), init_word(0, 0), "a differing word outside `own` is not adopted");
    // own words below / above the range are compared too
    let mut m = g.line(0);
    m[1] ^= 4;
    m[4] ^= 4;
    assert_eq!(g.observe_writeback(0, &m, 2..4, true), vec![1, 4]);
    // without learning every word is compared, `own` included
    let mut n = g.line(0);
    n[2] ^= 1;
    assert_eq!(g.observe_writeback(0, &n, 2..4, false), vec![2]);
    assert_eq!(g.word(0, 2), 11);
    assert_eq!(g.observe_writeback(0, &g.line(0), 2..4, false), Vec::<usize>::new());
    // an empty own range with learning compares everything
    let mut o = g.line(1);
    o[7] ^= 1;
    assert_eq!(g.observe_writeback(1, &o, 0..0, true), vec![7]);
}

#[test]
fn flush_check_compares_memory_and_directory_with_the_golden_and_the_clients_reports() {
    let g = Golden::new(3, 2);
    let mem = |l: usize| init_line(l);
    let dir_n = |_: usize, _: usize| Perm::N;
    assert!(g.flush_check(3, &mem, &dir_n).is_empty());
    // the memory differs with no dirty copy: the first differing word is reported
    g.store(1, 6, 0xabc);
    g.store(1, 2, 0xdef);
    let e = g.flush_check(3, &mem, &dir_n);
    assert_eq!(e, vec![format!("line 1: memory word 2 = {:#x}, golden 0xdef with no dirty copy", init_word(1, 2))]);
    // word 0 alone differs: it is the first word compared
    let g0 = Golden::new(1, 1);
    g0.store(0, 0, 0x55);
    assert_eq!(g0.flush_check(1, &mem, &dir_n), vec![format!("line 0: memory word 0 = {:#x}, golden 0x55 with no dirty copy", init_word(0, 0))]);
    // a dirty copy reported by a client: the memory may differ
    let l = g.line(1);
    assert!(g.report(0, 1, Perm::T, &l, true).is_empty());
    let e = g.flush_check(3, &mem, &|l, c| if l == 1 && c == 0 { Perm::T } else { Perm::N });
    assert!(e.is_empty(), "{e:?}");
    // the directory disagrees with what the client reported
    let e = g.flush_check(3, &mem, &dir_n);
    assert_eq!(e, vec!["line 1: the directory has client 0 as N, the client reported T".to_string()]);
    let e = g.flush_check(3, &mem, &|l, c| if l == 1 && c == 1 { Perm::B } else if l == 1 && c == 0 { Perm::T } else { Perm::N });
    assert_eq!(e, vec!["line 1: the directory has client 1 as B, the client reported N".to_string()]);
    // only the lines of the range are checked, with the same numbering for mem and dir
    let e = g.flush_check_lines(1..2, &|l| init_line(l), &|_, _| Perm::N);
    assert_eq!(e.len(), 1);
    assert!(g.flush_check_lines(0..1, &mem, &dir_n).is_empty());
    assert!(g.flush_check_lines(2..3, &mem, &dir_n).is_empty());
    assert_eq!(g.flush_check(2, &mem, &dir_n).len(), 1, "n_lines bounds the lines checked");
    // words above n_cmp are not compared
    let g2 = Golden::with_words(1, 1, 2);
    g2.store(0, 5, 1);
    assert!(g2.flush_check(1, &|l| init_line(l), &dir_n).is_empty());
    g2.store(0, 1, 1);
    assert_eq!(g2.flush_check(1, &|l| init_line(l), &dir_n).len(), 1);
}
