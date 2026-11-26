// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Option table, lookup and spelling suggestions.
//!
//! Mirrors `V3OptionParser.cpp` (the `V3OptionParser::find` / `parse` /
//! `finalize` / `getSuggestion` logic) and `VSpellCheck` from `V3String.cpp`
//! (edit distance at `V3String.cpp:825`, cutoff at `:865`, best candidate at
//! `:874`).  The table below is the `DECL_OPTION(...)` list of
//! `V3Options::parseOptsList` (`V3Options.cpp:1245-2049`) with the source line
//! of each declaration; the behaviour of each option lives in `options.rs`.

use std::sync::OnceLock;

/// How an option consumes its argument (`V3OptionParser::Impl::en` plus the
/// partial-match flag of the `ActionBase` template).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// `-opt`, no argument (`Set` of a bool, `CbCall`).
    Call,
    /// `-opt` and `-no-opt` / `-noopt` (`OnOff`, `CbOnOff`).
    OnOff,
    /// `-fopt` and `-fno-opt` (`FOnOff`, `CbFOnOff`).
    FOnOff,
    /// `-opt value`; the value is the next argv even if it starts with `-`
    /// (`Set` of int/string, `CbVal`).
    Val,
    /// Prefix match, remainder of the argument is the value (`CbPartialMatch`).
    Part,
    /// Prefix match plus a following value (`CbPartialMatchVal`).
    PartVal,
}

/// One registered option.  Names carry a single leading dash (or `+`).
#[derive(Clone, Copy, Debug)]
pub struct Spec {
    pub name: &'static str,
    pub kind: Kind,
    /// `.undocumented()`: left out of the spelling suggestions.
    pub undocumented: bool,
}

