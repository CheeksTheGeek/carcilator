// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Diagnostics format tests. Expected texts follow Verilator's own regression
//! outputs (`test_regress/t/t_alias_hier_ref_bad.out`, `t_array_list_bad.out`).

use carc_util::{Code, Diag, Severity};
use std::process::Command;

const MANUAL: &str = "        ... See the manual at https://verilator.org/verilator_doc.html?v=5.053 for more assistance.\n";

fn diag_at(file: &str, line: u32, col: u32) -> (Diag, carc_util::FileLineId) {
    let mut d = Diag::new_buffered();
    let fl = d.files.intern(file, line, col, line, col);
    (d, fl)
}

#[test]
fn emit_error_format() {
    let (mut d, fl) = diag_at("t.v", 3, 5);
    d.emit(Severity::Error, None, fl, "boom");
    // The first plain %Error carries Verilator's one-time manual hint (V3Error.cpp:224).
    assert_eq!(d.take_output(), format!("%Error: t.v:3:5: boom\n{MANUAL}"));
    // ... and only the first.
    let fl2 = d.files.intern("t.v", 4, 1, 4, 1);
    d.emit(Severity::Error, None, fl2, "again");
    assert_eq!(d.take_output(), "%Error: t.v:4:1: again\n");
}

#[test]
fn emit_warning_format() {
    let (mut d, fl) = diag_at("t.v", 3, 5);
    d.emit(Severity::Warning, Some(Code::WIDTHTRUNC), fl, "msg");
    let hints = "                     ... For warning description see https://verilator.org/warn/WIDTHTRUNC?v=5.053\n                     ... Use \"/* verilator lint_off WIDTHTRUNC */\" and lint_on around source to disable this message.\n";
    assert_eq!(
        d.take_output(),
        format!("%Warning-WIDTHTRUNC: t.v:3:5: msg\n{hints}")
    );
    assert_eq!((d.warn_count(), d.error_count()), (1, 0));
    // Hints are given once per code.
    let fl2 = d.files.intern("t.v", 9, 2, 9, 2);
    d.emit(Severity::Warning, Some(Code::WIDTHTRUNC), fl2, "msg2");
    assert_eq!(d.take_output(), "%Warning-WIDTHTRUNC: t.v:9:2: msg2\n");
}

#[test]
fn pretend_error_codes_print_as_errors_without_lint_hint() {
    let (mut d, fl) = diag_at("t.v", 1, 1);
    d.emit(Severity::Error, Some(Code::PINNOTFOUND), fl, "no pin");
    assert_eq!(
        d.take_output(),
        "%Error-PINNOTFOUND: t.v:1:1: no pin\n                    ... For error description see https://verilator.org/warn/PINNOTFOUND?v=5.053\n"
    );
    assert_eq!((d.warn_count(), d.error_count()), (0, 1));
}

#[test]
fn werror_makes_a_warning_an_error() {
    let (mut d, fl) = diag_at("t.v", 1, 1);
    d.set_pretend_error(Code::WIDTH, true);
    d.emit(Severity::Warning, Some(Code::WIDTHEXPAND), fl, "x");
    assert!(
        d.take_output()
            .starts_with("%Error-WIDTHEXPAND: t.v:1:1: x\n")
    );
    assert_eq!(d.error_count(), 1);
}

#[test]
fn dangerous_warning_gets_extra_hint() {
    let (mut d, fl) = diag_at("t.v", 1, 1);
    d.emit(Severity::Warning, Some(Code::COMBDLY), fl, "x");
    let out = d.take_output();
    assert!(out.ends_with(
        "                  *** See https://verilator.org/warn/COMBDLY?v=5.053 before disabling this,\n                  else you may end up with different sim results.\n"
    ), "{out}");
}

#[test]
fn error_count_and_exit_code() {
    let (mut d, fl) = diag_at("t.v", 3, 5);
    assert!(!d.exit_if_errors());
    assert_eq!(d.error_count(), 0);
    d.emit(Severity::Error, None, fl, "boom");
    d.emit(Severity::Error, None, fl, "boom2");
    assert_eq!(d.error_count(), 2);
    d.take_output();
    assert!(d.exit_if_errors());
    assert!(d.has_fatal_exited());
    assert_eq!(d.take_output(), "%Error: Exiting due to 2 error(s)\n");
    // The final line is a fatal message, so it counts as an error too.
    assert_eq!(d.error_count(), 3);
}

