// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! 10GBASE-R PCS (Clause 49): block encoding / decoding of every block format, the scrambler, the lock and BER state diagrams at their limits, the test pattern, and a negative
//! for every `PcsRule` that reports exactly that rule.
use eth::frame::Frame;
use eth::pcs::*;
use eth::rules::PcsRule;
use eth::xgmii::{self, Col, ERR, IDLE, SEQ, START, TERM};

fn frame(n: usize) -> Frame {
    Frame::new([2, 0, 0, 0, 0, 1], [2, 0, 0, 0, 0, 2], 0x0800, (0..n).map(|i| i as u8).collect())
}

fn os_col(lanes: &[usize]) -> Col {
    // Sequence ordered sets (Local Fault) at the given lanes (0 and / or 4), idles elsewhere
    let mut c = Col::IDLE;
    for &b in lanes {
        c.set(b, SEQ, true);
        c.set(b + 1, 0, false);
        c.set(b + 2, 0, false);
        c.set(b + 3, 1, false);
    }
    c
}

/// Scramble a list of already formed (unscrambled) blocks the way the wire carries them.
fn wire(blocks: &[Block]) -> Vec<Block> {
    let mut scr = Scrambler::new(0x155_5555_5555_5555);
    blocks.iter().map(|b| Block { hdr: b.hdr, payload: scr.scramble(b.payload) }).collect()
}

fn idle() -> Block {
    encode(&Col::IDLE)
}

fn check(blocks: &[Block]) -> PcsChecker {
    let mut c = PcsChecker::new();
    for (i, b) in wire(blocks).iter().enumerate() {
        c.block(i as u64 * 6400, b);
    }
    c.finish();
    c
}

/// idle blocks, one frame (the blocks of its columns), idle blocks
fn frame_blocks(n: usize, lane: usize) -> Vec<Block> {
    let mut v: Vec<Block> = vec![idle(); 4];
    v.extend(xgmii::encode(&frame(n).wire(), lane).iter().map(encode));
    v.extend(vec![idle(); 4]);
    v
}

#[test]
fn scrambler_matches_a_bit_serial_reference_and_self_synchronises() {
    // out(n) = in(n) ^ out(n - 39) ^ out(n - 58): the polynomial 1 + x^39 + x^58 with the history of the seed
    let seed = 0x2AB_CDEF_0123_4567u64 & ((1 << 58) - 1);
    let mut hist: Vec<u8> = (0..58).map(|i| (seed >> (57 - i) & 1) as u8).collect(); // oldest first: out(-58) .. out(-1)
    let mut s = Scrambler::new(seed);
    let mut x = 0x9E37_79B9_7F4A_7C15u64;
    for _ in 0..50 {
        x = x.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        let got = s.scramble(x);
        let mut want = 0u64;
        for i in 0..64 {
            let n = hist.len();
            let o = (x >> i & 1) as u8 ^ hist[n - 39] ^ hist[n - 58];
            hist.push(o);
            want |= u64::from(o) << i;
        }
        assert_eq!(got, want);
    }
    // a descrambler with a wrong state is right again after 58 bits, i.e. from the second block on
    let mut tx = Scrambler::new(seed);
    let mut rx = Scrambler::new(0x3FF_FFFF_FFFF_FFFF);
    let data: Vec<u64> = (0..10).map(|i| 0x0123_4567_89AB_CDEF ^ (i * 0x1111)).collect();
    for (i, &d) in data.iter().enumerate() {
        let out = rx.descramble(tx.scramble(d));
        if i >= 1 {
            assert_eq!(out, d, "block {i}");
        }
    }
}

