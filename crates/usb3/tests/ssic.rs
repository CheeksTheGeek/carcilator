// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! SuperSpeed Inter-Chip supplement 1.02 (`usb3::ssic`): the RRAP codec and checker (`SSIC-1 .. SSIC-6`), the Table 3-2 link timers on the Gen 1 models, and the section table
//! (`docs/ref/usb3/ssic.md`, generated and gated against the supplement's headings). Rust level only: the SSIC physical layer is the M-PHY, which the PIPE based Carcilator
//! testbench does not have; the RRAP packets themselves run over a defined-here serial interface in the Carcilator testbench `tb_ssic.sv` (README 7.53).

use std::collections::BTreeSet;
use usb3::ssic::*;

const MS: u64 = 1_000_000_000;

fn cmd_w(data: u8, lower: u8, upper: u8) -> u32 {
    Packet { kind: Kind::WriteCmd, data, lower, upper }.encode()
}
fn cmd_r(lower: u8, upper: u8) -> u32 {
    Packet { kind: Kind::ReadCmd, data: 0, lower, upper }.encode()
}
fn rsp_w() -> u32 {
    Packet { kind: Kind::WriteRsp, data: 0, lower: 0, upper: 0 }.encode()
}
fn rsp_r(d: u8) -> u32 {
    Packet { kind: Kind::ReadRsp, data: d, lower: 0, upper: 0 }.encode()
}

#[test]
fn the_codec_follows_figure_2_1() {
    // Write Command, UpperAddr 4, LowerAddr 01, Data A5: six ones in the other 31 bits, so P is 1 (odd parity of the whole packet)
    assert_eq!(cmd_w(0xa5, 0x01, 4), 0x80a5_0140);
    for k in [Kind::WriteCmd, Kind::WriteRsp, Kind::ReadCmd, Kind::ReadRsp] {
        for (d, l, u) in [(0u8, 0u8, 0u8), (0xff, 0xff, 0xf), (0x5a, 0x33, 4), (1, 2, 3)] {
            let p = Packet { kind: k, data: d, lower: l, upper: u };
            let w = p.encode();
            assert_eq!(w.count_ones() & 1, 1, "{k:?}: odd parity");
            let (q, parity_ok, rsvd_ok) = Packet::decode(w);
            assert!(parity_ok && rsvd_ok);
            assert_eq!(q.kind, k);
            // the fields a type carries survive; the others are reserved (zero)
            match k {
                Kind::WriteCmd => assert_eq!((q.data, q.lower, q.upper), (d, l, u)),
                Kind::ReadCmd => assert_eq!((q.lower, q.upper), (l, u)),
                Kind::ReadRsp => assert_eq!(q.data, d),
                Kind::WriteRsp => {}
            }
        }
    }
    // a flipped bit breaks the parity; a set reserved bit is found
    assert!(!Packet::decode(cmd_w(1, 2, 3) ^ 1 << 12).1);
    let (_, p, r) = Packet::decode(cmd_w(1, 2, 3) ^ 1 << 25 ^ 1 << 31);
    assert!(p && !r);
}

#[test]
fn a_target_keeps_registers_and_reads_reserved_ones_as_zero() {
    let mut t = Target::default();
    let w = |t: &mut Target, u: u8, l: u8, d: u8| t.respond(&Packet { kind: Kind::WriteCmd, data: d, lower: l, upper: u }).unwrap();
    let r = |t: &mut Target, u: u8, l: u8| t.respond(&Packet { kind: Kind::ReadCmd, data: 0, lower: l, upper: u }).unwrap().data;
    assert_eq!(w(&mut t, 0, 0x10, 0x77).kind, Kind::WriteRsp);
    assert_eq!(r(&mut t, 0, 0x10), 0x77);
    // reserved registers: writes are answered and ignored, reads return zero
    for (u, l) in [(4u8, 5u8), (4, 0xfe), (5, 1), (5, 0xff), (6, 0), (0xd, 0xff)] {
        assert!(reserved_register(u, l), "{u:x} {l:02x}");
        assert_eq!(w(&mut t, u, l, 0xff).kind, Kind::WriteRsp);
        assert_eq!(r(&mut t, u, l), 0, "{u:x} {l:02x}");
    }
    for (u, l) in [(0u8, 0u8), (3, 0xff), (4, 0), (4, 0xff), (5, 0), (0xe, 0), (0xf, 3)] {
        assert!(!reserved_register(u, l), "{u:x} {l:02x}");
    }
    assert_eq!(t.respond(&Packet { kind: Kind::ReadRsp, data: 0, lower: 0, upper: 0 }), None);
}

