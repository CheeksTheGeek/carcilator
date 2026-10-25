// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! `$display` formatting against goldens.
//!
//! * `display_formats`: the 50 cases of `fixtures/fmt.sv`, compared with `fixtures/fmt.out`
//!   (Verilator 5.032 `--binary`, run-time evaluated).
//! * `ref_*`: cases captured by calling the real 5.053 runtime (`fixtures/fmt_ref.cpp`)
//!   where 5.032 differs from the reference source or the SV frontend cannot express the
//!   argument shape.

#![allow(clippy::approx_constant)] // 3.14159 is the fixture value, not pi

use carcilator_rt::{Arg, Context, FmtSpec, fmt};

fn int(bits: u32, words: &[u64]) -> Arg<'_> {
    Arg::Int {
        bits,
        signed: false,
        words,
    }
}

fn sint(bits: u32, words: &[u64]) -> Arg<'_> {
    Arg::Int {
        bits,
        signed: true,
        words,
    }
}

fn fixture(name: &str) -> Vec<u8> {
    let path = format!("{}/tests/fixtures/{name}", env!("CARGO_MANIFEST_DIR"));
    std::fs::read(&path).unwrap_or_else(|e| panic!("{path}: {e}"))
}

fn run(ctx: &Context, f: &str, args: &[Arg<'_>]) -> Vec<u8> {
    fmt::format(ctx, &FmtSpec::from(f), args)
}

#[test]
fn display_formats() {
    let a = [0xA5u64];
    let five = [5u64];
    let b = [0xfu64];
    let x = [0xdead_beefu64];
    let w = [0xabcd_ef01_2345_6789u64, 0x1_2345_6789];
    let q = [u64::MAX];
    let s = [0xfbu64];
    let sw128: u128 = (1u128 << 70) - 123_456_789_012_345_678_901u128;
    let sw = [sw128 as u64, (sw128 >> 64) as u64];
    let n4 = [5u64];
    let sixty_five = [65u64];
    let r = 3.14159f64;
    let hello = b"hello";
    let mod_t = Arg::Scope {
        module: "t",
        scope: "",
    };
    let tu = Arg::TimeUnit(-9);
    let ten = [10u64];
    let zero = [0u64];

    let mut ctx = Context::for_test();
    let mut out: Vec<u8> = Vec::new();
    let mut emit = |ctx: &Context, f: &str, args: &[Arg<'_>]| {
        out.extend_from_slice(&run(ctx, f, args));
        out.push(b'\n');
    };

    emit(&ctx, "%d", &[int(8, &a)]); // 0
    emit(&ctx, "%d", &[int(8, &five)]); // 1
    emit(&ctx, "%0d", &[int(8, &five)]); // 2
    emit(&ctx, "%5d", &[int(8, &a)]); // 3
    emit(&ctx, "%-5d|", &[int(8, &a)]); // 4
    emit(&ctx, "%05d", &[int(8, &a)]); // 5
    emit(&ctx, "%h", &[int(32, &x)]); // 6
    emit(&ctx, "%h", &[int(8, &five)]); // 7
    emit(&ctx, "%0h", &[int(16, &b)]); // 8
    emit(&ctx, "%x", &[int(100, &w)]); // 9
    emit(&ctx, "%0x", &[int(100, &w)]); // 10
    emit(&ctx, "%o", &[int(8, &a)]); // 11
    emit(&ctx, "%b", &[int(8, &a)]); // 12
    emit(&ctx, "%0b", &[int(8, &a)]); // 13
    emit(&ctx, "%b", &[int(4, &n4)]); // 14
    emit(&ctx, "%s", &[Arg::Str(hello)]); // 15
    emit(&ctx, "%10s|", &[Arg::Str(hello)]); // 16
    emit(&ctx, "%-10s|", &[Arg::Str(hello)]); // 17
    emit(&ctx, "%c", &[int(8, &sixty_five)]); // 18
    emit(&ctx, "%d", &[sint(8, &s)]); // 19
    emit(&ctx, "%0d", &[sint(8, &s)]); // 20
    emit(&ctx, "%d", &[int(100, &w)]); // 21
    emit(&ctx, "%d", &[sint(70, &sw)]); // 22
    emit(&ctx, "%0d", &[int(64, &q)]); // 23
    emit(&ctx, "%e", &[Arg::Real(r)]); // 24
    emit(&ctx, "%f", &[Arg::Real(r)]); // 25
    emit(&ctx, "%g", &[Arg::Real(r)]); // 26
    emit(&ctx, "%8.3f|", &[Arg::Real(r)]); // 27
    emit(&ctx, "%-10.2e|", &[Arg::Real(r)]); // 28
    emit(&ctx, "%0.0f", &[Arg::Real(r)]); // 29
    emit(&ctx, "%f", &[int(8, &a)]); // 30
    emit(&ctx, "%d", &[Arg::Real(r)]); // 31
    emit(&ctx, "%%|%d", &[int(8, &five)]); // 32
    emit(&ctx, "%m", &[mod_t]); // 33
    emit(&ctx, "%v", &[int(4, &n4)]); // 34
    emit(&ctx, "%-5d|%5d|", &[int(8, &a), int(8, &a)]); // 35
    emit(&ctx, "%4h|%-6b|", &[int(8, &five), int(4, &n4)]); // 36
    emit(&ctx, "%s", &[int(8, &a)]); // 37
    emit(&ctx, "x=%d y=%h", &[int(8, &a), int(32, &x)]); // 38
    emit(&ctx, "%t", &[tu, int(64, &zero)]); // 39: time 0
    emit(&ctx, "%t", &[tu, int(64, &ten)]); // 40
    emit(&ctx, "%0t|", &[tu, int(64, &ten)]); // 41
    emit(&ctx, "%12t|", &[tu, int(64, &ten)]); // 42
    emit(&ctx, "%-12t|", &[tu, int(64, &ten)]); // 43
    emit(&ctx, "%t", &[tu, Arg::Real(10.0)]); // 44
    ctx.timeformat(Some(-9), Some(2), Some(" ns"), Some(10));
    emit(&ctx, "%t", &[tu, int(64, &ten)]); // 45
    emit(&ctx, "%t|", &[tu, Arg::Real(10.0)]); // 46
    ctx.timeformat(Some(-12), Some(0), Some(""), Some(8));
    emit(&ctx, "%t", &[tu, int(64, &ten)]); // 47
    ctx.timeformat(Some(-6), Some(3), Some("us"), Some(0));
    emit(&ctx, "%t", &[tu, int(64, &ten)]); // 48
    emit(&ctx, "%0t", &[tu, Arg::Real(10.0)]); // 49

    let golden = fixture("fmt.out");
    let got_lines: Vec<&[u8]> = out.split(|&c| c == b'\n').collect();
    let want_lines: Vec<&[u8]> = golden.split(|&c| c == b'\n').collect();
    assert_eq!(got_lines.len(), want_lines.len(), "line count");
    for (i, (g, w)) in got_lines.iter().zip(&want_lines).enumerate() {
        assert_eq!(
            String::from_utf8_lossy(g),
            String::from_utf8_lossy(w),
            "case {i}"
        );
        assert_eq!(g, w, "case {i} bytes");
    }
}

fn hex_decode(h: &str) -> Vec<u8> {
    (0..h.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&h[i..i + 2], 16).unwrap())
        .collect()
}