/// Declaration order of `V3Options.cpp`; sorted bytewise by `sorted_table`.
#[rustfmt::skip]
const TABLE: &[(&str, Kind, bool)] = &[
    ("+define+", Kind::Part, false),  // V3Options.cpp:1245
    ("+incdir+", Kind::Part, false),  // V3Options.cpp:1248
    ("+libext+", Kind::Part, false),  // V3Options.cpp:1257
    ("+librescan", Kind::Call, false),  // V3Options.cpp:1266
    ("+notimingchecks", Kind::Call, false),  // V3Options.cpp:1267
    ("+systemverilogext+", Kind::Part, false),  // V3Options.cpp:1268
    ("+verilog1995ext+", Kind::Part, false),  // V3Options.cpp:1271
    ("+verilog2001ext+", Kind::Part, false),  // V3Options.cpp:1274
    ("+1364-1995ext+", Kind::Part, false),  // V3Options.cpp:1277
    ("+1364-2001ext+", Kind::Part, false),  // V3Options.cpp:1280
    ("+1364-2005ext+", Kind::Part, false),  // V3Options.cpp:1283
    ("+1800-2005ext+", Kind::Part, false),  // V3Options.cpp:1286
    ("+1800-2009ext+", Kind::Part, false),  // V3Options.cpp:1289
    ("+1800-2012ext+", Kind::Part, false),  // V3Options.cpp:1292
    ("+1800-2017ext+", Kind::Part, false),  // V3Options.cpp:1295
    ("+1800-2023ext+", Kind::Part, false),  // V3Options.cpp:1298
    ("-aslr", Kind::OnOff, false),  // V3Options.cpp:1303
    ("-assert", Kind::OnOff, false),  // V3Options.cpp:1304
    ("-assert-case", Kind::OnOff, false),  // V3Options.cpp:1308
    ("-assert-unroll-limit", Kind::Val, false),  // V3Options.cpp:1309
    ("-autoflush", Kind::OnOff, false),  // V3Options.cpp:1312
    ("-bbox-sys", Kind::OnOff, false),  // V3Options.cpp:1314
    ("-bbox-unsup", Kind::OnOff, false),  // V3Options.cpp:1315
    ("-binary", Kind::Call, false),  // V3Options.cpp:1319
    ("-build", Kind::Call, false),  // V3Options.cpp:1326
    ("-interp", Kind::Call, false),  // carcilator-only: elaborate to CIR and run the interpreter
    ("-four-state", Kind::Call, false),  // carcilator-only: LRM four-state values (the default)
    ("-two-state", Kind::Call, false),  // carcilator-only: two-state values as in Verilator
    ("-rust-dep", Kind::Val, false),  // carcilator-only: <name>=<path>, a Rust crate the generated model depends on (the DPI module `use`s it)
    ("-verilator-compat", Kind::Call, false),  // carcilator-only: every Verilator behaviour that departs from the LRM
    ("-cover-actions", Kind::OnOff, false),  // carcilator-only: pass actions of cover directives run (LRM 16.14.3)
    ("-legacy-packed-inout", Kind::OnOff, false),  // carcilator-only: packed-struct inout connection dropped (Verilator #4925)
    ("-reference-port", Kind::Call, false),  // carcilator-only: select the frozen v1 pipeline
    ("-sched", Kind::Call, false),            // carcilator-only: scheduled interpreter mode
    ("-legacy-star-init", Kind::OnOff, false),  // carcilator-only: `always @*` runs once at time 0 like `always_comb` (Verilator); default off, LRM 9.2.2.2.2: it waits for a change of what it reads
    ("-legacy-change-init", Kind::OnOff, false),  // carcilator-only: `always @(a or b)` change terms fire once at time 0 (Verilator 5.053)
    ("-legacy-random-stream", Kind::OnOff, false),  // carcilator-only: one global RNG stream for all processes (Verilator's vl_thread_rng) instead of IEEE 1800-2023 18.14 per-process RNGs
    ("-comb-nba-blocking", Kind::OnOff, false),  // carcilator-only: `<=` in always_comb/always_latch/always @* runs as `=` (Verilator COMBDLY)
    ("-lrm-sysio", Kind::OnOff, false),  // carcilator-only: IEEE 1800-2023 clause 20/21 text/value rules where Verilator differs (`$printtimescale` as `Time scale of (m) is ...`); default on, off with --verilator-compat
    ("-dump-lrm", Kind::OnOff, false),  // carcilator-only: `$dumpvars` & co. write a clause 21.7 four-state VCD without --trace (default on; `--no-dump-lrm` is Verilator's "ignored, as Verilated without --trace")
    ("-lrm-strength", Kind::OnOff, false),  // carcilator-only: drive strengths per 6.3.2.2/28.11-28.12: `highz0`/`highz1` accepted, unequal-strength continuous assigns resolved per bit; default on, off with --verilator-compat (Verilator: "Unsupported: highz strength" / "Unable to resolve unequal strength specifier")
    ("-pulse-reject-percent", Kind::Val, false),  // carcilator-only: IEEE 1800-2023 30.7.2 reject limit invocation option (percent of each module path delay, 0..100, default 100)
    ("-pulse-error-percent", Kind::Val, false),  // carcilator-only: 30.7.2 error limit invocation option (default 100; raised to the reject percentage when smaller)
    ("-pulse-on-detect", Kind::Call, false),  // carcilator-only: 30.7.4.1 global on-detect pulse style (overrides pulsestyle declarations)
    ("-pulse-on-event", Kind::Call, false),  // carcilator-only: 30.7.4.1 global on-event pulse style (overrides pulsestyle declarations)
    ("-showcancelled", Kind::Call, false),  // carcilator-only: 30.7.4.2 global showcancelled (overrides declarations)
    ("-noshowcancelled", Kind::Call, false),  // carcilator-only: 30.7.4.2 global noshowcancelled (overrides declarations)
    ("-neg-tchk", Kind::OnOff, false),  // carcilator-only: negative-limit option of IEEE 1800-2023 31.9.4: `$setuphold`/`$recrem` delayed reference/data signals are really delayed and the limits adjusted; default off (the delayed signals are copies of the originals)
    ("-lrm-vpi", Kind::OnOff, false),  // carcilator-only: VPI follows clauses 37-38 (variable classes, class iteration, the routines Verilator leaves unimplemented); default on, off with --verilator-compat
    ("-lrm-strict", Kind::OnOff, false),  // carcilator-only: errors for code the LRM makes illegal and Verilator accepts (6.5 mixed/multiple variable drivers, 7.4.6 reversed part-select, 6.14 chandle as integer); default on, off with --verilator-compat
    ("-legacy-assertions", Kind::OnOff, false),  // carcilator-only: concurrent assertions as Verilator evaluates them (attempts merged per tick, Active region) instead of IEEE 1800-2023 16.14.1
    ("-self-profile", Kind::OnOff, false),  // carcilator-only: `--binary` builds the model twice, the second time with a profile of a short training run (default on for big designs; `--no-self-profile` or CARC_NO_SELF_PROFILE=1 off; docs/spikes/v9-selfpgo.md)
    ("-self-profile-args", Kind::Val, false),  // carcilator-only: plusargs of the self-profile training run (default none)
    ("-self-profile-secs", Kind::Val, false),  // carcilator-only: wall-time budget of the self-profile training run in seconds (default 10)
    ("-inline-rust", Kind::OnOff, false),  // carcilator-only: `$c`/`$cpure` bodies are Rust, not C++ (docs/rust-api.md)
    ("-build-dep-bin", Kind::Val, false),  // V3Options.cpp:1327
    ("-build-jobs", Kind::Val, false),  // V3Options.cpp:1328
    ("-CFLAGS", Kind::Val, false),  // V3Options.cpp:1340
    ("-cc", Kind::Call, false),  // V3Options.cpp:1341
    ("-clk", Kind::Val, false),  // V3Options.cpp:1342
    ("-no-clk", Kind::Val, false),  // V3Options.cpp:1345
    ("-comp-limit-blocks", Kind::Val, true),  // V3Options.cpp:1348
    ("-comp-limit-members", Kind::Val, true),  // V3Options.cpp:1349
    ("-comp-limit-parens", Kind::Val, true),  // V3Options.cpp:1352
    ("-comp-limit-syms", Kind::Val, true),  // V3Options.cpp:1353
    ("-compiler", Kind::Val, false),  // V3Options.cpp:1354
    ("-compiler-include", Kind::Val, false),  // V3Options.cpp:1373
    ("-converge-limit", Kind::Val, false),  // V3Options.cpp:1374
    ("-coverage", Kind::OnOff, false),  // V3Options.cpp:1375
    ("-coverage-branch", Kind::OnOff, false),  // V3Options.cpp:1376
    ("-coverage-expr", Kind::OnOff, false),  // V3Options.cpp:1377
    ("-coverage-expr-max", Kind::Val, false),  // V3Options.cpp:1378
    ("-coverage-fsm", Kind::OnOff, false),  // V3Options.cpp:1379
    ("-coverage-fsm-expand", Kind::Val, false),  // V3Options.cpp:1380
    ("-coverage-fsm-max-arcs", Kind::Val, false),  // V3Options.cpp:1393
    ("-coverage-line", Kind::OnOff, false),  // V3Options.cpp:1394
    ("-coverage-max-bins", Kind::Val, false),  // V3Options.cpp:1407
    ("-coverage-max-real-bins", Kind::Val, false),  // V3Options.cpp:1410
    ("-coverage-max-width", Kind::Val, false),  // V3Options.cpp:1413
    ("-coverage-merge-instances", Kind::OnOff, false),  // V3Options.cpp:1414
    ("-coverage-per-instance", Kind::OnOff, false),  // V3Options.cpp:1415
    ("-coverage-toggle", Kind::OnOff, false),  // V3Options.cpp:1416
    ("-coverage-underscore", Kind::OnOff, false),  // V3Options.cpp:1417
    ("-coverage-user", Kind::OnOff, false),  // V3Options.cpp:1418
    ("-D", Kind::Part, false),  // V3Options.cpp:1420
    ("-debug", Kind::Call, false),  // V3Options.cpp:1423
    ("-debugi", Kind::Val, false),  // V3Options.cpp:1424
    ("-debugi-", Kind::PartVal, false),  // V3Options.cpp:1425
    ("-debug-abort", Kind::Call, true),  // V3Options.cpp:1428
    ("-debug-check", Kind::OnOff, false),  // V3Options.cpp:1434
    ("-debug-collision", Kind::OnOff, true),  // V3Options.cpp:1435
    ("-debug-emitv", Kind::OnOff, true),  // V3Options.cpp:1436
    ("-debug-exit-elab", Kind::OnOff, true),  // V3Options.cpp:1437
    ("-debug-exit-parse", Kind::OnOff, true),  // V3Options.cpp:1438
    ("-debug-fatalsrc", Kind::Call, true),  // V3Options.cpp:1439
    ("-debug-leak", Kind::OnOff, false),  // V3Options.cpp:1442
    ("-debug-nondeterminism", Kind::OnOff, true),  // V3Options.cpp:1443
    ("-debug-options", Kind::OnOff, true),  // V3Options.cpp:1444
    ("-debug-partition", Kind::OnOff, true),  // V3Options.cpp:1445
    ("-debug-preproc-passthru", Kind::OnOff, true),  // V3Options.cpp:1446
    ("-debug-protect", Kind::OnOff, true),  // V3Options.cpp:1447
    ("-debug-runtime-timeout", Kind::Val, true),  // V3Options.cpp:1448
    ("-debug-self-test", Kind::OnOff, true),  // V3Options.cpp:1449
    ("-debug-sigsegv", Kind::Call, true),  // V3Options.cpp:1450
    ("-debug-stack-check", Kind::OnOff, true),  // V3Options.cpp:1451
    ("-debug-width", Kind::OnOff, true),  // V3Options.cpp:1452
    ("-decoration", Kind::Call, false),  // V3Options.cpp:1453
    ("-decorations", Kind::Val, false),  // V3Options.cpp:1454
    ("-no-decoration", Kind::Call, false),  // V3Options.cpp:1455
    ("-diagnostics-sarif", Kind::OnOff, false),  // V3Options.cpp:1456
    ("-diagnostics-sarif-output", Kind::Val, false),  // V3Options.cpp:1457
    ("-dpi-hdr-only", Kind::OnOff, false),  // V3Options.cpp:1461
    ("-dump-", Kind::Part, false),  // V3Options.cpp:1462
    ("-no-dump-", Kind::Part, false),  // V3Options.cpp:1465
    ("-dumpi-", Kind::PartVal, false),  // V3Options.cpp:1468
    ("-E", Kind::OnOff, false),  // V3Options.cpp:1472
    ("-emit-accessors", Kind::OnOff, false),  // V3Options.cpp:1479
    ("-error-limit", Kind::Val, false),  // V3Options.cpp:1480
    ("-exe", Kind::OnOff, false),  // V3Options.cpp:1481
    ("-expand-limit", Kind::Val, false),  // V3Options.cpp:1482
    ("-F", Kind::Val, false),  // V3Options.cpp:1485
    ("-FI", Kind::Val, false),  // V3Options.cpp:1488
    ("-f", Kind::Val, false),  // V3Options.cpp:1490
    ("-flatten", Kind::OnOff, false),  // V3Options.cpp:1493
    ("-fourstate", Kind::OnOff, true),  // V3Options.cpp:1494
    ("-future0", Kind::Val, false),  // V3Options.cpp:1495
    ("-future1", Kind::Val, false),  // V3Options.cpp:1496
    ("-facyc-simp", Kind::FOnOff, false),  // V3Options.cpp:1498
    ("-fassemble", Kind::FOnOff, false),  // V3Options.cpp:1499
    ("-fbit-scan-loops", Kind::FOnOff, false),  // V3Options.cpp:1500
    ("-fbitblast", Kind::FOnOff, false),  // V3Options.cpp:1501
    ("-fcase", Kind::FOnOff, false),  // V3Options.cpp:1502
    ("-fcase-decoder", Kind::FOnOff, false),  // V3Options.cpp:1507
    ("-fcase-table", Kind::FOnOff, false),  // V3Options.cpp:1508
    ("-fcase-tree", Kind::FOnOff, false),  // V3Options.cpp:1509
    ("-fcombine", Kind::FOnOff, false),  // V3Options.cpp:1510
    ("-fconst", Kind::FOnOff, false),  // V3Options.cpp:1511
    ("-fconst-before-dfg", Kind::FOnOff, false),  // V3Options.cpp:1512
    ("-fconst-bit-op-tree", Kind::FOnOff, false),  // V3Options.cpp:1513
    ("-fconst-eager", Kind::FOnOff, false),  // V3Options.cpp:1514
    ("-fdead-assigns", Kind::FOnOff, false),  // V3Options.cpp:1515
    ("-fdead-cells", Kind::FOnOff, false),  // V3Options.cpp:1516
    ("-fdead-methods", Kind::FOnOff, false),  // V3Options.cpp:1517
    ("-fdecompose", Kind::FOnOff, false),  // V3Options.cpp:1518
    ("-fdecompose-packed", Kind::FOnOff, false),  // V3Options.cpp:1522
    ("-fdecompose-unpacked", Kind::FOnOff, false),  // V3Options.cpp:1523
    ("-fdedup", Kind::FOnOff, false),  // V3Options.cpp:1524
    ("-fdfg", Kind::FOnOff, false),  // V3Options.cpp:1525
    ("-fdfg-break-cycles", Kind::FOnOff, false),  // V3Options.cpp:1526
    ("-fdfg-peephole", Kind::FOnOff, false),  // V3Options.cpp:1529
    ("-fdfg-peephole-", Kind::Part, false),  // V3Options.cpp:1530
    ("-fno-dfg-peephole-", Kind::Part, false),  // V3Options.cpp:1533
    ("-fdfg-pre-inline", Kind::FOnOff, false),  // V3Options.cpp:1536
    ("-fdfg-post-inline", Kind::FOnOff, false),  // V3Options.cpp:1539
    ("-fdfg-push-down-sels", Kind::FOnOff, false),  // V3Options.cpp:1542
    ("-fdfg-synthesize-all", Kind::FOnOff, false),  // V3Options.cpp:1543
    ("-fdfg-scoped", Kind::FOnOff, false),  // V3Options.cpp:1544
    ("-fexpand", Kind::FOnOff, false),  // V3Options.cpp:1548
    ("-ffunc-opt", Kind::FOnOff, false),  // V3Options.cpp:1549
    ("-ffunc-opt-balance-cat", Kind::FOnOff, false),  // V3Options.cpp:1553
    ("-ffunc-opt-split-cat", Kind::FOnOff, false),  // V3Options.cpp:1554
    ("-fgate", Kind::FOnOff, false),  // V3Options.cpp:1555
    ("-fico-change-detect", Kind::FOnOff, false),  // V3Options.cpp:1556
    ("-finline", Kind::FOnOff, false),  // V3Options.cpp:1559
    ("-finline-cfuncs", Kind::FOnOff, false),  // V3Options.cpp:1560
    ("-finline-funcs", Kind::FOnOff, false),  // V3Options.cpp:1561
    ("-finline-funcs-eager", Kind::FOnOff, false),  // V3Options.cpp:1562
    ("-flife", Kind::FOnOff, false),  // V3Options.cpp:1563
    ("-flife-post", Kind::FOnOff, false),  // V3Options.cpp:1564
    ("-flift-expr", Kind::FOnOff, false),  // V3Options.cpp:1565
    ("-flocalize", Kind::FOnOff, false),  // V3Options.cpp:1568
    ("-fmerge-cond", Kind::FOnOff, false),  // V3Options.cpp:1569
    ("-fmerge-cond-motion", Kind::FOnOff, false),  // V3Options.cpp:1570
    ("-fmerge-const-pool", Kind::FOnOff, false),  // V3Options.cpp:1571
    ("-freloop", Kind::FOnOff, false),  // V3Options.cpp:1574
    ("-freorder", Kind::FOnOff, false),  // V3Options.cpp:1575
    ("-fslice", Kind::FOnOff, false),  // V3Options.cpp:1576
    ("-fslice-element-limit", Kind::Val, false),  // V3Options.cpp:1577
    ("-fsplit", Kind::FOnOff, false),  // V3Options.cpp:1581
    ("-fsubst", Kind::FOnOff, false),  // V3Options.cpp:1582
    ("-fsubst-const", Kind::FOnOff, false),  // V3Options.cpp:1583
    ("-ftable", Kind::FOnOff, false),  // V3Options.cpp:1584
    ("-ftaskify-all-forked", Kind::FOnOff, true),  // V3Options.cpp:1585
    ("-fvar-split", Kind::FOnOff, false),  // V3Options.cpp:1586
    ("-G", Kind::Part, false),  // V3Options.cpp:1589
    ("-gate-stmts", Kind::Val, false),  // V3Options.cpp:1590
    ("-gdb", Kind::Call, false),  // V3Options.cpp:1591
    ("-gdbbt", Kind::Call, false),  // V3Options.cpp:1592
    ("-generate-key", Kind::Call, false),  // V3Options.cpp:1593
    ("-getenv", Kind::Val, false),  // V3Options.cpp:1597
    ("-get-supported", Kind::Val, false),  // V3Options.cpp:1601
    ("-hierarchical", Kind::OnOff, false),  // V3Options.cpp:1606
    ("-hierarchical-block", Kind::Val, false),  // V3Options.cpp:1607
    ("-hierarchical-child", Kind::Val, false),  // V3Options.cpp:1611
    ("-hierarchical-params-file", Kind::Val, false),  // V3Options.cpp:1612
    ("-I", Kind::Part, false),  // V3Options.cpp:1615
    ("-if-depth", Kind::Val, false),  // V3Options.cpp:1618
    ("-ignc", Kind::OnOff, true),  // V3Options.cpp:1619
    ("-inline-cfuncs", Kind::Val, false),  // V3Options.cpp:1620
    ("-inline-cfuncs-product", Kind::Val, false),  // V3Options.cpp:1621
    ("-inline-mult", Kind::Val, false),  // V3Options.cpp:1622
    ("-instr-count-dpi", Kind::Val, false),  // V3Options.cpp:1623
    ("-json-edit-nums", Kind::OnOff, false),  // V3Options.cpp:1628
    ("-json-ids", Kind::OnOff, false),  // V3Options.cpp:1629
    ("-json-only", Kind::OnOff, false),  // V3Options.cpp:1630
    ("-json-only-meta-output", Kind::Val, false),  // V3Options.cpp:1631
    ("-json-only-output", Kind::Val, false),  // V3Options.cpp:1635
    ("-LDFLAGS", Kind::Val, false),  // V3Options.cpp:1640
    ("-l2-name", Kind::Val, false),  // V3Options.cpp:1641
    ("-no-l2name", Kind::Call, true),  // V3Options.cpp:1642
    ("-l2name", Kind::Call, true),  // V3Options.cpp:1643
    ("-default-language", Kind::Val, false),  // V3Options.cpp:1656
    ("-language", Kind::Val, false),  // V3Options.cpp:1657
    ("-libmap", Kind::Val, false),  // V3Options.cpp:1658
    ("-lib-create", Kind::Val, false),  // V3Options.cpp:1659
    ("-lint-only", Kind::OnOff, false),  // V3Options.cpp:1663
    ("-localize-max-size", Kind::Val, false),  // V3Options.cpp:1664
    ("-MAKEFLAGS", Kind::Val, false),  // V3Options.cpp:1666
    ("-MMD", Kind::OnOff, false),  // V3Options.cpp:1667
    ("-MP", Kind::OnOff, false),  // V3Options.cpp:1668
    ("-Mdir", Kind::Val, false),  // V3Options.cpp:1669
    ("-main", Kind::OnOff, false),  // V3Options.cpp:1673
    ("-main-top-name", Kind::Val, false),  // V3Options.cpp:1674
    ("-make", Kind::Val, false),  // V3Options.cpp:1675
    ("-func-recursion-depth", Kind::Val, false),  // V3Options.cpp:1684
    ("-max-num-width", Kind::Val, false),  // V3Options.cpp:1685
    ("-mod-prefix", Kind::Val, false),  // V3Options.cpp:1686
    ("-O0", Kind::Call, false),  // V3Options.cpp:1691
    ("-O1", Kind::Call, false),  // V3Options.cpp:1692
    ("-O2", Kind::Call, false),  // V3Options.cpp:1693
    ("-O3", Kind::Call, false),  // V3Options.cpp:1694
    ("-o", Kind::Val, false),  // V3Options.cpp:1696
    ("-order-clock-delay", Kind::OnOff, true),  // V3Options.cpp:1697
    ("-output-groups", Kind::Val, false),  // V3Options.cpp:1700
    ("-output-groups-size", Kind::Val, false),  // V3Options.cpp:1704
    ("-output-split", Kind::Val, false),  // V3Options.cpp:1708
    ("-output-split-cfuncs", Kind::Val, false),  // V3Options.cpp:1709
    ("-output-split-ctrace", Kind::Val, false),  // V3Options.cpp:1715
    ("-P", Kind::Call, false),  // V3Options.cpp:1722
    ("-pins64", Kind::Call, false),  // V3Options.cpp:1723
    ("-no-pins64", Kind::Call, false),  // V3Options.cpp:1724
    ("-pins-bv", Kind::Val, false),  // V3Options.cpp:1725
    ("-pins-inout-enables", Kind::OnOff, false),  // V3Options.cpp:1729
    ("-pins-sc-uint", Kind::OnOff, false),  // V3Options.cpp:1730
    ("-pins-sc-uint-bool", Kind::OnOff, false),  // V3Options.cpp:1734
    ("-pins-sc-biguint", Kind::OnOff, false),  // V3Options.cpp:1735
    ("-pins-uint8", Kind::OnOff, false),  // V3Options.cpp:1739
    ("-pipe-filter", Kind::Val, false),  // V3Options.cpp:1740
    ("-pp-comments", Kind::OnOff, true),  // V3Options.cpp:1741
    ("-prefix", Kind::Val, false),  // V3Options.cpp:1742
    ("-preproc-comments", Kind::OnOff, false),  // V3Options.cpp:1746
    ("-preproc-defines", Kind::OnOff, false),  // V3Options.cpp:1747
    ("-preproc-resolve", Kind::OnOff, false),  // V3Options.cpp:1748
    ("-preproc-token-limit", Kind::Val, false),  // V3Options.cpp:1749
    ("-private", Kind::Call, false),  // V3Options.cpp:1753
    ("-prof-c", Kind::OnOff, false),  // V3Options.cpp:1754
    ("-prof-cfuncs", Kind::Call, false),  // V3Options.cpp:1755
    ("-prof-exec", Kind::OnOff, false),  // V3Options.cpp:1756
    ("-prof-pgo", Kind::OnOff, false),  // V3Options.cpp:1757
    ("-profile-cfuncs", Kind::Call, true),  // V3Options.cpp:1758
    ("-protect-ids", Kind::OnOff, false),  // V3Options.cpp:1761
    ("-protect-key", Kind::Val, false),  // V3Options.cpp:1762
    ("-protect-lib", Kind::Val, false),  // V3Options.cpp:1763
    ("-public", Kind::OnOff, false),  // V3Options.cpp:1768
    ("-public-depth", Kind::Val, false),  // V3Options.cpp:1777
    ("-public-flat-rw", Kind::OnOff, false),  // V3Options.cpp:1778
    ("-public-ignore", Kind::OnOff, false),  // V3Options.cpp:1782
    ("-public-params", Kind::OnOff, false),  // V3Options.cpp:1783
    ("-pvalue+", Kind::Part, false),  // V3Options.cpp:1787
    ("-quiet", Kind::OnOff, false),  // V3Options.cpp:1790
    ("-quiet-build", Kind::OnOff, false),  // V3Options.cpp:1795
    ("-quiet-exit", Kind::OnOff, false),  // V3Options.cpp:1796
    ("-quiet-stats", Kind::OnOff, false),  // V3Options.cpp:1797
    ("-relative-includes", Kind::OnOff, false),  // V3Options.cpp:1799
    ("-reloop-limit", Kind::Val, false),  // V3Options.cpp:1800
    ("-report-unoptflat", Kind::OnOff, false),  // V3Options.cpp:1804
    ("-replication-limit", Kind::Val, false),  // V3Options.cpp:1805
    ("-rr", Kind::Call, false),  // V3Options.cpp:1809
    ("-runtime-debug", Kind::Call, false),  // V3Options.cpp:1810
    ("-savable", Kind::OnOff, false),  // V3Options.cpp:1820
    ("-sc", Kind::Call, false),  // V3Options.cpp:1821
    ("-sched-zero-delay", Kind::OnOff, false),  // V3Options.cpp:1825
    ("-skip-identical", Kind::OnOff, false),  // V3Options.cpp:1826
    ("-stats", Kind::OnOff, false),  // V3Options.cpp:1827
    ("-stats-vars", Kind::OnOff, false),  // V3Options.cpp:1828
    ("-std", Kind::OnOff, false),  // V3Options.cpp:1832
    ("-std-package", Kind::OnOff, false),  // V3Options.cpp:1836
    ("-std-waiver", Kind::OnOff, false),  // V3Options.cpp:1837
    ("-stop-fail", Kind::OnOff, false),  // V3Options.cpp:1838
    ("-sv", Kind::Call, false),  // V3Options.cpp:1839
    ("-no-threads", Kind::Call, false),  // V3Options.cpp:1841
    ("-threads", Kind::Val, false),  // V3Options.cpp:1845
    ("-hierarchical-threads", Kind::Val, false),  // V3Options.cpp:1853
    ("-threads-coarsen", Kind::OnOff, true),  // V3Options.cpp:1857
    ("-threads-dpi", Kind::Val, false),  // V3Options.cpp:1858
    ("-threads-max-mtasks", Kind::Val, false),  // V3Options.cpp:1874
    ("-timescale", Kind::Val, false),  // V3Options.cpp:1878
    ("-timescale-override", Kind::Val, false),  // V3Options.cpp:1885
    ("-timing", Kind::OnOff, false),  // V3Options.cpp:1898
    ("-top", Kind::Val, false),  // V3Options.cpp:1899
    ("-top-module", Kind::Val, false),  // V3Options.cpp:1901
    ("-top-module-encoded", Kind::Val, true),  // V3Options.cpp:1903
    ("-trace", Kind::OnOff, false),  // V3Options.cpp:1904
    ("-trace-saif", Kind::Call, false),  // V3Options.cpp:1905
    ("-trace-coverage", Kind::OnOff, false),  // V3Options.cpp:1906
    ("-trace-depth", Kind::Val, false),  // V3Options.cpp:1907
    ("-trace-fst", Kind::Call, false),  // V3Options.cpp:1908
    ("-trace-fst-thread", Kind::Call, true),  // V3Options.cpp:1912
    ("-trace-max-array", Kind::Val, false),  // V3Options.cpp:1915
    ("-trace-max-width", Kind::Val, false),  // V3Options.cpp:1916
    ("-trace-params", Kind::OnOff, false),  // V3Options.cpp:1917
    ("-trace-structs", Kind::OnOff, false),  // V3Options.cpp:1918
    ("-trace-threads", Kind::Val, true),  // V3Options.cpp:1919
    ("-no-trace-top", Kind::Call, false),  // V3Options.cpp:1922
    ("-trace-underscore", Kind::OnOff, false),  // V3Options.cpp:1923
    ("-trace-vcd", Kind::Call, false),  // V3Options.cpp:1924
    ("-U", Kind::Part, false),  // V3Options.cpp:1926
    ("-underline-zero", Kind::OnOff, true),  // V3Options.cpp:1927
    ("-no-unlimited-stack", Kind::Call, false),  // V3Options.cpp:1928
    ("-constraint-array-limit", Kind::Val, false),  // V3Options.cpp:1929
    ("-unroll-count", Kind::Val, true),  // V3Options.cpp:1930
    ("-unroll-limit", Kind::Val, false),  // V3Options.cpp:1931
    ("-unroll-stmts", Kind::Val, true),  // V3Options.cpp:1932
    ("-unused-regexp", Kind::Val, false),  // V3Options.cpp:1933
    ("-help", Kind::Call, false),  // carcilator-only: a short usage text (the Verilator manual covers the rest)
    ("-V", Kind::Call, false),  // V3Options.cpp:1935
    ("-v", Kind::Val, false),  // V3Options.cpp:1939
    ("-valgrind", Kind::Call, false),  // V3Options.cpp:1942
    ("-verilate", Kind::OnOff, false),  // V3Options.cpp:1943
    ("-verilate-jobs", Kind::Val, false),  // V3Options.cpp:1944
    ("-version", Kind::Call, false),  // V3Options.cpp:1955
    ("-vpi", Kind::OnOff, false),  // V3Options.cpp:1959
    ("-Wall", Kind::Call, false),  // V3Options.cpp:1961
    ("-Werror-", Kind::Part, false),  // V3Options.cpp:1962
    ("-Wfuture-", Kind::Part, false),  // V3Options.cpp:1970
    ("-Wno-", Kind::Part, false),  // V3Options.cpp:1974
    ("-Wno-context", Kind::Call, false),  // V3Options.cpp:1987
    ("-Wno-fatal", Kind::Call, false),  // V3Options.cpp:1988
    ("-Wno-lint", Kind::Call, false),  // V3Options.cpp:1989
    ("-Wno-style", Kind::Call, false),  // V3Options.cpp:1990
    ("-work", Kind::Val, false),  // V3Options.cpp:1992
    ("-Wpedantic", Kind::Call, false),  // V3Options.cpp:1993
    ("-Wwarn-", Kind::Part, false),  // V3Options.cpp:1997
    ("-Wwarn-lint", Kind::Call, false),  // V3Options.cpp:2010
    ("-Wwarn-style", Kind::Call, false),  // V3Options.cpp:2012
    ("-waiver-multiline", Kind::OnOff, false),  // V3Options.cpp:2014
    ("-waiver-output", Kind::Val, false),  // V3Options.cpp:2015
    ("-x-assign", Kind::Val, false),  // V3Options.cpp:2017
    ("-x-initial", Kind::Val, false),  // V3Options.cpp:2032
    ("-x-initial-edge", Kind::OnOff, false),  // V3Options.cpp:2045
    ("-y", Kind::Val, false),  // V3Options.cpp:2047
];

