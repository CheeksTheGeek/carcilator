// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Runtime system functions against output recorded from the reference Verilator
//! (`tests/fixtures/sys/`, see its README): the same call sequence as `sys.sv`, every
//! printed line and every written file compared with the recording.

use carcilator_rt::Context;
use carcilator_rt::scanf::ScanArg;
use std::path::PathBuf;

fn fixtures() -> PathBuf {
    PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/sys"))
}

fn scratch(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("carc-sysfuncs-{}-{name}", std::process::id()));
    std::fs::create_dir_all(&d).unwrap();
    d
}

/// `%s` of a packed value: big-endian bytes, leading NULs shown as spaces.
fn s_of(w: u64, bits: u32) -> String {
    let n = bits.div_ceil(8);
    let mut out = String::new();
    let mut leading = true;
    for i in (0..n).rev() {
        let b = ((w >> (8 * i)) & 0xff) as u8;
        if b == 0 && leading {
            out.push(' ');
        } else {
            leading = false;
            out.push(b as char);
        }
    }
    out
}

struct Run {
    ctx: Context,
    out: String,
}

impl Run {
    fn disp(&mut self, s: String) {
        self.sync();
        self.out.push_str(&s);
        self.out.push('\n');
    }
    /// Move whatever the context printed (e.g. `$fwrite(1, ..)`, warnings) into the log.
    fn sync(&mut self) {
        let c = self.ctx.take_captured();
        self.out.push_str(&String::from_utf8(c).unwrap());
    }
}

fn i32v(w: &[u64]) -> i32 {
    w[0] as u32 as i32
}

