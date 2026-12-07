// SPDX-License-Identifier: GPL-3.0-or-later
//! Port of `test/kat/test_si_pam4.c` (Movement III Gen6 PAM4 PHY KAT, phases K/L/M/N): same vectors, same expected values.
//! The C tests share one LFSR (`lfsr`), so the five tests run in order inside one `#[test]` with the LFSR in a struct.
#![allow(clippy::needless_range_loop)]
#![allow(clippy::neg_cmp_op_on_partial_ord)]
use pcievhost::libm;
use pcievhost::si::codec_si::*;
use pcievhost::si::eq::si_tx_ffe_set_coeffs;
use pcievhost::si::pam4::*;

const NODE: usize = 0;
const NRZNODE: usize = 1;
const SPUI: i32 = SI_DEFAULT_SAMPLES_PER_UI;

fn report(name: &str, ok: bool) {
    println!("[{}] {}", if ok { "PASS" } else { "FAIL" }, name);
    assert!(ok, "{name}");
}

/// The shared 31-bit maximal LFSR (`x^31 + x^28 + 1`): two-bit PAM4 symbols and NRZ data bytes from one source.
struct Lfsr(u32);

impl Lfsr {
    /// 31-bit maximal LFSR -> two-bit PAM4 symbols (one quaternary PRBS source).
    fn next_sym(&mut self) -> i32 {
        let mut s0 = 0i32;
        let mut s1 = 0i32;
        for b in 0..2 {
            let fb = ((self.0 >> 30) ^ (self.0 >> 27)) & 1;
            self.0 = ((self.0 << 1) | fb) & 0x7fff_ffff;
            if b == 0 {
                s0 = (self.0 & 1) as i32;
            } else {
                s1 = (self.0 & 1) as i32;
            }
        }
        (s1 << 1) | s0 // 0..3
    }

    /// NRZ data byte from the same LFSR (for the NRZ BER reference).
    fn next_byte(&mut self) -> i32 {
        let mut v = 0i32;
        for b in 0..8 {
            let fb = ((self.0 >> 30) ^ (self.0 >> 27)) & 1;
            self.0 = ((self.0 << 1) | fb) & 0x7fff_ffff;
            v |= ((self.0 & 1) as i32) << b;
        }
        v & 0xff
    }
}

/// Test 1: Gray map round-trip + Gray (1-bit-adjacent) property.
fn test_gray_map() {
    let mut ok = true;

    // (a) round-trip: map every symbol to its level, slice it back exactly.
    println!("    Gray map (sym -> level -> slice):");
    for sym in 0..4 {
        let lvl = si_pam4_map(sym);
        let rt = si_pam4_slice(lvl);
        println!("       sym {}{} -> {:+0.4} V -> sym {}{}", (sym >> 1) & 1, sym & 1, lvl, (rt >> 1) & 1, rt & 1);
        if rt != sym {
            println!("    round-trip FAILED for sym {sym}");
            ok = false;
        }
    }

    // (b) slicer is robust a little either side of each nominal level.
    for sym in 0..4 {
        let lvl = si_pam4_map(sym);
        if si_pam4_slice(lvl + 0.10) != sym || si_pam4_slice(lvl - 0.10) != sym {
            println!("    slicer not robust around sym {sym} (level {lvl:+.3})");
            ok = false;
        }
    }

    // (c) Gray property: adjacent VOLTAGE levels differ by exactly 1 bit.
    for idx in 0..3 {
        let a = si_pam4_sym_at_level(idx);
        let b = si_pam4_sym_at_level(idx + 1);
        let diff = (a ^ b) & 0x3;
        let hd = (diff & 1) + ((diff >> 1) & 1);
        if hd != 1 {
            println!("    levels {idx},{} (sym {a},{b}) differ by {hd} bits, not 1", idx + 1);
            ok = false;
        }
    }

    // (d) pinned symbol->voltage map. Assert si_pam4_map(sym) for each FIXED Gray symbol against a hand-pinned literal.
    //       sym 00->-1, 01->-1/3, 10(dec 2)->+1, 11(dec 3)->+1/3
    let want_v = [-1.0, -1.0 / 3.0, 1.0, 1.0 / 3.0];
    for sym in 0..4 {
        if (si_pam4_map(sym) - want_v[sym as usize]).abs() > 1e-9 {
            println!("    sym {sym} maps to {:+.4} V, expected {:+.4} V", si_pam4_map(sym), want_v[sym as usize]);
            ok = false;
        }
    }

    report("Test 1: Gray map round-trip + 1-bit-adjacent + level set", ok);
}