#[test]
fn warnings_only_exit_status_follows_warn_fatal() {
    let (mut d, fl) = diag_at("t.v", 1, 1);
    d.emit(Severity::Warning, Some(Code::WIDTHTRUNC), fl, "x");
    d.take_output();
    // abortIfErrors() ignores warnings ...
    assert!(!d.exit_if_errors());
    // ... abortIfWarnings() (what Verilator calls after elaboration) does not.
    assert!(d.abort_if_warnings());
    assert_eq!(d.take_output(), "%Error: Exiting due to 1 warning(s)\n");

    let (mut d, fl) = diag_at("t.v", 1, 1);
    d.set_warn_fatal(false);
    d.emit(Severity::Warning, Some(Code::WIDTHTRUNC), fl, "x");
    assert!(!d.abort_if_warnings());
}

#[test]
fn errors_and_warnings_final_line() {
    let (mut d, fl) = diag_at("t.v", 1, 1);
    d.emit(Severity::Error, None, fl, "e");
    d.emit(Severity::Warning, Some(Code::WIDTHTRUNC), fl, "w");
    d.take_output();
    assert!(d.abort_if_warnings());
    assert_eq!(
        d.take_output(),
        "%Error: Exiting due to 1 error(s), 1 warning(s)\n"
    );
}

/// Re-executes this test binary: the child really calls `process::exit`.
#[test]
fn exit_if_errors_exits_process_with_1() {
    if std::env::var_os("CARC_UTIL_EXIT_CHILD").is_some() {
        let mut d = Diag::new();
        let fl = d.files.intern("t.v", 3, 5, 3, 5);
        d.emit(Severity::Error, None, fl, "boom");
        d.exit_if_errors();
        std::process::exit(77); // not reached
    }
    let out = Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "exit_if_errors_exits_process_with_1",
            "--nocapture",
            "--test-threads=1",
        ])
        .env("CARC_UTIL_EXIT_CHILD", "1")
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(1));
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(err.contains("%Error: t.v:3:5: boom\n"), "{err}");
    assert!(
        err.ends_with("%Error: Exiting due to 1 error(s)\n"),
        "{err}"
    );
}

#[test]
fn source_context_and_extra_lines() {
    let mut d = Diag::new_buffered();
    d.files
        .set_source("t.v", "module t;\n  assign b = a;\nendmodule\n");
    let fl = d.files.intern("t.v", 2, 12, 2, 13);
    d.emit_ex(
        Severity::Warning,
        Some(Code::WIDTHTRUNC),
        fl,
        "bad width",
        "... note: In instance 't'",
        false,
    );
    let text = d.take_output();
    let want = "\
%Warning-WIDTHTRUNC: t.v:2:12: bad width
                             : ... note: In instance 't'
    2 |   assign b = a;
      |            ^
";
    assert!(text.starts_with(want), "{text}");
}

#[test]
fn multi_column_context_uses_tildes() {
    let mut d = Diag::new_buffered();
    d.files.set_source("t.v", "  foo bar;\n");
    let fl = d.files.intern("t.v", 1, 3, 1, 6);
    d.emit(Severity::Error, None, fl, "x");
    let text = d.take_output();
    assert!(
        text.starts_with("%Error: t.v:1:3: x\n    1 |   foo bar;\n      |   ^~~\n"),
        "{text}"
    );
}

#[test]
fn warn_more_aligns_continuation_lines() {
    let (mut d, fl) = diag_at("t.v", 1, 1);
    d.emit(Severity::Error, None, fl, "first\n__WARNMORE__second");
    let out = d.take_output();
    assert!(
        out.starts_with("%Error: t.v:1:1: first\n        second\n"),
        "{out}"
    );
}

#[test]
fn duplicate_messages_are_dropped() {
    let (mut d, fl) = diag_at("t.v", 1, 1);
    d.emit(Severity::Error, None, fl, "same");
    d.emit(Severity::Error, None, fl, "same");
    assert_eq!(d.error_count(), 1);
}