#[test]
fn matches_reference_verilator_run() {
    let fx = fixtures();
    let tmp = scratch("main");
    let p = |n: &str| tmp.join(n).to_str().unwrap().to_owned();
    let f = |n: &str| fx.join(n).to_str().unwrap().to_owned();

    let mut ctx = Context::for_test();
    ctx.quiet = true;
    ctx.command_args(&[
        "+FOO",
        "+BAR=1",
        "+NUM=1_234",
        "+HEX=dEaD_beef",
        "+BIN=1x1",
        "+STR=hello",
        "+REAL=2.5",
        "+NEG=-9",
    ]);
    let mut r = Run {
        ctx,
        out: String::new(),
    };

    let fd = r.ctx.fopen(&p("o1.txt"), "w");
    let mcd = r.ctx.fopen_mcd(&p("o2.txt"));
    r.disp(format!("fd={fd:08x} mcd={mcd:08x}"));
    r.ctx.fwrite(fd, b"alpha 12 -7 0x1f 3.5\nline two\nlast");
    r.ctx.fwrite(mcd, b"to mcd 42\n");
    r.ctx.fwrite(mcd | 1, b"both\n");
    r.ctx.fflush(fd);
    r.ctx.fclose(fd);
    r.ctx.fclose(mcd);
    let fd2 = r.ctx.fopen(&p("o1.txt"), "r");
    r.disp(format!("fd2={fd2:08x}"));

    let mut s = Vec::new();
    let (mut a, mut b) = ([0u64], [0u64]);
    let n = r.ctx.fscanf(
        fd2,
        b"%s %d %d",
        &mut [
            ScanArg::Str(&mut s),
            ScanArg::Int {
                bits: 32,
                signed: true,
                words: &mut a,
            },
            ScanArg::Int {
                bits: 32,
                signed: true,
                words: &mut b,
            },
        ],
    );
    r.disp(format!(
        "scan r={n} str={} a={} b={}",
        String::from_utf8_lossy(&s),
        i32v(&a),
        i32v(&b)
    ));
    let mut w = [0u64];
    let mut rl = 0.0f64;
    let n = r.ctx.fscanf(
        fd2,
        b" 0x%h %f",
        &mut [
            ScanArg::Int {
                bits: 32,
                signed: false,
                words: &mut w,
            },
            ScanArg::Real(&mut rl),
        ],
    );
    r.disp(format!("scan r={n} w={:08x} rl={rl:.6}", w[0]));
    let mut line = Vec::new();
    let n = r.ctx.fgets_string(fd2, &mut line);
    r.disp(format!("fgets r={n} [{}]", String::from_utf8_lossy(&line)));
    let mut s5 = [0u64];
    let n = r.ctx.fgets_bits(40, &mut s5, fd2);
    r.disp(format!("fgets5 r={n} [{}] {:010x}", s_of(s5[0], 40), s5[0]));
    let t = r.ctx.ftell(fd2);
    r.disp(format!("tell={t}"));
    let rr = r.ctx.fseek(fd2, 0, 0);
    let t = r.ctx.ftell(fd2);
    let c = r.ctx.fgetc(fd2);
    r.disp(format!("seek r={} tell={t} c={c}", rr as i32));
    let rr = r.ctx.ungetc(fd2, 65);
    let c = r.ctx.fgetc(fd2);
    r.disp(format!("unget r={rr} c={c}"));
    while !r.ctx.feof(fd2) {
        r.ctx.fgetc(fd2);
    }
    let e = r.ctx.feof(fd2);
    let nx = r.ctx.fgetc(fd2);
    r.disp(format!("eof={} next={nx}", u8::from(e)));
    let n = r.ctx.fscanf(
        fd2,
        b"%d",
        &mut [ScanArg::Int {
            bits: 32,
            signed: true,
            words: &mut a,
        }],
    );
    r.disp(format!("scan at eof r={n}"));
    r.ctx.fclose(fd2);
    let bad = r.ctx.fopen("/nonexistent/dir/x", "r");
    r.disp(format!("badopen={bad}"));

    // $sscanf
    let mut sv = [0u64];
    let mut c8 = [0u64];
    let mut st = Vec::new();
    let n = r.ctx.sscanf_str(
        b"  -42 abc 0x_1F_ 1e3 77",
        b"%d %s %h %f %o",
        &mut [
            ScanArg::Int {
                bits: 16,
                signed: true,
                words: &mut sv,
            },
            ScanArg::Str(&mut st),
            ScanArg::Int {
                bits: 32,
                signed: false,
                words: &mut w,
            },
            ScanArg::Real(&mut rl),
            ScanArg::Int {
                bits: 8,
                signed: false,
                words: &mut c8,
            },
        ],
    );
    r.disp(format!(
        "sscanf r={n} sv={} str={} w={:08x} rl={rl:.6} c8={:03o}",
        sv[0] as u16 as i16,
        String::from_utf8_lossy(&st),
        w[0],
        c8[0]
    ));
    let mut q = [0u64];
    let n = r.ctx.sscanf_str(
        b"1_000_000",
        b"%d",
        &mut [ScanArg::Int {
            bits: 64,
            signed: false,
            words: &mut q,
        }],
    );
    r.disp(format!("us r={n} q={}", q[0]));
    let n = r.ctx.sscanf_str(
        b"-5",
        b"%d",
        &mut [ScanArg::Int {
            bits: 64,
            signed: false,
            words: &mut q,
        }],
    );
    r.disp(format!("negunsigned r={n} q={:016x}", q[0]));
    let n = r.ctx.sscanf_str(
        b"-5",
        b"%d",
        &mut [ScanArg::Int {
            bits: 16,
            signed: true,
            words: &mut sv,
        }],
    );
    r.disp(format!("negsigned r={n} sv={}", sv[0] as u16 as i16));
    let mut big = [0u64; 2];
    let n = r.ctx.sscanf_str(
        b"1010 zz11 x",
        b"%b %b %h",
        &mut [
            ScanArg::Int {
                bits: 8,
                signed: false,
                words: &mut c8,
            },
            ScanArg::Int {
                bits: 128,
                signed: false,
                words: &mut big,
            },
            ScanArg::Int {
                bits: 32,
                signed: false,
                words: &mut w,
            },
        ],
    );
    r.disp(format!(
        "bin r={n} c8={:08b} big={:016x}{:016x} w={:08x}",
        c8[0], big[1], big[0], w[0]
    ));
    let n = r.ctx.sscanf_str(
        b"abcdef",
        b"%3s%2s",
        &mut [
            ScanArg::Int {
                bits: 40,
                signed: false,
                words: &mut s5,
            },
            ScanArg::Int {
                bits: 8,
                signed: false,
                words: &mut c8,
            },
        ],
    );
    r.disp(format!(
        "width r={n} s5={} c8={}",
        s_of(s5[0], 40),
        c8[0] as u8 as char
    ));
    let n = r.ctx.sscanf_str(
        b"12:34",
        b"%d:%d",
        &mut [
            ScanArg::Int {
                bits: 32,
                signed: true,
                words: &mut a,
            },
            ScanArg::Int {
                bits: 32,
                signed: true,
                words: &mut b,
            },
        ],
    );
    r.disp(format!("lit r={n} a={} b={}", i32v(&a), i32v(&b)));
    let n = r.ctx.sscanf_str(
        b"7 8",
        b"%d %*d %d",
        &mut [
            ScanArg::Int {
                bits: 32,
                signed: true,
                words: &mut a,
            },
            ScanArg::Int {
                bits: 32,
                signed: true,
                words: &mut b,
            },
        ],
    );
    r.disp(format!("skip r={n} a={} b={}", i32v(&a), i32v(&b)));
    let n = r.ctx.sscanf_str(
        b"x",
        b"%d",
        &mut [ScanArg::Int {
            bits: 32,
            signed: true,
            words: &mut a,
        }],
    );
    r.disp(format!("xdec r={n} a={}", i32v(&a)));
    let n = r.ctx.sscanf_str(
        b"",
        b"%d",
        &mut [ScanArg::Int {
            bits: 32,
            signed: true,
            words: &mut a,
        }],
    );
    r.disp(format!("empty r={n}"));
    let n = r.ctx.sscanf_str(
        b"zq",
        b"%d",
        &mut [ScanArg::Int {
            bits: 32,
            signed: true,
            words: &mut a,
        }],
    );
    r.disp(format!("nomatch r={n}"));
    let n = r.ctx.sscanf_str(
        b"100%",
        b"%d%%",
        &mut [ScanArg::Int {
            bits: 32,
            signed: true,
            words: &mut a,
        }],
    );
    r.disp(format!("pct r={n} a={}", i32v(&a)));
    let n = r.ctx.sscanf_str(
        b"ab",
        b"%c%c",
        &mut [
            ScanArg::Int {
                bits: 8,
                signed: false,
                words: &mut c8,
            },
            ScanArg::Int {
                bits: 32,
                signed: false,
                words: &mut w,
            },
        ],
    );
    r.disp(format!("chr r={n} c8={} w={}", c8[0], w[0]));
    let mut m24 = [0u64];
    let n = r.ctx.sscanf_str(
        b"12ab",
        b"%h",
        &mut [ScanArg::Int {
            bits: 24,
            signed: false,
            words: &mut m24,
        }],
    );
    r.disp(format!("h r={n} {:06x}", m24[0]));
    let n = r.ctx.sscanf_bits(
        32,
        &[0x3132_2033],
        b"%d",
        &mut [ScanArg::Int {
            bits: 32,
            signed: true,
            words: &mut a,
        }],
    );
    r.disp(format!("fromint r={n} a={}", i32v(&a)));
    let mut l2 = Vec::new();
    let n = r.ctx.sscanf_str(
        b"words are here",
        b"%s %s",
        &mut [
            ScanArg::Str(&mut l2),
            ScanArg::Int {
                bits: 8,
                signed: false,
                words: &mut c8,
            },
        ],
    );
    r.disp(format!(
        "fromstr r={n} line={} c8={}",
        String::from_utf8_lossy(&l2),
        c8[0] as u8 as char
    ));
    big = [0; 2];
    let n = r.ctx.sscanf_str(
        b"123456789012345678901234567890",
        b"%d",
        &mut [ScanArg::Int {
            bits: 128,
            signed: false,
            words: &mut big,
        }],
    );
    r.disp(format!("bigdec r={n} big={:016x}{:016x}", big[1], big[0]));

    // plusargs
    let t1 = r.ctx.test_plusargs("FOO") as u8;
    let t2 = r.ctx.test_plusargs("nothere") as u8;
    let t3 = r.ctx.test_plusargs("BA") as u8;
    r.disp(format!("t1={t1} t2={t2} t3={t3}"));
    let n = r.ctx.value_plusargs(32, "NUM=%d", &mut a) as u8;
    r.disp(format!("NUM r={n} a={}", i32v(&a)));
    let n = r.ctx.value_plusargs(32, "HEX=%h", &mut w) as u8;
    r.disp(format!("HEX r={n} w={:08x}", w[0]));
    let n = r.ctx.value_plusargs(8, "BIN=%b", &mut c8) as u8;
    r.disp(format!("BIN r={n} c8={:08b}", c8[0]));
    let n = r.ctx.value_plusargs(40, "STR=%s", &mut s5) as u8;
    r.disp(format!("STR r={n} s5={}", s_of(s5[0], 40)));
    let mut sbuf = Vec::new();
    let n = r.ctx.value_plusargs_str("STR=%s", &mut sbuf) as u8;
    r.disp(format!("STRs r={n} str={}", String::from_utf8_lossy(&sbuf)));
    let mut rw = [0u64];
    let n = r.ctx.value_plusargs(64, "REAL=%f", &mut rw) as u8;
    r.disp(format!("REAL r={n} rl={:.6}", f64::from_bits(rw[0])));
    let n = r.ctx.value_plusargs(32, "MISSING=%d", &mut a) as u8;
    r.disp(format!("MISSING r={n}"));
    let n = r.ctx.value_plusargs(16, "NEG=%d", &mut sv) as u8;
    r.disp(format!("NEG r={n} sv={}", sv[0] as u16 as i16));
    let n = r.ctx.value_plusargs(32, "NUM%d", &mut a) as u8;
    r.disp(format!("NUMnoeq r={n} a={}", i32v(&a)));

    // readmem / writemem
    let mut mem24 = [0u64; 4];
    r.ctx
        .readmem(true, 24, 4, 0, &f("mem.hex"), &mut mem24, 0, !0, false);
    for (i, v) in mem24.iter().enumerate() {
        r.disp(format!("mem24[{i}]={v:06x}"));
    }
    let mut m8 = [0u64; 6];
    r.ctx
        .readmem(false, 8, 6, 0, &f("mem.bin"), &mut m8, 1, 4, false);
    for (i, v) in m8.iter().enumerate() {
        r.disp(format!("m8[{i}]={v:08b}"));
    }
    let mut mw = [0u64; 6];
    r.ctx
        .readmem(true, 70, 3, 0, &f("memw.hex"), &mut mw, 0, !0, false);
    for i in 0..3 {
        r.disp(format!("mw[{i}]={:02x}{:016x}", mw[2 * i + 1], mw[2 * i]));
    }
    r.ctx.writemem(true, 24, 4, 0, &p("w1.hex"), &mem24, 0, !0);
    r.ctx.writemem(false, 8, 6, 0, &p("w2.bin"), &m8, 4, 1);
    r.ctx.writemem(true, 70, 3, 0, &p("w3.hex"), &mw, 1, !0);
    r.ctx
        .readmem(true, 24, 4, 0, "nonexist.hex", &mut mem24, 0, !0, false);
    r.disp("done".to_owned());

    let want = std::fs::read_to_string(fx.join("sys.out")).unwrap();
    let want: Vec<&str> = want.lines().take_while(|l| *l != "done").collect();
    let got: Vec<&str> = r.out.lines().take_while(|l| *l != "done").collect();
    // The recording's `$fwrite(mcd | 1)` line comes from C stdout *before* the next
    // `$display` (stdio order); here it was routed through the context sink at the same point.
    assert_eq!(got, want, "\n--- got ---\n{}", r.out);
    println!("compared {} lines against the reference run", want.len());

    let mut files = 0;
    for (written, golden) in [
        ("o1.txt", "o1.txt"),
        ("o2.txt", "o2.txt"),
        ("w1.hex", "w1.hex"),
        ("w2.bin", "w2.bin"),
        ("w3.hex", "w3.hex"),
    ] {
        assert_eq!(
            std::fs::read(tmp.join(written)).unwrap(),
            std::fs::read(fx.join("golden").join(golden)).unwrap(),
            "{written}"
        );
        files += 1;
    }
    println!("files identical to the reference run: {files}/5");
    std::fs::remove_dir_all(&tmp).ok();
}

