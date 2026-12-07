// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! On-The-Go and Embedded Host Supplement 3.0 (`usb3::otg3`): the OTG descriptor check, the role swap protocol checker (`OTG3-1 .. OTG3-5`) and the section table
//! (`docs/ref/usb3/otg3.md`, generated and gated against the supplement's headings). Rust level only: the RTL device of the Carcilator testbench is a peripheral without OTG roles.

use std::collections::BTreeSet;
use usb3::otg3::*;

const MS: u64 = 1_000_000_000;

fn swap(evs: &[(u64, Ev)], end_ms: u64) -> Vec<&'static str> {
    let mut c = RspChecker::new();
    for (t, e) in evs {
        c.ev(t * MS, *e);
    }
    c.advance(end_ms * MS);
    c.rule_set()
}

fn hrr(phase: u8) -> Ev {
    Ev::HostRoleRequest { ntype: 4, phase, reserved_zero: true }
}

fn enabled() -> [(u64, Ev); 2] {
    [(0, Ev::Configured), (100, Ev::SetB3RspEnable { ok: true, device_rsp_capable: true })]
}

#[test]
fn the_otg_descriptor_is_checked() {
    let ok = [5, 9, 0b1111, 0x00, 0x03];
    assert_eq!(check_otg_descriptor(&ok, true), None);
    assert!(check_otg_descriptor(&[5, 9, 0b1111, 0x00, 0x02], true).is_some(), "bcdOTG of an OTG 3.0 device");
    assert_eq!(check_otg_descriptor(&[5, 9, 0b1111, 0x00, 0x02], false), None, "a device that supports neither RSP, SRP nor ADP");
    assert!(check_otg_descriptor(&[5, 9, 0x10, 0x00, 0x03], true).is_some(), "D4 reserved");
    assert!(check_otg_descriptor(&[5, 8, 0x01, 0x00, 0x03], true).is_some(), "type");
    assert!(check_otg_descriptor(&[4, 9, 0x01, 0x00], true).is_some(), "length");
    assert!(check_otg_descriptor(&[5, 9, 0b1111, 0x00], true).is_some());
}

#[test]
fn the_rules_each_have_a_defect_that_ends_with_their_own_id() {
    let none = Vec::<&str>::new();
    let mut ok = enabled().to_vec();
    ok.extend([(1000, hrr(1)), (1500, Ev::SetNtfHostRel), (1550, hrr(2)), (1600, Ev::WarmReset)]);
    assert_eq!(swap(&ok, 3000), none);
    // OTG3-2: the notification: the wrong type, a reserved RSP Phase, a reserved field set
    for bad in [Ev::HostRoleRequest { ntype: 3, phase: 1, reserved_zero: true }, hrr(0), hrr(3), Ev::HostRoleRequest { ntype: 4, phase: 1, reserved_zero: false }] {
        let mut v = enabled().to_vec();
        v.push((1000, bad));
        let ids = swap(&v, 1001);
        assert!(ids.contains(&OtgRule::RoleRequest.id()), "{bad:?}: {ids:?}");
    }
    // OTG3-3: a HOST_ROLE_REQUEST before RSP is enabled; a device that is not RSP capable that accepts B3_RSP_ENABLE; a capable one that STALLs it
    assert_eq!(swap(&[(0, Ev::Configured), (1000, hrr(1))], 1001), vec![OtgRule::RspEnabled.id()]);
    assert_eq!(swap(&[(0, Ev::Configured), (100, Ev::SetB3RspEnable { ok: true, device_rsp_capable: false })], 200), vec![OtgRule::RspEnabled.id()]);
    assert_eq!(swap(&[(0, Ev::Configured), (100, Ev::SetB3RspEnable { ok: false, device_rsp_capable: true })], 200), vec![OtgRule::RspEnabled.id()]);
    assert_eq!(swap(&[(0, Ev::Configured), (100, Ev::SetB3RspEnable { ok: false, device_rsp_capable: false })], 200), none, "a device that is not RSP capable STALLs it");
    // OTG3-4: the order
    let mut v = enabled().to_vec();
    v.extend([(1000, Ev::SetNtfHostRel)]);
    assert_eq!(swap(&v, 1001), vec![OtgRule::RspOrder.id()]);
    let mut v = enabled().to_vec();
    v.extend([(1000, hrr(1)), (1100, hrr(2))]);
    assert_eq!(swap(&v, 1101), vec![OtgRule::RspOrder.id()]);
    // OTG3-5: the timers: TRSP_ENABLE 2 s, TRSP_ACK 2 s, TRSP_CNF 100 ms, TRSP_WRST 100 ms (at the limit right, 1 ms beyond wrong)
    assert_eq!(swap(&[(0, Ev::Configured), (2000, Ev::SetB3RspEnable { ok: true, device_rsp_capable: true })], 2001), none);
    assert_eq!(swap(&[(0, Ev::Configured), (2001, Ev::SetB3RspEnable { ok: true, device_rsp_capable: true })], 2002), vec![OtgRule::RspTiming.id()]);
    for (ack, cnf, wrst, bad) in [(2000u64, 100u64, 100u64, false), (2001, 100, 100, true), (1000, 101, 100, true), (1000, 100, 101, true)] {
        let mut v = enabled().to_vec();
        v.extend([(1000, hrr(1)), (1000 + ack, Ev::SetNtfHostRel), (1000 + ack + cnf, hrr(2)), (1000 + ack + cnf + wrst, Ev::WarmReset)]);
        let ids = swap(&v, 6000);
        assert_eq!(ids == vec![OtgRule::RspTiming.id()], bad, "{ack} {cnf} {wrst}: {ids:?}");
        assert!(bad || ids.is_empty());
    }
    // a step that never comes: the checker's late bounds
    let mut v = enabled().to_vec();
    v.push((1000, hrr(1)));
    assert_eq!(swap(&v, 4500), vec![OtgRule::RspTiming.id()]);
    assert_eq!(swap(&v, 2500), none);
    let ids: BTreeSet<&str> = OtgRule::ALL.iter().map(|r| r.id()).collect();
    assert_eq!(ids.len(), 5);
}