#[test]
fn every_block_format_round_trips_with_the_right_block_type() {
    let mut cols: Vec<(Col, u8, BType)> = Vec::new();
    cols.push((Col::IDLE, BT_C, BType::C));
    let mut d = Col::default();
    for k in 0..8 {
        d.set(k, 0x10 + k as u8, false);
    }
    cols.push((d, 0, BType::D));
    // Start on lane 0 (0x78) and on lane 4 after idles (0x33), after an ordered set (0x66)
    let mut s0 = d;
    s0.set(0, START, true);
    cols.push((s0, BT_S, BType::S));
    let mut s4 = d;
    for k in 0..4 {
        s4.set(k, IDLE, true);
    }
    s4.set(4, START, true);
    cols.push((s4, BT_C_S, BType::S));
    let mut os_s = s4;
    os_s.set(0, SEQ, true);
    for k in 1..4 {
        os_s.set(k, 0, false);
    }
    cols.push((os_s, BT_O_S, BType::S));
    // ordered sets: 0x4B (O0 + four control characters), 0x2D (four control characters + O4), 0x55 (two)
    cols.push((os_col(&[0]), BT_O_C, BType::C));
    cols.push((os_col(&[4]), BT_C_O, BType::C));
    cols.push((os_col(&[0, 4]), BT_O_O, BType::C));
    // Terminate in each lane: data before, idle after
    for (t, &bt) in BT_T.iter().enumerate() {
        let mut c = Col::IDLE;
        for k in 0..t {
            c.set(k, 0x40 + k as u8, false);
        }
        c.set(t, TERM, true);
        cols.push((c, bt, BType::T));
    }
    for (c, bt, ty) in cols {
        assert_eq!(t_type(&c), ty, "{c:?}");
        let b = encode(&c);
        assert_eq!(b.hdr, if ty == BType::D { HDR_DATA } else { HDR_CTRL });
        if ty != BType::D {
            assert_eq!(b.payload as u8, bt);
        }
        let (rt, back) = decode(&b);
        assert_eq!((rt, back), (ty, c), "block type {bt:02x}");
    }
    // the known blocks: an idle block and a block of two Local Fault ordered sets (49.2.13.2.1 LBLOCK)
    assert_eq!(idle(), Block { hdr: HDR_CTRL, payload: 0x1E });
    assert_eq!(lblock().payload, 0x55 | 1 << 24 | 1 << 56);
    assert_eq!(lblock().hdr, HDR_CTRL);
}

#[test]
fn control_codes_of_table_49_1() {
    for x in 0..=255u8 {
        let known = c_code(x).is_some();
        assert_eq!(known, matches!(x, 0x07 | 0x06 | 0xFE | 0x1C | 0x3C | 0x7C | 0xBC | 0xDC | 0xF7), "{x:02x}");
        if let Some(c) = c_code(x) {
            assert_eq!(c_char(c), Some(x));
        }
    }
    // a column that has no block format is the error block (EBLOCK_T), and decodes to eight /E/
    let mut c = Col::IDLE;
    c.set(3, 0x55, false); // data between idles
    assert_eq!(t_type(&c), BType::E);
    assert_eq!(encode(&c), eblock());
    let (ty, back) = decode(&eblock());
    assert_eq!(ty, BType::E);
    assert!((0..8).all(|k| back.lane(k) == (ERR, true)));
    // invalid blocks decode to the error characters: sync 00 and 11, a reserved block type, a bad control code, O code 0xF
    for b in [Block { hdr: 0, payload: 0x1E }, Block { hdr: 3, payload: 0x1E }, Block { hdr: HDR_CTRL, payload: 0x00 }, Block { hdr: HDR_CTRL, payload: 0x1E | 7 << 8 }, Block { hdr: HDR_CTRL, payload: 0x4B | 0xF << 32 }] {
        assert_eq!(decode(&b).0, BType::E, "{b:?}");
    }
}

#[test]
fn clean_frames_check_clean_and_decode_back() {
    for lane in [0usize, 4] {
        for n in [46usize, 47, 100, 1500] {
            let blocks = frame_blocks(n, lane);
            let c = check(&blocks);
            assert!(c.log.is_empty(), "lane {lane} n {n}: {:?}", c.log.v);
            // the decoded columns assemble to the frame
            let mut x = eth::xgmii::XgmiiChecker::new(Default::default());
            for (t, col) in &c.cols {
                x.step(*t, *col);
            }
            assert_eq!(x.frames.len(), 1);
            assert_eq!(x.frames[0].body, frame(n).octets());
        }
    }
}

fn corrupt(blocks: &mut [Block], at: usize, f: impl Fn(&mut Block)) {
    f(&mut blocks[at]);
}

