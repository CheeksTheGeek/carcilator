// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Boundary scan (3.11.5.8 s12.3): the 61-bit chain of Table 33 resolved through the ballout (Figure 50) independently of the model's table,
//! the scan timing rules of Table 36 (tSCK, tSES, tSEH, tSCS, tSCH, tSDS, tSDH) with negative and at-limit tests, and "no command in scan mode".
#![allow(clippy::needless_range_loop, clippy::too_many_arguments)]
use gddr4::{Bits, Config, Density, Device, Page, PinsIn, Rule, Violation};

struct S {
    dev: Device,
    p: PinsIn,
    viol: Vec<Violation>,
    sout: Vec<(u64, bool, bool)>,
}

impl S {
    fn new() -> S {
        let mut c = Config::new(Density::Gb1, Page::Kb2, "GDDR4-3200", 625).unwrap();
        c.opt = gddr4::Options::fast_init(2_000_000, 2_000_000);
        S {
            dev: Device::new(c),
            p: PinsIn::default(),
            viol: Vec::new(),
            sout: Vec::new(),
        }
    }
    fn at(&mut self, t: u64, f: impl FnOnce(&mut PinsIn)) {
        f(&mut self.p);
        let o = self.dev.eval(t, &self.p);
        self.viol.extend(self.dev.take_violations());
        self.sout.push((t, o.sout.val & 1 == 1, o.sout_oe));
    }
}

/// Pin values of the test pattern.
fn pattern(p: &mut PinsIn) {
    p.dq = Bits::known(0xA5C3_1E78);
    p.dm = Bits::known(0b1001);
    p.rdqs = Bits::known(0b0110);
    p.wdqs = Bits::known(0b1010);
    p.a = Bits::known(0b1011_0010);
    p.ras_n = Bits::known(1);
    p.cas_n = Bits::known(0);
    p.we_n = Bits::known(1);
    p.cke_n = Bits::known(0);
    p.ck = Bits::known(0);
    p.ck_n = Bits::known(1);
    p.rfm = Bits::known(1);
    p.reset = Bits::known(0); // SSH
    p.mf = Bits::known(0); // SOE#
    p.cs_n = Bits::known(0); // SCK
    p.sen = Bits::known(0);
}

/// Table 33 (ball per bit) and the ball -> pin map of Figure 50 / Table 25 / Table 26, written out here independently of the model.
const BALLS: [&str; 61] = [
    "D3", "C2", "C3", "B2", "B3", "A4", "B10", "B11", "C10", "C11", "D10", "D11", "E10", "F10",
    "E11", "G10", "F11", "H9", "H10", "H11", "J11", "J10", "L9", "K11", "K10", "M11", "L10", "N11",
    "M10", "N10", "P11", "P10", "R11", "R10", "T11", "T10", "T3", "T2", "R3", "R2", "P3", "P2",
    "N3", "M3", "N2", "L3", "M2", "K3", "K2", "L4", "J3", "J2", "H2", "H3", "H4", "G4", "F2", "G3",
    "E2", "F3", "E3",
];