fn headings() -> BTreeSet<String> {
    let dir = std::env::var("USB3_SPECS").unwrap_or_else(|_| "/mnt/ssd/carc-models-specs/usb3".into());
    let text = std::fs::read_to_string(format!("{dir}/r1.1/usb_otg_and_eh_3-0_release_1_1_10may2012.txt")).unwrap_or_else(|e| panic!("the supplement extract: {e}"));
    let mut out = BTreeSet::new();
    for (i, l) in text.lines().enumerate() {
        let mut tok = l.split_whitespace().peekable();
        if tok.peek().is_some_and(|t| t.chars().all(|c| c.is_ascii_digit())) {
            tok.next();
        }
        let Some(num) = tok.next() else { continue };
        let title = tok.collect::<Vec<_>>().join(" ");
        let dotted = num.contains('.') && num.chars().all(|c| c.is_ascii_digit() || c == '.') && !num.ends_with('.') && !num.starts_with('.') && num.split('.').count() <= 5;
        // the body only: the table of contents (before line 340) has dot leaders as well, and its entries are the same headings
        if i > 340 && dotted && title.len() >= 2 && title.len() <= 70 && !title.contains("....") && title.chars().next().is_some_and(|c| c.is_ascii_uppercase()) && !title.ends_with('.') {
            out.insert(num.to_string());
        }
    }
    out
}

#[test]
fn the_section_table_covers_every_heading_of_the_supplement() {
    let found = headings();
    assert!(found.len() >= 40, "only {} headings found", found.len());
    let keys: BTreeSet<String> = SECTIONS.iter().map(|s| s.key.to_string()).collect();
    assert_eq!(keys.len(), SECTIONS.len(), "duplicate section keys");
    let missing: Vec<_> = found.difference(&keys).collect();
    assert!(missing.is_empty(), "headings of the supplement with no row in otg3::SECTIONS: {missing:?}");
    let extra: Vec<_> = keys.iter().filter(|k| k.contains('.') && !found.contains(*k)).collect();
    assert!(extra.is_empty(), "rows of otg3::SECTIONS that are no heading of the supplement: {extra:?}");
    let known: BTreeSet<&str> = usb3::Rule::ALL.iter().map(|r| r.id()).chain(OtgRule::ALL.iter().map(|r| r.id())).collect();
    for s in SECTIONS {
        for r in s.rules {
            assert!(known.contains(r), "section {}: unknown rule {r}", s.key);
        }
        assert!(!s.note.is_empty());
    }
    eprintln!("otg3: {} headings, {} rows", found.len(), SECTIONS.len());
}