/// A Master / Target exchange: (time of the Command ms, word, time of the response ms or none, word).
type Exchange = (u64, u32, Option<(u64, u32)>);

fn run(ex: &[Exchange], end_ms: u64) -> Vec<&'static str> {
    let mut c = RrapChecker::new();
    for (t, w, r) in ex {
        c.master(t * MS, *w);
        if let Some((tr, wr)) = r {
            c.target(tr * MS, *wr);
        }
    }
    c.advance(end_ms * MS);
    c.rule_set()
}

#[test]
fn the_rules_each_have_a_defect_that_ends_with_their_own_id() {
    let none = Vec::<&str>::new();
    // a clean exchange: a write, a read of what was written, a read of a reserved register
    let clean = [(0, cmd_w(7, 0x10, 0), Some((1, rsp_w()))), (100, cmd_r(0x10, 0), Some((101, rsp_r(7)))), (200, cmd_r(5, 4), Some((205, rsp_r(0))))];
    assert_eq!(run(&clean, 400), none);
    // SSIC-1: even parity
    assert_eq!(run(&[(0, cmd_w(7, 0x10, 0) ^ 1 << 31, None)], 0), vec![SsicRule::Parity.id()]);
    assert_eq!(run(&[(0, cmd_w(7, 0x10, 0), Some((1, rsp_w() ^ 1 << 31)))], 5), vec![SsicRule::Parity.id()]);
    // SSIC-2: a reserved bit (bit 25) with the parity repaired
    assert_eq!(run(&[(0, cmd_w(7, 0x10, 0) ^ 1 << 25 ^ 1 << 31, Some((1, rsp_w())))], 5), vec![SsicRule::Reserved.id()]);
    // SSIC-3: a Read Response to a Write Command; a response with no Command; a response to a Command with bad parity
    assert_eq!(run(&[(0, cmd_w(7, 0x10, 0), Some((1, rsp_r(0))))], 5), vec![SsicRule::Pairing.id()]);
    assert_eq!(run(&[(0, cmd_r(0x10, 0), Some((1, rsp_w())))], 5), vec![SsicRule::Pairing.id()]);
    let mut c = RrapChecker::new();
    c.target(MS, rsp_w());
    assert_eq!(c.rule_set(), vec![SsicRule::Pairing.id()]);
    assert_eq!(run(&[(0, cmd_w(7, 0x10, 0) ^ 1 << 31, Some((1, rsp_w())))], 5), vec![SsicRule::Parity.id(), SsicRule::Pairing.id()]);
    // SSIC-4: 50 ms is in time, 51 ms is not; no response at all within 50 ms (a command whose parity is valid)
    assert_eq!(run(&[(0, cmd_w(7, 0x10, 0), Some((50, rsp_w())))], 100), none);
    assert_eq!(run(&[(0, cmd_w(7, 0x10, 0), Some((51, rsp_w())))], 100), vec![SsicRule::TargetTime.id()]);
    assert_eq!(run(&[(0, cmd_r(0x10, 0), None)], 49), none);
    assert_eq!(run(&[(0, cmd_r(0x10, 0), None)], 51), vec![SsicRule::TargetTime.id()]);
    // SSIC-5: a new Command before the Response or 60 ms: wrong at 59 ms, right at 60 ms and after a Response
    assert_eq!(run(&[(0, cmd_r(0x10, 0), None), (59, cmd_r(0x10, 0), Some((60, rsp_r(0))))], 70), vec![SsicRule::TargetTime.id(), SsicRule::MasterWait.id()]);
    assert_eq!(run(&[(0, cmd_r(0x10, 0), None), (60, cmd_r(0x10, 0), Some((61, rsp_r(0))))], 70), vec![SsicRule::TargetTime.id()]);
    assert_eq!(run(&[(0, cmd_r(0x10, 0), Some((1, rsp_r(0)))), (2, cmd_r(0x10, 0), Some((3, rsp_r(0))))], 70), none);
    // SSIC-6: a read of a reserved register that returns data
    assert_eq!(run(&[(0, cmd_r(5, 4), Some((1, rsp_r(0x12))))], 5), vec![SsicRule::ReservedRegs.id()]);
    assert_eq!(run(&[(0, cmd_r(0x10, 0), Some((1, rsp_r(0x12))))], 5), none);
    // the Master sending a response packet
    assert_eq!(run(&[(0, rsp_w(), None)], 5), vec![SsicRule::Pairing.id()]);
    // every rule is covered above
    let seen: BTreeSet<&str> = ["SSIC-1", "SSIC-2", "SSIC-3", "SSIC-4", "SSIC-5", "SSIC-6"].into();
    assert_eq!(SsicRule::ALL.iter().map(|r| r.id()).collect::<BTreeSet<_>>(), seen);
}