/// The table sorted bytewise by name, like the `std::map` in `V3OptionParser::Impl`.
pub fn sorted_table() -> &'static [Spec] {
    static SORTED: OnceLock<Vec<Spec>> = OnceLock::new();
    SORTED.get_or_init(|| {
        let mut v: Vec<Spec> = TABLE
            .iter()
            .map(|&(name, kind, undocumented)| Spec {
                name,
                kind,
                undocumented,
            })
            .collect();
        v.sort_by(|a, b| a.name.cmp(b.name));
        v
    })
}

/// All option names in table order (sorted, as registered).  Used by tests to
/// assert the table has no duplicates (`UASSERT(... is already registered)`).
pub fn option_names() -> Vec<String> {
    sorted_table().iter().map(|s| s.name.to_string()).collect()
}

/// Number of options in the table.
pub fn option_count() -> usize {
    TABLE.len()
}

/// `V3OptionParser::hasPrefixNo`
fn has_prefix_no(optp: &str) -> bool {
    let s = optp
        .strip_prefix('-')
        .map_or(optp, |r| r.strip_prefix('-').unwrap_or(r));
    s.starts_with("no")
}

/// `V3OptionParser::hasPrefixFNo`
fn has_prefix_fno(optp: &str) -> bool {
    let s = optp
        .strip_prefix('-')
        .map_or(optp, |r| r.strip_prefix('-').unwrap_or(r));
    s.starts_with("fno")
}