/// Drive a clean (or lossy) PAM4 link and measure the three eyes + RLM.
fn run_pam4(sn: &mut SiNodeState, rng: &mut Lfsr, lane: usize, loss_db: f64, warm: i32, meas: i32) -> ([f64; 3], f64) {
    si_pam4_configure(sn, loss_db, SPUI, 0.0);
    let mut syms = [0i32; SI_PAM4_BLK_UI];
    for _ in 0..warm {
        for u in 0..SI_PAM4_BLK_UI {
            syms[u] = rng.next_sym();
        }
        si_pam4_process_block(sn, &syms, None, lane);
    }
    si_pam4_eye_reset(sn, lane);
    for _ in 0..meas {
        for u in 0..SI_PAM4_BLK_UI {
            syms[u] = rng.next_sym();
        }
        si_pam4_process_block(sn, &syms, None, lane);
    }
    si_pam4_eyes(sn, lane)
}

/// NRZ reference eye height (single-sided) via the codec_si path, same loss.
fn run_nrz_eye(sn: &mut SiNodeState, rng: &mut Lfsr, lane: usize, loss_db: f64, warm: i32, meas: i32) -> f64 {
    let p = SiParams { samples_per_ui: SPUI, levels: SI_DEFAULT_LEVELS, ch_loss_nyquist_db: loss_db, ..Default::default() };
    si_configure(sn, Some(&p));
    for _ in 0..warm {
        let _ = si_process_symbol_tx(sn, rng.next_byte() as u32, lane);
    }
    si_eye_reset(sn, lane);
    for _ in 0..meas {
        let _ = si_process_symbol_tx(sn, rng.next_byte() as u32, lane);
    }
    si_get_eye(sn, lane).0 // single-sided; full NRZ swing opening = 2*h
}

/// Test 2: three open eyes each ~1/3 the NRZ eye, near-ideal RLM.
fn test_three_eyes(sn0: &mut SiNodeState, sn1: &mut SiNodeState, rng: &mut Lfsr) {
    let mut ok = true;
    let lane = 0;
    let loss = 0.0; // clean link (no ISI): the 3 eyes stand out exactly

    let (eyes, rlm) = run_pam4(sn0, rng, lane, loss, 400, 4000);

    let h_nrz_ss = run_nrz_eye(sn1, rng, lane, loss, 400, 4000);
    let nrz_full = 2.0 * h_nrz_ss; // full NRZ eye opening

    println!("    clean PAM4 link (loss {loss:.1} dB @ Nyquist):");
    println!("       lower  eye  = {:0.4} V", eyes[0]);
    println!("       middle eye  = {:0.4} V", eyes[1]);
    println!("       upper  eye  = {:0.4} V", eyes[2]);
    println!("       RLM         = {rlm:0.4}  (ideal 1.0)");
    println!("       NRZ eye     = {nrz_full:0.4} V (full swing); each PAM4 eye / NRZ:");
    for e in 0..3 {
        println!("         eye {e} / NRZ = {:0.3}  (ideal 0.333)", eyes[e] / nrz_full);
    }

    // All three eyes clearly open.
    for e in 0..3 {
        if !(eyes[e] > 0.30) {
            println!("    eye {e} not clearly open ({:.4})", eyes[e]);
            ok = false;
        }
    }

    // Each eye is about 1/3 of the NRZ eye.
    for e in 0..3 {
        let ratio = eyes[e] / nrz_full;
        if !(ratio > 0.28 && ratio < 0.40) {
            println!("    eye {e} ratio {ratio:.3} not ~1/3 of NRZ");
            ok = false;
        }
    }

    // Near-ideal level spacing.
    if !(rlm > 0.97) {
        println!("    RLM {rlm:.4} below 0.97");
        ok = false;
    }

    report("Test 2: three PAM4 eyes ~= 1/3 NRZ, RLM ~= 1.0", ok);
}

/// Measure the worst (smallest) of the three eyes for the EQ test.
fn worst_eye(eyes: &[f64; 3]) -> f64 {
    let mut m = eyes[0];
    for e in 1..3 {
        if eyes[e] < m {
            m = eyes[e];
        }
    }
    m
}

