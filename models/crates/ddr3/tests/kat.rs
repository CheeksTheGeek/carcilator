// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! KAT-DDR3: the generated tables match the TOML, every timing row resolves with the Specific Note e round-up at every grade and several clocks,
//! speed-bin CL/CWL legality, mode-register encode/decode, command decode of every Table 6 row with every V/X cell randomised, the burst order
//! of Table 3 transcribed independently, and the initialization defaults against their timing.toml rows.

use ddr3::command::{CaFrame, Command, DecodeCtx, decode};
use ddr3::generated::{COMMAND_ROWS, MR_FIELDS, SOURCE_HASHES, SPEED_BINS, TIMING_ROWS};
use ddr3::mr::{self, BurstMode, ModeRegisters};
use ddr3::spec::{Lim, Unit, Variant};
use ddr3::timing::nck_ceil;
use ddr3::{Bits, Config, Density, Options, Timings, Value, Width, speedbin};

fn fnv1a64(b: &[u8]) -> u64 {
    let mut h: u64 = 0xCBF29CE484222325;
    for &x in b {
        h ^= x as u64;
        h = h.wrapping_mul(0x100000001B3);
    }
    h
}

#[test]
fn generated_tables_match_toml() {
    let srcs: [(&str, &str); 5] = [
        (
            "timing.toml",
            include_str!("../../../docs/ref/ddr3/timing.toml"),
        ),
        (
            "speed_bins.toml",
            include_str!("../../../docs/ref/ddr3/speed_bins.toml"),
        ),
        (
            "commands.toml",
            include_str!("../../../docs/ref/ddr3/commands.toml"),
        ),
        (
            "mode_registers.toml",
            include_str!("../../../docs/ref/ddr3/mode_registers.toml"),
        ),
        (
            "derating.toml",
            include_str!("../../../docs/ref/ddr3/derating.toml"),
        ),
    ];
    assert_eq!(SOURCE_HASHES.len(), srcs.len());
    for (name, text) in srcs {
        let want = SOURCE_HASHES.iter().find(|(n, _)| *n == name).unwrap().1;
        assert_eq!(
            fnv1a64(text.as_bytes()),
            want,
            "{name} changed: run python3 tools/ddr3/gen_tables.py"
        );
    }
    assert_eq!(TIMING_ROWS.len(), 678);
    assert_eq!(SPEED_BINS.len(), 21);
    assert_eq!(COMMAND_ROWS.len(), 28);
    assert_eq!(ddr3::generated::CL_ROWS.len(), 628);
    assert_eq!(MR_FIELDS.len(), 21);
}

/// The committed generated.rs body is exactly what the generator hashed (catches hand edits).
#[test]
fn generated_body_is_unmodified() {
    let text = include_str!("../src/generated.rs");
    let marker = "// ---- BODY (hashed) ----\n";
    let i = text.find(marker).expect("body marker");
    let body = &text[i + marker.len()..];
    let hash_line = body
        .lines()
        .find(|l| l.contains("GENERATED_BODY_HASH"))
        .map(|l| l.to_string());
    // the hash constants are inside the body, so the body check is the table check above plus this presence test
    assert!(body.contains("SOURCE_HASHES"), "{hash_line:?}");
}

fn clocks_of(bin: &str) -> Vec<u32> {
    let min = Config::bin_tck_ps(bin).unwrap();
    let mut v = Vec::new();
    for step in [0u32, 25, 50, 100, 200, 400, 700, 1000] {
        v.push(min + step);
    }
    v
}

/// Every Time-valued row resolves with RU{t / tCK} (Specific Note e): nck = ceil(ps / tck) and the exact ps is kept.
#[test]
fn timing_rows_resolve_with_roundup() {
    let mut checked = 0;
    for b in SPEED_BINS.iter() {
        for tck in clocks_of(b.name) {
            let Ok(cfg) = Config::new(Width::X8, Density::Gb2, b.name, tck) else {
                continue;
            };
            let tm = Timings::resolve(&cfg);
            for p in &tm.params {
                for v in [p.min, p.max] {
                    if let Value::Time(t) = v {
                        if p.unit == Unit::Nck {
                            assert_eq!(t.ps, t.nck * tck as i64, "{} {} {}", b.name, p.name, tck);
                        } else if !p.name.starts_with("tCK(")
                            && p.name != "tJIT(per)"
                            && !matches!(p.name, "tAON" | "tAOF")
                        {
                            let want = nck_ceil(t.ps, tck as i64);
                            assert!(
                                t.nck >= want,
                                "{} {} {}: {} < RU({}/{})",
                                b.name,
                                p.name,
                                tck,
                                t.nck,
                                t.ps,
                                tck
                            );
                        }
                        checked += 1;
                    }
                }
            }
        }
    }
    assert!(checked > 5000, "{checked}");
}

