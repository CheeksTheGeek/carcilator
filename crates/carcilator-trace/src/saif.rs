//! Port of verilated_saif_c.cpp / verilated_saif_c.h (Verilator 5.053 rev 1838b6ed0)
//!
//! SAIF activity writer: per-bit high time and toggle counts, printed at close.
//! Events and doubles are not tracked (the C++ emit functions are NOPs).

use std::collections::HashMap;
use std::io::{self, Write};

use crate::prefix::PrefixStack;
use crate::tracer::{Backend, TraceConfig, timescaled_str};
use crate::types::{PrefixType, SigDecl, last_word};

/// `VerilatedSaifActivityBit` (verilated_saif_c.cpp:65)
#[derive(Clone, Copy, Default)]
struct ActivityBit {
    last_val: bool,
    high_time: u64,
    transitions: usize,
}

impl ActivityBit {
    fn aggregate_val(&mut self, dt: u64, new_val: bool) {
        self.transitions += usize::from(new_val != self.last_val);
        self.high_time += if self.last_val { dt } else { 0 };
        self.last_val = new_val;
    }
}

/// `VerilatedSaifActivityVar` (verilated_saif_c.cpp:89)
struct ActivityVar {
    last_time: u64,
    bits: Vec<ActivityBit>,
}

impl ActivityVar {
    fn width(&self) -> usize {
        self.bits.len()
    }

    fn emit_bit(&mut self, time: u64, newval: u8) {
        assert!(self.last_time <= time);
        self.bits[0].aggregate_val(time - self.last_time, newval & 1 != 0);
        self.last_time = time;
    }

    /// `emitData` and `emitWData` (the latter indexes 32-bit words).
    fn emit_words(&mut self, time: u64, words: &[u32], nbits: u32) {
        assert!(self.last_time <= time);
        let dt = time - self.last_time;
        for i in 0..self.width().min(nbits as usize) {
            let v = words.get(i / 32).is_some_and(|w| (w >> (i % 32)) & 1 != 0);
            self.bits[i].aggregate_val(dt, v);
        }
        self.last_time = time;
    }
}

/// `VerilatedSaifActivityScope`: the tree of instance scopes.
struct Scope {
    path: String,
    name: String,
    children: Vec<usize>,
    parent: Option<usize>,
}

pub struct SaifWriter<W: Write> {
    out: W,
    buf: String,
    indent: usize,
    start_time: u64,
    time: u64,
    prefixes: PrefixStack,
    scopes: Vec<Scope>,
    top_scopes: Vec<usize>,
    current: Option<usize>,
    /// `m_scopeToActivities`
    scope_to_activities: HashMap<String, Vec<(u32, String)>>,
    /// `m_activity`
    activity: HashMap<u32, ActivityVar>,
    err: Option<io::Error>,
}

fn is_array(ty: PrefixType) -> bool {
    matches!(ty, PrefixType::ArrayUnpacked | PrefixType::ArrayPacked)
}

impl<W: Write> SaifWriter<W> {
    pub fn new(out: W) -> Self {
        SaifWriter {
            out,
            buf: String::new(),
            indent: 0,
            start_time: 0,
            time: 0,
            prefixes: PrefixStack::default(),
            scopes: Vec::new(),
            top_scopes: Vec::new(),
            current: None,
            scope_to_activities: HashMap::new(),
            activity: HashMap::new(),
            err: None,
        }
    }

    pub fn into_inner(self) -> W {
        self.out
    }

    fn print_indent(&mut self) {
        for _ in 0..self.indent {
            self.buf.push(' ');
        }
    }

    fn open_instance_scope(&mut self, name: &str) {
        self.print_indent();
        self.buf.push_str("(INSTANCE ");
        self.buf.push_str(name);
        self.buf.push('\n');
        self.indent += 1;
    }

    fn close_instance_scope(&mut self) {
        self.indent -= 1;
        self.print_indent();
        self.buf.push_str(")\n");
    }

    /// `recursivelyPrintScopes` (verilated_saif_c.cpp:342)
    fn print_scopes(&mut self, idx: usize) {
        let name = self.scopes[idx].name.clone();
        self.open_instance_scope(&name);
        self.print_scope_activities(idx);
        for c in self.scopes[idx].children.clone() {
            self.print_scopes(c);
        }
        self.close_instance_scope();
    }

    /// `printScopeActivities` with the single accumulator.
    fn print_scope_activities(&mut self, idx: usize) {
        let path = self.scopes[idx].path.clone();
        let Some(list) = self.scope_to_activities.get(&path).cloned() else {
            return;
        };
        let mut any_net = false;
        for (code, name) in list {
            any_net = self.print_activity_stats(code, &name, any_net);
        }
        if any_net {
            self.indent -= 1;
            self.print_indent();
            self.buf.push_str(")\n"); // NET
        }
    }

