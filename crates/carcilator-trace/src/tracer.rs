//! Port of verilated_trace.h / verilated_trace_imp.h (Verilator 5.053 rev 1838b6ed0)
//!
//! The format-independent half of `VerilatedTrace` and `VerilatedTraceBuffer`: the
//! `$dumpvars` enable filter (`declCode`), the previous-value store with its
//! `full*`/`chg*` change detection, the first-dump-is-full rule and the time-unit
//! parsing.  Format specifics live behind [`Backend`].
//!
//! A traced model drives it with:
//!
//! 1. optional `set_time_unit` / `set_time_resolution` / `dumpvars`,
//! 2. `open`, then `push_prefix` / `declare` / `pop_prefix` (the init callbacks),
//! 3. `end_decls`,
//! 4. per time step `set_time(t)` followed by `change*` / `event` calls,
//! 5. `close`.

use std::collections::HashMap;
use std::io;

use crate::types::{Form, PrefixType, SigDecl};

/// Time scale information handed to a backend when the file is opened.
#[derive(Clone, Copy, Debug)]
pub struct TraceConfig {
    /// `m_timeRes` in seconds (verilated_trace.h:227).
    pub time_res: f64,
    /// `m_timeUnit` in seconds (verilated_trace.h:228).
    pub time_unit: f64,
}

/// An enumeration table (`declDTypeEnum`).  Only the FST backend records it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EnumDecl {
    pub dtype_enum: i32,
    pub name: String,
    pub min_val_bits: u32,
    /// `(item name, item value)`; values are strings of `0`/`1`.
    pub items: Vec<(String, String)>,
}

/// The format-specific half of a trace writer (`VerilatedVcd`, `VerilatedFst`, ...).
///
/// The `emit_*` methods mirror the duck-typed `emit*` functions of the C++ buffer
/// classes and are only called for enabled signals.
pub trait Backend {
    /// Called by `open` (header output).  `VerilatedVcd::open` etc.
    fn open(&mut self, cfg: &TraceConfig);
    /// Called after the last declaration (`traceInit` has finished); `next_code` is
    /// one past the highest code in use.
    fn end_decls(&mut self, next_code: u32);
    /// Current hierarchical prefix (`m_prefixStack.back().first`).
    fn prefix(&self) -> &str;
    /// `pushPrefix`; `left` and `right` are only used by FST.
    fn push_prefix(&mut self, name: &str, ty: PrefixType, left: i32, right: i32);
    fn pop_prefix(&mut self);
    /// `declDTypeEnum`; ignored by VCD and SAIF.
    fn declare_enum(&mut self, _e: &EnumDecl) {}
    /// A `decl*` call.  `hier` is `prefix() + name`; `enabled` is the `declCode` result.
    fn declare(&mut self, d: &SigDecl, hier: &str, enabled: bool);
    fn emit_time_change(&mut self, t: u64);
    fn emit_event(&mut self, code: u32);
    fn emit_bit(&mut self, code: u32, v: u8);
    fn emit_cdata(&mut self, code: u32, v: u8, bits: u32);
    fn emit_sdata(&mut self, code: u32, v: u16, bits: u32);
    fn emit_idata(&mut self, code: u32, v: u32, bits: u32);
    fn emit_qdata(&mut self, code: u32, v: u64, bits: u32);
    fn emit_wdata(&mut self, code: u32, words: &[u32], bits: u32);
    fn emit_double(&mut self, code: u32, v: f64);
    /// `preChangeDump()`: called before a change (not full) dump; `true` when the backend
    /// started a new file (rollover), which makes this step a full dump.
    fn pre_change_dump(&mut self) -> bool {
        false
    }
    /// `flush()`
    fn flush(&mut self);
    /// `close()`; returns the first I/O error that happened, if any.
    fn close(&mut self) -> io::Result<()>;
}

/// `timescaleToDouble` (verilated_trace_imp.h:36)
pub fn timescale_to_double(s: &str) -> f64 {
    let (mut value, rest) = strtod(s);
    // On error so we allow just "ns" to return 1e-9.
    if value == 0.0 && rest.len() == s.len() {
        value = 1.0;
    }
    let rest = rest.trim_start_matches(|c: char| c.is_ascii_whitespace());
    match rest.chars().next() {
        Some('s') => value *= 1e0,
        Some('m') => value *= 1e-3,
        Some('u') => value *= 1e-6,
        Some('n') => value *= 1e-9,
        Some('p') => value *= 1e-12,
        Some('f') => value *= 1e-15,
        Some('a') => value *= 1e-18,
        _ => {}
    }
    value
}

