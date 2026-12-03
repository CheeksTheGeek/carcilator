// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Known-answer vectors of the Gen 4 coding printed as `VEC name hex`: `tools/usb4-ll/sv_vectors.sh` runs the same calls in the SystemVerilog lane engine
//! (rtl/usb4_ll_ref/usb4_ll_g4.sv, an independent implementation) under iverilog and the two lists must be identical.
use usb4_ll::gen4::*;

fn hexset(s: &SetTrits) -> String {
    format!("{:014x}", pack_set(s))
}

#[test]
fn vectors() {
    // TS generators per lane
    for tx in 0..2usize {
        let mut g = TsGen::new(tx);
        let t1: Vec<Trit> = g.ts(TsKind::Ts1, 1);
        let t1b: Vec<Trit> = g.ts(TsKind::Ts1, 2);
        let sets = sets_of(&t1);
        let setsb = sets_of(&t1b);
        println!("VEC ts1_{tx}_a0 {}", hexset(&sets[0]));
        println!("VEC ts1_{tx}_a1 {}", hexset(&sets[1]));
        println!("VEC ts1_{tx}_a15 {}", hexset(&sets[15]));
        println!("VEC ts1_{tx}_b1 {}", hexset(&setsb[1]));
        g.load_prts(tx);
        let t2 = g.ts(TsKind::Ts2, 4);
        let s2 = sets_of(&t2);
        println!("VEC ts2_{tx}_0 {}", hexset(&s2[0]));
        println!("VEC ts2_{tx}_1 {}", hexset(&s2[1]));
        let t4 = g.ts(TsKind::Ts4, 3);
        let s4 = sets_of(&t4);
        println!("VEC ts4_{tx}_0 {}", hexset(&s4[0]));
        println!("VEC ts4_{tx}_2 {}", hexset(&s4[2]));
    }
    // blocks
    let idle: Vec<u8> = (0..660).map(|i| [0x08, 0x01, 0x00, 0x11][i % 4]).collect();
    let mut bits = Vec::new();
    for &x in &idle {
        for k in (0..8).rev() {
            bits.push((x >> k) & 1);
        }
    }
    let payload: Vec<(u16, bool)> = bits.chunks(11).map(|c| (c.iter().fold(0u16, |a, &b| (a << 1) | b as u16), false)).collect();
    let blk = fec_block(&payload);
    for j in [0usize, 1, 2, 119, 120, 121, 125] {
        println!("VEC idle_blk_{j} {}", hexset(&set_from_syms(&blk.sets[j])));
    }
    let dp = deskew_payload(2);
    let blk = fec_block(&dp);
    for j in [0usize, 1, 2, 35, 36, 119, 120, 123, 125] {
        println!("VEC dsk_blk_{j} {}", hexset(&set_from_syms(&blk.sets[j])));
    }
    // CL0s_EXIT block (24 Ordered Sets of phase 1, then idle data)
    let mut p: Vec<(u16, bool)> = Vec::new();
    for _ in 0..24 {
        p.extend([(Ctl::Cl0sExit(1).binary(), true); 4]);
    }
    let nsyms = 480 - p.len();
    let nb = nsyms * 11 / 8;
    let mut bits2 = Vec::new();
    for i in 0..nb {
        let x = [0x08u8, 0x01, 0x00, 0x11][i % 4];
        for k in (0..8).rev() {
            bits2.push((x >> k) & 1);
        }
    }
    p.extend(bits2.chunks(11).map(|c| (c.iter().fold(0u16, |a, &b| (a << 1) | b as u16), false)));
    let blk = fec_block(&p);
    for j in [0usize, 23, 24, 25, 120, 125] {
        println!("VEC os1_blk_{j} {}", hexset(&set_from_syms(&blk.sets[j])));
    }
    // scrambled first Sets of the De-skew Block, lane 0 and 1: Sets 0, 2, 4 (lane 0) and 1, 3 (lane 1)
    let blk = fec_block(&deskew_payload(2));
    for lane in 0..2usize {
        let mut sc = Scr4::new(lane);
        let mut pc = Precode::default();
        for s in 0..4usize {
            let mut set = set_from_syms(&blk.sets[2 * s + lane]);
            for t in set.iter_mut() {
                let x = sc.scramble(*t);
                *t = pc.encode(x);
            }
            println!("VEC scr_{lane}_{s} {}", hexset(&set));
        }
    }
    // control Symbols
    println!("VEC ctl_deskew4 {:03x}", Ctl::Deskew(4).binary());
    println!("VEC ctl_cl0s3 {:03x}", Ctl::Cl0sExit(3).binary());
    println!("VEC ctl_cloff {:03x}", Ctl::ClOff(2, 0).binary());
    println!("VEC sym_7ff {:04x}", { let t = sym_to_trits(0x7ff, false); t.iter().fold(0u32, |a, &x| (a << 2) | x as u32) });
    println!("VEC sym_6d5 {:04x}", { let t = sym_to_trits(0x6d5, false); t.iter().fold(0u32, |a, &x| (a << 2) | x as u32) });
}