#[test]
fn a_model_target_and_master_pass_the_checker() {
    let mut t = Target::default();
    let mut c = RrapChecker::new();
    let mut now = 0u64;
    for (w, expect) in [(cmd_w(0x11, 0x20, 1), None), (cmd_r(0x20, 1), Some(0x11)), (cmd_r(0xff, 4), Some(0)), (cmd_w(1, 3, 0xe), None), (cmd_r(9, 0xd), Some(0))] {
        c.master(now, w);
        let (p, _, _) = Packet::decode(w);
        let r = t.respond(&p).unwrap();
        if let Some(d) = expect {
            assert_eq!(r.data, d);
        }
        c.target(now + 2 * MS, r.encode());
        now += 70 * MS;
    }
    c.advance(now + 100 * MS);
    assert_eq!(c.rule_set(), Vec::<&str>::new());
}

#[test]
fn the_ssic_link_timers_run_the_gen1_models() {
    // Table 3-2: PENDING_HP_TIMER 100 us, PM_LC_TIMER 100 us, PM_ENTRY_TIMER 120 us, tPollingActiveTimeout 58 ms in the model timing
    let t = ssic_timing();
    assert_eq!(t.pending_hp, usb3::mac::us2(100));
    assert_eq!(t.pm_lc, usb3::mac::us2(100));
    assert_eq!(t.pm_entry, usb3::mac::us2(120));
    assert_eq!(t.active_timeout, usb3::mac::ms2(58));
    assert!(LINK_TIMERS.iter().any(|(n, _, m)| *n == "PM_ENTRY_TIMER" && *m == 120_000_000));
    let t = usb3::mac::Timing { rxdetect_quiet: 50, tseq_sets: 40, ..t };
    let mut b = usb3::bench::Bench::new(t.clone(), t);
    b.host.enumerate_and_loopback(&[1, 64, 1025, 0], 5, 7);
    b.host.jobs.push_back(usb3::proto::Job::GoUx(usb3::mac::Ux::U1));
    b.host.jobs.push_back(usb3::proto::Job::BulkOut(vec![9; 40]));
    b.host.jobs.push_back(usb3::proto::Job::BulkIn { expect: vec![9; 40] });
    assert!(b.run_to_done(6_000_000), "{:?}", b.host.stats.failed);
    assert_eq!(b.host.stats.mismatches, 0);
    let mut c = usb3::checker::Checker::new(usb3::checker::CheckCfg { tseq_sets: 40, ..Default::default() });
    c.feed_taps(&b.down, &b.up, b.t);
    // the line checker's rules bound timers from above only (and PM_ENTRY_TIMER from below at 8 us): the longer SSIC timers are inside them
    let ids: BTreeSet<&str> = c.rule_set().into_iter().filter(|i| *i != "U3-C6").collect();
    assert!(ids.is_empty(), "{ids:?}");
}