/// The decimal subset of C `strtod`: returns the value and the unparsed remainder
/// (the whole input if nothing could be parsed).
fn strtod(s: &str) -> (f64, &str) {
    let b = s.as_bytes();
    let mut i = 0;
    while i < b.len() && b[i].is_ascii_whitespace() {
        i += 1;
    }
    let start = i;
    if i < b.len() && (b[i] == b'+' || b[i] == b'-') {
        i += 1;
    }
    let digits_start = i;
    while i < b.len() && b[i].is_ascii_digit() {
        i += 1;
    }
    let mut ndigits = i - digits_start;
    if i < b.len() && b[i] == b'.' {
        let mut j = i + 1;
        while j < b.len() && b[j].is_ascii_digit() {
            j += 1;
        }
        ndigits += j - i - 1;
        if ndigits > 0 {
            i = j;
        }
    }
    if ndigits == 0 {
        return (0.0, s);
    }
    if i < b.len() && (b[i] == b'e' || b[i] == b'E') {
        let mut j = i + 1;
        if j < b.len() && (b[j] == b'+' || b[j] == b'-') {
            j += 1;
        }
        let e0 = j;
        while j < b.len() && b[j].is_ascii_digit() {
            j += 1;
        }
        if j > e0 {
            i = j;
        }
    }
    (s[start..i].parse::<f64>().unwrap_or(0.0), &s[i..])
}

/// `vl_timescaled_double(value, "%0.0f%s")` (verilated.cpp:3126), as `timeResStr()` uses.
pub fn timescaled_str(mut value: f64) -> String {
    let suffix;
    // clang-format off
    if value >= 1e0 {
        suffix = "s";
    } else if value >= 1e-3 {
        suffix = "ms";
        value *= 1e3;
    } else if value >= 1e-6 {
        suffix = "us";
        value *= 1e6;
    } else if value >= 1e-9 {
        suffix = "ns";
        value *= 1e9;
    } else if value >= 1e-12 {
        suffix = "ps";
        value *= 1e12;
    } else if value >= 1e-15 {
        suffix = "fs";
        value *= 1e15;
    } else if value >= 1e-18 {
        suffix = "as";
        value *= 1e18;
    } else {
        suffix = "s";
    }
    format!("{value:.0}{suffix}")
}

/// What the previous-value store needs to know about a code.
#[derive(Clone, Copy)]
struct CodeInfo {
    form: Form,
    bits: u32,
}

/// `VerilatedTrace` plus `VerilatedTraceBuffer` over a [`Backend`].
pub struct Tracer<B: Backend> {
    backend: B,
    // Configuration (verilated_trace.h:226-228).  The context defaults are 1ps / 1ps:
    // `Verilated::threadContextp()->timeprecisionString()` is picosecond until a
    // model configures it.
    time_res: f64,
    time_unit: f64,
    dumpvars: Vec<(i32, String)>,
    // Declaration state
    next_code: u32,
    num_signals: u32,
    max_bits: u32,
    enabled_vec: Vec<bool>,
    code_info: HashMap<u32, CodeInfo>,
    // Dump state
    oldval: Vec<u32>,
    enabled: Option<Vec<bool>>,
    const_dump: bool,
    full_dump: bool,
    step_full: bool,
    step_live: bool,
    did_some_dump: bool,
    time_last_dump: u64,
    opened: bool,
}

impl<B: Backend> Tracer<B> {
    pub fn new(backend: B) -> Tracer<B> {
        Tracer {
            backend,
            time_res: 1e-12,
            time_unit: 1e-12,
            dumpvars: Vec::new(),
            next_code: 1,
            num_signals: 0,
            max_bits: 0,
            enabled_vec: Vec::new(),
            code_info: HashMap::new(),
            oldval: Vec::new(),
            enabled: None,
            const_dump: true,
            full_dump: true,
            step_full: false,
            step_live: false,
            did_some_dump: false,
            time_last_dump: 0,
            opened: false,
        }
    }

    pub fn backend(&self) -> &B {
        &self.backend
    }

    pub fn into_backend(self) -> B {
        self.backend
    }

    /// `set_time_unit`
    pub fn set_time_unit(&mut self, unit: &str) {
        self.time_unit = timescale_to_double(unit);
    }

    /// `set_time_resolution`
    pub fn set_time_resolution(&mut self, unit: &str) {
        self.time_res = timescale_to_double(unit);
    }

    /// `timeResStr()`
    pub fn time_res_str(&self) -> String {
        timescaled_str(self.time_res)
    }

    /// `dumpvars(level, hier)` (verilated_trace_imp.h:276): level 0 clears the list
    /// (everything on), otherwise appends an item with `.` turned into a space.
    pub fn dumpvars(&mut self, level: i32, hier: &str) {
        if level == 0 {
            self.dumpvars.clear();
        } else {
            self.dumpvars.push((level, hier.replace('.', " ")));
        }
    }