    /// `printActivityStats` (verilated_saif_c.cpp:399)
    fn print_activity_stats(&mut self, code: u32, name: &str, mut any_net: bool) -> bool {
        let now = self.time;
        let start = self.start_time;
        let mut act = self.activity.remove(&code).expect("activity declared");
        for i in 0..act.width() {
            let dt = now - act.last_time;
            let bit = &mut act.bits[i];
            let cur = bit.last_val;
            bit.aggregate_val(dt, cur);
            let bit = *bit;
            if !any_net {
                self.print_indent();
                self.buf.push_str("(NET\n");
                self.indent += 1;
                any_net = true;
            }
            self.print_indent();
            self.buf.push('(');
            self.buf.push_str(name);
            if act.width() > 1 {
                self.buf.push_str(&format!("\\[{i}\\]"));
            }
            // We only have two-value logic so TZ, TX and TB will always be 0
            self.buf.push_str(&format!(
                " (T0 {}) (T1 {}) (TZ 0) (TX 0) (TB 0) (TC {}))\n",
                now - start - bit.high_time,
                bit.high_time,
                bit.transitions
            ));
        }
        act.last_time = now;
        self.activity.insert(code, act);
        any_net
    }

    fn act(&mut self, code: u32) -> &mut ActivityVar {
        self.activity
            .get_mut(&code)
            .expect("Activity must be declared earlier")
    }
}

impl<W: Write> Backend for SaifWriter<W> {
    fn open(&mut self, cfg: &TraceConfig) {
        self.start_time = self.time;
        self.buf.push_str("// Generated by verilated_saif\n");
        self.buf.push_str("(SAIFILE\n");
        self.buf.push_str("(SAIFVERSION \"2.0\")\n");
        self.buf.push_str("(DIRECTION \"backward\")\n");
        self.buf.push_str("(PROGRAM_NAME \"Verilator\")\n");
        self.buf.push_str("(DIVIDER / )\n");
        self.buf
            .push_str(&format!("(TIMESCALE {})\n", timescaled_str(cfg.time_res)));
    }

    fn end_decls(&mut self, _next_code: u32) {}

    fn prefix(&self) -> &str {
        self.prefixes.prefix()
    }

    fn push_prefix(&mut self, name: &str, ty: PrefixType, _left: i32, _right: i32) {
        let proper = !is_array(ty) && ty != PrefixType::RootioWrapper;
        let Some(scope_name) = self.prefixes.push(name, ty, proper) else {
            return;
        };
        if !is_array(ty) {
            // scopePath = prevPrefix + name; the stack top is now newPrefix (+ " ")
            let path = self.prefixes.prefix().trim_end_matches(' ').to_string();
            let idx = self.scopes.len();
            self.scopes.push(Scope {
                path,
                name: scope_name,
                children: Vec::new(),
                parent: self.current,
            });
            match self.current {
                Some(p) => self.scopes[p].children.push(idx),
                None => self.top_scopes.push(idx),
            }
            self.current = Some(idx);
        }
    }

    fn pop_prefix(&mut self) {
        let ty = self.prefixes.pop();
        if !is_array(ty)
            && ty != PrefixType::RootioWrapper
            && let Some(c) = self.current
        {
            self.current = self.scopes[c].parent;
        }
    }

    fn declare(&mut self, d: &SigDecl, hier: &str, enabled: bool) {
        if !enabled {
            return;
        }
        let mut name = last_word(hier).to_string();
        let cur = self.current.expect("signal declared outside a scope");
        if let Some(n) = d.array {
            name.push_str(&format!("[{n}]"));
        }
        let path = self.scopes[cur].path.clone();
        self.scope_to_activities
            .entry(path)
            .or_default()
            .push((d.code, name));
        // m_activity.emplace: the first declaration of a code wins
        let start = self.start_time;
        self.activity.entry(d.code).or_insert_with(|| ActivityVar {
            last_time: start,
            bits: vec![ActivityBit::default(); d.bits() as usize],
        });
    }

    fn emit_time_change(&mut self, t: u64) {
        self.time = t;
    }

    fn emit_event(&mut self, _code: u32) {}

    fn emit_bit(&mut self, code: u32, v: u8) {
        let t = self.time;
        self.act(code).emit_bit(t, v);
    }

    fn emit_cdata(&mut self, code: u32, v: u8, bits: u32) {
        let t = self.time;
        self.act(code).emit_words(t, &[u32::from(v)], bits);
    }

    fn emit_sdata(&mut self, code: u32, v: u16, bits: u32) {
        let t = self.time;
        self.act(code).emit_words(t, &[u32::from(v)], bits);
    }

    fn emit_idata(&mut self, code: u32, v: u32, bits: u32) {
        let t = self.time;
        self.act(code).emit_words(t, &[v], bits);
    }

    fn emit_qdata(&mut self, code: u32, v: u64, bits: u32) {
        let t = self.time;
        self.act(code)
            .emit_words(t, &[v as u32, (v >> 32) as u32], bits);
    }

    fn emit_wdata(&mut self, code: u32, words: &[u32], bits: u32) {
        let t = self.time;
        self.act(code).emit_words(t, words, bits);
    }

    fn emit_double(&mut self, _code: u32, _v: f64) {}

    fn flush(&mut self) {}

    /// `close` / `finalizeSaifFileContents` (verilated_saif_c.cpp:330)
    fn close(&mut self) -> io::Result<()> {
        self.buf
            .push_str(&format!("(DURATION {})\n", self.time - self.start_time));
        self.indent += 1;
        for s in self.top_scopes.clone() {
            self.print_scopes(s);
        }
        self.indent -= 1;
        self.buf.push_str(")\n"); // SAIFILE
        if let Err(e) = self.out.write_all(self.buf.as_bytes()) {
            self.err.get_or_insert(e);
        }
        self.buf.clear();
        match self.err.take() {
            Some(e) => Err(e),
            None => self.out.flush(),
        }
    }
}
