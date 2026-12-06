// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Kills and supporting evidence for the survivors of `cache.rs` / `sys.rs` / `topo.rs` (group E of the coherent-model mutation triage).
//!
//! * `flush_check_names_the_first_differing_word`: `TlSystem::flush_check` of a block with no dirty copy whose memory differs from the golden names
//!   the FIRST differing word ("defined here": the message of `sys.rs` flush_check; the golden / memory comparison is TL 8.3 coherent data). It kills
//!   the start of the `find` range (`0..WORDS` -> `1..WORDS`), which picks word k >= 1 when words 0 and k both differ.
//! * `acquires_use_source_zero`: supporting evidence of the proof that `Cache::free_source(0, 8)` always answers 0 (one Acquire outstanding per
//!   client at most): every Acquire of a seeded sweep leaves on source 0 and a client never has two Acquires in flight.

use tilelink::cache::init_word;
use tilelink::sys::*;
use tilelink::*;

#[test]
fn flush_check_names_the_first_differing_word() {
    for (words, first) in [(&[0usize, 3][..], 0usize), (&[0, 1][..], 0), (&[3][..], 3), (&[5, 6][..], 5), (&[7][..], 7), (&[2, 0, 6][..], 0)] {
        let s = TlSystem::new(SysCfg::new(16, 2, 2, 1));
        for &w in words {
            s.golden.store(1, w, 0xAB00 + w as u64);
        }
        let e = s.flush_check();
        let want = format!("line 1: memory word {first} = {:#x}, golden {:#x} with no dirty copy", init_word(1, first), 0xAB00 + first as u64);
        assert_eq!(e, vec![want], "differing words {words:?}");
    }
    // untouched golden: nothing to report
    assert!(TlSystem::new(SysCfg::new(16, 2, 2, 1)).flush_check().is_empty());
}

#[test]
fn acquires_use_source_zero() {
    let mut seen = 0u64;
    for seed in 1..=6u64 {
        for (clients, lines) in [(2usize, 2usize), (3, 3)] {
            let mut cfg = SysCfg::new(16, clients, lines, seed);
            cfg.n_ops = 150;
            let mut s = TlSystem::new(cfg);
            for _ in 0..100 {
                s.step(true);
            }
            let mut inflight = vec![0i32; clients];
            let mut beats = vec![0u32; clients];
            let mut c = 0;
            while !s.done() && c < 60_000 {
                // the beats accepted at the coming edge: valid on the output and ready on the hub side
                for i in 0..clients {
                    let o = &s.caches[i].out;
                    if o.a.valid && s.hub.outs[i].a_ready && matches!(o.a.beat.opcode, A_ACQUIRE_BLOCK | A_ACQUIRE_PERM) {
                        assert_eq!(o.a.beat.source, 0, "client {i}: an Acquire leaves on a source other than 0");
                        inflight[i] += 1;
                        assert!(inflight[i] <= 1, "client {i}: two Acquires in flight");
                        seen += 1;
                    }
                    let d = &s.hub.outs[i].d;
                    if d.valid && o.d_ready && matches!(d.beat.opcode, D_GRANT | D_GRANT_DATA) {
                        // the Grant completes the Acquire with its last beat
                        let need = if d.beat.opcode == D_GRANT_DATA { 64 / 16 } else { 1 };
                        beats[i] += 1;
                        if beats[i] == need {
                            beats[i] = 0;
                            inflight[i] -= 1;
                        }
                    }
                }
                s.step(false);
                c += 1;
            }
            assert!(s.done(), "seed {seed} {clients}x{lines} did not finish");
        }
    }
    assert!(seen > 200, "the sweep must issue Acquires ({seen})");
}