    pub fn num_signals(&self) -> u32 {
        self.num_signals
    }

    pub fn max_bits(&self) -> u32 {
        self.max_bits
    }

    /// One past the highest trace code declared so far (`nextCode()` after `traceInit`).
    pub fn next_code(&self) -> u32 {
        self.next_code
    }

    /// Start the file and the declaration phase (`VerilatedXxx::open`).
    pub fn open(&mut self) {
        self.next_code = 1;
        self.num_signals = 0;
        self.max_bits = 0;
        self.enabled_vec.clear();
        self.code_info.clear();
        self.const_dump = true; // First dump must contain the const signals
        self.full_dump = true; // First dump must be full
        self.opened = true;
        let cfg = TraceConfig {
            time_res: self.time_res,
            time_unit: self.time_unit,
        };
        self.backend.open(&cfg);
    }

    pub fn push_prefix(&mut self, name: &str, ty: PrefixType) {
        self.backend.push_prefix(name, ty, 0, 0);
    }

    /// `pushPrefix` with the `left`/`right` bounds FST records for packed
    /// structs/unions (`left` = member count) and arrays (the bounds).
    pub fn push_prefix_lr(&mut self, name: &str, ty: PrefixType, left: i32, right: i32) {
        self.backend.push_prefix(name, ty, left, right);
    }

    pub fn pop_prefix(&mut self) {
        self.backend.pop_prefix();
    }

    pub fn declare_enum(&mut self, e: &EnumDecl) {
        self.backend.declare_enum(e);
    }

    /// A `decl*` call.  Returns whether the signal is enabled by `dumpvars`.
    pub fn declare(&mut self, d: &SigDecl) -> bool {
        let hier = format!("{}{}", self.backend.prefix(), d.name);
        let enabled = self.decl_code(d.code, &hier, d.bits());
        let span_end = d.code + d.code_span();
        if span_end > self.next_code {
            self.next_code = span_end;
        }
        self.code_info.entry(d.code).or_insert(CodeInfo {
            form: d.form,
            bits: d.bits(),
        });
        self.backend.declare(d, &hier, enabled);
        enabled
    }

    /// `declCode` (verilated_trace_imp.h:174)
    fn decl_code(&mut self, code: u32, decl_name: &str, bits: u32) -> bool {
        assert!(
            code != 0,
            "Internal: internal trace problem, code 0 is illegal"
        );
        // To keep it simple, this is O(enables * signals), but we expect few enables
        let mut enabled = self.dumpvars.is_empty();
        for (level, hier) in &self.dumpvars {
            let dv = hier.as_bytes();
            let np = decl_name.as_bytes();
            let mut k = 0;
            while k < dv.len() && k < np.len() && dv[k] == np[k] {
                k += 1;
            }
            if k < dv.len() {
                continue; // Didn't match dumpvar item
            }
            if k < np.len() && np[k] != b' ' {
                continue; // e.g. "t" isn't a match for "top"
            }
            let levels = np[k..].iter().filter(|&&c| c == b' ').count() as i32;
            if levels > *level {
                continue; // Too deep
            }
            // We only need to set first code word if it's a multicode signal
            // as that's all we'll check for later
            if self.enabled_vec.len() <= code as usize {
                self.enabled_vec.resize((code as usize + 1024) * 2, false);
            }
            self.enabled_vec[code as usize] = true;
            enabled = true;
            break;
        }
        self.num_signals += 1;
        self.max_bits = self.max_bits.max(bits);
        enabled
    }

    /// Finish the declaration phase (the tail of `traceInit`, verilated_trace_imp.h:149).
    pub fn end_decls(&mut self) {
        self.oldval = vec![0; self.next_code as usize];
        self.enabled = if self.enabled_vec.is_empty() {
            None // all on
        } else {
            let mut v = vec![false; self.next_code as usize + 1];
            for (code, slot) in v.iter_mut().enumerate().take(self.next_code as usize) {
                *slot = self.enabled_vec.get(code).copied().unwrap_or(false);
            }
            Some(v)
        };
        self.enabled_vec.clear();
        self.backend.end_decls(self.next_code);
    }

    /// Request that the next time step is a full dump (`fullDump(true)`).
    pub fn full_dump(&mut self) {
        self.full_dump = true;
    }

    /// Request that the next time step re-emits constants (`constDump(true)`).
    pub fn const_dump(&mut self) {
        self.const_dump = true;
    }

    pub fn is_const_dump_pending(&self) -> bool {
        self.const_dump
    }