fn headings() -> BTreeSet<String> {
    let dir = std::env::var("USB3_SPECS").unwrap_or_else(|_| "/mnt/ssd/carc-models-specs/usb3".into());
    let text = std::fs::read_to_string(format!("{dir}/r1.1/superspeed_inter-chip_supplement_1_02_19may2014.txt")).unwrap_or_else(|e| panic!("the supplement extract: {e}"));
    let mut out = BTreeSet::new();
    for l in text.lines() {
        // a heading: an optional line number, a dotted section number, a title, no dot leaders (the table of contents has them)
        let mut tok = l.split_whitespace().peekable();
        if tok.peek().is_some_and(|t| t.chars().all(|c| c.is_ascii_digit())) {
            tok.next();
        }
        let Some(num) = tok.next() else { continue };
        let title = tok.collect::<Vec<_>>().join(" ");
        let dotted = num.contains('.') && num.chars().all(|c| c.is_ascii_digit() || c == '.') && !num.ends_with('.') && !num.starts_with('.') && num.split('.').count() <= 5;
        if dotted && title.len() >= 2 && title.len() <= 70 && !title.contains("....") && title.chars().next().is_some_and(|c| c.is_ascii_uppercase()) && !title.ends_with('.') {
            out.insert(num.to_string());
        }
    }
    out
}

#[test]
fn the_section_table_covers_every_heading_of_the_supplement() {
    let found = headings();
    assert!(found.len() > 50, "only {} headings found", found.len());
    let keys: BTreeSet<String> = SECTIONS.iter().map(|s| s.key.to_string()).collect();
    assert_eq!(keys.len(), SECTIONS.len(), "duplicate section keys");
    let missing: Vec<_> = found.difference(&keys).collect();
    assert!(missing.is_empty(), "headings of the supplement with no row in ssic::SECTIONS: {missing:?}");
    // every dotted row is a heading of the supplement (the chapter rows have no dot)
    let extra: Vec<_> = keys.iter().filter(|k| k.contains('.') && !found.contains(*k)).collect();
    assert!(extra.is_empty(), "rows of ssic::SECTIONS that are no heading of the supplement: {extra:?}");
    // rules named exist
    let known: BTreeSet<&str> = usb3::Rule::ALL.iter().map(|r| r.id()).chain(SsicRule::ALL.iter().map(|r| r.id())).collect();
    for s in SECTIONS {
        for r in s.rules {
            assert!(known.contains(r), "section {}: unknown rule {r}", s.key);
        }
        assert!(!s.note.is_empty());
    }
    eprintln!("ssic: {} headings, {} rows", found.len(), SECTIONS.len());
}

