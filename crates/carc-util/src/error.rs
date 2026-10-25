// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Diagnostics: message composition, de-duplication, counting and exit behaviour.
//!
//! Ported from Verilator `V3Error.cpp` (`V3ErrorGuarded::msgPrefix` :73, `isError` :66,
//! `v3errorEnd` :113, `v3errorEndGuts` :133, `V3Error::stripMetaText` :273,
//! `V3Error::abortIfWarnings` :306) and `V3FileLine.cpp:398-431` (`FileLine::v3errorEnd`,
//! which prefixes `file:line:col: ` and appends the source context). Verilator keeps
//! this state in a mutex-guarded singleton; here it is the [`Diag`] instance.
//!
//! Not ported: waivers (`V3Control::waive`/`V3Waiver`), SARIF output, the `--debug`
//! tree dump on a fatal error and `warnContextParent()` (include chains). The
//! error-exit callback is likewise absent.

use std::collections::BTreeSet;

use crate::code::Code;
use crate::fileline::{FileLineId, FileLineTable};
use crate::stats::Stats;

/// Verilator: V3Error.h:673 `V3Error::WARN_MORE`.
pub const WARN_MORE: &str = "__WARNMORE__";
/// Verilator: V3Error.h:676 `V3Error::WARN_CONTEXT_BEGIN`.
pub const WARN_CONTEXT_BEGIN: &str = "__WARNBEGIN__";
/// Verilator: V3Error.h:679 `V3Error::WARN_CONTEXT_END`.
pub const WARN_CONTEXT_END: &str = "__WARNEND__";
/// Verilator: V3Error.h:683 `V3Error::warnAdditionalInfo()`.
pub const WARN_ADDITIONAL_INFO: &str = "__WARNADDITIONALINFO__";

/// Verilator: V3Error.h:`V3ErrorGuarded::MAX_ERRORS`.
pub const MAX_ERRORS: i32 = 50;

/// What the caller is reporting. When no [`Code`] is given the severity selects the
/// default `EC_*` code (`Error` -> `EC_ERROR`, `Fatal` -> `EC_FATAL`, `Info` ->
/// `EC_INFO`, `Warning` -> `USERWARN`). When a code is given the code alone decides
/// how the message prints (`%Warning-X`/`%Error-X`), as in Verilator.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Severity {
    Error,
    Warning,
    Info,
    Fatal,
}

/// One `lint_off`/`lint_on -rule R -file F -lines a-b` entry. Verilator: V3Control.cpp
/// `V3ControlIgnoresLine`; `min == max == 0` means every line.
#[derive(Debug, Clone)]
struct VltIgnore {
    code: Code,
    on: bool,
    file: String,
    min: u32,
    max: u32,
}

/// One `lint_off -rule R -file F -match M` waiver. Verilator: V3Control.cpp `WaiverSetting`.
#[derive(Debug, Clone)]
struct VltWaiver {
    code: Code,
    file: String,
    contents: String,
    msg: String,
}

/// Verilator: V3String.cpp `VString::wildmatch` (`*` and `?`).
pub fn wildmatch(s: &str, p: &str) -> bool {
    fn go(s: &[u8], p: &[u8]) -> bool {
        match p.first() {
            None => s.is_empty(),
            Some(b'*') => (0..=s.len()).any(|i| go(&s[i..], &p[1..])),
            Some(b'?') => !s.is_empty() && go(&s[1..], &p[1..]),
            Some(&c) => s.first() == Some(&c) && go(&s[1..], &p[1..]),
        }
    }
    go(s.as_bytes(), p.as_bytes())
}

fn vlt_file_matches(pat: &str, file: &str) -> bool {
    wildmatch(file, pat)
}

#[derive(Debug)]
enum Sink {
    Stderr,
    Buffer(String),
}

/// Diagnostic sink and counters (one per compilation).
#[derive(Debug)]
pub struct Diag {
    /// Locations referenced by [`FileLineId`]s passed to [`Diag::emit`].
    pub files: FileLineTable,
    /// Statistics; diagnostics add `Warnings, Suppressed X` here.
    pub stats: Stats,
    sink: Sink,
    version: String,
    tell_manual: bool,
    tell_internal: bool,
    messages: BTreeSet<String>,
    warn_count: i32,
    err_count: i32,
    pretend_error: Vec<bool>,
    described_each_warn: Vec<bool>,
    showed_suppressed: Vec<bool>,
    enabled: Vec<bool>,
    debug: i32,
    error_limit: i32,
    warn_fatal: bool,
    quiet_exit: bool,
    context: bool,
    fired_too_many: bool,
    exit_on_fatal: bool,
    fatal_exited: bool,
    vlt_ignores: Vec<VltIgnore>,
    vlt_waivers: Vec<VltWaiver>,
}