    /// Begin a time step (`dump(timeui)`, verilated_trace_imp.h:324).  Returns false
    /// (and ignores the step, including its changes) if time did not advance.
    /// The first step after `open` is a full dump: every `change*` call emits.
    pub fn set_time(&mut self, t: u64) -> bool {
        if self.did_some_dump && t <= self.time_last_dump {
            self.step_live = false;
            return false;
        }
        self.time_last_dump = t;
        self.did_some_dump = true;
        self.step_live = true;
        // `preFullDump` / `preChangeDump`: a rollover to the next file (`openNextImp`) asks for
        // a full dump, and this same step then runs as one (verilated_trace_imp.h:341-356).
        if !self.full_dump && self.backend.pre_change_dump() {
            self.full_dump = true;
            self.const_dump = true;
        }
        self.step_full = self.full_dump;
        self.full_dump = false;
        self.const_dump = false;
        self.backend.emit_time_change(t);
        true
    }

    fn is_enabled(&self, code: u32) -> bool {
        match &self.enabled {
            None => true,
            Some(v) => v.get(code as usize).copied().unwrap_or(false),
        }
    }

    /// `chgBit`/`chgCData`/`chgSData`/`chgIData`/`chgQData`/`chgWData` (and the `full*`
    /// versions during a full dump).  `words` holds the value as little-endian 32-bit
    /// words, already masked to the signal width.  For doubles use [`Self::change_double`].
    pub fn change(&mut self, code: u32, words: &[u32]) {
        if !self.step_live {
            return;
        }
        let info = *self
            .code_info
            .get(&code)
            .expect("change() on an undeclared code");
        let full = self.step_full;
        let oldp = code as usize;
        match info.form {
            Form::Bit => {
                let new = words[0] as u8;
                if full || self.oldval[oldp] ^ u32::from(new) != 0 {
                    self.oldval[oldp] = u32::from(new);
                    if self.is_enabled(code) {
                        self.backend.emit_bit(code, new);
                    }
                }
            }
            Form::Bus => {
                let new = words[0];
                if full || self.oldval[oldp] ^ new != 0 {
                    self.oldval[oldp] = new;
                    if self.is_enabled(code) {
                        if info.bits <= 8 {
                            self.backend.emit_cdata(code, new as u8, info.bits);
                        } else if info.bits <= 16 {
                            self.backend.emit_sdata(code, new as u16, info.bits);
                        } else {
                            self.backend.emit_idata(code, new, info.bits);
                        }
                    }
                }
            }
            Form::Quad => {
                let new =
                    u64::from(words[0]) | (u64::from(words.get(1).copied().unwrap_or(0)) << 32);
                let old = u64::from(self.oldval[oldp]) | (u64::from(self.oldval[oldp + 1]) << 32);
                if full || old ^ new != 0 {
                    self.oldval[oldp] = new as u32;
                    self.oldval[oldp + 1] = (new >> 32) as u32;
                    if self.is_enabled(code) {
                        self.backend.emit_qdata(code, new, info.bits);
                    }
                }
            }
            Form::Wide => {
                let n = info.bits.div_ceil(32) as usize;
                let differs = (0..n).any(|i| self.oldval[oldp + i] ^ words[i] != 0);
                if full || differs {
                    self.oldval[oldp..oldp + n].copy_from_slice(&words[..n]);
                    if self.is_enabled(code) {
                        self.backend.emit_wdata(code, &words[..n], info.bits);
                    }
                }
            }
            Form::Double => {
                let bits =
                    u64::from(words[0]) | (u64::from(words.get(1).copied().unwrap_or(0)) << 32);
                self.change_double(code, f64::from_bits(bits));
            }
            Form::Event => self.event(code),
        }
    }

    /// `chgDouble` / `fullDouble`: compares with `!=`, so NaN always counts as changed.
    pub fn change_double(&mut self, code: u32, new: f64) {
        if !self.step_live {
            return;
        }
        let oldp = code as usize;
        let old =
            f64::from_bits(u64::from(self.oldval[oldp]) | (u64::from(self.oldval[oldp + 1]) << 32));
        if self.step_full || old != new {
            let bits = new.to_bits();
            self.oldval[oldp] = bits as u32;
            self.oldval[oldp + 1] = (bits >> 32) as u32;
            if self.is_enabled(code) {
                self.backend.emit_double(code, new);
            }
        }
    }

    /// `chgEventTriggered` / `fullEventTriggered`: an event that fired in this step.
    pub fn event(&mut self, code: u32) {
        if !self.step_live {
            return;
        }
        // No need to update the old value store
        if self.is_enabled(code) {
            self.backend.emit_event(code);
        }
    }

    pub fn flush(&mut self) {
        self.backend.flush();
    }

    /// `close()`
    pub fn close(&mut self) -> io::Result<()> {
        if !self.opened {
            return Ok(());
        }
        self.opened = false;
        self.backend.close()
    }
}