fn render_sections() -> String {
    let mut s = String::from(
        "<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. -->\n# OTG and Embedded Host supplement 3.0 (revision 1.1): what is modelled\n\nGenerated from `usb3::otg3::SECTIONS` by `crates/usb3/tests/otg3.rs` (`USB3_WRITE_CATALOGUE=1`); the test checks that every numbered heading of the supplement \
(`usb_otg_and_eh_3-0_release_1_1_10may2012.txt`) has a row. The supplement adds to a USB 3.x link: the OTG descriptor with an RSP bit and the release number, the two feature selectors NTF_HOST_REL (51) and B3_RSP_ENABLE (52), the HOST_ROLE_REQUEST device notification and \
the Role Swap Protocol (RSP) with its timers (Table 5-4). These are modelled at the event level (`RspChecker`, `check_otg_descriptor`; rules in `otg3_rules.md`), at the Rust level and in Carcilator (`fwotg`: the RTL device is an RSP capable B-device, `OTG=1`, the Rust host runs the role swap with marks that become the events of the checker, the Table 5-4 times divided by `+USB3_OTG_SCALE`, **defined here**); \
the main link checker does not decode SET_FEATURE selectors 51 / 52 (it knows U1 / U2 enable and FUNCTION_SUSPEND), so the events come from the host program. HNP, SRP and ADP are the OTG 2.0 protocols of `crates/usb` (rules `OTG-n`); \
the connector, cable and electrical chapters and the A- and B-device state diagrams (internal controller states) are not link behaviour.\n\n\
Classes: **modelled**, **reused** (an existing model or rule), **gap** (digital and specified, not modelled: the note says why), **phys** (connectors, electrical), **info**.\n\n| Section | Title | Class | Rules | Note |\n|---|---|---|---|---|\n",
    );
    for x in SECTIONS {
        let c = match x.class {
            Class::Modelled => "modelled",
            Class::Reused => "reused",
            Class::Gap => "gap",
            Class::Phys => "phys",
            Class::Info => "info",
        };
        s.push_str(&format!("| {} | {} | {} | {} | {} |\n", x.key, x.title, c, if x.rules.is_empty() { "-".to_string() } else { x.rules.join(", ") }, x.note));
    }
    let n = |c: Class| SECTIONS.iter().filter(|x| x.class == c).count();
    s.push_str(&format!("\n{} sections: {} modelled, {} reused, {} gap, {} phys, {} info.\n", SECTIONS.len(), n(Class::Modelled), n(Class::Reused), n(Class::Gap), n(Class::Phys), n(Class::Info)));
    s
}

fn render_rules() -> String {
    let mut s = String::from("<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. -->\n# OTG 3.0 rule catalogue\n\nGenerated from `usb3::otg3::OtgRule` by `crates/usb3/tests/otg3.rs` (`USB3_WRITE_CATALOGUE=1`). `OTG3 n` = the On-The-Go and Embedded Host Supplement to the USB Revision 3.0 Specification, revision 1.1. Every rule has a defect that ends with its own ID (`tests/otg3.rs`).\n\n| ID | Name | Source | Rule |\n|---|---|---|---|\n");
    for r in OtgRule::ALL {
        s.push_str(&format!("| {} | {:?} | {} | {} |\n", r.id(), r, r.cite(), r.text()));
    }
    s
}

#[test]
fn otg3_docs_are_generated() {
    for (name, want) in [("otg3.md", render_sections()), ("otg3_rules.md", render_rules())] {
        let path = format!("{}/../../docs/ref/usb3/{name}", env!("CARGO_MANIFEST_DIR"));
        if std::env::var_os("USB3_WRITE_CATALOGUE").is_some() {
            std::fs::write(&path, &want).unwrap();
        }
        let have = std::fs::read_to_string(&path).unwrap_or_else(|_| panic!("{path} (run with USB3_WRITE_CATALOGUE=1)"));
        assert_eq!(have, want, "docs/ref/usb3/{name} is out of date");
    }
}