impl Diag {
    /// Diagnostics to stderr; a fatal message terminates the process with status 1.
    pub fn new() -> Self {
        Self::with_sink(Sink::Stderr, true)
    }

    /// Diagnostics captured in memory (see [`Diag::take_output`]); a fatal message sets
    /// [`Diag::has_fatal_exited`] instead of terminating the process.
    pub fn new_buffered() -> Self {
        Self::with_sink(Sink::Buffer(String::new()), false)
    }

    fn with_sink(sink: Sink, exit_on_fatal: bool) -> Self {
        let n = Code::COUNT;
        // Verilator: V3Error.cpp:`V3Error::init`; FileLine default msgEn: everything
        // enabled except the default-off codes.
        let mut d = Diag {
            files: FileLineTable::new(),
            stats: Stats::new(),
            sink,
            version: "5.053".to_owned(),
            tell_manual: false,
            tell_internal: false,
            messages: BTreeSet::new(),
            warn_count: 0,
            err_count: 0,
            pretend_error: vec![false; n],
            described_each_warn: vec![false; n],
            showed_suppressed: vec![false; n],
            enabled: vec![true; n],
            debug: 0,
            error_limit: MAX_ERRORS,
            warn_fatal: true,
            quiet_exit: false,
            context: true,
            fired_too_many: false,
            exit_on_fatal,
            fatal_exited: false,
            vlt_ignores: Vec::new(),
            vlt_waivers: Vec::new(),
        };
        for &c in Code::all() {
            d.pretend_error[c as usize] = c.pretend_error();
            d.enabled[c as usize] = !c.defaults_off();
        }
        d
    }

    // ---- options --------------------------------------------------------------------

    /// `PACKAGE_VERSION_NUMBER_STRING`, used in the `?v=` of hint URLs (default `5.053`).
    pub fn set_version_number(&mut self, v: &str) {
        self.version = v.to_owned();
    }
    /// `--debugi` default level (affects display of suppressed warnings).
    pub fn set_debug(&mut self, level: i32) {
        self.debug = level;
    }
    /// `--error-limit`; 0 disables.
    pub fn set_error_limit(&mut self, n: i32) {
        self.error_limit = n;
    }
    /// `--Wfuture`-style `warnFatal` (default true): warnings make [`Diag::abort_if_warnings`] exit.
    pub fn set_warn_fatal(&mut self, flag: bool) {
        self.warn_fatal = flag;
    }
    /// `--quiet-exit`: suppress the final "too many errors" message.
    pub fn set_quiet_exit(&mut self, flag: bool) {
        self.quiet_exit = flag;
    }
    /// `--context` / `--no-context` (default on).
    pub fn set_context(&mut self, flag: bool) {
        self.context = flag;
    }
    /// Enable or disable a warning (and the codes it delegates to), like `-Wno-X`/`-Wwarn-X`.
    pub fn set_warn_enabled(&mut self, code: Code, on: bool) {
        let enabled = &mut self.enabled;
        code.for_delegate_codes(|c| enabled[c as usize] = on);
    }
    /// `-Wall`: enable all lint warnings (`V3Options.cpp:1961` only turns on `I_LINT`).
    pub fn enable_wall(&mut self) {
        self.set_warn_enabled(Code::I_LINT, true);
    }
    pub fn warn_is_off(&self, code: Code) -> bool {
        !self.enabled[code as usize]
    }
    /// Present a warning as an error (`-Werror-X`).
    pub fn set_pretend_error(&mut self, code: Code, flag: bool) {
        let p = &mut self.pretend_error;
        code.for_delegate_codes(|c| p[c as usize] = flag);
    }
    pub fn pretend_error(&self, code: Code) -> bool {
        self.pretend_error[code as usize]
    }

    // ---- counts ---------------------------------------------------------------------

    pub fn error_count(&self) -> u32 {
        self.err_count as u32
    }
    pub fn warn_count(&self) -> u32 {
        self.warn_count as u32
    }
    /// Verilator: V3Error.h `isErrorOrWarn()`.
    pub fn is_error_or_warn(&self) -> bool {
        self.err_count != 0 || (self.warn_fatal && self.warn_count != 0)
    }
    /// True once a fatal message was emitted on a [`Diag::new_buffered`] instance.
    pub fn has_fatal_exited(&self) -> bool {
        self.fatal_exited
    }

