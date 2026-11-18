// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! The X-residency recorder (lane v10-xres, `docs/spikes/v10-xres.md`): a model built with `--cfg carc_xres` writes, at
//! exit, the variables that hold an unknown bit in the second half of the run (`CARC_XRES_OUT`), and
//! `carc_codegen_native::XRegion` reads the file back.
use carc_codegen_native::{XRegion, XWindow};
use std::process::Command;

const DESIGN: &str = r#"
module top;
  logic clk = 0;
  logic rst = 1;
  logic [7:0] u;      // never reset: X for the whole run
  logic [7:0] r;      // reset, then counts
  logic [7:0] t;      // X only while in reset
  logic [3:0] mem [0:3];   // element 2 is never written: X for the whole run
  always #5 clk = ~clk;
  always @(posedge clk) begin
    if (rst) begin r <= 0; t <= 8'bx; end
    else begin r <= r + 1; t <= 8'd5; end
    u <= u + 1;
    if (rst) begin mem[0] <= 0; mem[1] <= 0; mem[3] <= 0; end
  end
  initial begin #33 rst = 0; end
  initial begin #4000; $display("r=%0d u=%b t=%0d m=%b", r, u, t, mem[2]); $finish; end
endmodule
"#;

fn record(tag: &str, every: &str) -> XRegion {
    let tmp = std::env::var_os("TMPDIR")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(std::env::temp_dir)
        .join(format!("carc-xres-{}-{tag}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(&tmp).unwrap();
    std::fs::write(tmp.join("t.sv"), DESIGN).unwrap();
    let b = Command::new(env!("CARGO_BIN_EXE_carcilator"))
        .current_dir(&tmp)
        .env("CARCILATOR_CODEGEN", "native")
        .env("CARC_NO_SELF_PROFILE", "1")
        .env("RUSTFLAGS", "--cfg carc_xres")
        .args([
            "--binary", "--build", "--prefix", "Vt", "-Mdir", "obj", "t.sv", "--top-module", "top",
        ])
        .output()
        .unwrap();
    let log = String::from_utf8_lossy(&b.stdout).into_owned() + &String::from_utf8_lossy(&b.stderr);
    assert!(b.status.success(), "{log}");
    let out = tmp.join("xres.txt");
    let r = Command::new("timeout")
        .arg("30")
        .arg(tmp.join("obj/Vt"))
        .current_dir(&tmp)
        .env("CARC_XRES_OUT", &out)
        .env("CARC_XRES_EVERY", every)
        .output()
        .unwrap();
    let so = String::from_utf8_lossy(&r.stdout).into_owned();
    assert!(so.contains("r="), "model output: {so}");
    let x = XRegion::load(&out).unwrap();
    let _ = std::fs::remove_dir_all(&tmp);
    x
}

#[test]
fn only_the_register_that_stays_x_is_in_the_region() {
    let x = record("a", "1");
    assert!(x.header.samples > 100, "samples: {}", x.header.samples);
    let find = |n: &str| {
        x.vars
            .iter()
            .find(|(k, _)| k.rsplit('.').next() == Some(n))
            .unwrap_or_else(|| panic!("{n} not recorded: {:?}", x.vars.keys().collect::<Vec<_>>()))
            .0
            .clone()
    };
    for w in [XWindow::SecondHalf, XWindow::SinceClear, XWindow::Final] {
        assert_eq!(x.is_x(&find("u"), w), Some(true), "u {w:?}");
        assert_eq!(x.is_x(&find("r"), w), Some(false), "r {w:?}");
        assert_eq!(x.is_x(&find("t"), w), Some(false), "t {w:?}");
    }
    // the array: element 2 only
    let m = &x.vars[&find("mem")];
    assert_eq!(m.elems, Some(vec![(2, 2)]), "{m:?}");
    // a round trip through the text keeps it
    assert_eq!(XRegion::parse(&x.to_text()).unwrap(), x);
    // a sparser sampling gives the same answer
    let y = record("b", "7");
    assert_eq!(y.is_x(&find("u"), XWindow::SecondHalf), Some(true));
    assert_eq!(y.is_x(&find("t"), XWindow::SecondHalf), Some(false));
}