#[test]
fn every_rule_of_the_transmit_side_has_a_negative_that_reports_exactly_it() {
    for &rule in PcsRule::ALL {
        let mut b = frame_blocks(100, 0);
        let want: Vec<&str> = match rule {
            PcsRule::SyncHeader => {
                // the scrambled block keeps its payload; only the header is bad
                let mut w = wire(&b);
                w[3].hdr = 3;
                let mut c = PcsChecker::new();
                for (i, x) in w.iter().enumerate() {
                    c.block(i as u64 * 6400, x);
                }
                c.finish();
                assert_eq!(c.log.ids(), [rule.id()], "{:?}", c.log.v);
                continue;
            }
            PcsRule::BlockType => {
                corrupt(&mut b, 3, |x| x.payload = 0x00);
                vec![rule.id()]
            }
            PcsRule::ControlCode => {
                corrupt(&mut b, 3, |x| x.payload = 0x1E | 0x07 << 29);
                vec![rule.id()]
            }
            PcsRule::OrderedSet => {
                corrupt(&mut b, 3, |x| x.payload = 0x4B | 1 << 24 | 0xF << 32);
                vec![rule.id()]
            }
            PcsRule::BlockSequence => {
                // the terminate block is an idle block: a control block inside a frame
                let t = b.iter().position(|x| x.hdr == HDR_CTRL && BT_T.contains(&(x.payload as u8))).unwrap();
                corrupt(&mut b, t, |x| *x = idle());
                vec![rule.id()]
            }
            PcsRule::Reserved => {
                // a Terminate block with the first blank bit set (frame of 100 octets: the terminate is in an early lane)
                let t = b.iter().position(|x| x.hdr == HDR_CTRL && BT_T.contains(&(x.payload as u8))).unwrap();
                let k = BT_T.iter().position(|&y| y == b[t].payload as u8).unwrap();
                assert!(k < 7);
                corrupt(&mut b, t, |x| x.payload |= 1 << (8 + 8 * k));
                vec![rule.id()]
            }
            PcsRule::Scrambler => {
                // eight blocks that do not decode: one violation; seven: seven bad blocks
                for i in 3..11 {
                    corrupt(&mut b, i, |x| *x = Block { hdr: HDR_CTRL, payload: 0x00 });
                }
                vec![rule.id()]
            }
            PcsRule::BlockLock | PcsRule::HiBer | PcsRule::TestPattern => continue, // the receive side: the tests below
        };
        let c = check(&b);
        assert_eq!(c.log.ids(), want, "{rule:?}: {:?}", c.log.v);
    }
    // seven undecodable blocks are seven bad blocks, not a scrambler violation
    let mut b = frame_blocks(100, 0);
    for i in 3..10 {
        corrupt(&mut b, i, |x| *x = Block { hdr: HDR_CTRL, payload: 0x00 });
    }
    let c = check(&b);
    assert_eq!(c.log.ids(), ["ETH-P2"]);
    assert_eq!(c.log.v.len(), 7);
}

#[test]
fn a_wrong_scrambler_is_one_violation_on_an_idle_line() {
    // the transmitter scrambles with 1 + x^40 + x^58 (a tap off by one)
    let mut s: u64 = 0x155_5555_5555_5555;
    let mut c = PcsChecker::new();
    for n in 0..40u64 {
        let mut o = 0u64;
        let d = idle().payload;
        for i in 0..64 {
            let x = (d >> i & 1) ^ (s >> 39 & 1) ^ (s >> 57 & 1);
            s = (s << 1 | x) & ((1 << 58) - 1);
            o |= x << i;
        }
        c.block(n * 6400, &Block { hdr: HDR_CTRL, payload: o });
    }
    c.finish();
    assert_eq!(c.log.ids(), ["ETH-P7"], "{:?}", c.log.v.len());
    assert_eq!(c.log.v.len(), 1);
}

#[test]
fn block_lock_state_diagram_at_its_limits() {
    // 63 valid headers: no lock, the 64th gives it
    let mut l = BlockLock::default();
    for _ in 0..63 {
        assert!(!l.header(true));
    }
    assert!(!l.rx_block_lock);
    l.header(true);
    assert!(l.rx_block_lock);
    // an invalid header while hunting slips at once
    let mut l = BlockLock::default();
    for _ in 0..10 {
        l.header(true);
    }
    assert!(l.header(false));
    assert!(!l.rx_block_lock);
    // a window with one invalid header does not lock
    let mut l = BlockLock::default();
    for i in 0..64 {
        l.header(i != 5 || false);
    }
    assert!(!l.rx_block_lock, "the invalid header of the first window slipped and restarted it");
    // locked: 15 invalid headers within 64 keep the lock, the 16th loses it
    for (invalid, loses) in [(15u32, false), (16, true)] {
        let mut l = BlockLock::default();
        for _ in 0..64 {
            l.header(true);
        }
        assert!(l.rx_block_lock);
        let mut slipped = false;
        for i in 0..64u32 {
            if l.header(i >= invalid) {
                slipped = true;
            }
        }
        assert_eq!(slipped, loses, "{invalid} invalid headers");
        assert_eq!(l.rx_block_lock, !loses);
    }
    // 16 invalid headers spread over two windows do not lose the lock (the count restarts every 64 headers)
    let mut l = BlockLock::default();
    for _ in 0..64 {
        l.header(true);
    }
    for w in 0..2 {
        for i in 0..64u32 {
            assert!(!l.header(!(i < 8)) || w == 99);
        }
    }
    assert!(l.rx_block_lock);
}

