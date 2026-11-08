// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! The generated crates call each other directly. rustc's default full RELRO turns off the PLT, so a
//! call from one generated crate to a function of another is `call *foo@GOTPCREL(%rip)`, an
//! indirect call through the GOT that the linker does not relax; NVDLA (66 000 such call sites,
//! tens of thousands executed per simulated cycle) is front-end bound and a 20 000-function
//! synthetic benchmark runs 1.6-2x slower that way (docs/spikes/v8-nvdla2.md). `-C relro-level=partial`
//! (default; `CARC_FULL_RELRO=1` keeps rustc's default) makes them direct calls.
//! Red first: with `CARC_FULL_RELRO=1` the model has hundreds of GOT-indirect calls and BIND_NOW.
use std::process::Command;

const SV: &str = r#"
module top;
  logic clk = 0;
  always #5 clk = ~clk;
  logic [15:0] r [0:63];
  logic [15:0] w [0:63];
  genvar i;
  for (i = 0; i < 64; i++) begin : g
    always @(posedge clk) r[i] <= r[i] + 16'(i) + w[(i + 1) % 64];
    always_comb w[i] = r[i] ^ (r[(i + 3) % 64] << 1);
  end
  logic [31:0] sum;
  always_comb begin
    sum = 0;
    for (int k = 0; k < 64; k++) sum = sum + w[k];
  end
  initial begin
    for (int k = 0; k < 64; k++) r[k] = 16'(k * 3);
    repeat (50) @(posedge clk);
    $display("sum=%0d", sum);
    $finish;
  end
endmodule
"#;

struct Built {
    out: String,
    indirect: usize,
    bind_now: bool,
}

fn build(full_relro: bool) -> Built {
    let tmp = std::env::var_os("TMPDIR")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(std::env::temp_dir)
        .join(format!(
            "carc-directcalls-{}-{full_relro}",
            std::process::id()
        ));
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(&tmp).unwrap();
    std::fs::write(tmp.join("t.sv"), SV).unwrap();
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_carcilator"));
    cmd.current_dir(&tmp)
        .env("CARCILATOR_CODEGEN", "native")
        // many small crates, so that the calls between them cross crates
        .env("CARCILATOR_SPLIT_MIN", "1000")
        .env("CARCILATOR_CRATE_BYTES", "3000");
    if full_relro {
        cmd.env("CARC_FULL_RELRO", "1");
    }
    let b = cmd
        .args([
            "--binary",
            "--build",
            "--prefix",
            "Vt",
            "-Mdir",
            "obj",
            "t.sv",
            "--top-module",
            "top",
        ])
        .output()
        .unwrap();
    let log = String::from_utf8_lossy(&b.stdout).into_owned() + &String::from_utf8_lossy(&b.stderr);
    assert!(b.status.success(), "{log}");
    assert!(!log.contains("using the hybrid"), "{log}");
    let exe = tmp.join("obj/Vt");
    let r = Command::new(&exe).output().unwrap();
    let out = String::from_utf8_lossy(&r.stdout)
        .lines()
        .filter(|l| l.starts_with("sum="))
        .collect::<Vec<_>>()
        .join("\n");
    let dis = Command::new("objdump")
        .args(["-d", "--no-show-raw-insn"])
        .arg(&exe)
        .output()
        .unwrap();
    let indirect = String::from_utf8_lossy(&dis.stdout)
        .lines()
        .filter(|l| l.contains("call   *0x") && l.contains("(%rip)"))
        .count();
    let dynamic = Command::new("readelf")
        .arg("-d")
        .arg(&exe)
        .output()
        .unwrap();
    let bind_now = String::from_utf8_lossy(&dynamic.stdout).contains("BIND_NOW");
    let _ = std::fs::remove_dir_all(&tmp);
    Built {
        out,
        indirect,
        bind_now,
    }
}

#[test]
fn calls_between_generated_crates_are_direct() {
    let base = build(true);
    let now = build(false);
    assert!(base.out.contains("sum="), "{}", base.out);
    assert_eq!(now.out, base.out);
    assert!(base.bind_now, "baseline should be full RELRO");
    assert!(!now.bind_now, "default build is still full RELRO");
    assert!(
        base.indirect >= 100 && now.indirect * 3 < base.indirect,
        "GOT-indirect calls: baseline {} default {}",
        base.indirect,
        now.indirect
    );
}