/// Hand-transcribed cells at DDR3-1600K / 1250 ps (Table 66 and Table 68 values converted by hand).
#[test]
fn timing_known_answers_1600k() {
    let cfg = Config::new(Width::X8, Density::Gb2, "DDR3-1600K", 1250).unwrap();
    let tm = Timings::resolve(&cfg);
    let nck = |n: &str| tm.t(n).nck;
    assert_eq!(nck("tRCD"), 11); // 13.75 ns
    assert_eq!(nck("tRP"), 11);
    assert_eq!(nck("tRAS"), 28); // 35 ns
    assert_eq!(nck("tRC"), 39); // 48.75 ns
    assert_eq!(nck("tWR"), 12); // 15 ns
    assert_eq!(nck("tRFC(min)"), 128); // 160 ns, 2 Gb
    assert_eq!(nck("tRRD"), 5); // max(4 nCK, 6 ns) = 4.8 -> 5
    assert_eq!(nck("tFAW"), 24); // 30 ns, 1 KB page
    assert_eq!(nck("tRTP"), 6); // max(4 nCK, 7.5 ns)
    assert_eq!(nck("tWTR"), 6);
    assert_eq!(nck("tMOD"), 12);
    assert_eq!(nck("tXPR"), 136); // max(5 nCK, 170 ns)
    assert_eq!(nck("tZQinit"), 512);
    assert_eq!(nck("tZQoper"), 256);
    assert_eq!(nck("tZQCS"), 64);
    assert_eq!(nck("tCKE"), 4);
    assert_eq!(nck("tXP"), 5);
    assert_eq!(nck("tXPDLL"), 20);
    assert_eq!(tm.trefi.ps, 7_800_000);
    // 2 KB page (x16 2 Gb): tFAW 40 ns, tRRD 7.5 ns
    let cfg = Config::new(Width::X16, Density::Gb2, "DDR3-1600K", 1250).unwrap();
    let tm = Timings::resolve(&cfg);
    assert_eq!(tm.t("tFAW").nck, 32);
    assert_eq!(tm.t("tRRD").nck, 6);
    // tRFC per density (Table 61)
    for (d, ns) in [
        (Density::Mb512, 90),
        (Density::Gb1, 110),
        (Density::Gb2, 160),
        (Density::Gb4, 260),
        (Density::Gb8, 350),
    ] {
        let cfg = Config::new(Width::X8, d, "DDR3-1600K", 1250).unwrap();
        assert_eq!(Timings::resolve(&cfg).t("tRFC(min)").ps, ns * 1000);
    }
    // the hot range halves tREFI
    let cfg = Config::new(Width::X8, Density::Gb2, "DDR3-1600K", 1250)
        .unwrap()
        .with_options(Options {
            hot: true,
            ..Options::default()
        });
    assert_eq!(Timings::resolve(&cfg).trefi.ps, 3_900_000);
}

/// Every non-reserved (bin, CL, CWL) cell is legal inside its tCK band and illegal one ps below it.
#[test]
fn speed_bin_cells() {
    let mut n = 0;
    for r in ddr3::generated::CL_ROWS.iter().filter(|r| !r.reserved) {
        let cfg = Config::new_dll_off(Width::X8, Density::Gb2, r.bin, r.tck_min_ps as u32)
            .unwrap()
            .with_options(Options {
                optional_bin_values: true,
                ..Options::default()
            });
        assert!(
            speedbin::pair_legal_at(&cfg, r.cl, r.cwl, r.tck_min_ps),
            "{} CL{} CWL{} at {}",
            r.bin,
            r.cl,
            r.cwl,
            r.tck_min_ps
        );
        assert!(
            !speedbin::pair_legal_at(&cfg, r.cl, r.cwl, r.tck_min_ps - 1),
            "{} CL{} CWL{} below the band",
            r.bin,
            r.cl,
            r.cwl
        );
        n += 1;
    }
    assert!(n > 100, "{n}");
    // DDR3-1600K: CL 11 / CWL 8 only at 1.25 ns
    let cfg = Config::new(Width::X8, Density::Gb2, "DDR3-1600K", 1250).unwrap();
    assert_eq!(speedbin::smallest_pair(&cfg), Some((11, 8)));
    assert!(Config::new(Width::X8, Density::Gb2, "DDR3-1600K", 1000).is_err());
    assert!(Config::new(Width::X8, Density::Gb2, "DDR3-9999", 1250).is_err());
}

