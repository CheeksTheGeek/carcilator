// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Calls into a freshly compiled shared object through the C ABI, with the argument classes of
//! `svdpi.h`. Skipped (with a message) when no C compiler is available.
use carc_dpi::CHost;
use carc_interp::{DpiArg, DpiExports, DpiHost, DpiSig};
use carc_ir::ArgDir::{self, *};
use std::process::Command;

const SRC: &str = r#"
#include <stdint.h>
#include <string.h>
typedef uint32_t svBitVecVal;
typedef struct { uint32_t aval, bval; } svLogicVecVal;
typedef unsigned char svBit, svLogic;
int c_add(int a, int b) { return a + b; }
signed char c_neg8(signed char a) { return -a; }
long long c_mul64(long long a, long long b) { return a * b; }
double c_scale(double x, int k, double y) { return x * k + y; }
float c_half(float x) { return x / 2; }
int c_slen(const char* s) { return (int)strlen(s); }
const char* c_greet(void) { return "hi there"; }
void* c_ptr(void* p) { return (char*)p + 8; }
svBit c_not(svBit b) { return !b; }
void c_outs(int* o, svBit* b, svLogic* l, double* r, float* f, long long* q) {
  *o = -5; *b = 1; *l = 2; *r = 2.5; *f = 0.25f; *q = -(1LL << 40);
}
void c_inc(int* io) { *io += 1; }
void c_vec(const svBitVecVal* x, svLogicVecVal* y, svBitVecVal* z) {
  /* x: 41 bits, y: 36-bit logic out, z: 41-bit inout (bitwise not of x low word) */
  y[0].aval = x[0] ^ 0xff; y[0].bval = 1; y[1].aval = x[1] & 0xf; y[1].bval = 0;
  z[0] = ~z[0]; z[1] = z[1] ^ 0x1ff;
}
void c_str_out(const char** s) { *s = "from c"; }
"#;

struct NoExports;
impl DpiExports for NoExports {
    fn call_export(&mut self, n: &str, _: &mut [DpiArg]) -> Result<Option<DpiArg>, String> {
        Err(format!("no export {n}"))
    }
}

fn build() -> Option<CHost> {
    // One file pair per call: the tests run in parallel and must not overwrite each other's library.
    static N: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let n = N.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let dir = env!("CARGO_TARGET_TMPDIR");
    let (c, so) = (
        format!("{dir}/carc_dpi_t{n}.c"),
        format!("{dir}/carc_dpi_t{n}.so"),
    );
    std::fs::write(&c, SRC).unwrap();
    match Command::new("cc")
        .args(["-shared", "-fPIC", "-O1", "-o", &so, &c])
        .status()
    {
        Ok(s) if s.success() => Some(CHost::open(&so).expect("dlopen")),
        _ => {
            eprintln!("skipping: no C compiler");
            None
        }
    }
}

fn int(w: u32, v: i64) -> DpiArg {
    DpiArg::Int {
        width: w,
        signed: true,
        value: v,
    }
}

fn call(
    h: &mut CHost,
    name: &str,
    dirs: &[ArgDir],
    ret: Option<DpiArg>,
    args: &mut [DpiArg],
) -> Option<DpiArg> {
    let sig = DpiSig {
        dirs: dirs.to_vec(),
        ret,
    };
    h.call(name, &sig, args, &mut NoExports).expect(name)
}