fn ball_level(ball: &str, p: &PinsIn) -> bool {
    let dq = |i: u32| p.dq.get(i).unwrap();
    let b = |x: Bits, i: u32| x.get(i).unwrap();
    match ball {
        "B2" => dq(0),
        "B3" => dq(1),
        "C2" => dq(2),
        "C3" => dq(3),
        "E2" => dq(4),
        "F3" => dq(5),
        "F2" => dq(6),
        "G3" => dq(7),
        "B11" => dq(8),
        "B10" => dq(9),
        "C11" => dq(10),
        "C10" => dq(11),
        "E11" => dq(12),
        "F10" => dq(13),
        "F11" => dq(14),
        "G10" => dq(15),
        "M11" => dq(16),
        "L10" => dq(17),
        "N11" => dq(18),
        "M10" => dq(19),
        "R11" => dq(20),
        "R10" => dq(21),
        "T11" => dq(22),
        "T10" => dq(23),
        "M2" => dq(24),
        "L3" => dq(25),
        "N2" => dq(26),
        "M3" => dq(27),
        "R2" => dq(28),
        "R3" => dq(29),
        "T2" => dq(30),
        "T3" => dq(31),
        "D3" => b(p.rdqs, 0),
        "D10" => b(p.rdqs, 1),
        "P10" => b(p.rdqs, 2),
        "P3" => b(p.rdqs, 3),
        "D11" => b(p.wdqs, 1),
        "P11" => b(p.wdqs, 2),
        "P2" => b(p.wdqs, 3),
        "E3" => b(p.dm, 0),
        "E10" => b(p.dm, 1),
        "N10" => b(p.dm, 2),
        "N3" => b(p.dm, 3),
        "G4" => b(p.cas_n, 0),
        "H10" => b(p.we_n, 0),
        "H3" => b(p.cke_n, 0),
        "H2" => b(p.ras_n, 0),
        "H11" => b(p.rfm, 0),
        "K2" => b(p.a, 0),
        "H4" => b(p.a, 1),
        "K3" => b(p.a, 2),
        "L4" => b(p.a, 3),
        "K11" => b(p.a, 4),
        "H9" => b(p.a, 5),
        "K10" => b(p.a, 6),
        "L9" => b(p.a, 7),
        "J11" => b(p.ck, 0),
        "J10" => b(p.ck_n, 0),
        "A4" | "J3" | "J2" => false, // ZQ with its resistor, PERR#, RFU read as 0
        _ => panic!("ball {ball}"),
    }
}

struct Timing {
    ses: i64,
    sck: i64,
    seh: i64,
    scs: Option<i64>,
    sch: Option<i64>,
    sds: Option<i64>,
    sdh: Option<i64>,
}

const Z: Timing = Timing {
    ses: 0,
    sck: 0,
    seh: 0,
    scs: None,
    sch: None,
    sds: None,
    sdh: None,
};

/// One scan session: capture, then `shifts` shift clocks. Deltas are offsets to the limits (0 = exactly at the limit).
fn session(tm: &Timing, shifts: usize) -> (S, Vec<bool>) {
    let mut s = S::new();
    s.at(1000, pattern);
    let t_sen = 200_000u64;
    s.at(t_sen, |p| p.sen = Bits::known(1));
    // capture clock (SSH = RESET low)
    let t_c = (t_sen as i64 + 20_000 + tm.ses) as u64;
    if let Some(d) = tm.sds {
        // a pin under test changes tSDS (+d) before the capture clock
        s.at((t_c as i64 - 10_000 - d) as u64, |p| {
            p.dq = Bits::known(p.dq.val ^ 1)
        });
    }
    s.at(t_c, |p| p.cs_n = Bits::known(1));
    if let Some(d) = tm.sdh {
        s.at((t_c as i64 + 10_000 + d) as u64, |p| {
            p.dq = Bits::known(p.dq.val ^ 2)
        });
    }
    s.at(t_c + 20_000, |p| p.cs_n = Bits::known(0));
    // SSH high: hold after the capture clock tSCH (+d), setup before the first shift clock tSCS (+d)
    let t_n = (t_c as i64 + 40_000 + tm.sck) as u64;
    let t_ssh = match (tm.sch, tm.scs) {
        (Some(d), _) => (t_c as i64 + 14_000 + d) as u64,
        (None, Some(d)) => (t_n as i64 - 14_000 - d) as u64,
        _ => t_c + 24_000,
    };
    s.at(t_ssh, |p| p.reset = Bits::known(1));
    let mut t = t_n;
    let mut got = Vec::new();
    for _ in 0..shifts {
        s.at(t, |p| p.cs_n = Bits::known(1));
        let last = *s.sout.last().unwrap();
        assert!(last.2, "SOUT driven while SOE# is low");
        got.push(last.1);
        s.at(t + 20_000, |p| p.cs_n = Bits::known(0));
        t += 40_000;
    }
    // SSH low again, then SEN low tSEH (+d) after the last scan clock
    let t_last = t - 40_000;
    s.at(t_last + 15_000, |p| p.reset = Bits::known(0));
    s.at((t_last as i64 + 20_000 + tm.seh) as u64, |p| {
        p.sen = Bits::known(0)
    });
    (s, got)
}

