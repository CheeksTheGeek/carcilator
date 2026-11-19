// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Library map files and configurations (IEEE 1800-2023 33.3, 33.5, 33.6): the LRM example of 33.6
//! (`tests/lrm/c33/ex`) with the default library order and with `cfg1`..`cfg4`.
use std::process::Command;

fn run(top: &str, with_sources: bool) -> Vec<String> {
    let ex = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/lrm/c33/ex");
    let tmp = std::env::var_os("TMPDIR")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(std::env::temp_dir)
        .join(format!(
            "carc-libmap-{}-{}",
            top.replace('.', "_"),
            std::process::id()
        ));
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(&tmp).unwrap();
    let mut c = Command::new(env!("CARGO_BIN_EXE_carcilator"));
    c.current_dir(&tmp)
        .args(["--interp", "--binary", "--prefix", "Vt", "-Mdir", "obj"]);
    c.args(["--top-module", top, "-libmap"])
        .arg(ex.join("lib.map"));
    for f in ["top.v", "adder.v", "adder.vg", "cfgs.v"] {
        if with_sources || f == "cfgs.v" {
            c.arg(ex.join(f));
        }
    }
    let b = c.output().unwrap();
    assert!(
        b.status.success(),
        "build: {}",
        String::from_utf8_lossy(&b.stderr)
    );
    let r = Command::new(tmp.join("obj/Vt")).output().unwrap();
    let mut lines: Vec<String> = String::from_utf8_lossy(&r.stdout)
        .lines()
        .filter(|l| l.starts_with("adder-") || l.starts_with("m-"))
        .map(str::to_owned)
        .collect();
    lines.sort();
    let _ = std::fs::remove_dir_all(&tmp);
    lines
}

#[test]
fn default_library_order_follows_the_map_file() {
    let l = run("rtlLib.top", true);
    assert_eq!(
        l.iter().filter(|s| s.starts_with("adder-aLib")).count(),
        2,
        "{l:?}"
    );
    assert_eq!(
        l.iter().filter(|s| s.starts_with("m-rtlLib")).count(),
        4,
        "{l:?}"
    );
}

#[test]
fn config_liblist_cell_and_instance_clauses_select_libraries() {
    let c2 = run("cfg2", false);
    assert!(
        c2.iter().all(|s| s.contains("gate")) && c2.len() == 6,
        "{c2:?}"
    );
    let c3 = run("cfg3", false);
    assert_eq!(
        c3.iter().filter(|s| s.starts_with("adder-aLib")).count(),
        2,
        "{c3:?}"
    );
    assert_eq!(
        c3.iter().filter(|s| s.starts_with("m-gate")).count(),
        4,
        "{c3:?}"
    );
    let c4 = run("cfg4", false);
    assert!(c4.contains(&"adder-gate top.a1".to_string()), "{c4:?}");
    assert!(c4.contains(&"m-aLib top.a2.f1".to_string()), "{c4:?}");
}