fn render_sections() -> String {
    let mut s = String::from(
        "<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. -->\n# SuperSpeed Inter-Chip (SSIC) supplement 1.02: what is modelled\n\nGenerated from `usb3::ssic::SECTIONS` by `crates/usb3/tests/ssic.rs` (`USB3_WRITE_CATALOGUE=1`); the test checks that every numbered heading of the supplement \
(`superspeed_inter-chip_supplement_1_02_19may2014.txt`) has a row. SSIC is USB 3.0 over the MIPI M-PHY: the M-PHY (electrical layer, LS-MODE / HS-BURST / STALL / HIBERN8 state machine, attribute tables) and the PHY Adapter's symbol mapping are not USB link behaviour and \
are not modelled. What the supplement specifies as a digital protocol of its own is the Remote Register Access Protocol (RRAP, 2.5.2): packet codec, a Target, the checker with rules `SSIC-1 .. SSIC-6` (`ssic_rules.md`), and the \
Table 3-2 timers as a Gen 1 timing profile. They run at the Rust level (negatives in `tests/ssic.rs`) and in Carcilator (`tb_ssic.sv`: an SV RRAP Master and Target over a serial interface that is **defined here**, one bit per 1 MHz clock, byte 0 first, bit 0 first, watched by the checker, with fault runs for \
SSIC-1 .. SSIC-6; the PIPE testbench itself has no M-PHY). The packet layout of Figure 2-1 was **verified against the rendered figure** (page 23 of the PDF: P = byte 3 bit 7, Rsvd, Data = byte 2, LowerAddr = byte 1, UpperAddr = byte 0 bits 7..4, Rsvd bits 3..2, type bits 1..0), `the_packet_bit_layout_is_the_one_of_figure_2_1`.\n\n\
Classes: **modelled** (here), **reused** (the USB 3.x model or rule applies unchanged), **gap** (digital and specified, not modelled: the note says why), **M-PHY** (physical layer / M-PHY, nothing for a USB link model), **info**.\n\n| Section | Title | Class | Rules | Note |\n|---|---|---|---|---|\n",
    );
    for x in SECTIONS {
        let c = match x.class {
            Class::Modelled => "modelled",
            Class::Reused => "reused",
            Class::Gap => "gap",
            Class::Mphy => "M-PHY",
            Class::Info => "info",
        };
        s.push_str(&format!("| {} | {} | {} | {} | {} |\n", x.key, x.title, c, if x.rules.is_empty() { "-".to_string() } else { x.rules.join(", ") }, x.note));
    }
    let n = |c: Class| SECTIONS.iter().filter(|x| x.class == c).count();
    s.push_str(&format!("\n{} sections: {} modelled, {} reused, {} gap, {} M-PHY, {} info.\n", SECTIONS.len(), n(Class::Modelled), n(Class::Reused), n(Class::Gap), n(Class::Mphy), n(Class::Info)));
    s
}

fn render_rules() -> String {
    let mut s = String::from("<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. -->\n# SSIC rule catalogue\n\nGenerated from `usb3::ssic::SsicRule` by `crates/usb3/tests/ssic.rs` (`USB3_WRITE_CATALOGUE=1`). `SSIC n` = the Inter-Chip Supplement to the USB Revision 3.0 Specification, revision 1.02. Every rule has a defect that ends with its own ID (`tests/ssic.rs`).\n\n| ID | Name | Source | Rule |\n|---|---|---|---|\n");
    for r in SsicRule::ALL {
        s.push_str(&format!("| {} | {:?} | {} | {} |\n", r.id(), r, r.cite(), r.text()));
    }
    s
}

#[test]
fn ssic_docs_are_generated() {
    for (name, want) in [("ssic.md", render_sections()), ("ssic_rules.md", render_rules())] {
        let path = format!("{}/../../docs/ref/usb3/{name}", env!("CARGO_MANIFEST_DIR"));
        if std::env::var_os("USB3_WRITE_CATALOGUE").is_some() {
            std::fs::write(&path, &want).unwrap();
        }
        let have = std::fs::read_to_string(&path).unwrap_or_else(|_| panic!("{path} (run with USB3_WRITE_CATALOGUE=1)"));
        assert_eq!(have, want, "docs/ref/usb3/{name} is out of date");
    }
}