/// Result of a successful lookup.
#[derive(Clone, Copy, Debug)]
pub struct Found {
    pub spec: &'static Spec,
    /// For `OnOff` / `FOnOff`: the option was given in its positive form.
    pub flag: bool,
}

/// `V3OptionParser::find` (`V3OptionParser.cpp:151`).  `optp` has one leading
/// dash (`--x` reduced to `-x`) or a leading `+`.  Exact match first, then a
/// linear scan in sorted order trying `-fno-`, `-no` and prefix matches.
pub fn find(optp: &str) -> Option<Found> {
    let table = sorted_table();
    if let Ok(i) = table.binary_search_by(|s| s.name.cmp(optp)) {
        let spec = &table[i];
        return Some(Found {
            spec,
            flag: flag_for(spec.kind, optp),
        });
    }
    for spec in table {
        if spec.kind == Kind::FOnOff
            && let Some(nop) = optp.strip_prefix("-fno-")
            && spec.name[2..] == *nop
        {
            return Some(Found { spec, flag: false });
        }
        if spec.kind == Kind::OnOff {
            if let Some(nop) = optp.strip_prefix("-no")
                && (spec.name == nop || (spec.name.starts_with('-') && spec.name[1..] == *nop))
            {
                return Some(Found { spec, flag: false });
            }
        } else if matches!(spec.kind, Kind::Part | Kind::PartVal) && optp.starts_with(spec.name) {
            return Some(Found { spec, flag: true });
        }
    }
    None
}