#[test]
fn scan_chain_order_and_values() {
    let (s, got) = session(&Z, 64);
    assert!(s.viol.is_empty(), "{:?}", s.viol);
    let mut pat = PinsIn::default();
    pattern(&mut pat);
    for (i, ball) in BALLS.iter().enumerate() {
        assert_eq!(got[i], ball_level(ball, &pat), "bit {} ball {ball}", i + 1);
    }
    // after bit 61 the output is 0 (Table 33 note 2)
    assert_eq!(&got[61..], &[false, false, false]);
}

#[test]
fn scan_output_enable_is_soe_low() {
    let mut s = S::new();
    s.at(1000, pattern);
    s.at(200_000, |p| p.sen = Bits::known(1));
    s.at(250_000, |p| p.mf = Bits::known(1));
    s.at(300_000, |p| p.cs_n = Bits::known(1));
    assert!(!s.sout.last().unwrap().2, "SOUT Hi-Z while SOE# is high");
}

#[test]
fn scan_mode_executes_no_command() {
    // SEN high: pins that would be an ACTIVE command are ignored
    let mut s = S::new();
    s.at(1000, pattern);
    s.at(200_000, |p| p.sen = Bits::known(1));
    for i in 0..10u64 {
        let t = 300_000 + i * 40_000;
        s.at(t, |p| {
            p.ck = Bits::known(1);
            p.ck_n = Bits::known(0);
            p.ras_n = Bits::known(0);
            p.cas_n = Bits::known(1);
            p.we_n = Bits::known(1);
        });
        s.at(t + 20_000, |p| {
            p.ck = Bits::known(0);
            p.ck_n = Bits::known(1);
        });
    }
    assert!(s.viol.is_empty(), "{:?}", s.viol);
    assert!(s.dev.in_scan_mode());
}

fn only(s: &S, r: Rule) -> bool {
    !s.viol.is_empty() && s.viol.iter().all(|v| v.rule == r)
}

#[test]
fn scan_timing_rules() {
    let (s, _) = session(&Z, 4);
    assert!(s.viol.is_empty(), "limits: {:?}", s.viol);
    let cases: [(&str, Rule, Timing, Timing); 7] = [
        (
            "tSES",
            Rule::tSES,
            Timing { ses: -1, ..Z },
            Timing { ses: 0, ..Z },
        ),
        (
            "tSCK",
            Rule::tSCK,
            Timing { sck: -1, ..Z },
            Timing { sck: 0, ..Z },
        ),
        (
            "tSCS",
            Rule::tSCS,
            Timing { scs: Some(-1), ..Z },
            Timing { scs: Some(0), ..Z },
        ),
        (
            "tSCH",
            Rule::tSCH,
            Timing { sch: Some(-1), ..Z },
            Timing { sch: Some(0), ..Z },
        ),
        (
            "tSDS",
            Rule::tSDS,
            Timing { sds: Some(-1), ..Z },
            Timing { sds: Some(0), ..Z },
        ),
        (
            "tSDH",
            Rule::tSDH,
            Timing { sdh: Some(-1), ..Z },
            Timing { sdh: Some(0), ..Z },
        ),
        (
            "tSEH",
            Rule::tSEH,
            Timing { seh: -1, ..Z },
            Timing { seh: 0, ..Z },
        ),
    ];
    for (name, rule, bad, ok) in cases {
        let (s, _) = session(&ok, 4);
        assert!(s.viol.is_empty(), "{name} at the limit: {:?}", s.viol);
        let (s, _) = session(&bad, 4);
        assert!(
            only(&s, rule),
            "{name} one ps under the limit: {:?}",
            s.viol
        );
    }
}