/// Test 3: a lossy channel closes the eyes; TX-FFE + PAM4 DFE reopen them.
fn test_eq_reopens(sn: &mut SiNodeState, rng: &mut Lfsr) {
    let mut ok = true;
    let lane = 0;
    let loss = 5.0;

    let mut syms = [0i32; SI_PAM4_BLK_UI];

    // (a) No EQ: closed (negative-margin) eyes.
    let (eyes_closed, _rlm_c) = run_pam4(sn, rng, lane, loss, 600, 5000);
    let w_closed = worst_eye(&eyes_closed);

    // (b) Classic split: TX-FFE pre-cursor de-emphasis cancels the leading ISI, a PAM4 DFE post-cursor tap cancels the
    //     trailing ISI -> eyes reopen.
    si_pam4_configure(sn, loss, SPUI, 0.0);
    si_tx_ffe_set_coeffs(&mut sn.eq, lane, -0.05, 1.0, 0.0);
    si_pam4_set_dfe(sn, lane, 0.05);
    for _ in 0..600 {
        for u in 0..SI_PAM4_BLK_UI {
            syms[u] = rng.next_sym();
        }
        si_pam4_process_block(sn, &syms, None, lane);
    }
    si_pam4_eye_reset(sn, lane);
    for _ in 0..5000 {
        for u in 0..SI_PAM4_BLK_UI {
            syms[u] = rng.next_sym();
        }
        si_pam4_process_block(sn, &syms, None, lane);
    }
    let (eyes_open, _rlm_o) = si_pam4_eyes(sn, lane);
    let w_open = worst_eye(&eyes_open);

    println!("    lossy PAM4 link (loss {loss:.1} dB @ Nyquist):");
    println!("       worst eye  NO EQ   = {w_closed:+0.4} V  [{:.4} {:.4} {:.4}]", eyes_closed[0], eyes_closed[1], eyes_closed[2]);
    println!("       worst eye  FFE+DFE = {w_open:+0.4} V  [{:.4} {:.4} {:.4}]", eyes_open[0], eyes_open[1], eyes_open[2]);
    println!("       reopen delta       = {:+0.4} V", w_open - w_closed);

    if !(w_closed < 0.0) {
        println!("    eye not closed w/o EQ ({w_closed:.4})");
        ok = false;
    }
    if !(w_open > 0.04) {
        println!("    EQ failed to reopen worst eye ({w_open:.4})");
        ok = false;
    }
    if !((w_open - w_closed) > 0.08) {
        println!("    reopen too small ({:.4})", w_open - w_closed);
        ok = false;
    }

    report("Test 3: PAM4 eyes close on a lossy line and FFE+DFE reopen them", ok);
}

