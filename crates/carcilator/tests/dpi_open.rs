// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! DPI open arrays (LRM H.12) in the native generator: the C function gets an `svOpenArrayHandle`
//! on a C-layout copy of the actual argument (bounds of the declared range, in either direction),
//! reads it with the `svdpi.h` queries and element accessors, writes the `output` array, and the
//! SV side sees the result.
use std::process::Command;

const SV: &str = r#"
module t;
  int i[2:-2];
  int o[2:-2];
  bit [6:0] q[0:1][3:1];
  bit [6:0] r[0:1][3:1];
  import "DPI-C" function int dpi_sum(input int i[], output int o[]);
  import "DPI-C" function int dpi_two(input bit [6:0] q[][], output bit [6:0] r[][]);
  initial begin
    int s, w;
    for (int k = -2; k <= 2; k++) i[k] = k * 10;
    for (int a = 0; a <= 1; a++) for (int b = 1; b <= 3; b++) q[a][b] = 7'(a * 16 + b);
    s = dpi_sum(i, o);
    w = dpi_two(q, r);
    $display("sum=%0d o=%0d,%0d,%0d,%0d,%0d", s, o[2], o[1], o[0], o[-1], o[-2]);
    $display("two=%0d r=%0d,%0d,%0d,%0d,%0d,%0d", w, r[0][1], r[0][2], r[0][3], r[1][1], r[1][2], r[1][3]);
    $finish;
  end
endmodule
"#;

const C: &str = r#"
#include "svdpi.h"
int dpi_sum(const svOpenArrayHandle i, const svOpenArrayHandle o) {
    int s = 0;
    for (int k = svLow(i, 1); k <= svHigh(i, 1); k++) {
        int v = *(int*)svGetArrElemPtr1(i, k);
        s += v * (k + 3);
        *(int*)svGetArrElemPtr1(o, k) = v + 1;
    }
    return s + svLeft(i, 1) * 1000 + svRight(i, 1) * 10;
}
int dpi_two(const svOpenArrayHandle q, const svOpenArrayHandle r) {
    int n = 0;
    for (int a = svLow(q, 1); a <= svHigh(q, 1); a++)
        for (int b = svLow(q, 2); b <= svHigh(q, 2); b++) {
            svBitVecVal v;
            svGetBitArrElem2VecVal(&v, q, a, b);
            v = v + 100;
            svPutBitArrElem2VecVal(r, &v, a, b);
            n += svDimensions(q) * 10 + svSize(q, 2);
        }
    return n;
}
"#;

#[test]
fn native_open_array_arguments() {
    let tmp = std::env::var_os("TMPDIR")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(std::env::temp_dir)
        .join(format!("carc-dpiopen-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(&tmp).unwrap();
    std::fs::write(tmp.join("t.sv"), SV).unwrap();
    std::fs::write(tmp.join("d.c"), C).unwrap();
    let b = Command::new(env!("CARGO_BIN_EXE_carcilator"))
        .current_dir(&tmp)
        .env("CARCILATOR_CODEGEN", "native")
        .args([
            "--binary", "--build", "--prefix", "Vt", "-Mdir", "obj", "t.sv", "d.c",
        ])
        .output()
        .unwrap();
    let log = String::from_utf8_lossy(&b.stdout).into_owned() + &String::from_utf8_lossy(&b.stderr);
    assert!(b.status.success(), "{log}");
    assert!(!log.contains("using the hybrid"), "{log}");
    let r = Command::new(tmp.join("obj/Vt")).output().unwrap();
    let out = String::from_utf8_lossy(&r.stdout).into_owned();
    let _ = std::fs::remove_dir_all(&tmp);
    // sum = -20*1 + -10*2 + 0*3 + 10*4 + 20*5 = 100; + left 2 * 1000 + right -2 * 10
    assert!(
        out.contains("sum=2080 o=21,11,1,-9,-19"),
        "unexpected output:\n{out}"
    );
    // 6 elements, each 2 dimensions * 10 + 3 (size of dimension 2); every element + 100
    assert!(
        out.contains("two=138 r=101,102,103,117,118,119"),
        "unexpected output:\n{out}"
    );
}
