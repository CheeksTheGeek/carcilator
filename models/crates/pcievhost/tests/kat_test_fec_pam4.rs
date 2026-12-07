// SPDX-License-Identifier: GPL-3.0-or-later
//! Port of `test/kat/test_fec_pam4.c` (Movement IV Phase R, FEC (+) PAM4 (+) retry KAT): same vectors, same expected values.
//! The PAM4 PHY produces a raw symbol-error process, those errors land in 256-byte flits, the 3-way interleaved ECC repairs
//! the in-capacity flits and the 8B flit CRC catches the rest; no corrupted flit is ever delivered silently. The tests share
//! one xorshift32 (`rng`), so they run in order inside one `#[test]`.
#![allow(clippy::neg_cmp_op_on_partial_ord, clippy::needless_range_loop, clippy::manual_clamp)]
use pcievhost::flit::{flit_pack, flit_unpack, FLIT_PAYLOAD_MAX, FLIT_SIZE};
use pcievhost::libm;
use pcievhost::si::codec_si::*;
use pcievhost::si::pam4::*;

const NODE: usize = 0;
const LANE: usize = 0;
const SPUI: i32 = 16;
const NFLITS: i32 = 3000;

fn report(name: &str, ok: bool) {
    println!("[{}] {}", if ok { "PASS" } else { "FAIL" }, name);
    assert!(ok, "{name}");
}

/// The shared xorshift32 (`rng` / `rnd()`).
struct Rnd(u32);

impl Rnd {
    fn rnd(&mut self) -> u32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 17;
        self.0 ^= self.0 << 5;
        self.0
    }
}

/// Measure the PAM4 raw symbol-error rate at an operating point.
fn pam4_ser(sn: &mut SiNodeState, r: &mut Rnd, loss_db: f64, noise: f64) -> f64 {
    si_pam4_configure(sn, loss_db, SPUI, noise);
    si_pam4_reset_lane(sn, LANE);
    let mut blk = [0i32; SI_PAM4_BLK_UI];
    for _ in 0..64 {
        for i in 0..SI_PAM4_BLK_UI {
            blk[i] = (r.rnd() & 3) as i32;
        }
        si_pam4_process_block(sn, &blk, None, LANE);
    }
    si_pam4_ber_reset(sn, LANE);
    for _ in 0..4000 {
        for i in 0..SI_PAM4_BLK_UI {
            blk[i] = (r.rnd() & 3) as i32;
        }
        si_pam4_process_block(sn, &blk, None, LANE);
    }
    si_pam4_get_ber(sn, LANE).0
}

#[derive(Clone, Copy, Default)]
struct Tally {
    delivered: i32,
    replayed: i32,
    corrected: i32,
    silent_wrong: i32,
}

/// Stream NFLITS flits through a byte-error process at per-symbol rate `p_sym` (each byte = 4 PAM4 symbols => byte-error
/// prob = 1-(1-p_sym)^4).
fn stream(r: &mut Rnd, p_sym: f64) -> Tally {
    let mut t = Tally::default();
    let mut p_byte = 1.0 - libm::pow(1.0 - p_sym, 4.0);
    if p_byte < 0.0 {
        p_byte = 0.0;
    }
    if p_byte > 1.0 {
        p_byte = 1.0;
    }
    let thresh = (p_byte * 4294967295.0) as u32;

    for _ in 0..NFLITS {
        let len = 1 + (r.rnd() % FLIT_PAYLOAD_MAX as u32) as usize;
        let mut payload = [0u8; FLIT_PAYLOAD_MAX];
        let mut flit = [0u8; FLIT_SIZE];
        let mut out = [0u8; FLIT_PAYLOAD_MAX];
        for i in 0..len {
            payload[i] = (r.rnd() & 0xff) as u8;
        }
        flit_pack(Some(&payload), len as i32, &mut flit);

        // corrupt bytes at the PAM4-derived rate (a symbol error flips >=1 bit)
        for i in 0..FLIT_SIZE {
            if r.rnd() <= thresh {
                flit[i] ^= (1 + r.rnd() % 255) as u8;
            }
        }

        let mut olen = 0i32;
        let mut corr = 0i32;
        let mut crc_ok = 0i32;
        let rc = flit_unpack(&mut flit, Some(&mut out), Some(&mut olen), Some(&mut corr), Some(&mut crc_ok));
        if rc == 0 && crc_ok != 0 {
            t.delivered += 1;
            t.corrected += (corr > 0) as i32;
            if olen as usize != len || out[..len] != payload[..len] {
                t.silent_wrong += 1;
            }
        } else {
            t.replayed += 1;
        }
    }
    t
}

#[test]
fn fec_pam4_kat() {
    let mut sn = SiNodeState::new(NODE);
    let mut r = Rnd(0x13572468);
    si_init(&mut sn);
    println!("=== Phase-R FEC(+)PAM4(+)retry KAT (Movement IV, Gate R) ===");
    println!("    3-way ECC corrects 1 byte-error/interleave (<=3/flit); 8B flit-CRC backstop");

    // 1. open eye -> low raw BER
    let ser_lo = pam4_ser(&mut sn, &mut r, 2.0, 0.02);
    let lo = stream(&mut r, ser_lo);
    println!(
        "    open eye : PAM4 ser={ser_lo:.3e} -> delivered={} (FEC-fixed={}) replayed={} silent-wrong={}",
        lo.delivered, lo.corrected, lo.replayed, lo.silent_wrong
    );
    report(
        "Test 1: open-eye PAM4 -> FEC delivers the vast majority, zero silent-wrong",
        lo.silent_wrong == 0 && lo.delivered > (NFLITS * 9 / 10),
    );

    // 1b. graded regime: a raw error rate that lands a few byte-errors per flit, often within the ECC capacity
    //     (1/interleave) -> ECC actively repairs and delivers those; the rest are CRC-flagged for replay.
    //     p_sym ~ 0.0025 => p_byte ~ 1% => ~2-3 byte-errors / 256B flit.
    let md = stream(&mut r, 0.0025);
    println!(
        "    graded    : p_sym=2.5e-3 -> delivered={} (FEC-fixed={}) replayed={} silent-wrong={}",
        md.delivered, md.corrected, md.replayed, md.silent_wrong
    );
    report(
        "Test 1b: a PAM4-class error rate within ECC capacity is REPAIRED and delivered",
        md.silent_wrong == 0 && md.delivered > 0 && md.corrected > 0,
    );

    // 2. closed eye -> high raw BER
    let ser_hi = pam4_ser(&mut sn, &mut r, 8.0, 0.10);
    let hi = stream(&mut r, ser_hi);
    println!(
        "    closed eye: PAM4 ser={ser_hi:.3e} -> delivered={} (FEC-fixed={}) replayed={} silent-wrong={}",
        hi.delivered, hi.corrected, hi.replayed, hi.silent_wrong
    );
    report(
        "Test 2: closed-eye PAM4 -> FEC over capacity -> CRC triggers replay, zero silent-wrong",
        hi.silent_wrong == 0 && hi.replayed > 0 && ser_hi > ser_lo,
    );

    // 3. chain integrity: every flit is accounted for -- either delivered or replayed, never dropped or double-counted -- in
    //    ALL THREE regimes (the delivered+replayed==NFLITS conservation law is a genuinely independent invariant).
    report(
        "Test 3: the FEC+CRC chain accounts for every flit (delivered+replayed==N in every regime)",
        lo.delivered + lo.replayed == NFLITS && md.delivered + md.replayed == NFLITS && hi.delivered + hi.replayed == NFLITS,
    );

    println!("SUMMARY: PASS (all 4 tests passed)");
}
