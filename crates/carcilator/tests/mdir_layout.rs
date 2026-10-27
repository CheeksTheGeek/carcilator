// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! The generated Cargo workspace is hidden inside `--Mdir`: tests that scan `obj_dir/*` as files
//! (t_flag_prefix) must not meet a directory.
use std::process::Command;

#[test]
fn binary_mdir_has_no_visible_directory() {
    let tmp = std::env::var_os("TMPDIR")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(std::env::temp_dir)
        .join(format!("carc-mdir-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(&tmp).unwrap();
    std::fs::write(
        tmp.join("t.sv"),
        "module t; initial begin $write(\"hi\\n\"); $finish; end endmodule\n",
    )
    .unwrap();
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_carcilator"));
    cmd.current_dir(&tmp)
        .args(["--binary", "--prefix", "Vp", "--Mdir", "obj", "t.sv"]);
    if let Some(t) = std::env::var_os("CARGO_TARGET_DIR") {
        cmd.env(
            "CARCILATOR_TARGET_DIR",
            std::path::Path::new(&t).join("pool"),
        );
    }
    let out = cmd.output().unwrap();
    let text =
        String::from_utf8_lossy(&out.stderr).into_owned() + &String::from_utf8_lossy(&out.stdout);
    assert!(out.status.success(), "{text}");
    let dirs: Vec<_> = std::fs::read_dir(tmp.join("obj"))
        .unwrap()
        .filter_map(Result::ok)
        .filter(|e| e.path().is_dir() && !e.file_name().to_string_lossy().starts_with('.'))
        .map(|e| e.file_name())
        .collect();
    let _ = std::fs::remove_dir_all(&tmp);
    assert!(dirs.is_empty(), "visible directories in Mdir: {dirs:?}");
}