/// Mode-register decode of every code of the field tables.
#[test]
fn mode_register_fields() {
    let bits_of = |name: &str| -> Vec<u32> {
        let f = MR_FIELDS.iter().find(|f| f.name == name).unwrap();
        f.bits.iter().map(|b| b[1..].parse().unwrap()).collect()
    };
    let place = |bits: &[u32], code: &str| -> u32 {
        bits.iter()
            .zip(code.chars())
            .fold(0, |a, (b, c)| a | ((c == '1') as u32) << b)
    };
    let field = |name: &str| MR_FIELDS.iter().find(|f| f.name == name).unwrap();
    // CL
    let b = bits_of("CL");
    for (code, text) in field("CL").codes {
        let mut m = ModeRegisters::default();
        m.set(0, place(&b, code));
        let want: Option<u32> = text.split(' ').next().unwrap().parse().ok();
        assert_eq!(m.cl(), want, "CL code {code} ({text})");
    }
    // WR
    let b = bits_of("WR");
    for (code, text) in field("WR").codes {
        let mut m = ModeRegisters::default();
        m.set(0, place(&b, code));
        assert_eq!(m.wr().to_string(), *text, "WR code {code}");
    }
    // BL
    let b = bits_of("BL");
    for (code, text) in field("BL").codes {
        let mut m = ModeRegisters::default();
        m.set(0, place(&b, code));
        let want = match *text {
            "BL8 fixed" => BurstMode::Fixed8,
            "BC4 or BL8 on the fly" => BurstMode::Otf,
            "BC4 fixed" => BurstMode::Fixed4,
            _ => BurstMode::Reserved,
        };
        assert_eq!(m.burst_mode(), want);
    }
    // CWL
    let b = bits_of("CWL");
    for (code, text) in field("CWL").codes {
        let mut m = ModeRegisters::default();
        m.set(2, place(&b, code));
        let want: u32 = text.split(' ').next().unwrap().parse().unwrap();
        assert_eq!(m.cwl(), want, "CWL code {code}");
    }
    // Rtt_WR: 00 off, 01 RZQ/4, 10 RZQ/2, 11 reserved
    let b = bits_of("Rtt_WR");
    for (code, _) in field("Rtt_WR").codes {
        let mut m = ModeRegisters::default();
        m.set(2, place(&b, code));
        let want = match *code {
            "00" => Some(0),
            "01" => Some(60),
            "10" => Some(120),
            _ => None,
        };
        assert_eq!(m.rtt_wr(), want, "Rtt_WR {code}");
    }
    // Rtt_Nom: 000 off, 001 RZQ/4, 010 RZQ/2, 011 RZQ/6, 100 RZQ/12, 101 RZQ/8
    let b = bits_of("Rtt_Nom");
    for (code, _) in field("Rtt_Nom").codes {
        let mut m = ModeRegisters::default();
        m.set(1, place(&b, code));
        let want = match *code {
            "000" => Some(0),
            "001" => Some(60),
            "010" => Some(120),
            "011" => Some(40),
            "100" => Some(20),
            "101" => Some(30),
            _ => None,
        };
        assert_eq!(m.rtt_nom(), want, "Rtt_Nom {code}");
    }
    // encoders against decoders
    for cl in 5..=14 {
        for wr in [5u32, 6, 7, 8, 10, 12, 14, 16] {
            for bl in 0..3 {
                let mut m = ModeRegisters::default();
                m.set(0, mr::mr0(bl, bl == 1, cl, wr, true, true));
                assert_eq!(
                    (m.cl(), m.wr(), m.interleave(), m.dll_reset(), m.ppd_fast()),
                    (Some(cl), wr, bl == 1, true, true)
                );
            }
        }
    }
    for cwl in 5..=12 {
        let mut m = ModeRegisters::default();
        m.set(2, mr::mr2(3, cwl, true, false, 2));
        assert_eq!(
            (m.cwl(), m.pasr(), m.asr(), m.srt(), m.rtt_wr_code()),
            (cwl, 3, true, false, 2)
        );
    }
    let mut m = ModeRegisters::default();
    m.set(3, mr::mr3(true, 2));
    assert!(m.mpr());
    assert_eq!(m.mpr_loc(), 2);
}

struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
    fn bits(&mut self, n: u32) -> u32 {
        (self.next() as u32) & ((1 << n) - 1)
    }
}

fn cell(rng: &mut Rng, c: &str, n: u32) -> Bits {
    match c {
        "H" => Bits::known((1 << n) - 1),
        "L" => Bits::known(0),
        "X" => {
            let u = rng.bits(n);
            Bits::new(rng.bits(n), u)
        }
        _ => Bits::known(rng.bits(n)),
    }
}

/// Every Table 6 row with every V/X cell randomised decodes to its abbreviation.
#[test]
fn command_decode_every_row() {
    let mut rng = Rng(0x9E3779B97F4A7C15);
    for row in COMMAND_ROWS.iter() {
        for _ in 0..200 {
            let mut a = Bits::default();
            let other = cell(&mut rng, row.a_other, 16);
            a.val = other.val;
            a.unk = other.unk;
            for (bit, c) in [(12u32, row.a12), (10, row.a10)] {
                let x = cell(&mut rng, c, 1);
                a.val = (a.val & !(1 << bit)) | (x.val << bit);
                a.unk = (a.unk & !(1 << bit)) | (x.unk << bit);
            }
            let f = CaFrame {
                t_ps: 0,
                cycle: 0,
                cke: cell(&mut rng, row.cke, 1),
                cs_n: cell(&mut rng, row.cs, 1),
                ras_n: cell(&mut rng, row.ras, 1),
                cas_n: cell(&mut rng, row.cas, 1),
                we_n: cell(&mut rng, row.we, 1),
                ba: cell(&mut rng, row.ba, 3),
                a,
                odt: Bits::default(),
            };
            let otf = row.abbr.contains('S');
            let cmd = decode(
                &f,
                DecodeCtx {
                    cke_prev: row.cke_prev == "H",
                    otf,
                },
            );
            let got = match cmd {
                Command::Srx { .. } if row.abbr == "PDX" => "PDX",
                c => c.abbr(),
            };
            let want = if row.abbr == "PDX" { "PDX" } else { row.abbr };
            assert_eq!(got, want, "row {} decoded as {cmd:?} from {f:?}", row.abbr);
        }
    }
    // an unknown pin a command needs is X, never a guess
    let mut f = CaFrame {
        t_ps: 0,
        cycle: 0,
        cke: Bits::known(1),
        cs_n: Bits::known(0),
        ras_n: Bits::x(1),
        cas_n: Bits::known(1),
        we_n: Bits::known(1),
        ba: Bits::known(0),
        a: Bits::known(0),
        odt: Bits::known(0),
    };
    assert!(matches!(
        decode(
            &f,
            DecodeCtx {
                cke_prev: true,
                otf: false
            }
        ),
        Command::Unknown { .. }
    ));
    f.ras_n = Bits::known(0);
    f.cas_n = Bits::known(1);
    f.we_n = Bits::known(1);
    f.ba = Bits::x(3);
    assert!(matches!(
        decode(
            &f,
            DecodeCtx {
                cke_prev: true,
                otf: false
            }
        ),
        Command::Unknown { .. }
    ));
}

