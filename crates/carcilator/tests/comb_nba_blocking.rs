// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! `--comb-nba-blocking` (lane v8-compat): `<=` in `always_latch`/`always_comb`/`always @*` runs as a
//! blocking assignment, as in Verilator (COMBDLY). The default keeps the LRM's NBA region.
//! `comb_nba_blocking.sv` is BlackParrot's shape (posedge flop -> `~clk` NBA latch -> flop);
//! `comb_nba_blocking.vl.out` is the output of the reference Verilator (5.0xx, `-Wno-COMBDLY`).
use std::process::Command;

fn run(interp: bool, flag: bool) -> (String, String) {
    let tmp = std::env::var_os("TMPDIR")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(std::env::temp_dir)
        .join(format!(
            "carc-combnba-{}-{}-{}",
            std::process::id(),
            interp,
            flag
        ));
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(&tmp).unwrap();
    let src = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/sv/comb_nba_blocking.sv");
    let mut c = Command::new(env!("CARGO_BIN_EXE_carcilator"));
    c.current_dir(&tmp)
        .args([
            "--binary",
            "--two-state",
            "--timing",
            "--prefix",
            "Vt",
            "-Mdir",
            "obj",
            "--top-module",
            "top",
            "-Wno-fatal",
            "-Wno-COMBDLY",
        ])
        .arg(src);
    if interp {
        c.arg("--interp");
    } else {
        c.env("CARCILATOR_CODEGEN", "native-only");
    }
    if flag {
        c.arg("--comb-nba-blocking");
    }
    let b = c.output().unwrap();
    let log = String::from_utf8_lossy(&b.stdout).into_owned() + &String::from_utf8_lossy(&b.stderr);
    assert!(b.status.success(), "{log}");
    let r = Command::new(tmp.join("obj/Vt")).output().unwrap();
    let out = String::from_utf8_lossy(&r.stdout).into_owned();
    let _ = std::fs::remove_dir_all(&tmp);
    let keep = |s: &str| {
        s.lines()
            .filter(|l| !l.starts_with("- "))
            .collect::<Vec<_>>()
            .join("\n")
    };
    (keep(&out), log)
}

#[test]
fn flag_matches_verilator_and_native_equals_interp() {
    let vl = std::fs::read_to_string(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/sv/comb_nba_blocking.vl.out"
    ))
    .unwrap();
    let vl: String = vl
        .lines()
        .filter(|l| !l.starts_with("- "))
        .collect::<Vec<_>>()
        .join("\n");
    let (ni, log) = run(false, true);
    let (ii, _) = run(true, true);
    assert!(
        log.contains("COMBDLY") && log.contains("always_latch"),
        "{log}"
    );
    assert_eq!(ni, ii, "native != interpreter with the flag");
    assert_eq!(ni, vl, "with the flag the output must equal Verilator's");
    let (nd, _) = run(false, false);
    let (id, _) = run(true, false);
    assert_eq!(nd, id, "native != interpreter by default");
    assert_ne!(
        nd, vl,
        "the default follows the LRM and differs from Verilator"
    );
}