#[test]
fn operations_on_closed_or_invalid_descriptors_are_safe() {
    // Verilator dereferences a null FILE* for `$feof`/`$fgetc` on a closed descriptor
    // (the reference binary segfaults); here they return the invalid values.
    let tmp = scratch("closed");
    let mut ctx = Context::for_test();
    let fd = ctx.fopen(tmp.join("x").to_str().unwrap(), "w");
    assert_eq!(fd, 0x8000_002c);
    ctx.fclose(fd);
    ctx.fclose(fd); // second close ignored
    assert!(ctx.feof(fd));
    assert_eq!(ctx.fgetc(fd), -1);
    assert_eq!(ctx.ftell(fd), !0);
    assert_eq!(ctx.fseek(fd, 0, 0), !0);
    assert_eq!(ctx.fscanf(fd, b"%d", &mut []), -1);
    ctx.fwrite(fd, b"ignored");
    // LIFO reuse of the freed id; further ids count down from the top of the first batch.
    let a = ctx.fopen(tmp.join("a").to_str().unwrap(), "w");
    let b = ctx.fopen(tmp.join("b").to_str().unwrap(), "w");
    assert_eq!((a, b), (0x8000_002c, 0x8000_002b));
    // stdout/stderr descriptors and the MCD stdout bit.
    ctx.fwrite(0x8000_0001, b"s1\n");
    ctx.fwrite(1, b"s2\n");
    assert_eq!(ctx.take_captured(), b"s1\ns2\n");
    assert_eq!(ctx.fopen_mcd(tmp.join("m1").to_str().unwrap()), 1 << 30);
    assert_eq!(ctx.fopen_mcd(tmp.join("m2").to_str().unwrap()), 1 << 29);
    std::fs::remove_dir_all(&tmp).ok();
}

