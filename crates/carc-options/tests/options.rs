// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Tests for the Verilator-compatible command-line parser
//! (`V3Options::parseOptsList` / `V3OptionParser`).

use carc_options::options::Options;
use std::fs;
use std::path::PathBuf;

const FOOTER: &str = "        ... See the manual at https://verilator.org/verilator_doc.html?v=latest for more assistance.";

fn args(s: &str) -> Vec<String> {
    s.split_whitespace().map(str::to_string).collect()
}

fn parse(s: &str) -> Options {
    Options::parse(&args(s)).unwrap_or_else(|e| panic!("parse of {s:?} failed:\n{e}"))
}

fn parse_err(s: &str) -> String {
    match Options::parse(&args(s)) {
        Ok(_) => panic!("parse of {s:?} unexpectedly succeeded"),
        Err(e) => e,
    }
}

/// A scratch directory removed on drop.
struct Scratch(PathBuf);

impl Scratch {
    fn new(name: &str) -> Scratch {
        let mut p = std::env::temp_dir();
        p.push(format!("carc-options-test-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&p);
        fs::create_dir_all(&p).unwrap();
        Scratch(p)
    }
    fn path(&self, rel: &str) -> String {
        self.0.join(rel).to_str().unwrap().to_string()
    }
    fn write(&self, rel: &str, text: &str) -> String {
        let p = self.0.join(rel);
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(&p, text).unwrap();
        p.to_str().unwrap().to_string()
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn parses_binary_flow() {
    let o = parse("--binary -j 0 --top-module t t.v -Mdir obj");
    assert!(o.binary && o.build && o.exe && o.main);
    assert_eq!(o.timing, Some(true));
    assert_eq!(o.top_module, "t");
    assert_eq!(o.files, vec!["t.v".to_string()]);
    assert_eq!(o.mdir, "obj");
    assert!(o.build_jobs >= 1, "-j 0 means default parallelism");
    assert_eq!(o.verilate_jobs, o.build_jobs);
    assert!(o.incdir_fallbacks.contains(&"obj".to_string()));
}

#[test]
fn binary_keeps_explicit_timing() {
    let o = parse("--no-timing --binary t.v");
    assert_eq!(o.timing, Some(false));
    let o = parse("--binary t.v");
    assert_eq!(o.timing, Some(true));
    let o = parse("--cc t.v");
    assert_eq!(o.timing, None);
}

#[test]
fn defaults() {
    let o = parse("t.v");
    assert_eq!(o.mdir, "obj_dir");
    assert_eq!(o.x_assign, "fast");
    assert_eq!(o.x_initial, "unique");
    assert_eq!(o.threads, 1);
    assert_eq!(o.int("converge-limit"), 100);
    assert_eq!(o.int("replication-limit"), 8192);
    assert_eq!(o.int("max-num-width"), 65536);
    assert_eq!(o.int("func-recursion-depth"), 1000);
    assert_eq!(o.int("error-limit"), 50);
    assert_eq!(o.lib_exts, vec![".v".to_string(), ".sv".to_string()]);
    assert_eq!(o.work, "work");
    assert!(!o.cc && !o.lint_only && !o.trace);
    assert!(o.fopt("const") && o.fopt("table"));
}

#[test]
fn dash_forms_equivalent() {
    let a = parse("-Mdir obj -top-module t -cc -exe t.v");
    let b = parse("--Mdir obj --top-module t --cc --exe t.v");
    assert_eq!(a.mdir, b.mdir);
    assert_eq!(a.top_module, b.top_module);
    assert_eq!((a.cc, a.exe), (b.cc, b.exe));
    assert_eq!(a.files, b.files);
    assert_eq!(a.mdir, "obj");
    // `-top` is the short spelling of `--top-module`.
    assert_eq!(parse("--top t t.v").top_module, "t");
}

#[test]
fn on_off_forms() {
    let o = parse("--trace --no-trace --lint-only --notrace-structs");
    assert!(!o.trace);
    assert!(o.lint_only);
    assert!(!parse("--no-lint-only t.v").lint_only);
    assert!(parse("--stop-fail").flag("stop-fail"));
    assert!(!parse("--stop-fail --no-stop-fail").flag("stop-fail"));
    assert!(parse("--relative-includes").relative_includes);
}

#[test]
fn f_file_expansion() {
    let s = Scratch::new("f");
    let inner = s.write("inner.f", "-DINNER=1\n+incdir+inc_inner\n");
    let outer = s.write(
        "outer.f",
        &format!(
            "// line comment\n# hash comment\n/* block\n   comment */ -Mdir out\n-f {inner}\n  t.v // trailing\n\"quoted name.v\" -GW=3\n"
        ),
    );
    let o = parse(&format!("-f {outer} --cc"));
    assert!(o.cc);
    assert_eq!(o.mdir, "out");
    assert_eq!(o.defines, vec![("INNER".to_string(), "1".to_string())]);
    assert_eq!(o.incdirs, vec!["inc_inner".to_string()]);
    assert_eq!(
        o.files,
        vec!["t.v".to_string(), "quoted name.v".to_string()]
    );
    assert_eq!(o.params, vec![("W".to_string(), "3".to_string())]);
}

#[test]
fn f_comment_rules() {
    let s = Scratch::new("fc");
    // `//` only starts a comment after whitespace; `#` only at line start.
    let f = s.write("c.f", "a//b.v\nx#y.v\n  # gone\nz.v // gone\n");
    let o = parse(&format!("-f {f}"));
    assert_eq!(
        o.files,
        vec!["a//b.v".to_string(), "x#y.v".to_string(), "z.v".to_string()]
    );
}

#[test]
fn f_fargs_comment_wins() {
    let s = Scratch::new("fa");
    let f = s.write(
        "a.f",
        "ignored.v\n// verilator fargs --cc picked.v\nalso_ignored.v\n",
    );
    let o = parse(&format!("-f {f}"));
    assert!(o.cc);
    assert_eq!(o.files, vec!["picked.v".to_string()]);
}

#[test]
fn f_unterminated_comment_and_missing_file() {
    let s = Scratch::new("fe");
    let f = s.write("u.f", "t.v /* never closed\n");
    let e = parse_err(&format!("-f {f}"));
    assert!(
        e.starts_with("%Error: Unterminated /* comment inside -f file.\n"),
        "{e}"
    );
    assert!(e.contains(FOOTER));
    assert!(e.ends_with("%Error: Exiting due to 1 error(s)"), "{e}");

    let e = parse_err("-f no_such_file_xyz.vc");
    assert!(
        e.starts_with("%Error: Cannot open -f command file: no_such_file_xyz.vc\n"),
        "{e}"
    );
}

#[test]
fn big_f_is_relative_to_file() {
    let s = Scratch::new("bigf");
    let sub = s.write(
        "sub/list.f",
        "inner.v -Isub_inc +incdir+a+b -v lib.v -y ydir\n",
    );
    let o = parse(&format!("-F {sub}"));
    let d = s.path("sub");
    assert_eq!(o.files, vec![format!("{d}/inner.v")]);
    assert_eq!(
        o.incdirs,
        vec![
            format!("{d}/sub_inc"),
            format!("{d}/a"),
            format!("{d}/b"),
            format!("{d}/ydir")
        ]
    );
    assert_eq!(o.libraries, vec![format!("{d}/lib.v")]);
    // Plain -f leaves relative names alone.
    let o = parse(&format!("-f {sub}"));
    assert_eq!(o.files, vec!["inner.v".to_string()]);
    // Absolute names are never rebased.
    let abs = s.write("sub/abs.f", "/abs/x.v\n");
    let o = parse(&format!("-F {abs}"));
    assert_eq!(o.files, vec!["/abs/x.v".to_string()]);
}

#[test]
fn env_substitution_in_file_names() {
    // CARGO_PKG_NAME is set by cargo for test runs.
    let o =
        parse("$CARGO_PKG_NAME/a.v ${CARGO_PKG_NAME}/b.v $(CARGO_PKG_NAME)/c.v $NO_SUCH_VAR_Q/d.v");
    assert_eq!(
        o.files,
        vec![
            "carc-options/a.v".to_string(),
            "carc-options/b.v".to_string(),
            "carc-options/c.v".to_string(),
            "$NO_SUCH_VAR_Q/d.v".to_string(),
        ]
    );
    let e = parse_err("${CARGO_PKG_NAME/a.v");
    assert!(
        e.starts_with(
            "%Error: Unmatched brackets in variable substitution in file: ${CARGO_PKG_NAME/a.v"
        ),
        "{e}"
    );
}

#[test]
fn defines_and_undefines() {
    let o = parse("-DA -DB=2 -D C=3 +define+X=1+Y+Z=a=b -UQ");
    assert_eq!(
        o.defines,
        vec![
            ("A".to_string(), "".to_string()),
            ("B".to_string(), "2".to_string()),
            ("X".to_string(), "1".to_string()),
            ("Y".to_string(), "".to_string()),
            ("Z".to_string(), "a=b".to_string()),
        ]
    );
    // `-D C=3` is `-D` with an empty partial value followed by the file `C=3`.
    assert!(o.files.contains(&"C=3".to_string()));
    assert_eq!(o.undefines, vec!["Q".to_string()]);
}

#[test]
fn include_dirs_and_library_options() {
    let o = parse(
        "-Iinc1 +incdir+inc2+inc3 -y ydir -v lib.v +libext+.vh+.svh -libmap m.map -work mylib",
    );
    assert_eq!(
        o.incdirs,
        vec![
            "inc1".to_string(),
            "inc2".to_string(),
            "inc3".to_string(),
            "ydir".to_string()
        ]
    );
    assert_eq!(o.libraries, vec!["lib.v".to_string()]);
    assert_eq!(
        o.lib_exts,
        vec![
            ".v".to_string(),
            ".sv".to_string(),
            ".vh".to_string(),
            ".svh".to_string()
        ]
    );
    assert_eq!(o.libmap_files, vec!["m.map".to_string()]);
    assert_eq!(o.work, "mylib");
}

#[test]
fn parameters() {
    let o = parse("-GC=3 -GA=1 -GB=2 -pvalue+D=4 -GA=9");
    // Later -G of the same name replaces the earlier one; Verilator keeps a
    // std::map, so the list is ordered by name.
    assert_eq!(
        o.params,
        vec![
            ("A".to_string(), "9".to_string()),
            ("B".to_string(), "2".to_string()),
            ("C".to_string(), "3".to_string()),
            ("D".to_string(), "4".to_string()),
        ]
    );
}

#[test]
fn classify_files_by_suffix() {
    let o = parse("a.v b.sv c.cpp d.cc e.c f.cxx g.a h.o i.so j.vlt k.txt");
    assert_eq!(o.files, vec!["a.v", "b.sv", "k.txt"]);
    assert_eq!(o.cpp_files, vec!["c.cpp", "d.cc", "e.c", "f.cxx"]);
    assert_eq!(o.ld_lib_files, vec!["g.a", "h.o", "i.so"]);
    assert_eq!(o.vlt_files, vec!["j.vlt"]);
}

#[test]
fn wno_codes() {
    let o = parse(
        "-Wno-WIDTH -Wno-UNUSED,DECLFILENAME -Wwarn-UNUSED --Wno-fatal -Wno-lint -Wno-style -Wno-context -Wall",
    );
    // -Wwarn-UNUSED undoes the earlier -Wno-UNUSED.
    assert_eq!(
        o.warn_off,
        vec!["WIDTH".to_string(), "DECLFILENAME".to_string()]
    );
    assert!(o.warn_on.contains(&"UNUSED".to_string()));
    assert!(!o.warn_fatal);
    assert!(!o.context);
    // -Wall turns lint back on after -Wno-lint, -Wno-style leaves style off.
    assert_eq!(o.lint_off, Some(false));
    assert_eq!(o.style_off, Some(true));
}

#[test]
fn werror_wfuture_wpedantic() {
    let o = parse("-Werror-WIDTH -Wfuture-FUTUREX -Wwarn-FUTUREX -Wpedantic");
    assert_eq!(o.werror, vec!["WIDTH".to_string()]);
    assert!(o.pedantic);
    assert!(o.futures.contains(&"FUTUREX".to_string()));
    // A -Wno- of a code registered via -Wfuture- is accepted.
    parse("-Wfuture-NEWCODE -Wno-NEWCODE");
    // Case-insensitive code names.
    assert_eq!(parse("-Wno-width").warn_off, vec!["WIDTH".to_string()]);
}

#[test]
fn unknown_warning_is_fatal() {
    let e = parse_err("-Wno-NOSUCHERRORASTHIS");
    assert_eq!(
        e,
        format!("%Error: Unknown warning specified: -Wno-NOSUCHERRORASTHIS\n{FOOTER}")
    );
    let e = parse_err("-Wwarn-NOSUCHERRORASTHIS");
    assert!(
        e.starts_with("%Error: Unknown warning specified: -Wwarn-NOSUCHERRORASTHIS\n"),
        "{e}"
    );
    let e = parse_err("-Werror-NOSUCHERRORASTHIS");
    assert!(
        e.starts_with("%Error: Unknown warning specified: -Werror-NOSUCHERRORASTHIS\n"),
        "{e}"
    );
    // Hard-error codes cannot be disabled with -Wno-, but -Wwarn-/-Werror- take them.
    let e = parse_err("-Wno-UNSUPPORTED");
    assert!(
        e.starts_with("%Error: Unknown warning specified: -Wno-UNSUPPORTED"),
        "{e}"
    );
    let o = parse("-Wwarn-UNSUPPORTED -Werror-UNSUPPORTED");
    assert!(o.warn_on.contains(&"UNSUPPORTED".to_string()));
    assert!(o.werror.contains(&"UNSUPPORTED".to_string()));
    // A near miss gets a suggestion.
    let e = parse_err("-Wno-WIDHT");
    assert!(
        e.starts_with(
            "%Error: Unknown warning specified: -Wno-WIDHT... Suggested alternative: '-Wno-WIDTH'\n"
        ),
        "{e}"
    );
}

#[test]
fn invalid_option_message() {
    let e = parse_err("--foo t.v");
    assert_eq!(e, format!("%Error: Invalid option: --foo\n{FOOTER}"));
    let e = parse_err("+invalid-plus");
    assert_eq!(
        e,
        format!("%Error: Invalid option: +invalid-plus\n{FOOTER}")
    );
    // Close to a real option: suggestion text, no separator.
    let e = parse_err("--ccc");
    assert!(
        e.starts_with("%Error: Invalid option: --ccc... Suggested alternative: '-cc'\n"),
        "{e}"
    );
    // Options removed from Verilator 5 give the same error.
    let e = parse_err("--xml-only");
    assert!(e.starts_with("%Error: Invalid option: --xml-only"), "{e}");
    // A value option with no value is not matched.
    let e = parse_err("--top-module");
    assert!(e.starts_with("%Error: Invalid option: --top-module"), "{e}");
}

#[test]
fn value_option_takes_dash_argument() {
    let o = parse("-o -weird-name t.v");
    assert_eq!(o.exe_name, "-weird-name");
}

#[test]
fn optimization_levels() {
    let o = parse("-O0");
    assert_eq!(o.opt_level, Some(0));
    assert!(!o.fopt("const") && !o.fopt("table") && !o.fopt("inline"));
    let o = parse("-O3");
    assert_eq!(o.opt_level, Some(3));
    assert!(o.fopt("const"));
    assert_eq!(o.int("inline-mult"), -1);
    let o = parse("-O0 -fconst");
    assert!(o.fopt("const") && !o.fopt("table"));
}

#[test]
fn f_options() {
    let o = parse("-fno-table -fno-case -fno-func-opt -fno-dfg-peephole-foo --fno-gate -fgate");
    assert!(!o.fopt("table"));
    assert!(!o.fopt("case-decoder") && !o.fopt("case-table") && !o.fopt("case-tree"));
    assert!(!o.fopt("func-opt-split-cat") && !o.fopt("func-opt-balance-cat"));
    assert!(o.dfg_peephole_disabled.contains("foo"));
    assert!(o.fopt("gate"));
    let o = parse("-fno-decompose -fslice-element-limit 10");
    assert!(!o.fopt("decompose-packed") && !o.fopt("decompose-unpacked"));
    assert_eq!(o.int("fslice-element-limit"), 10);
}

#[test]
fn fourstate_is_verilators_spelling_of_four_state() {
    assert!(parse("--fourstate t.v").flag("four-state"));
    assert!(parse("--four-state t.v").flag("four-state"));
    assert!(!parse("--fourstate --no-fourstate t.v").flag("four-state"));
    // LRM 6.3/6.8: four-state values are the default.
    assert!(parse("t.v").flag("four-state"));
}

/// Every default is the LRM's; `--verilator-compat` flips them all, an explicit option wins.
#[test]
fn lrm_defaults_and_verilator_compat() {
    // (flag, LRM default, with --verilator-compat)
    let table = [
        ("four-state", true, false),
        ("stop-fail", false, true),
        ("cover-actions", true, false),
        ("legacy-change-init", false, true),
        ("legacy-star-init", false, true),
        ("comb-nba-blocking", false, true),
        ("legacy-packed-inout", false, true),
        ("legacy-random-stream", false, true),
        ("dump-lrm", true, false),
        ("lrm-sysio", true, false),
        ("legacy-assertions", false, true),
        ("lrm-strict", true, false),
        ("lrm-strength", true, false),
    ];
    for (k, lrm, compat) in table {
        assert_eq!(parse("t.v").flag(k), lrm, "default of {k}");
        assert_eq!(
            parse("--verilator-compat t.v").flag(k),
            compat,
            "compat {k}"
        );
        // order of the options does not matter
        assert_eq!(
            parse("t.v --verilator-compat").flag(k),
            compat,
            "compat {k}"
        );
    }
    assert!(!parse("--two-state t.v").flag("four-state"));
    assert!(!parse("--four-state --two-state t.v").flag("four-state"));
    assert!(parse("--verilator-compat --four-state t.v").flag("four-state"));
    assert!(parse("--verilator-compat --stop-fail t.v").flag("stop-fail"));
    assert!(!parse("--verilator-compat --no-stop-fail t.v").flag("stop-fail"));
    assert!(parse("--stop-fail t.v").flag("stop-fail"));
    assert!(!parse("--verilator-compat --no-legacy-change-init t.v").flag("legacy-change-init"));
    assert!(parse("--legacy-change-init t.v").flag("legacy-change-init"));
    assert!(parse("--verilator-compat --cover-actions t.v").flag("cover-actions"));
    assert!(!parse("--no-fourstate t.v").flag("four-state"));
    // the switches of the later rows are implied too, and each can be set back on its own
    assert!(
        !parse("--verilator-compat --no-legacy-random-stream t.v").flag("legacy-random-stream")
    );
    assert!(parse("--legacy-random-stream t.v").flag("legacy-random-stream"));
    assert!(parse("--verilator-compat --dump-lrm t.v").flag("dump-lrm"));
    assert!(!parse("--no-dump-lrm t.v").flag("dump-lrm"));
    assert!(!parse("--verilator-compat --no-legacy-assertions t.v").flag("legacy-assertions"));
    assert!(parse("--legacy-assertions t.v").flag("legacy-assertions"));
    assert!(!parse("--no-lrm-strict t.v").flag("lrm-strict"));
    assert!(parse("--verilator-compat --lrm-strict t.v").flag("lrm-strict"));
}

#[test]
fn x_assign_and_x_initial() {
    let o = parse("--x-assign 0 --x-initial fast");
    assert_eq!((o.x_assign.as_str(), o.x_initial.as_str()), ("0", "fast"));
    let o = parse("--x-assign unique --x-initial 0 --x-initial-edge");
    assert_eq!((o.x_assign.as_str(), o.x_initial.as_str()), ("unique", "0"));
    assert!(o.flag("x-initial-edge"));
    let e = parse_err("--x-assign bad_one t.v");
    assert_eq!(
        e,
        format!(
            "%Error: Unknown setting for --x-assign: 'bad_one'\n        ... Suggest '0', '1', 'fast', or 'unique'\n{FOOTER}\n%Error: Exiting due to 1 error(s)"
        )
    );
    let e = parse_err("--x-initial 1");
    assert!(e.starts_with("%Error: Unknown setting for --x-initial: '1'\n        ... Suggest '0', 'fast', or 'unique'\n"), "{e}");
}

#[test]
fn errors_accumulate_with_one_footer() {
    let e = parse_err(
        "--output-split-cfuncs -1 --output-split-ctrace -1 --preproc-token-limit 0 --reloop-limit -1 --replication-limit -1",
    );
    assert_eq!(
        e,
        format!(
            "%Error: --output-split-cfuncs must be >= 0: -1\n{FOOTER}\n\
             %Error: --output-split-ctrace must be >= 0: -1\n\
             %Error: --preproc-token-limit must be > 0: 0\n\
             %Error: --reloop-limit must be >= 2: -1\n\
             %Error: --replication-limit must be >= 0: -1\n\
             %Error: Exiting due to 5 error(s)"
        )
    );
}

#[test]
fn validation_errors() {
    let e = parse_err("--compiler foo");
    assert!(e.starts_with("%Error: Unknown setting for --compiler: 'foo'\n        ... Suggest 'clang', 'gcc', or 'msvc'\n"), "{e}");
    let e = parse_err("--decorations foo");
    assert!(e.starts_with("%Error: Unknown setting for --decorations: 'foo'\n        ... Suggest 'none', 'medium', or 'node'\n"), "{e}");
    let e = parse_err("--threads-dpi foo");
    assert!(e.starts_with("%Error: Unknown setting for --threads-dpi: 'foo'\n        ... Suggest 'all', 'none', or 'pure'\n"), "{e}");
    let e = parse_err("--make foo");
    assert!(
        e.starts_with("%Error: Unknown --make system specified: 'foo'\n"),
        "{e}"
    );
    let e = parse_err("--prefix 1bad-name");
    assert!(
        e.starts_with("%Error: --prefix argument must be a legal C++ identifier: '1bad-name'\n"),
        "{e}"
    );
    // Digits are identifier characters to Verilator, only punctuation fails.
    assert_eq!(parse("--prefix V1ok --mod-prefix M_2 t.v").prefix, "V1ok");
    let e = parse_err("--build-jobs -3");
    assert!(
        e.starts_with(
            "%Error: --build-jobs requires a non-negative integer, but '-3' was passed\n"
        ),
        "{e}"
    );
    let e = parse_err("--coverage-max-bins 0");
    assert!(e.starts_with("%Error: --coverage-max-bins requires an integer from 1 to 4294967295, but '0' was passed\n"), "{e}");
    let e = parse_err("--pins-bv 70");
    assert!(
        e.starts_with("%Error: --pins-bv maximum is 65: 70\n"),
        "{e}"
    );
    let e = parse_err("--language 1-2-3-4");
    assert!(
        e.starts_with("%Error: Unknown language specified: 1-2-3-4\n"),
        "{e}"
    );
    let e = parse_err("--output-groups -2");
    assert!(
        e.starts_with("%Error: --output-groups must be >= -1: -2\n"),
        "{e}"
    );
}

#[test]
fn fatal_validation() {
    let e = parse_err("--threads -1");
    assert_eq!(e, format!("%Error: --threads must be >= 0: -1\n{FOOTER}"));
    let e = parse_err("--hierarchical-threads -1");
    assert!(
        e.starts_with("%Error: --hierarchical-threads must be >= 0: -1\n"),
        "{e}"
    );
    let e = parse_err("--threads-max-mtasks 0");
    assert!(
        e.starts_with("%Error: --threads-max-mtasks must be >= 1: 0\n"),
        "{e}"
    );
    let e = parse_err("--fslice-element-limit -1");
    assert!(
        e.starts_with("%Error: --fslice-element-limit must be >= 0: -1\n"),
        "{e}"
    );
    // A fatal error after an earlier error does not repeat the footer or add a count.
    let e = parse_err("--reloop-limit 0 --threads -1");
    assert_eq!(
        e,
        format!(
            "%Error: --reloop-limit must be >= 2: 0\n{FOOTER}\n%Error: --threads must be >= 0: -1"
        )
    );
}

#[test]
fn language_options() {
    assert_eq!(parse("t.v").default_language, "1800-2023");
    assert_eq!(
        parse("--language 1364-2001 t.v").default_language,
        "1364-2001"
    );
    assert_eq!(
        parse("--default-language 1800-2005").default_language,
        "1800-2005"
    );
    assert_eq!(parse("-sv").default_language, "1800-2023");
    let o = parse("+systemverilogext+.svh+.sv2 +verilog2001ext+.v01 +1364-1995ext+.old");
    assert_eq!(
        o.lang_exts,
        vec![
            (".svh".to_string(), "1800-2017".to_string()),
            (".sv2".to_string(), "1800-2017".to_string()),
            (".v01".to_string(), "1364-2001".to_string()),
            (".old".to_string(), "1364-1995".to_string()),
        ]
    );
}

#[test]
fn threads_and_jobs() {
    assert_eq!(parse("--threads 4").threads, 4);
    assert_eq!(parse("-j 3 t.v").build_jobs, 3);
    let o = parse("-j 3");
    assert_eq!((o.build_jobs, o.verilate_jobs, o.output_groups), (3, 3, 3));
    // `-j` with no numeric argument consumes only itself.
    let o = parse("-j t.v");
    assert_eq!(o.files, vec!["t.v".to_string()]);
    assert_eq!(o.build_jobs, 0);
    // Explicit --build-jobs wins over a later -j.
    let o = parse("--build-jobs 5 -j 2");
    assert_eq!((o.build_jobs, o.verilate_jobs), (5, 2));
    // Defaults after parse.
    let o = parse("t.v");
    assert_eq!((o.build_jobs, o.verilate_jobs, o.output_groups), (1, 1, 0));
}

#[test]
fn deprecated_options_warn() {
    let o = parse(
        "--trace-fst-thread --trace-threads 2 --order-clock-delay --clk foo --no-clk bar -fno-dfg-pre-inline -fno-dfg-post-inline -fno-dfg-scoped -fno-dfg-break-cycles -fno-lift-expr -fno-merge-const-pool -fno-var-split --assert-unroll-limit 1024",
    );
    let w: Vec<&str> = o.warnings.iter().map(String::as_str).collect();
    assert_eq!(
        w,
        vec![
            "%Warning-DEPRECATED: Option '--trace-fst-thread' is deprecated and has no effect.",
            "%Warning-DEPRECATED: Option '--trace-threads' is deprecated and has no effect.",
            "%Warning-DEPRECATED: Option order-clock-delay is deprecated and has no effect.",
            "%Warning-DEPRECATED: Option '--clk' is deprecated and has no effect.",
            "%Warning-DEPRECATED: Option '--no-clk' is deprecated and has no effect.",
            "%Warning-DEPRECATED: Option '-fno-dfg-pre-inline' is deprecated and has no effect",
            "%Warning-DEPRECATED: Option '-fno-dfg-post-inline' is deprecated and has no effect",
            "%Warning-DEPRECATED: Option '-fno-dfg-scoped' is deprecated, use '-fno-dfg' instead.",
            "%Warning-DEPRECATED: Option '-fno-dfg-break-cycles' is deprecated and has no effect",
            "%Warning-DEPRECATED: Option '-fno-lift-expr' is deprecated and has no effect",
            "%Warning-DEPRECATED: Option '-fno-merge-const-pool' is deprecated and has no effect",
            "%Warning-DEPRECATED: Option '-fno-var-split' is deprecated and has no effect",
            "%Warning-DEPRECATED: Option '--assert-unroll-limit' is deprecated and has no effect.",
        ]
    );
    let o = parse("--no-threads");
    assert_eq!(o.threads, 1);
    assert_eq!(
        o.warnings,
        vec!["%Warning-DEPRECATED: Option --no-threads is deprecated, use '--threads 1' instead"]
    );
    let o = parse("--threads 0");
    assert_eq!(o.threads, 1);
    assert_eq!(
        o.warnings,
        vec!["%Warning-DEPRECATED: Option --threads 0 is deprecated, use '--threads 1' instead"]
    );
}

#[test]
fn output_mode_options() {
    let o = parse(
        "--sc --prefix Vtop --mod-prefix Mod --l2-name vv -o prog --pins-uint8 --pins64 --dpi-hdr-only",
    );
    assert!(o.sc && !o.cc);
    assert_eq!((o.prefix.as_str(), o.mod_prefix.as_str()), ("Vtop", "Mod"));
    assert_eq!(o.l2_name, "vv");
    assert_eq!(o.exe_name, "prog");
    assert!(o.flag("pins-uint8") && o.flag("dpi-hdr-only"));
    assert_eq!(o.int("pins-bv"), 65);
    // --cc after --sc flips back.
    let o = parse("--sc --cc");
    assert!(o.cc && !o.sc);
    let o = parse("--assert");
    assert!(o.flag("assert") && o.flag("assert-case"));
    let o = parse("--quiet-exit --lint-only -Wall --error-limit 7 --converge-limit 9 --timing");
    assert!(o.flag("quiet-exit") && o.lint_only);
    assert_eq!(o.int("error-limit"), 7);
    assert_eq!(o.int("converge-limit"), 9);
    assert_eq!(o.timing, Some(true));
}

#[test]
fn passthrough_flags() {
    let o = parse("-CFLAGS -O2 -CFLAGS -DX=1 -LDFLAGS -lm --cc t.v");
    assert_eq!(
        o.cflags_passthrough,
        vec!["-O2".to_string(), "-DX=1".to_string()]
    );
    assert_eq!(o.ldflags, vec!["-lm".to_string()]);
}

#[test]
fn port_later_options_are_accepted() {
    let o = parse(
        "--trace-fst --trace-depth 3 --coverage --coverage-line --hierarchical \
         --json-only --public --public-flat-rw -MMD -MP --x-initial-edge \
         --debug --debugi 5 --dump-tree --dumpi-graph 3 --stats --vpi -debugi-V3Width 3 \
         --gdb --rr --valgrind +librescan +notimingchecks -FI inc.vh t.v",
    );
    assert!(o.trace_enabled_fst);
    assert_eq!(o.int("trace-depth"), 3);
    assert!(o.flag("coverage") && o.flag("coverage-line") && o.hierarchical);
    assert_eq!(o.files, vec!["t.v".to_string()]);
    assert_eq!(o.force_incs, vec!["inc.vh".to_string()]);
    // --public warns UNOPTPUBLIC.
    assert!(o.warnings.iter().any(|w| w.starts_with("%Warning-UNOPTPUBLIC: Option '--public' prevents optimization")));
}

#[test]
fn future_options() {
    let o = parse("-future0 ignored0 -future1 ignored1");
    assert!(o.future0s.contains(&"ignored0".to_string()));
    // The option itself must be consumed once registered.
    let o2 = parse("-future0 newopt --newopt t.v");
    assert_eq!(o2.files, vec!["t.v".to_string()]);
    drop(o);
    let o3 = parse("-future1 newval --newval 7 t.v");
    assert_eq!(o3.files, vec!["t.v".to_string()]);
}

#[test]
fn early_exit_options() {
    let o = parse("--version");
    assert_eq!(
        o.early_exit.as_deref(),
        Some("Carcilator 0.1.0 (Verilator-compatible 5.053)\n")
    );
    assert!(parse("-V").early_exit.is_some());
    assert_eq!(
        parse("--get-supported COROUTINES").early_exit.as_deref(),
        Some("1\n")
    );
    assert_eq!(
        parse("--get-supported NOSUCH").early_exit.as_deref(),
        Some("\n")
    );
    assert_eq!(
        parse("--getenv CARGO_PKG_NAME").early_exit.as_deref(),
        Some("carc-options\n")
    );
    // Parsing stops at the early exit: later bad options are never seen.
    assert!(Options::parse(&args("--version --bogus")).is_ok());
}

#[test]
fn timescale_and_misc_values() {
    let o = parse("--timescale 1ns/1ps --timescale-override 1us/1ns --top-module-encoded x");
    assert_eq!(o.timescale, "1ns/1ps");
    assert_eq!(o.timescale_override, "1us/1ns");
    let o = parse(
        "--unused-regexp *unused* --max-num-width 128 --func-recursion-depth 9 --if-depth 4 --replication-limit 10",
    );
    assert_eq!(o.unused_regexp, "*unused*");
    assert_eq!(o.int("max-num-width"), 128);
    assert_eq!(o.int("func-recursion-depth"), 9);
    assert_eq!(o.int("if-depth"), 4);
    assert_eq!(o.int("replication-limit"), 10);
    let o = parse("--bbox-sys --bbox-unsup --no-std --public-depth 2 --private");
    assert!(o.flag("bbox-sys") && o.flag("bbox-unsup"));
    assert!(!o.flag("std-package") && !o.flag("std-waiver"));
}

#[test]
fn option_table_is_sorted_and_unique() {
    let names = carc_options::optparse::option_names();
    let mut sorted = names.clone();
    sorted.sort();
    sorted.dedup();
    assert_eq!(
        names, sorted,
        "table must be strictly sorted without duplicates"
    );
    assert!(names.len() >= 300);
}

// V3Options::notify (V3Options.cpp:947-1085): cross-option errors, checked against the
// reference Verilator's text (reference output captured with `verilator --lint-only ...`).
#[test]
fn notify_backend_modes_are_exclusive() {
    let e = parse_err("--lint-only --build --json-only a.v");
    assert!(
        e.contains(
            "%Error: The following cannot be used together: --build, --lint-only, --json-only. Suggest see manual"
        ),
        "{e}"
    );
    assert!(e.ends_with("%Error: Exiting due to 1 error(s)"), "{e}");
    let e = parse_err("--lint-only --binary a.v");
    assert!(
        e.contains("--binary, --lint-only. Suggest see manual"),
        "{e}"
    );
    let e = parse_err("-E --lint-only a.v");
    assert!(e.contains("-E, --lint-only. Suggest see manual"), "{e}");
    parse("--lint-only a.v");
    parse("--binary a.v");
}

#[test]
fn notify_trace_and_savable() {
    let e = parse_err("--lint-only --trace-vcd --trace-fst a.v");
    assert!(
        e.contains("%Error: Only one of --trace-fst, --trace-saif or --trace--vcd may be used"),
        "{e}"
    );
    // --lint-only turns --timing on by default, which --savable rejects.
    let e = parse_err("--lint-only --savable --coverage a.v");
    assert!(e.contains("%Error: Unsupported: --coverage and --savable not supported together"));
    assert!(e.contains("%Error: Unsupported: --timing and --savable not supported together"));
    assert!(e.ends_with("Exiting due to 2 error(s)"), "{e}");
    parse("--lint-only --no-timing --savable a.v");
    parse("--cc --savable a.v");
}

#[test]
fn protect_ids_with_public_is_unsupported() {
    // V3Options.cpp:1017-1034: the error, then one INSECURE warning per exposing option.
    let e = Options::parse(&[
        "--protect-ids".into(),
        "--trace".into(),
        "--public".into(),
        "--vpi".into(),
        "t.v".into(),
    ])
    .unwrap_err();
    assert!(
        e.starts_with("%Error-UNSUPPORTED: Unsupported: Using --protect-ids with --public"),
        "{e}"
    );
    assert!(
        e.contains("with --trace may expose") && e.contains("with --vpi may expose"),
        "{e}"
    );
    assert!(e.ends_with("Exiting due to 1 error(s)"), "{e}");
    // -Wno-UNOPTPUBLIC given earlier silences that warning.
    let o = parse("-Wno-UNOPTPUBLIC --public t.v");
    assert!(o.warnings.is_empty(), "{:?}", o.warnings);
}