#[test]
fn the_rsp_error_bounds_of_the_checker_are_pinned() {
    let flagged = |evs: &[(u64, Ev)], end_ps: u64| {
        let mut c = RspChecker::new();
        for (t, e) in evs {
            c.ev(*t, *e);
        }
        c.advance(end_ps);
        c.v.iter().any(|x| x.rule == OtgRule::RspTiming)
    };
    let mut pre = enabled().iter().map(|(t, e)| (t * MS, *e)).collect::<Vec<_>>();
    pre.push((1000 * MS, hrr(1)));
    // INITIATE without SET_FEATURE(NTF_HOST_REL): TRSP_ACK 2 s plus 1 s for the device's TRSP_ACK_ERR (3 s in all)
    let end = 1000 * MS + 3000 * MS;
    assert!(!flagged(&pre, end));
    assert!(flagged(&pre, end + 1));
    // SET_FEATURE without CONFIRM: TRSP_CNF_ERR 200 ms
    pre.push((1500 * MS, Ev::SetNtfHostRel));
    let end = 1500 * MS + 200 * MS;
    assert!(!flagged(&pre, end));
    assert!(flagged(&pre, end + 1));
    // CONFIRM without a Warm Reset: TRSP_WRST_ERR 200 ms
    pre.push((1550 * MS, hrr(2)));
    let end = 1550 * MS + 200 * MS;
    assert!(!flagged(&pre, end));
    assert!(flagged(&pre, end + 1));
}

/// The scaled Carcilator runs divide the Table 5-4 times and the error timers by one factor; with the factor 1000 a step 3 ms after its trigger is late and one 1 ms after is not.
#[test]
fn a_scaled_checker_divides_every_timer() {
    let ev = |scale: u64, evs: &[(u64, Ev)], end: u64| {
        let mut c = RspChecker::with_scale(scale);
        for (t, e) in evs {
            c.ev(*t, *e);
        }
        c.advance(end);
        c.rule_set()
    };
    let us = 1_000_000u64;
    let none = Vec::<&str>::new();
    let timing = vec![OtgRule::RspTiming.id()];
    let en = |t: u64| (t, Ev::SetB3RspEnable { ok: true, device_rsp_capable: true });
    // TRSP_ENABLE 2 s / 1000 = 2 ms
    assert_eq!(ev(1000, &[(0, Ev::Configured), en(1900 * us)], 1900 * us), none);
    assert_eq!(ev(1000, &[(0, Ev::Configured), en(2100 * us)], 2100 * us), timing);
    // TRSP_ACK 2 s / 1000, TRSP_CNF 100 ms / 1000 = 100 us, TRSP_WRST 100 us, and the error timers (3 s, 200 ms, 200 ms)
    let hrr = |p: u8| Ev::HostRoleRequest { ntype: 4, phase: p, reserved_zero: true };
    let swap = |ack: u64, cnf: u64, wrst: u64| [en(0), (10, hrr(1)), (10 + ack, Ev::SetNtfHostRel), (10 + ack + cnf, hrr(2)), (10 + ack + cnf + wrst, Ev::WarmReset)];
    assert_eq!(ev(1000, &swap(1900 * us, 90 * us, 90 * us), 3_000 * us), none);
    assert_eq!(ev(1000, &swap(2100 * us, 90 * us, 90 * us), 3_000 * us), timing);
    assert_eq!(ev(1000, &swap(1900 * us, 110 * us, 90 * us), 3_000 * us), timing);
    assert_eq!(ev(1000, &swap(1900 * us, 90 * us, 110 * us), 3_000 * us), timing);
    assert_eq!(ev(1000, &[en(0), (10, hrr(1))], 2_900 * us), none);
    assert_eq!(ev(1000, &[en(0), (10, hrr(1))], 3_100 * us), timing);
    assert_eq!(ev(1000, &[en(0), (10, hrr(1)), (20, Ev::SetNtfHostRel)], 150 * us), none);
    assert_eq!(ev(1000, &[en(0), (10, hrr(1)), (20, Ev::SetNtfHostRel)], 250 * us), timing);
    assert_eq!(ev(1000, &[en(0), (10, hrr(1)), (20, Ev::SetNtfHostRel), (30, hrr(2))], 150 * us), none);
    assert_eq!(ev(1000, &[en(0), (10, hrr(1)), (20, Ev::SetNtfHostRel), (30, hrr(2))], 250 * us), timing);
    // scale 0 is scale 1
    assert_eq!(ev(0, &[(0, Ev::Configured), en(1900 * us)], 1900 * us), none);
}
