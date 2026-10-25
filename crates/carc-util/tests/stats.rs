// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
use carc_util::Stats;

fn sample() -> Stats {
    let mut s = Stats::new();
    s.info.version = "Carcilator 0.1".into();
    s.info.arguments = "--cc t.v".into();
    s.info.build_jobs = 1;
    s.info.verilate_jobs = 1;
    s.add("Input, Verilog modules read", 2.0);
    s.add_sum("Optimizations, Cases complex", 1.0);
    s.add_sum("Optimizations, Cases complex", 2.0);
    s.add_sum("Zero adds are dropped", 0.0);
    s.add_precise("Ratio", 0.5, 2);
    s.add_perf("Stage, Elapsed time (sec), 001_cells", 0.25);
    s.add_stage("Link", "Vars, width     4", 3.0, 0);
    s.add_stage("Scoped", "Vars, width     4", 5.0, 0);
    s.add_stage("Scoped", "Node count, ADD", 1.0, 0);
    s
}

#[test]
fn report_layout() {
    let mut s = sample();
    let got = s.render();
    // Structure checks that don't depend on hand-counted padding:
    assert!(got.starts_with("Verilator Statistics Report\n\nInformation:\n  Version: Carcilator 0.1\n  Arguments: --cc t.v\n  Build jobs: 1\n  Verilate jobs: 1\n\nGlobal Statistics:\n\n"));
    assert!(got.contains("  Optimizations, Cases complex"));
    assert!(!got.contains("Zero adds"));
    let line = |name: &str| got.lines().find(|l| l.contains(name)).unwrap().to_owned();
    // Values are right-aligned in 9 columns after a space; summed entries are combined.
    assert!(
        line("Cases complex").ends_with("         3"),
        "{}",
        line("Cases complex")
    );
    assert!(line("Ratio").ends_with("     0.50"));
    assert!(line("001_cells").ends_with(" 0.250000"));
    // Performance entries are listed after their own header, not under Global.
    let perf = got.find("Performance Statistics:").unwrap();
    assert!(got.find("001_cells").unwrap() > perf);
    assert!(got.find("Ratio").unwrap() < perf);
    // Stage section: header names the stages; a stat missing from a stage leaves a blank cell.
    let st = &got[got.find("Stage Statistics:").unwrap()..];
    let hdr = st.lines().nth(1).unwrap();
    assert!(
        hdr.starts_with("  Stat     ") && hdr.contains(" Link      Scoped   "),
        "{hdr:?}"
    );
    let node = st.lines().find(|l| l.contains("Node count, ADD")).unwrap();
    assert!(
        node.ends_with(&format!("{}{:>10}", " ".repeat(10), "1")),
        "{node:?}"
    );
    let vars = st.lines().find(|l| l.contains("Vars, width")).unwrap();
    assert!(vars.ends_with("         3         5"), "{vars:?}");
    // Blank line separates groups whose text before the first comma differs.
    assert!(st.contains("\n\n  Node count, ADD"));
    assert!(st.contains("\n\n  Vars, width"));
}

#[test]
fn get_stat_sum_and_dump() {
    let mut s = sample();
    s.calculate();
    assert_eq!(s.get_stat_sum("Optimizations, Cases complex"), 3.0);
    assert_eq!(s.get_stat_sum("missing"), 0.0);
    let dir = std::env::var("TMPDIR").unwrap_or_else(|_| "/tmp".into());
    let path =
        std::path::Path::new(&dir).join(format!("carc-util-stats-{}.txt", std::process::id()));
    s.dump(&path).unwrap();
    let text = std::fs::read_to_string(&path).unwrap();
    std::fs::remove_file(&path).unwrap();
    assert!(text.starts_with("Verilator Statistics Report\n"));
    assert!(text.contains("Optimizations, Cases complex"));
}