#[test]
fn the_ssic_time_limits_and_reserved_bits_of_the_target_are_pinned() {
    let tt = |c: &RrapChecker| c.v.iter().any(|x| x.rule == SsicRule::TargetTime);
    // the checker's own deadline: a Command no Response has answered after 50 ms (1 ps more than that)
    let mut c = RrapChecker::new();
    c.master(0, cmd_r(0x10, 0));
    c.advance(50 * MS);
    assert!(!tt(&c));
    c.advance(50 * MS + 1);
    assert!(tt(&c));
    // a new Command while the previous one is unanswered: the previous one was due after 50 ms
    for (t_ms, bad) in [(50u64, false), (51, true)] {
        let mut c = RrapChecker::new();
        c.master(0, cmd_r(0x10, 0));
        c.master(t_ms * MS, cmd_r(0x10, 0));
        assert_eq!(tt(&c), bad, "{t_ms} ms");
    }
    // a Response in time at 50 ms and 1 ps late
    for (t, bad) in [(50 * MS, false), (50 * MS + 1, true)] {
        let mut c = RrapChecker::new();
        c.master(0, cmd_w(1, 2, 0));
        c.target(t, rsp_w());
        assert_eq!(tt(&c), bad, "{t} ps");
    }
    // the Target's own packet with a reserved bit set (parity repaired)
    let mut c = RrapChecker::new();
    c.master(0, cmd_w(1, 2, 0));
    c.target(MS, rsp_w() ^ 1 << 25 ^ 1 << 31);
    assert_eq!(c.rule_set(), vec![SsicRule::Reserved.id()]);
    // a Command whose parity is invalid is not due for a Response
    let mut c = RrapChecker::new();
    c.master(0, cmd_w(1, 2, 0) ^ 1 << 31);
    c.advance(500 * MS);
    assert_eq!(c.rule_set(), vec![SsicRule::Parity.id()]);
}

/// Figure 2-1 (page 23 of the supplement, read from the rendered figure): the bit extents of every packet type, field by field.
#[test]
fn the_packet_bit_layout_is_the_one_of_figure_2_1() {
    // Write Command: byte 3 = P (bit 7) + Rsvd (6..0); byte 2 = Data; byte 1 = LowerAddr; byte 0 = UpperAddr (7..4), Rsvd (3..2), type 00 (1..0)
    let w = Packet { kind: Kind::WriteCmd, data: 0xa5, lower: 0x3c, upper: 0x9 }.encode();
    assert_eq!(w & 3, 0b00);
    assert_eq!((w >> 2) & 3, 0, "Rsvd 3..2");
    assert_eq!((w >> 4) & 15, 0x9, "UpperAddr 7..4 of byte 0");
    assert_eq!((w >> 8) & 0xff, 0x3c, "LowerAddr = byte 1");
    assert_eq!((w >> 16) & 0xff, 0xa5, "Data = byte 2");
    assert_eq!((w >> 24) & 0x7f, 0, "Rsvd 6..0 of byte 3");
    assert_eq!(w.count_ones() & 1, 1, "P (bit 31) makes the parity of the 32 bits odd");
    // Write Response: P, Rsvd (all the rest), type 01
    let w = Packet { kind: Kind::WriteRsp, data: 0xff, lower: 0xff, upper: 0xf }.encode();
    assert_eq!(w & 0x7fff_ffff, 0b01, "a Write Response is the type and P only");
    // Read Command: Rsvd over byte 3 (6..0) and byte 2, LowerAddr, UpperAddr, Rsvd 3..2, type 10
    let w = Packet { kind: Kind::ReadCmd, data: 0xff, lower: 0x81, upper: 0x6 }.encode();
    assert_eq!(w & 0x7fff_ffff, 0b10 | (0x6 << 4) | (0x81 << 8), "a Read Command has no Data");
    // Read Response: P, Rsvd, Data = byte 2, Rsvd over bytes 1 and 0 (7..2), type 11
    let w = Packet { kind: Kind::ReadRsp, data: 0x5a, lower: 0xff, upper: 0xf }.encode();
    assert_eq!(w & 0x7fff_ffff, 0b11 | (0x5a << 16), "a Read Response is Data and the type");
    // decode is the inverse and sees every reserved bit
    for bit in (2..4).chain(8..16).chain(24..31) {
        let (_, parity_ok, rsvd_ok) = Packet::decode(Packet { kind: Kind::WriteRsp, data: 0, lower: 0, upper: 0 }.encode() ^ (1 << bit));
        assert!(!parity_ok && !rsvd_ok, "bit {bit}");
    }
}