#[test]
fn ber_monitor_at_its_limits() {
    let w = 1000u64;
    // 15 invalid headers in a window: no high BER; 16: hi_ber at the 16th header, held to the end of the window, cleared at the end of the first clean window
    for (bad, hi) in [(15u32, false), (16, true)] {
        let mut m = BerMon::new(w);
        let mut first = None;
        for i in 0..w {
            m.header(!(i % 3 == 0 && i < bad as u64 * 3));
            if m.hi_ber && first.is_none() {
                first = Some(i);
            }
        }
        assert_eq!(first.is_some(), hi, "{bad} bad headers");
        if hi {
            assert_eq!(first, Some(15 * 3), "hi_ber the moment the 16th invalid header is counted");
            assert!(m.hi_ber, "still set at the end of the window that had 16");
            for _ in 0..w {
                m.header(true);
            }
            assert!(!m.hi_ber, "cleared at the end of the next window that has fewer");
        }
    }
    // reset conditions: no block lock re-initialises the monitor
    let mut m = BerMon::new(w);
    for _ in 0..16 {
        m.header(false);
    }
    assert!(m.hi_ber);
    m.init();
    assert!(!m.hi_ber);
    assert!((WINDOW_MIN..=WINDOW_MAX).contains(&WINDOW_BLOCKS));
    // 125 us at 6.4 ns per block, +1% / -25%
    assert_eq!(WINDOW_BLOCKS, 125_000 * 10 / 64);
    assert_eq!(WINDOW_MIN, WINDOW_BLOCKS * 75 / 100);
    assert_eq!(WINDOW_MAX, WINDOW_BLOCKS * 101 / 100);
}

#[test]
fn rx_status_combines_lock_and_ber() {
    let mut s = RxStatus::new(WINDOW_BLOCKS);
    let mut slips = 0;
    for _ in 0..64 {
        if s.header(HDR_CTRL) {
            slips += 1;
        }
    }
    assert!(s.block_lock() && !s.hi_ber() && slips == 0);
    for _ in 0..16 {
        s.header(0);
    }
    assert!(!s.block_lock(), "16 invalid headers in 64 lose the lock");
    assert!(!s.hi_ber(), "the BER monitor restarts without lock (BER_MT_INIT)");
}

#[test]
fn test_pattern_generator_and_checker() {
    for zeros in [true, false] {
        let mut g = TestPattern::new(0x2AA_AAAA_AAAA_AAAA, 0x155_5555_5555_5555, zeros);
        let mut c = TestChecker::new(zeros);
        for _ in 0..1024 {
            let b = g.block();
            assert_eq!(b.hdr, HDR_CTRL);
            c.block(&b);
        }
        assert_eq!(c.errors, 0, "zeros {zeros}: the seed loads disturb only the first block of each window");
        // one wrong block (a flipped bit): the block itself and the next one (taps at 39 and 58) differ; the first mismatch of a window (its seed load) is not counted
        let mut g = TestPattern::new(0x2AA_AAAA_AAAA_AAAA, 0x155_5555_5555_5555, zeros);
        let mut c = TestChecker::new(zeros);
        for n in 0..1024 {
            let mut b = g.block();
            if n == 300 {
                b.payload ^= 1 << 10;
            }
            c.block(&b);
        }
        assert_eq!(c.errors, 2, "the seed load of the window already used the one uncounted mismatch; bit 10 then shows in this block and, via the tap 58 bits later, in the next");
    }
    // the data patterns: 64 zeros, or two Local Fault ordered sets; the inverse after the inverted seeds
    let mut g = TestPattern::new(0, 0, true);
    assert_eq!(g.data_pattern(), 0);
    g.zeros = false;
    assert_eq!(g.data_pattern(), lblock().payload);
}

#[test]
fn square_wave_and_pattern_lengths() {
    for n in 4..=11usize {
        let w = square_wave(n, 8 * n);
        assert!(w[..n].iter().all(|&b| b) && w[n..2 * n].iter().all(|&b| !b) && w[2 * n..3 * n].iter().all(|&b| b));
    }
}

#[test]
fn scrambler_window_is_sixteen_blocks() {
    // eight invalid blocks: seven in a row and the eighth `k` blocks after the first; k = 15 and 16 still fall into the window of 16 blocks (one scrambler report), 17 does not
    for (k, scrambler) in [(15usize, true), (16, true), (17, false)] {
        let mut b: Vec<Block> = vec![idle(); 60];
        for x in b.iter_mut().take(10).skip(3) {
            *x = Block { hdr: HDR_CTRL, payload: 0x00 };
        }
        b[3 + k] = Block { hdr: HDR_CTRL, payload: 0x00 };
        let c = check(&b);
        if scrambler {
            assert_eq!(c.log.ids(), ["ETH-P7"], "k {k}: {:?}", c.log.v.len());
            assert_eq!(c.log.v.len(), 1);
        } else {
            assert_eq!(c.log.ids(), ["ETH-P2"], "k {k}");
            assert_eq!(c.log.v.len(), 8);
        }
    }
}