fn flag_for(kind: Kind, optp: &str) -> bool {
    match kind {
        Kind::OnOff => !has_prefix_no(optp),
        Kind::FOnOff => !has_prefix_fno(optp),
        _ => true,
    }
}

/// Outcome of `V3OptionParser::parse`.
#[derive(Debug)]
pub enum Parsed<'a> {
    /// Not an option the table knows (or a value option with no value left).
    NoMatch,
    /// Matched; `consumed` argv entries were used.
    Match {
        found: Found,
        optp: &'a str,
        value: Option<&'a str>,
        consumed: usize,
    },
}

/// `V3OptionParser::parse` (`V3OptionParser.cpp:201`): `argv[idx]` is the
/// option, `--x` is reduced to `-x`.
pub fn parse<'a>(idx: usize, argv: &'a [String]) -> Parsed<'a> {
    let mut optp = argv[idx].as_str();
    if optp.starts_with("--") {
        optp = &optp[1..];
    }
    let Some(found) = find(optp) else {
        return Parsed::NoMatch;
    };
    match found.spec.kind {
        Kind::Val | Kind::PartVal => {
            if idx + 1 < argv.len() {
                Parsed::Match {
                    found,
                    optp,
                    value: Some(argv[idx + 1].as_str()),
                    consumed: 2,
                }
            } else {
                Parsed::NoMatch
            }
        }
        _ => Parsed::Match {
            found,
            optp,
            value: None,
            consumed: 1,
        },
    }
}