/// Test 4: at one fixed noise (same SNR) PAM4 raw BER >> NRZ BER.
fn test_ber_vs_nrz(sn0: &mut SiNodeState, sn1: &mut SiNodeState, rng: &mut Lfsr) {
    let mut ok = true;
    let lane = 0;
    let sigma = 0.30; // normalized RMS Gaussian noise (both links)

    // PAM4 BER (loss 0, noise only): decision distance 1/3 -> Q = 1/(3*sigma).
    si_pam4_configure(sn0, 0.0, SPUI, sigma);
    si_pam4_ber_reset(sn0, lane);
    let mut syms = [0i32; SI_PAM4_BLK_UI];
    let p_blk = 40000; // 40000 * 16 = 640k symbols / 1.28M bits
    for _ in 0..p_blk {
        for u in 0..SI_PAM4_BLK_UI {
            syms[u] = rng.next_sym();
        }
        si_pam4_process_block(sn0, &syms, None, lane);
    }
    let (pam4_ser, pam4_ber, p_syms, _p_serr, p_berr) = si_pam4_get_ber(sn0, lane);

    // NRZ BER (loss 0, same sigma): decision distance 1 -> Q = 1/sigma.
    let p = SiParams { samples_per_ui: SPUI, levels: SI_DEFAULT_LEVELS, noise_rms_v: sigma, ..Default::default() };
    si_configure(sn1, Some(&p));
    si_ber_reset(sn1, lane);
    let n_sym = 200000; // 200000 * 16 = 3.2M NRZ bits
    for _ in 0..n_sym {
        let _ = si_process_symbol_tx(sn1, rng.next_byte() as u32, lane);
    }
    let (nrz_ber, n_bits, n_err) = si_get_ber(sn1, lane);

    // Analytic Q-function KNOWN-ANSWER references (computed a different way from the counting engine):
    //   NRZ  : decision distance 1.0  -> BER = 0.5*erfc(1/(sigma*sqrt2)).
    //   PAM4 : decision distance 1/3, M=4 -> SER = (2*(M-1)/M)*Q(d/sigma) = 1.5*Q(1/(3*sigma)) = 0.75*erfc(1/(3*sigma*sqrt2)).
    let q_nrz = 1.0 / sigma;
    let q_pam4 = 1.0 / (3.0 * sigma);
    let ber_nrz_th = 0.5 * libm::erfc(q_nrz / 2.0f64.sqrt());
    let ser_pam4_th = 0.75 * libm::erfc(q_pam4 / 2.0f64.sqrt());

    println!("    same noise sigma = {sigma:.3} (same SNR), loss 0:");
    println!("       NRZ  : Q={q_nrz:.2}  BER = {nrz_ber:.3e}  ({n_err}/{n_bits})   theory ~{ber_nrz_th:.3e}");
    println!(
        "       PAM4 : Q={q_pam4:.2}  SER = {pam4_ser:.3e}  BER = {pam4_ber:.3e}  ({p_berr} bit err/{} bits)  theory SER~{ser_pam4_th:.3e}",
        2 * p_syms
    );
    println!("       PAM4 BER / NRZ BER = {:.1} x", if nrz_ber > 0.0 { pam4_ber / nrz_ber } else { f64::INFINITY });

    if !(n_bits > 0) {
        ok = false;
    }
    // Known-answer: the measured NRZ BER must match the analytic Q-function reference (3.2M bits => ~3% statistical spread;
    // +/-15% is comfortable).
    if !(nrz_ber > 0.85 * ber_nrz_th && nrz_ber < 1.15 * ber_nrz_th) {
        println!("    NRZ BER {nrz_ber:.3e} off analytic reference {ber_nrz_th:.3e}");
        ok = false;
    }
    // Known-answer: the measured PAM4 symbol-error rate must match the analytic M-PAM SER reference (640k symbols => tight;
    // +/-8%).
    if !(pam4_ser > 0.92 * ser_pam4_th && pam4_ser < 1.08 * ser_pam4_th) {
        println!("    PAM4 SER {pam4_ser:.3e} off analytic reference {ser_pam4_th:.3e}");
        ok = false;
    }
    // The headline still holds: PAM4 BER is dramatically higher than NRZ at the same SNR (the FEC motivation).
    if !(pam4_ber > 50.0 * nrz_ber) {
        println!("    PAM4 BER not >> NRZ BER ({pam4_ber:.3e} vs {nrz_ber:.3e})");
        ok = false;
    }

    report("Test 4: PAM4 raw BER >> NRZ BER at the same SNR (motivates FEC)", ok);
}

fn count(e: &[bool]) -> i32 {
    e.iter().filter(|&&x| x).count() as i32
}