#[test]
fn fread_and_system() {
    let tmp = scratch("fread");
    let path = tmp.join("bin");
    std::fs::write(&path, [0x11, 0x22, 0x33, 0x44, 0x55, 0x66, 0x77]).unwrap();
    let mut ctx = Context::for_test();
    let fd = ctx.fopen(path.to_str().unwrap(), "r");
    // 16-bit rows, big-endian packing, reading 3 rows starting at row 1 of a 4-row array.
    let mut mem = [0u64; 4];
    let n = ctx.fread(16, 0, 4, &mut mem, fd, 1, 3);
    assert_eq!((n, mem), (6, [0, 0x1122, 0x3344, 0x5566]));
    // Count is clamped to the room left in the array.
    ctx.fclose(fd);
    let fd = ctx.fopen(path.to_str().unwrap(), "r");
    let mut mem = [0u64; 2];
    assert_eq!(ctx.fread(16, 0, 2, &mut mem, fd, 1, 9), 2);
    assert_eq!(mem, [0, 0x1122]);
    assert_eq!(ctx.fread(8, 0, 1, &mut mem, 0, 0, 1), 0); // invalid descriptor
    assert_eq!(ctx.system("exit 3"), 3);
    assert_eq!(ctx.system("true"), 0);
    std::fs::remove_dir_all(&tmp).ok();
}

