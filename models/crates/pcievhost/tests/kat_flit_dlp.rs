// SPDX-License-Identifier: GPL-3.0-or-later
//! G1 port of `test/kat/test_flit_dlp.c`: Phase P5 DLP bytes (spec 4.2.3.4.2, Tables 4-16/4-17, Figure 4-30, pp.359-360).
//! Expectations are literal bit patterns transcribed from the printed tables, plus a non-vacuity check.
#![allow(clippy::needless_range_loop)]
mod a2_common;
use a2_common::Rep;
use pcievhost::flit_dlp::*;

#[test]
fn kat_flit_dlp() {
    let mut r = Rep::new();
    let mut dlp = [0u8; 6];
    let mut d: FlitDlp;

    println!("=== Flit DLP bytes (4.2.3.4.2, Tables 4-16/4-17, p.360) ===");

    // 1. Field POSITIONS in DLP0 (Table 4-17), each pinned to a literal bit.
    d = FlitDlp { usage: DLP_USAGE_PAYLOAD, ..FlitDlp::default() };
    flit_dlp_encode(&d, &mut dlp);
    r.report("Flit Usage 01b -> DLP0 bit 6 set (0x40)", (dlp[0] & 0xC0) == 0x40);

    d = FlitDlp { prior_payload: 1, ..FlitDlp::default() };
    flit_dlp_encode(&d, &mut dlp);
    r.report("Prior-Flit-was-Payload -> DLP0 bit 5 (0x20)", (dlp[0] & 0x20) == 0x20);

    d = FlitDlp { dllp_is_optfc: 1, ..FlitDlp::default() };
    flit_dlp_encode(&d, &mut dlp);
    r.report("DLLP-type Opt_Update_FC -> DLP0 bit 4 (0x10)", (dlp[0] & 0x10) == 0x10);

    d = FlitDlp { replay_cmd: DLP_REPLAY_NAK_ALL, ..FlitDlp::default() };
    flit_dlp_encode(&d, &mut dlp);
    r.report("Replay Command 10b -> DLP0 bits 3:2 = 0x08", (dlp[0] & 0x0C) == 0x08);

    // 2. 10-bit Flit Sequence Number round-trips (DLP0[1:0]+DLP1 only).
    {
        let seqs: [u32; 6] = [0, 1, 2, 255, 256, 1023];
        let mut ok = true;
        for &s in &seqs {
            d = FlitDlp { seq: s, ..FlitDlp::default() };
            flit_dlp_encode(&d, &mut dlp);
            flit_dlp_decode(&dlp, &mut d);
            if d.seq != s {
                ok = false;
                println!("       seq {} -> {}", s, d.seq);
            }
        }
        r.report("10-bit Flit Sequence Number round-trips (0..1023)", ok);
    }

    // 3. 32-bit DLLP payload round-trips, and does NOT collide with seq.
    d = FlitDlp {
        seq: 1023,
        dllp: 0xFFFF_FFFF,
        usage: DLP_USAGE_PAYLOAD,
        replay_cmd: DLP_REPLAY_NAK_ONE,
        prior_payload: 1,
        dllp_is_optfc: 1,
    };
    flit_dlp_encode(&d, &mut dlp);
    {
        let mut rr = FlitDlp::default();
        flit_dlp_decode(&dlp, &mut rr);
        r.report(
            "full field set round-trips (seq 1023 + FULL 32-bit dllp, no overlap)",
            rr.seq == 1023
                && rr.dllp == 0xFFFF_FFFF
                && rr.usage == DLP_USAGE_PAYLOAD
                && rr.replay_cmd == DLP_REPLAY_NAK_ONE
                && rr.prior_payload == 1
                && rr.dllp_is_optfc == 1,
        );
    }

    // 3b. THE 10-vs-11-BIT DISTINGUISHER: seq lives ENTIRELY in DLP0[1:0] + DLP1, never DLP2.
    {
        let mut d0 = [0u8; 6];
        let mut d1 = [0u8; 6];
        let a = FlitDlp { seq: 0x3FF, dllp: 0, ..FlitDlp::default() };
        flit_dlp_encode(&a, &mut d0);
        r.report(
            "seq 0x3FF touches ONLY DLP0[1:0]+DLP1 (DLP2..5 == 0)",
            (d0[0] & 0xFC) == 0
                && d0[2] == 0
                && d0[3] == 0
                && d0[4] == 0
                && d0[5] == 0
                && (d0[0] & 0x3) == 0x3
                && d0[1] == 0xFF,
        );
        let mut b = FlitDlp { seq: 0x3FF, dllp: 0x8000_0000, ..FlitDlp::default() };
        flit_dlp_encode(&b, &mut d1);
        flit_dlp_decode(&d1, &mut b);
        r.report(
            "DLLP payload bit 31 (DLP2 MSB) survives alongside max seq",
            b.dllp == 0x8000_0000 && b.seq == 0x3FF && (d1[2] & 0x80) == 0x80,
        );
    }

    // 4. Table 4-16 Flit Types.
    flit_dlp_idle(&mut dlp);
    flit_dlp_decode(&dlp, &mut d);
    r.report(
        "IDLE Flit: Usage 00b, seq 00b, Replay 00b, all-zero DLP0/1",
        d.usage == DLP_USAGE_IDLE_NOP && d.seq == 0 && d.replay_cmd == DLP_REPLAY_EXPLICIT && dlp[0] == 0 && dlp[1] == 0,
    );

    flit_dlp_nop(100, &mut dlp);
    flit_dlp_decode(&dlp, &mut d);
    r.report(
        "NOP Flit: seq = next-1 (99), Usage 00b, Replay 00b",
        d.seq == 99 && d.usage == DLP_USAGE_IDLE_NOP && d.replay_cmd == DLP_REPLAY_EXPLICIT,
    );

    flit_dlp_nop(0, &mut dlp);
    flit_dlp_decode(&dlp, &mut d);
    r.report("NOP Flit seq wrap: next 0 -> seq 1023 (mod 1024)", d.seq == 1023);

    flit_dlp_payload(1, &mut dlp);
    flit_dlp_decode(&dlp, &mut d);
    r.report(
        "Payload Flit: Usage 01b, Replay 00b, seq 1 (!= 00b)",
        d.usage == DLP_USAGE_PAYLOAD && d.replay_cmd == DLP_REPLAY_EXPLICIT && d.seq == 1,
    );

    // 5. Replay Command semantics (Table 4-17): Ack/Nak carry last-valid seq.
    flit_dlp_ack_nak(DLP_REPLAY_ACK, 500, &mut dlp);
    flit_dlp_decode(&dlp, &mut d);
    r.report("Ack: Replay 01b, seq = last valid received (500)", d.replay_cmd == DLP_REPLAY_ACK && d.seq == 500);

    flit_dlp_ack_nak(DLP_REPLAY_NAK_ALL, 500, &mut dlp);
    flit_dlp_decode(&dlp, &mut d);
    r.report("Nak-all: Replay 10b, seq = last valid received (500)", d.replay_cmd == DLP_REPLAY_NAK_ALL && d.seq == 500);

    flit_dlp_ack_nak(DLP_REPLAY_NAK_ONE, 500, &mut dlp);
    flit_dlp_decode(&dlp, &mut d);
    r.report(
        "Nak-single: Replay 11b, seq = last valid received (replays 501)",
        d.replay_cmd == DLP_REPLAY_NAK_ONE && d.seq == 500,
    );

    // 5b. Optimized_Update_FC (Table 4-18 p.361): bit 31=0, VC 30:28, NPRH 27:20, PRH 19:12, PRD 11:0.
    {
        let f = FlitOptFc { vc: 5, nprh: 0xA3, prh: 0x5C, prd: 0xABC };
        let mut rr = FlitOptFc::default();
        let w = flit_opt_fc_encode(&f);
        r.report("Opt_Update_FC: indicator bit 31 == 0", (w & 0x8000_0000) == 0);
        r.report("Opt_Update_FC: VC in bits 30:28", ((w >> 28) & 0x7) == 5);
        r.report("Opt_Update_FC: NPRH in bits 27:20", ((w >> 20) & 0xFF) == 0xA3);
        r.report("Opt_Update_FC: PRH in bits 19:12", ((w >> 12) & 0xFF) == 0x5C);
        r.report("Opt_Update_FC: PRD in bits 11:0", (w & 0xFFF) == 0xABC);
        r.report(
            "Opt_Update_FC round-trips",
            flit_opt_fc_decode(w, &mut rr) == 1 && rr.vc == 5 && rr.nprh == 0xA3 && rr.prh == 0x5C && rr.prd == 0xABC,
        );
    }

    // 5c. Flit_Marker (Table 4-19 p.362): bit 31=1, Flit_Status 30:29, PTM bit 28.
    {
        let mut m = FlitMarker { flit_status: FLIT_STATUS_NULLIFIED, ptm: 1 };
        let mut rr = FlitMarker::default();
        let w = flit_marker_encode(&m);
        r.report("Flit_Marker: indicator bit 31 == 1", (w & 0x8000_0000) != 0);
        r.report(
            "Flit_Marker: Flit_Status Nullified (01b) in bits 30:29",
            ((w >> 29) & 0x3) == FLIT_STATUS_NULLIFIED,
        );
        r.report("Flit_Marker: PTM in bit 28", ((w >> 28) & 1) == 1);
        r.report(
            "Flit_Marker round-trips",
            flit_marker_decode(w, &mut rr) == 1 && rr.flit_status == FLIT_STATUS_NULLIFIED && rr.ptm == 1,
        );
        m.flit_status = FLIT_STATUS_POISONED;
        m.ptm = 0;
        flit_marker_decode(flit_marker_encode(&m), &mut rr);
        r.report("Flit_Marker: Flit_Status Poisoned (10b)", rr.flit_status == FLIT_STATUS_POISONED);
    }

    // 5d. bit 31 is the DISCRIMINATOR.
    {
        let f = FlitOptFc::default();
        let m = FlitMarker { flit_status: FLIT_STATUS_NONE, ptm: 0 };
        let mut mr = FlitMarker::default();
        let mut fr = FlitOptFc::default();
        r.report(
            "bit 31 discriminates: Opt_Update_FC not decoded as Flit_Marker",
            flit_marker_decode(flit_opt_fc_encode(&f), &mut mr) == 0,
        );
        r.report(
            "bit 31 discriminates: Flit_Marker not decoded as Opt_Update_FC",
            flit_opt_fc_decode(flit_marker_encode(&m), &mut fr) == 0,
        );
    }

    // 6. Non-vacuity: a wrong expectation must FAIL.
    d = FlitDlp { usage: DLP_USAGE_PAYLOAD, ..FlitDlp::default() };
    flit_dlp_encode(&d, &mut dlp);
    r.report("non-vacuity: Payload Usage is NOT the IDLE encoding", (dlp[0] & 0xC0) != 0x00);

    let passes = r.lines.iter().filter(|l| l.starts_with("[PASS]")).count();
    let fails = r.lines.len() - passes;
    println!("\nSUMMARY: {} ({} passed, {} failed)", if fails != 0 { "FAIL" } else { "PASS" }, passes, fails);
    r.finish();
}