/// Test 5: Gen6 mod-4 precoder (PCIe 6.0 section 4.2.3.1.4, Tables 4-7/4-8, p.345).
///
/// encoder `Tn = (Pn - Tn-1) mod 4, T-1 = 00b` (Table 4-7); decoder `Pn = (Rn + Rn-1) mod 4, R-1 = 00b` (Table 4-8).
/// Sub-checks: (a) encode->decode identity on a mixed 2-bit symbol stream; (b) encoder recurrence vs the spec's own worked
/// example (Table 4-9, p.346) AND an independent step-by-step hand recurrence; (c) a SINGLE received-symbol error decodes to
/// EXACTLY TWO symbol errors (UI n and n+1) for every error magnitude 1..3.
fn test_precoding() {
    let mut ok = true;

    // ---- (b) pinned vector: PCIe 6.0 Table 4-9 (p.346), rows Pn and Tn ----
    // Pn (post-Gray 2-bit symbols): 11,10,11,10,00,01,00,01 = 3,2,3,2,0,1,0,1
    // Tn (precoded, T-1 = 00b)    :  3, 3, 0, 2, 2, 3, 1, 0
    let p_spec = [3, 2, 3, 2, 0, 1, 0, 1];
    let t_spec = [3, 3, 0, 2, 2, 3, 1, 0];
    let mut t8 = [0i32; 8];
    let mut pd = [0i32; 8];

    si_pam4_precode(&p_spec, 8, &mut t8);

    println!("    Table 4-9 (p.346) worked example, Tn = (Pn - Tn-1) mod 4, T-1 = 00b:");
    println!("       {:<4} {:<4} {:<7} {:<9} {:<6}", "UI", "Pn", "Tn-1", "computed", "spec");
    let mut hand_prev = 0;
    for i in 0..8 {
        // Independent step-by-step hand recurrence (C's % can be negative, so the hand computation uses +4 before the
        // modulo).
        let hand = (p_spec[i] - hand_prev + 4) % 4;
        println!("       {:<4} {:<4} {:<7} {:<9} {:<6}", i, p_spec[i], hand_prev, t8[i], t_spec[i]);
        if t8[i] != t_spec[i] {
            println!("    Tn[{i}] = {} != spec Table 4-9 value {}", t8[i], t_spec[i]);
            ok = false;
        }
        if t8[i] != hand {
            println!("    Tn[{i}] = {} != hand recurrence value {hand}", t8[i]);
            ok = false;
        }
        hand_prev = hand;
    }

    // Decoder inverts the spec vector too (Table 4-8: Pn = (Rn + Rn-1) mod 4).
    si_pam4_decode(&t8, 8, &mut pd);
    for i in 0..8 {
        if pd[i] != p_spec[i] {
            println!("    decode(Table 4-9 Tn)[{i}] = {} != Pn {}", pd[i], p_spec[i]);
            ok = false;
        }
    }

    // ---- (a) encode -> decode identity on a mixed PAM4 symbol stream ----
    const N: usize = 257;
    let mut p = [0i32; N];
    let mut t = [0i32; N];
    let mut pr = [0i32; N];
    let mut lcg: u32 = 12345;
    for i in 0..N {
        lcg = lcg.wrapping_mul(1103515245).wrapping_add(12345); // mixed stream, all 4 symbols
        p[i] = ((lcg >> 16) & 3) as i32;
    }
    si_pam4_precode(&p, N as i32, &mut t);
    si_pam4_decode(&t, N as i32, &mut pr);
    let mut id_err = 0;
    for i in 0..N {
        if t[i] < 0 || t[i] > 3 {
            println!("    Tn[{i}] = {} out of PAM4 range", t[i]);
            ok = false;
        }
        if pr[i] != p[i] {
            id_err += 1;
        }
    }
    println!("    encode->decode identity over {N} mixed symbols: {id_err} mismatches");
    if id_err != 0 {
        ok = false;
    }

    // ---- (c) single received-symbol error -> EXACTLY TWO decoded errors ----
    println!("    single symbol error at UI k -> decoded symbol errors (expect exactly 2, at k and k+1):");
    for delta in 1..=3 {
        let k = 100; // interior UI
        let mut r = t;
        let mut pe = [0i32; N];
        let mut derr = [false; N];
        r[k] = (t[k] + delta) & 3; // one corrupted received symbol
        si_pam4_decode(&r, N as i32, &mut pe);
        for i in 0..N {
            derr[i] = pe[i] != p[i];
        }
        let c = count(&derr);
        println!(
            "       error magnitude +{delta}: {c} decoded errors (UI {k}:{}, UI {}:{})",
            derr[k] as i32,
            k + 1,
            derr[k + 1] as i32
        );
        if c != 2 || !derr[k] || !derr[k + 1] {
            println!("    expected exactly 2 decoded errors at UI {k} and {}, got {c}", k + 1);
            ok = false;
        }
    }

    report("Test 5: Gen6 mod-4 precoder (Tables 4-7/4-8) inverts, matches Table 4-9, bounds errors to 2", ok);
}

#[test]
fn si_pam4_kat() {
    println!("=== Movement III PAM4 PHY KAT (Phases K/L/M/N) ===");
    let mut rng = Lfsr(0x1234567);
    let mut sn0 = SiNodeState::new(NODE);
    let mut sn1 = SiNodeState::new(NRZNODE);

    test_gray_map();
    test_three_eyes(&mut sn0, &mut sn1, &mut rng);
    test_eq_reopens(&mut sn0, &mut rng);
    test_ber_vs_nrz(&mut sn0, &mut sn1, &mut rng);
    test_precoding();

    println!("------------------------------------------------------------");
    println!("SUMMARY: PASS (all 5 tests passed)");
}