#[test]
fn ref_cases() {
    let golden = String::from_utf8(fixture("fmt_ref.out")).unwrap();
    let want: std::collections::HashMap<&str, Vec<u8>> = golden
        .lines()
        .map(|l| {
            let (k, v) = l.split_once('\t').unwrap_or((l, ""));
            (k, hex_decode(v))
        })
        .collect();

    let hello: &[u8] = b"hello";
    let name: &[u8] = b"ENUM_B";
    let empty: &[u8] = b"";
    let r = 3.14159f64;
    let w4 = [0x0123_4567_89ab_cdefu64, 0x0000_0001_fedc_ba98];
    let ws = [0xffff_ffff_f8a4_32ebu64, 0x0000_000f_ffff_ffff];
    let a5 = [0xa5u64];
    let two = [2u64];
    let fe = [0xfeu64];
    let five = [5u64];
    let u32v = [0x0403_0201u64];
    let u40v = [0x05_0403_0201u64];
    let n5 = [5u64];
    let fb = [0xfbu64];
    let f = [0xfu64];
    let nine = [9u64];
    let zero = [0u64];
    let seven = [7u64];
    let t1234567 = [1_234_567u64];
    let umax = [u64::MAX];
    let t1500 = [1500u64];
    let tu9 = Arg::TimeUnit(-9);

    let mut ctx = Context::for_test();
    ctx.time_unit = -9;
    ctx.time_precision = -12;

    let mut cases: Vec<(&str, Vec<u8>)> = Vec::new();
    {
        let mut c = |label: &'static str, ctx: &Context, f: &str, args: &[Arg<'_>]| {
            cases.push((label, run(ctx, f, args)));
        };
        c("real_h", &ctx, "%h", &[Arg::Real(r)]);
        c("real_x_w", &ctx, "%0h", &[Arg::Real(r)]);
        c("real_s", &ctx, "%s", &[Arg::Real(r)]);
        c("real_d", &ctx, "%d", &[Arg::Real(2.5)]);
        c("real_d_neg", &ctx, "%d", &[Arg::Real(-2.5)]);
        c("real_p", &ctx, "%p", &[Arg::Real(r)]);
        c("real_g", &ctx, "%g", &[Arg::Real(1e10)]);
        c("real_t", &ctx, "%t", &[Arg::TimeUnit(-9), Arg::Real(1.5)]);
        c("str_p", &ctx, "%p", &[Arg::Str(hello)]);
        c("str_x", &ctx, "%x", &[Arg::Str(hello)]);
        c("str_0x", &ctx, "%0x", &[Arg::Str(hello)]);
        c("str_4x", &ctx, "%4x", &[Arg::Str(hello)]);
        c("str_d", &ctx, "%d", &[Arg::Str(hello)]);
        c("str_10s", &ctx, "%10s", &[Arg::Str(hello)]);
        c("str_neg10s", &ctx, "%-10s|", &[Arg::Str(hello)]);
        c("complex_p", &ctx, "%p", &[Arg::Complex(hello)]);
        c("complex_d", &ctx, "%d", &[Arg::Complex(hello)]);
        let en = |bits, signed, words, name| Arg::Enum {
            bits,
            signed,
            words,
            name,
        };
        c("enum_p", &ctx, "%p", &[en(8, false, &two, name)]);
        c("enum_s", &ctx, "%s", &[en(8, false, &two, name)]);
        c("enum_d", &ctx, "%d", &[en(8, false, &two, name)]);
        c("enum_p_noname", &ctx, "%p", &[en(8, false, &two, empty)]);
        c("enum_0p_noname", &ctx, "%0p", &[en(8, false, &two, empty)]);
        c("enum_sd_signed", &ctx, "%d", &[en(8, true, &fe, name)]);
        c("enum_0d", &ctx, "%0d", &[en(16, false, &five, name)]);
        c("int_p", &ctx, "%p", &[int(8, &a5)]);
        c("int_0p", &ctx, "%0p", &[int(8, &a5)]);
        c("int_u", &ctx, "%u", &[int(32, &u32v)]);
        c("int_u_q", &ctx, "%u", &[int(40, &u40v)]);
        c("int_z", &ctx, "%z", &[int(8, &a5)]);
        c("int_z_w", &ctx, "%z", &[int(100, &w4)]);
        c("wide_d", &ctx, "%d", &[int(100, &w4)]);
        c("wide_sd", &ctx, "%d", &[sint(100, &ws)]);
        c("wide_h", &ctx, "%h", &[int(100, &w4)]);
        c("wide_o", &ctx, "%o", &[int(100, &w4)]);
        c("wide_b", &ctx, "%b", &[int(100, &w4)]);
        c("wide_e", &ctx, "%e", &[int(100, &w4)]);
        c("wide_f", &ctx, "%f", &[sint(100, &ws)]);
        c("wide_g", &ctx, "%g", &[int(100, &w4)]);
        c("int_e_signed", &ctx, "%e", &[sint(8, &fb)]);
        c("v_3", &ctx, "%v", &[int(3, &n5)]);
        c("c_wide", &ctx, "%c", &[int(100, &w4)]);
        c("too_few", &ctx, "%d %d", &[int(8, &five)]);
        c("bad_escape", &ctx, "%y %q", &[]);
        c("lib", &ctx, "%l", &[]);
        let sc = |module, scope| Arg::Scope { module, scope };
        c("scope_m", &ctx, "%m", &[sc("top.t", "sub")]);
        c("scope_m_noscope", &ctx, "%m", &[sc("top", "")]);
        c("scope_m_nomod", &ctx, "%m", &[sc("", "sub")]);
        c("no_scope", &ctx, "%m", &[]);
        c("bigtime", &ctx, "%t", &[tu9, int(64, &umax)]);
        c(
            "time_ps",
            &ctx,
            "%t",
            &[Arg::TimeUnit(-12), int(64, &t1234567)],
        );
        c("time_w5", &ctx, "%5t|", &[tu9, int(64, &seven)]);
        c("time_left", &ctx, "%-5t|", &[tu9, int(64, &seven)]);
        c("time_0", &ctx, "%0t|", &[tu9, int(64, &seven)]);
        c("pct_only", &ctx, "100%%", &[]);
        c(
            "zero_width_x",
            &ctx,
            "%0x|%0b|%0o|%0d",
            &[int(16, &f), int(16, &five), int(16, &nine), int(16, &zero)],
        );
    }
    ctx.timeformat(Some(-6), Some(3), Some("us"), Some(12));
    cases.push(("tf_int", run(&ctx, "%t", &[tu9, int(64, &t1500)])));
    cases.push(("tf_real", run(&ctx, "%t", &[tu9, Arg::Real(1500.0)])));
    cases.push((
        "tf_bigint",
        run(&ctx, "%t", &[Arg::TimeUnit(3), int(64, &umax)]),
    ));

    assert_eq!(cases.len(), want.len(), "case count vs fmt_ref.out");
    for (label, got) in cases {
        let w = want
            .get(label)
            .unwrap_or_else(|| panic!("no golden {label}"));
        assert_eq!(
            String::from_utf8_lossy(&got),
            String::from_utf8_lossy(w),
            "ref case {label}"
        );
        assert_eq!(&got, w, "ref case {label} bytes");
    }
}