// ---------------------------------------------------------------------------
// VSpellCheck

const LENGTH_LIMIT: usize = 100;

/// `VSpellCheck::editDistance` (`V3String.cpp:825`): Damerau-Levenshtein.
fn edit_distance(s: &[u8], t: &[u8]) -> usize {
    let (s_len, t_len) = (s.len(), t.len());
    if s_len == 0 {
        return t_len;
    }
    if t_len == 0 {
        return s_len;
    }
    if s_len >= LENGTH_LIMIT {
        return s_len;
    }
    if t_len >= LENGTH_LIMIT {
        return t_len;
    }
    let mut two_ago = vec![0usize; LENGTH_LIMIT + 1];
    let mut one_ago = vec![0usize; LENGTH_LIMIT + 1];
    let mut next = vec![0usize; LENGTH_LIMIT + 1];
    for (i, v) in one_ago.iter_mut().enumerate().take(s_len + 1) {
        *v = i;
    }
    for i in 0..t_len {
        next[0] = i + 1;
        for j in 0..s_len {
            let cost = usize::from(s[j] != t[i]);
            let deletion = next[j] + 1;
            let insertion = one_ago[j + 1] + 1;
            let substitution = one_ago[j] + cost;
            let mut cheapest = deletion.min(insertion).min(substitution);
            if i > 0 && j > 0 && s[j] == t[i - 1] && s[j - 1] == t[i] {
                cheapest = cheapest.min(two_ago[j - 1] + 1);
            }
            next[j + 1] = cheapest;
        }
        two_ago[..=s_len].copy_from_slice(&one_ago[..=s_len]);
        one_ago[..=s_len].copy_from_slice(&next[..=s_len]);
    }
    next[s_len]
}