    /// Captured output of a buffered instance (empty for stderr).
    pub fn take_output(&mut self) -> String {
        match &mut self.sink {
            Sink::Buffer(b) => std::mem::take(b),
            Sink::Stderr => String::new(),
        }
    }

    // ---- .vlt waivers ---------------------------------------------------------------

    /// `lint_off`/`lint_on` from a `.vlt`. Verilator: V3Control.cpp:925 `addIgnore`.
    /// `file == "*"` with no line range is the global form (`FileLine::globalWarnOff`).
    pub fn add_vlt_ignore(&mut self, code: Code, on: bool, file: &str, min: u32, max: u32) {
        if file == "*" {
            self.set_warn_enabled(code, on);
        } else {
            self.vlt_ignores.push(VltIgnore {
                code,
                on,
                file: file.to_owned(),
                min,
                max,
            });
        }
    }

    /// `lint_off -match`. Verilator: V3Control.cpp:933 `addIgnoreMatch` (a trailing `*` is
    /// implied on the message pattern).
    pub fn add_vlt_waiver(&mut self, code: Code, file: &str, contents: &str, msg: &str) {
        let mut m = msg.to_owned();
        if !m.ends_with('*') {
            m.push('*');
        }
        self.vlt_waivers.push(VltWaiver {
            code,
            file: file.to_owned(),
            contents: contents.to_owned(),
            msg: m,
        });
    }

    /// Verilator: V3Control.cpp `applyIgnores` + `waive` (:679). Hard errors never waive.
    fn vlt_waived(&self, code: Code, fl: FileLineId, msg: &str) -> bool {
        if code.hard_error() || fl == FileLineId::NONE {
            return false;
        }
        let file = self.files.filename(fl);
        let line = self.files.first_lineno(fl);
        let mut state: Option<bool> = None;
        for ig in &self.vlt_ignores {
            if code.is_under(ig.code)
                && vlt_file_matches(&ig.file, file)
                && (ig.min == 0 && ig.max == 0 || (ig.min <= line && line <= ig.max))
            {
                state = Some(ig.on);
            }
        }
        if state == Some(false) {
            return true;
        }
        self.vlt_waivers.iter().any(|w| {
            code.is_under(w.code)
                && vlt_file_matches(&w.file, file)
                && wildmatch(msg, &w.msg)
                && (w.contents.is_empty() || msg.contains(&w.contents))
        })
    }

    // ---- emission -------------------------------------------------------------------

    /// Report one diagnostic. Prints Verilator's format, e.g. `%Error: t.v:3:5: boom` or
    /// `%Warning-WIDTH: t.v:3:5: msg`, then the source context and the one-time hint lines.
    pub fn emit(&mut self, sev: Severity, code: Option<Code>, fl: FileLineId, msg: &str) {
        self.emit_ex(sev, code, fl, msg, "", false);
    }

    /// [`Diag::emit`] with `extra` (appended on the line after the first, excluded from
    /// duplicate detection; Verilator uses it for `... note: In instance 't'`) and
    /// `no_context` (`warnContextNone()`: don't show source context).
    pub fn emit_ex(
        &mut self,
        sev: Severity,
        code: Option<Code>,
        fl: FileLineId,
        msg: &str,
        extra: &str,
        no_context: bool,
    ) {
        let code = code.unwrap_or(match sev {
            Severity::Error => Code::EC_ERROR,
            Severity::Fatal => Code::EC_FATAL,
            Severity::Info => Code::EC_INFO,
            Severity::Warning => Code::USERWARN,
        });
        // Verilator: V3FileLine.cpp:398 FileLine::v3errorEnd
        let located = self.files.last_lineno(fl) != 0;
        let mut nsstr = String::new();
        if located {
            nsstr += &format!(
                "{WARN_CONTEXT_BEGIN}{}: {WARN_CONTEXT_END}",
                self.files.ascii(fl)
            );
        }
        nsstr += msg;
        nsstr.push('\n');
        let mut extrass = String::new();
        if !extra.is_empty() {
            let width = self.files.ascii(fl).len();
            extrass = format!(
                "{WARN_CONTEXT_BEGIN}{}: {WARN_CONTEXT_END}{extra}",
                " ".repeat(width)
            );
        }
        let mut suppressed = false;
        if self.warn_is_off(code) {
            // Verilator: V3Error.cpp:suppressThisWarning
            self.stats
                .add_sum(format!("Warnings, Suppressed {}", code.ascii()), 1.0);
            suppressed = true;
        } else if self.vlt_waived(code, fl, msg) {
            self.stats
                .add_sum(format!("Warnings, Suppressed {}", code.ascii()), 1.0);
            suppressed = true;
        } else if !no_context && self.context {
            nsstr += &self
                .files
                .warn_context(fl, WARN_CONTEXT_BEGIN, WARN_CONTEXT_END);
        }
        self.v3error_end(code, suppressed, &nsstr, &extrass);
    }