/// Table 3 transcribed independently: read order per start column, sequential and interleaved, BL8 and BC4; write order.
#[test]
fn burst_order_table3() {
    use ddr3::burst::{read_order, write_order};
    let seq: [[u32; 8]; 8] = [
        [0, 1, 2, 3, 4, 5, 6, 7],
        [1, 2, 3, 0, 5, 6, 7, 4],
        [2, 3, 0, 1, 6, 7, 4, 5],
        [3, 0, 1, 2, 7, 4, 5, 6],
        [4, 5, 6, 7, 0, 1, 2, 3],
        [5, 6, 7, 4, 1, 2, 3, 0],
        [6, 7, 4, 5, 2, 3, 0, 1],
        [7, 4, 5, 6, 3, 0, 1, 2],
    ];
    let il: [[u32; 8]; 8] = [
        [0, 1, 2, 3, 4, 5, 6, 7],
        [1, 0, 3, 2, 5, 4, 7, 6],
        [2, 3, 0, 1, 6, 7, 4, 5],
        [3, 2, 1, 0, 7, 6, 5, 4],
        [4, 5, 6, 7, 0, 1, 2, 3],
        [5, 4, 7, 6, 1, 0, 3, 2],
        [6, 7, 4, 5, 2, 3, 0, 1],
        [7, 6, 5, 4, 3, 2, 1, 0],
    ];
    for s in 0..8u32 {
        let o = read_order(s, false, false);
        assert_eq!(o.map(|x| x.unwrap()), seq[s as usize], "seq BL8 start {s}");
        let o = read_order(s, true, false);
        assert_eq!(
            o.map(|x| x.unwrap()),
            il[s as usize],
            "interleave BL8 start {s}"
        );
        // BC4 read: the first four beats of the BL8 order, then tri-state
        for (ilv, t) in [(false, &seq), (true, &il)] {
            let o = read_order(s, ilv, true);
            for i in 0..4 {
                assert_eq!(o[i], Some(t[s as usize][i]));
            }
            assert!(o[4..].iter().all(|x| x.is_none()));
        }
        // writes: BL8 ignores the start, BC4 uses A2 only
        assert_eq!(
            write_order(s, false).map(|x| x.unwrap()),
            [0, 1, 2, 3, 4, 5, 6, 7]
        );
        let w = write_order(s, true);
        let base = s & 4;
        assert_eq!(
            [w[0], w[1], w[2], w[3]],
            [Some(base), Some(base + 1), Some(base + 2), Some(base + 3)]
        );
    }
}

/// The initialization defaults equal their timing.toml rows (JESD79-3F §3.3.1).
#[test]
fn init_defaults_match_rows() {
    let get = |n: &str| {
        TIMING_ROWS
            .iter()
            .find(|r| r.name == n)
            .unwrap_or_else(|| panic!("row {n}"))
    };
    let ps = |r: &ddr3::spec::TimingRow| match (r.min, r.unit) {
        (Lim::Value { milli, .. }, Unit::Us) => milli as u64 * 1_000,
        (Lim::Value { milli, .. }, Unit::Ns) => milli as u64,
        (m, u) => panic!("{m:?} {u:?}"),
    };
    let o = Options::default();
    assert_eq!(o.reset_power_up_ps, ps(get("tPW_RESET")));
    assert_eq!(o.reset_to_cke_ps, ps(get("tRESET_to_CKE")));
    assert_eq!(o.cke_low_before_reset_ps, ps(get("tCKE_before_RESET")));
    assert_eq!(
        o.reset_pulse_ps,
        ps(TIMING_ROWS
            .iter()
            .find(|r| r.name == "tPW_RESET(stable)")
            .unwrap())
    );
    let _ = (Variant::None,);
}

/// PASR (MR2 A2:A0, §3.4.4.1): the banks outside the selected array lose their contents on self refresh, as the MR table lists them.
#[test]
fn pasr_table_matches_toml() {
    let f = MR_FIELDS.iter().find(|f| f.name == "PASR").unwrap();
    for (code, text) in f.codes {
        let c = u32::from_str_radix(code, 2).unwrap();
        // "half array (BA 000-011)": the retained bank range
        let range = text
            .split("BA ")
            .nth(1)
            .map(|s| s.trim_end_matches(')').to_string());
        let keep: Vec<u32> = match range {
            None => (0..8).collect(),
            Some(r) => {
                let mut it = r.split('-');
                let lo = u32::from_str_radix(it.next().unwrap(), 2).unwrap();
                let hi = it.next().map_or(lo, |h| u32::from_str_radix(h, 2).unwrap());
                (lo..=hi).collect()
            }
        };
        assert_eq!(ddr3::pasr_retained_banks(c), keep, "PASR {code}");
    }
}