#[test]
fn plusargs_before_command_args_is_fatal_once() {
    let mut ctx = Context::for_test();
    let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        ctx.test_plusargs("X");
    }));
    let msg = r.unwrap_err().downcast::<String>().unwrap();
    assert!(
        msg.contains("without testbench C first calling Verilated::commandArgs"),
        "{msg}"
    );
    assert!(!ctx.test_plusargs("X"), "complained only once");
}

#[test]
fn readmem_errors() {
    let tmp = scratch("rmerr");
    let mut ctx = Context::for_test();
    ctx.quiet = true;
    let mut mem = [0u64; 2];
    let cases: [(&str, bool, &str); 5] = [
        (
            "@5\n1\n",
            true,
            "$readmem file address beyond bounds of array",
        ),
        (
            "@zz\n1\n",
            true,
            "$readmem address contains 4-state characters",
        ),
        ("1\n@\n g\n", true, "$readmem file syntax error"),
        (
            "a\n",
            false,
            "$readmemb (binary) file contains hex characters",
        ),
        ("1\n0\n", true, ""),
    ];
    for (i, (text, hex, want)) in cases.iter().enumerate() {
        let path = tmp.join(format!("c{i}"));
        std::fs::write(&path, text).unwrap();
        let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            ctx.readmem(
                *hex,
                8,
                2,
                0,
                path.to_str().unwrap(),
                &mut mem,
                0,
                !0,
                false,
            );
        }));
        match (r, want.is_empty()) {
            (Ok(()), true) => {}
            (Err(e), false) => {
                let m = e.downcast::<String>().unwrap();
                assert!(m.contains(want), "{m}");
            }
            (r, _) => panic!("case {i}: unexpected {r:?}"),
        }
    }
    // $writemem range errors.
    let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        ctx.writemem(true, 8, 2, 0, tmp.join("w").to_str().unwrap(), &mem, 1, 0);
        ctx.writemem(true, 8, 2, 4, tmp.join("w").to_str().unwrap(), &mem, 5, 4);
    }));
    assert!(r.is_ok(), "descending range is valid");
    std::fs::remove_dir_all(&tmp).ok();
}