/// `VSpellCheck::cutoffDistance` (`V3String.cpp:865`).
fn cutoff_distance(goal_len: usize, candidate_len: usize) -> usize {
    let max_length = goal_len.max(candidate_len);
    let min_length = goal_len.min(candidate_len);
    if max_length <= 1 {
        return 0;
    }
    if max_length - min_length <= 1 {
        return (max_length / 3).max(1);
    }
    max_length.div_ceil(3)
}

/// `VSpellCheck::bestCandidateMsg` (`V3String.h:281`): the suggestion text
/// (`"... Suggested alternative: 'X'"`) or the empty string.  The first
/// candidate has priority among equals.
pub fn best_candidate_msg<'a>(goal: &str, candidates: impl IntoIterator<Item = &'a str>) -> String {
    let g = goal.as_bytes();
    let mut distancer = LENGTH_LIMIT * 10;
    let mut best: Option<&str> = None;
    for cand in candidates {
        let c = cand.as_bytes();
        let min_distance = c.len().abs_diff(g.len());
        if min_distance >= distancer {
            continue;
        }
        let cutoff = cutoff_distance(g.len(), c.len());
        if min_distance > cutoff {
            continue;
        }
        let dist = edit_distance(g, c);
        if dist < distancer && dist <= cutoff {
            distancer = dist;
            best = Some(cand);
        }
    }
    match best {
        // If the goal matches a candidate avoid suggesting replacing with itself.
        Some(_) if distancer == 0 => String::new(),
        Some(b) => format!("... Suggested alternative: '{b}'"),
        None => String::new(),
    }
}

/// `V3OptionParser::getSuggestion`: candidates are `extra` (pushed before
/// `finalize`, i.e. the `-Wno-`/`-Wwarn-` code spellings) followed by every
/// documented option, its `-fno-` form for `FOnOff` and its `-no` form for
/// `OnOff` (`V3OptionParser.cpp:232`).
pub fn get_suggestion(goal: &str, extra: &[String]) -> String {
    let mut cands: Vec<String> = extra.to_vec();
    for spec in sorted_table() {
        if spec.undocumented {
            continue;
        }
        cands.push(spec.name.to_string());
        if spec.kind == Kind::FOnOff {
            cands.push(format!("-fno-{}", &spec.name[2..]));
        }
        if spec.kind == Kind::OnOff {
            cands.push(format!("-no{}", spec.name));
        }
    }
    best_candidate_msg(goal, cands.iter().map(String::as_str))
}