    /// Verilator: V3Error.cpp:113 `v3errorEnd`.
    fn v3error_end(&mut self, code: Code, suppressed: bool, sstr: &str, extra: &str) {
        self.v3error_end_guts(code, suppressed, sstr, extra);
        if self.error_limit != 0 && self.err_count >= self.error_limit && !self.fired_too_many {
            self.fired_too_many = true;
            let text = format!(
                "Exiting due to too many errors encountered; --error-limit={}\n",
                self.err_count
            );
            self.v3error_end(Code::EC_FATALMANY, false, &text, "");
        }
    }

    /// Verilator: V3Error.cpp:66 `isError`.
    fn is_error(&self, code: Code, supp: bool) -> bool {
        if code.hard_error() {
            return true;
        }
        if supp {
            return false;
        }
        if code.severity_info() {
            return false;
        }
        self.pretend_error[code as usize]
    }

    /// Verilator: V3Error.cpp:73 `msgPrefix`.
    fn msg_prefix(&self, code: Code, supp: bool) -> String {
        if supp {
            return format!("-arning-suppressed-{}: ", code.ascii());
        }
        if code.severity_info() {
            return "-Info: ".to_owned();
        }
        match code {
            Code::EC_FATAL | Code::EC_FATALMANY | Code::EC_ERROR => return "%Error: ".to_owned(),
            Code::EC_FATALSRC => return "%Error: Internal Error: ".to_owned(),
            _ => {}
        }
        if self.is_error(code, supp) {
            return format!("%Error-{}: ", code.ascii());
        }
        format!("%Warning-{}: ", code.ascii())
    }

    fn write_out(&mut self, text: &str) {
        match &mut self.sink {
            Sink::Stderr => eprint!("{text}"),
            Sink::Buffer(b) => b.push_str(text),
        }
    }

    /// Verilator: V3Error.cpp:`vlAbortOrExit`.
    fn vl_abort_or_exit(&mut self) {
        if self.exit_on_fatal {
            std::process::exit(1);
        }
        self.fatal_exited = true;
    }

    /// Verilator: V3Error.cpp:133 `v3errorEndGuts`.
    fn v3error_end_guts(&mut self, code: Code, suppressed: bool, sstr: &str, extra: &str) {
        // Skip suppressed messages
        if suppressed {
            // On debug, show only non default-off warning to prevent pages of warnings
            if code.defaults_off() {
                return;
            }
            if self.debug < 3 || (self.debug < 9 && self.showed_suppressed[code as usize]) {
                return;
            }
            self.showed_suppressed[code as usize] = true;
        }
        let prefix = self.msg_prefix(code, suppressed);
        let mut msg = format!("{WARN_CONTEXT_BEGIN}{prefix}{WARN_CONTEXT_END}{sstr}");

        // If suppressed print only first line to reduce verbosity
        let mut first_line = msg.clone();
        if let Some(pos) = first_line.find('\n') {
            first_line.truncate(pos);
            first_line += "...";
        }
        if suppressed {
            msg = first_line.clone();
        }
        // Suppress duplicate messages
        if !self.messages.insert(first_line) {
            return;
        }

        let more_spaces = " ".repeat(prefix.len());
        msg = msg.replace(WARN_MORE, &more_spaces);

        let mut msg_additional = String::new();
        if let Some(pos) = msg.find(WARN_ADDITIONAL_INFO) {
            msg_additional = msg[pos + WARN_ADDITIONAL_INFO.len()..].to_owned();
            msg.truncate(pos);
        }
        msg.push('\n'); // Trailing newlines generally not put on messages so add
        if !extra.is_empty() && !suppressed {
            let mut extra_msg = extra.replace(WARN_MORE, &more_spaces);
            extra_msg = format!("{more_spaces}{extra_msg}\n");
            let pos = msg.find('\n').expect("newline just appended");
            msg.insert_str(pos + 1, &extra_msg);
        }
        // Output
        let mut text = String::new();
        if !(self.quiet_exit && code == Code::EC_FATALMANY) {
            text += &msg;
        }
        if suppressed || code.severity_info() {
            let out = strip_meta_text(&text, false);
            self.write_out(&out);
            return;
        }
        let an_error = self.is_error(code, suppressed);
        if code != Code::EC_FATALMANY // Not verbose on final too-many-errors error
            && !self.described_each_warn[code as usize]
        {
            self.described_each_warn[code as usize] = true;
            if code.is_named() {
                text += &format!(
                    "{more_spaces}... For {} description see {}\n",
                    if an_error { "error" } else { "warning" },
                    code.url(&self.version)
                );
            } else if self.err_count >= 1 && code.severity_fatal() && !self.tell_internal {
                self.tell_internal = true;
                text += &format!(
                    "{more_spaces}... This fatal error may be caused by the earlier error(s); resolve those first.\n"
                );
            } else if !self.tell_manual {
                self.tell_manual = true;
                text += &format!(
                    "{more_spaces}... See the manual at {} for more assistance.\n",
                    code.url(&self.version)
                );
            }
            if !self.pretend_error[code as usize] && !code.hard_error() {
                text += &format!(
                    "{more_spaces}... Use \"/* verilator lint_off {} */\" and lint_on around source to disable this message.\n",
                    code.ascii()
                );
                if code.dangerous() {
                    text += &format!(
                        "{more_spaces}*** See {} before disabling this,\n",
                        code.url(&self.version)
                    );
                    text +=
                        &format!("{more_spaces}else you may end up with different sim results.\n");
                }
            }
        }
        if !msg_additional.is_empty() {
            text += &msg_additional;
        }
        let out = strip_meta_text(&text, false);
        self.write_out(&out);

        if an_error {
            self.err_count += 1;
        } else {
            self.warn_count += 1;
        }
        if code.severity_fatal() {
            self.vl_abort_or_exit();
        }
    }