#[test]
fn default_off_and_disabled_warnings_are_suppressed() {
    let (mut d, fl) = diag_at("t.v", 1, 1);
    // UNUSEDSIGNAL is a style warning: off unless -Wall.
    d.emit(Severity::Warning, Some(Code::UNUSEDSIGNAL), fl, "unused");
    assert_eq!(d.take_output(), "");
    assert_eq!((d.warn_count(), d.error_count()), (0, 0));
    d.stats.calculate();
    assert_eq!(
        d.stats.get_stat_sum("Warnings, Suppressed UNUSEDSIGNAL"),
        1.0
    );

    d.enable_wall();
    d.emit(Severity::Warning, Some(Code::UNUSEDSIGNAL), fl, "unused");
    assert!(
        d.take_output()
            .starts_with("%Warning-UNUSEDSIGNAL: t.v:1:1: unused\n")
    );

    // -Wno-WIDTH disables WIDTHTRUNC through the delegate.
    d.set_warn_enabled(Code::WIDTH, false);
    d.emit(Severity::Warning, Some(Code::WIDTHTRUNC), fl, "w");
    assert_eq!(d.take_output(), "");
    assert_eq!(d.warn_count(), 1);
}

#[test]
fn suppressed_warning_shows_first_line_at_debug_3() {
    let (mut d, fl) = diag_at("t.v", 1, 1);
    d.set_debug(3);
    d.set_warn_enabled(Code::WIDTHTRUNC, false);
    d.emit(
        Severity::Warning,
        Some(Code::WIDTHTRUNC),
        fl,
        "line one\nline two",
    );
    assert_eq!(
        d.take_output(),
        "-arning-suppressed-WIDTHTRUNC: t.v:1:1: line one...\n"
    );
}

#[test]
fn info_has_no_count_and_no_hints() {
    let (mut d, fl) = diag_at("t.v", 1, 1);
    d.emit(Severity::Info, None, fl, "fyi");
    assert_eq!(d.take_output(), "-Info: t.v:1:1: fyi\n");
    assert_eq!((d.warn_count(), d.error_count()), (0, 0));
}

#[test]
fn no_location_has_no_prefix() {
    let mut d = Diag::new_buffered();
    d.emit(Severity::Error, None, carc_util::FileLineId::NONE, "global");
    assert!(d.take_output().starts_with("%Error: global\n"));
}

#[test]
fn error_limit_is_fatal() {
    let mut d = Diag::new_buffered();
    d.set_error_limit(2);
    let a = d.files.intern("t.v", 1, 1, 1, 1);
    let b = d.files.intern("t.v", 2, 1, 2, 1);
    let c = d.files.intern("t.v", 3, 1, 3, 1);
    d.emit(Severity::Error, None, a, "a");
    assert!(!d.has_fatal_exited());
    d.emit(Severity::Error, None, b, "b");
    assert!(d.has_fatal_exited());
    let out = d.take_output();
    assert!(
        out.ends_with("%Error: Exiting due to too many errors encountered; --error-limit=2\n"),
        "{out}"
    );
    let _ = c;
}

#[test]
fn quiet_exit_hides_too_many_errors() {
    let mut d = Diag::new_buffered();
    d.set_error_limit(1);
    d.set_quiet_exit(true);
    let a = d.files.intern("t.v", 1, 1, 1, 1);
    d.emit(Severity::Error, None, a, "a");
    assert!(d.has_fatal_exited());
    assert!(!d.take_output().contains("too many"));
}

#[test]
fn fatal_and_internal_prefixes() {
    let mut d = Diag::new_buffered();
    d.emit(Severity::Fatal, None, carc_util::FileLineId::NONE, "dead");
    assert!(d.has_fatal_exited());
    assert!(d.take_output().starts_with("%Error: dead\n"));
    let mut d = Diag::new_buffered();
    d.emit(
        Severity::Fatal,
        Some(Code::EC_FATALSRC),
        carc_util::FileLineId::NONE,
        "bug",
    );
    assert!(d.take_output().starts_with("%Error: Internal Error: bug\n"));
}

#[test]
fn strip_meta_text_matches_verilator() {
    use carc_util::error::strip_meta_text;
    let t = "__WARNBEGIN__ctx__WARNEND__body\n\n__WARNRELATED(3)x\n";
    assert_eq!(strip_meta_text(t, false), "ctxbody\nx\n");
    assert_eq!(strip_meta_text(t, true), "body\nx\n");
}