#[test]
fn c_abi_argument_classes() {
    let Some(mut h) = build() else { return };
    let r = call(
        &mut h,
        "c_add",
        &[Input, Input],
        Some(int(32, 0)),
        &mut [int(32, -3), int(32, 10)],
    );
    assert_eq!(r, Some(int(32, 7)));
    let r = call(
        &mut h,
        "c_neg8",
        &[Input],
        Some(int(8, 0)),
        &mut [int(8, 5)],
    );
    assert_eq!(r, Some(int(8, -5)));
    let r = call(
        &mut h,
        "c_mul64",
        &[Input, Input],
        Some(int(64, 0)),
        &mut [int(64, 1 << 33), int(64, -3)],
    );
    assert_eq!(r, Some(int(64, -3 << 33)));
    let r = call(
        &mut h,
        "c_scale",
        &[Input, Input, Input],
        Some(DpiArg::Real(0.0)),
        &mut [DpiArg::Real(1.5), int(32, 4), DpiArg::Real(0.25)],
    );
    assert_eq!(r, Some(DpiArg::Real(6.25)));
    let r = call(
        &mut h,
        "c_half",
        &[Input],
        Some(DpiArg::ShortReal(0.0)),
        &mut [DpiArg::ShortReal(3.0)],
    );
    assert_eq!(r, Some(DpiArg::ShortReal(1.5)));
    let r = call(
        &mut h,
        "c_slen",
        &[Input],
        Some(int(32, 0)),
        &mut [DpiArg::Str(b"hello".to_vec())],
    );
    assert_eq!(r, Some(int(32, 5)));
    let r = call(&mut h, "c_greet", &[], Some(DpiArg::Str(vec![])), &mut []);
    assert_eq!(r, Some(DpiArg::Str(b"hi there".to_vec())));
    let r = call(
        &mut h,
        "c_ptr",
        &[Input],
        Some(DpiArg::Chandle(0)),
        &mut [DpiArg::Chandle(0x1000)],
    );
    assert_eq!(r, Some(DpiArg::Chandle(0x1008)));
    let r = call(
        &mut h,
        "c_not",
        &[Input],
        Some(DpiArg::Bit(0)),
        &mut [DpiArg::Bit(0)],
    );
    assert_eq!(r, Some(DpiArg::Bit(1)));
}

#[test]
fn c_abi_outputs_and_vectors() {
    let Some(mut h) = build() else { return };
    let mut a = [
        int(32, 0),
        DpiArg::Bit(0),
        DpiArg::Logic(0),
        DpiArg::Real(0.0),
        DpiArg::ShortReal(0.0),
        int(64, 0),
    ];
    call(&mut h, "c_outs", &[Output; 6], None, &mut a);
    assert_eq!(
        a,
        [
            int(32, -5),
            DpiArg::Bit(1),
            DpiArg::Logic(2),
            DpiArg::Real(2.5),
            DpiArg::ShortReal(0.25),
            int(64, -(1 << 40))
        ]
    );
    let mut a = [int(32, 41)];
    call(&mut h, "c_inc", &[Inout], None, &mut a);
    assert_eq!(a, [int(32, 42)]);
    let mut a = [
        DpiArg::BitVec {
            width: 41,
            words: vec![0x1234, 0x1],
        },
        DpiArg::LogicVec {
            width: 36,
            words: vec![[0, 0]; 2],
        },
        DpiArg::BitVec {
            width: 41,
            words: vec![0, 0],
        },
    ];
    call(&mut h, "c_vec", &[Input, Output, Inout], None, &mut a);
    assert_eq!(
        a[1],
        DpiArg::LogicVec {
            width: 36,
            words: vec![[0x12cb, 1], [1, 0]]
        }
    );
    assert_eq!(
        a[2],
        DpiArg::BitVec {
            width: 41,
            words: vec![!0, 0x1ff]
        }
    );
    let mut a = [DpiArg::Str(vec![])];
    call(&mut h, "c_str_out", &[Output], None, &mut a);
    assert_eq!(a[0], DpiArg::Str(b"from c".to_vec()));
}

#[test]
fn too_many_arguments_is_an_error() {
    let Some(mut h) = build() else { return };
    let sig = DpiSig {
        dirs: vec![Input; 7],
        ret: Some(int(32, 0)),
    };
    let mut a: Vec<DpiArg> = (0..7).map(|i| int(32, i)).collect();
    assert!(h.call("c_add", &sig, &mut a, &mut NoExports).is_err());
}

#[test]
fn missing_symbol_is_an_error() {
    let Some(mut h) = build() else { return };
    let sig = DpiSig {
        dirs: vec![],
        ret: None,
    };
    assert!(
        h.call("no_such_fn", &sig, &mut [], &mut NoExports)
            .unwrap_err()
            .contains("not found")
    );
}