    // ---- exit -----------------------------------------------------------------------

    /// Verilator: V3Error.cpp:306 `V3Error::abortIfWarnings`. Emits the
    /// `%Error: Exiting due to N error(s)` line (and then exits) if there were errors,
    /// or warnings while `warnFatal` is set. Returns false when nothing was wrong.
    pub fn abort_if_warnings(&mut self) -> bool {
        if !self.is_error_or_warn() {
            return false;
        }
        let exwarn = self.warn_fatal && self.warn_count != 0;
        let text = if self.err_count != 0 && exwarn {
            format!(
                "Exiting due to {} error(s), {} warning(s)\n",
                self.err_count, self.warn_count
            )
        } else if self.err_count != 0 {
            format!("Exiting due to {} error(s)\n", self.err_count)
        } else {
            format!("Exiting due to {} warning(s)\n", self.warn_count)
        };
        self.emit(
            Severity::Fatal,
            Some(Code::EC_FATALMANY),
            FileLineId::NONE,
            text.trim_end_matches('\n'),
        );
        true
    }

    /// Verilator: V3Error.h `abortIfErrors()`: if any error was reported, print the
    /// final `Exiting due to` line and exit with status 1 (on a buffered [`Diag`] this
    /// instead sets [`Diag::has_fatal_exited`]). Returns whether it fired.
    pub fn exit_if_errors(&mut self) -> bool {
        if self.err_count != 0 {
            return self.abort_if_warnings();
        }
        false
    }
}

impl Default for Diag {
    fn default() -> Self {
        Self::new()
    }
}

/// Verilator: V3Error.cpp:273 `V3Error::stripMetaText`. Removes the `__WARN*` markers
/// (and, if `strip_context`, the text they bracket) and collapses double newlines.
pub fn strip_meta_text(text: &str, strip_context: bool) -> String {
    let b = text.as_bytes();
    let mut result = String::with_capacity(text.len());
    let mut in_begins: i32 = 0;
    let mut pos = 0;
    while pos < b.len() {
        let rest = &text[pos..];
        if rest.starts_with("__WARN") {
            if rest.starts_with("__WARNRELATED(") {
                while pos < b.len() && b[pos] != b')' {
                    pos += 1;
                }
                if pos < b.len() && b[pos] == b')' {
                    pos += 1;
                }
                continue;
            }
            if rest.starts_with(WARN_CONTEXT_BEGIN) {
                pos += WARN_CONTEXT_BEGIN.len();
                in_begins += 1;
                continue;
            }
            if rest.starts_with(WARN_CONTEXT_END) {
                pos += WARN_CONTEXT_END.len();
                in_begins -= 1;
                continue;
            }
        }
        // Copy one full char
        let ch = rest.chars().next().expect("pos is on a char boundary");
        if !strip_context || in_begins == 0 {
            // Remove double newlines
            if !(ch == '\n' && result.ends_with('\n')) {
                result.push(ch);
            }
        }
        pos += ch.len_utf8();
    }
    result
}
