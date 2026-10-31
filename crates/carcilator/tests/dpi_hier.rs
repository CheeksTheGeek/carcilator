// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! DPI in a hierarchy, natively (the hierarchical event-kernel emitter, no hybrid fallback): a
//! `context` import runs in the scope of the instance that calls it (`svGetScope`), and an export
//! called from C runs in that instance (LRM 35.5.3, 35.9). The same design must print the same
//! under the interpreter.
use std::process::Command;

const SV: &str = r#"
module sub #(parameter int ID = 0) ();
  import "DPI-C" context function int dpic_ctx(input int a);
  int stored;
  export "DPI-C" function dpix_set;
  function void dpix_set(input int v); stored = v + ID; endfunction
  export "DPI-C" function dpix_get;
  function int dpix_get(); return stored; endfunction
  task run(input int a);
    int r;
    r = dpic_ctx(a);
    $display("%m ID=%0d r=%0d stored=%0d", ID, r, stored);
  endtask
endmodule
module t;
  sub #(1) a ();
  sub #(2) b ();
  initial begin
    a.run(10);
    b.run(20);
    a.run(1);
    $finish;
  end
endmodule
"#;

const C: &str = r#"
#include <stdio.h>
#include "svdpi.h"
extern void dpix_set(int v);
extern int dpix_get(void);
int dpic_ctx(int a) {
    svScope s = svGetScope();
    printf("scope %s a=%d\n", svGetNameFromScope(s), a);
    dpix_set(a);
    return dpix_get();
}
"#;

const WANT: [&str; 6] = [
    "scope top.t.a a=10",
    "t.a.run ID=1 r=11 stored=11",
    "scope top.t.b a=20",
    "t.b.run ID=2 r=22 stored=22",
    "scope top.t.a a=1",
    "t.a.run ID=1 r=2 stored=2",
];

fn run(native: bool) -> String {
    let tmp = std::env::var_os("TMPDIR")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(std::env::temp_dir)
        .join(format!("carc-dpihier-{}-{native}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(&tmp).unwrap();
    std::fs::write(tmp.join("t.sv"), SV).unwrap();
    std::fs::write(tmp.join("d.c"), C).unwrap();
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_carcilator"));
    cmd.current_dir(&tmp);
    if native {
        cmd.env("CARCILATOR_CODEGEN", "native");
    }
    let mut args = vec![
        "--binary", "--build", "--prefix", "Vt", "-Mdir", "obj", "t.sv", "d.c",
    ];
    if !native {
        args.push("--interp");
    }
    let b = cmd.args(args).output().unwrap();
    let log = String::from_utf8_lossy(&b.stdout).into_owned() + &String::from_utf8_lossy(&b.stderr);
    assert!(b.status.success(), "{log}");
    assert!(!log.contains("using the hybrid"), "{log}");
    let r = Command::new(tmp.join("obj/Vt")).output().unwrap();
    let out = String::from_utf8_lossy(&r.stdout).into_owned();
    let _ = std::fs::remove_dir_all(&tmp);
    out
}

fn lines(out: &str) -> Vec<&str> {
    out.lines()
        .filter(|l| l.starts_with("scope ") || l.contains(" ID="))
        .collect()
}

#[test]
fn native_context_scope_and_export_follow_the_calling_instance() {
    let out = run(true);
    assert_eq!(lines(&out), WANT, "{out}");
}

#[test]
fn interpreter_agrees() {
    let out = run(false);
    assert_eq!(lines(&out), WANT, "{out}");
}
