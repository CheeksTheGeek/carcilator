// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! The IEEE 1800-2023 clause 21.7.1 four-state VCD dumper (`$dumpfile`, `$dumpvars`, `$dumpoff`,
//! `$dumpon`, `$dumpall`, `$dumplimit`, `$dumpflush`).
//!
//! This is the LRM writer, not the Verilator port in [`crate::vcd`]: values keep their `x` and
//! `z` bits, vectors are written in their shortest form (Table 21-8/21-9), `$dumpvars` selects
//! scopes and levels (21.7.1.2), `$dumpoff` dumps every variable as `x` and `$dumpon` dumps the
//! current values (21.7.1.3). Both engines feed it: a caller declares the design once as a list
//! of [`LrmItem`]s (the scope tree and the dumpable variables in depth-first order), queues the
//! system-task requests as they execute ([`LrmVcd::request`]) and calls [`LrmVcd::end_step`] at
//! the end of every simulation time step with a sampler that reads variable `i`.
//!
//! The dumper writes value changes as of the end of the time step (LRM 21.7.1.3: dumping starts
//! "at the end of the current simulation time unit"), so glitches inside a step do not appear.

use std::io::Write;

use crate::cfmt::fmt_g;

/// `scope_type` of 21.7.2.1.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ScopeType {
    Module,
    Task,
    Function,
    Begin,
    Fork,
}

impl ScopeType {
    fn text(self) -> &'static str {
        match self {
            ScopeType::Module => "module",
            ScopeType::Task => "task",
            ScopeType::Function => "function",
            ScopeType::Begin => "begin",
            ScopeType::Fork => "fork",
        }
    }
}

/// `var_type` of 21.7.2.1.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VarType {
    Event,
    Integer,
    Parameter,
    Real,
    Realtime,
    Reg,
    Supply0,
    Supply1,
    Time,
    Tri,
    Triand,
    Trior,
    Trireg,
    Tri0,
    Tri1,
    Wand,
    Wire,
    Wor,
}

impl VarType {
    fn text(self) -> &'static str {
        match self {
            VarType::Event => "event",
            VarType::Integer => "integer",
            VarType::Parameter => "parameter",
            VarType::Real => "real",
            VarType::Realtime => "realtime",
            VarType::Reg => "reg",
            VarType::Supply0 => "supply0",
            VarType::Supply1 => "supply1",
            VarType::Time => "time",
            VarType::Tri => "tri",
            VarType::Triand => "triand",
            VarType::Trior => "trior",
            VarType::Trireg => "trireg",
            VarType::Tri0 => "tri0",
            VarType::Tri1 => "tri1",
            VarType::Wand => "wand",
            VarType::Wire => "wire",
            VarType::Wor => "wor",
        }
    }
}

/// How a variable's value is dumped.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ValKind {
    /// Binary digits `0 1 x z`.
    Bits,
    /// `r<%.16g>`.
    Real,
    /// `1<id>` on each trigger.
    Event,
}

/// One dumpable variable.
#[derive(Clone, Debug)]
pub struct LrmVar {
    pub name: String,
    pub ty: VarType,
    pub kind: ValKind,
    pub width: u32,
    /// `[msb:lsb]` of a vector declaration; `None` for a scalar (dumped without a `b`).
    pub range: Option<(i32, i32)>,
}

/// One element of the depth-first design walk.
#[derive(Clone, Debug)]
pub enum LrmItem {
    Push { name: String, ty: ScopeType },
    Pop,
    Var(LrmVar),
}

/// A sampled value; the sampler fills the fields the variable's [`ValKind`] needs.
#[derive(Clone, Debug, Default)]
pub struct Sampled {
    /// `(val, unk)` planes, `(0,0)`=0, `(1,0)`=1, `(0,1)`=x, `(1,1)`=z.
    pub val: Vec<u64>,
    pub unk: Vec<u64>,
    pub real: f64,
    /// Triggers of an event so far (`ValKind::Event`).
    pub count: u64,
    /// Set by the writer: the event fired since the last time step.
    pub event: bool,
}

/// A queued system task.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Req {
    /// `$dumpvars(levels, targets...)`; no targets means every top-level scope.
    Vars {
        levels: u32,
        targets: Vec<String>,
    },
    Off,
    On,
    All,
    Limit(u64),
    Flush,
}

#[derive(Clone, Debug, PartialEq)]
enum Old {
    None,
    Bits(Vec<u64>, Vec<u64>),
    Real(u64),
    Count(u64),
}

/// The 4-state VCD dumper. See the module docs.
pub struct LrmVcd {
    out: Box<dyn Write>,
    items: Vec<LrmItem>,
    nvars: usize,
    timescale: String,
    dumpfile_text: String,
    pending: Vec<Req>,
    open: bool,
    selected: Vec<bool>,
    ids: Vec<String>,
    old: Vec<Old>,
    on: bool,
    stopped: bool,
    last_time: Option<u64>,
    written: u64,
    limit: Option<u64>,
    err: Option<std::io::Error>,
}

/// Identifier code of selected variable number `n`: bijective base 94 over `!`..`~`.
fn id_code(mut n: usize) -> String {
    let mut s = String::new();
    loop {
        s.push((b'!' + (n % 94) as u8) as char);
        n /= 94;
        if n == 0 {
            break;
        }
        n -= 1;
    }
    s
}

/// The shortest form of a vector value (Table 21-8): redundant left-extension digits go.
pub fn shorten(digits: &str) -> &str {
    let b = digits.as_bytes();
    let mut i = 0;
    while i + 1 < b.len() {
        let (c, n) = (b[i], b[i + 1]);
        // 0 extends with 0, x with x, z with z; a leading 1 is never redundant.
        let redundant = match c {
            b'0' => n == b'0' || n == b'1',
            b'x' => n == b'x',
            b'z' => n == b'z',
            _ => false,
        };
        if !redundant {
            break;
        }
        i += 1;
    }
    &digits[i..]
}

fn bit_char(val: &[u64], unk: &[u64], i: u32) -> char {
    let (w, o) = ((i / 64) as usize, i % 64);
    let v = val.get(w).copied().unwrap_or(0) >> o & 1;
    let u = unk.get(w).copied().unwrap_or(0) >> o & 1;
    match (v, u) {
        (0, 0) => '0',
        (1, 0) => '1',
        (0, 1) => 'x',
        _ => 'z',
    }
}

impl LrmVcd {
    /// `timescale` is the `$timescale` text (`1 ps`), `dumpfile_text` the `$dumpfile(...)` call
    /// recorded in `$version` (21.7.2.3).
    pub fn new(
        out: Box<dyn Write>,
        items: Vec<LrmItem>,
        timescale: &str,
        dumpfile_text: &str,
    ) -> LrmVcd {
        let nvars = items
            .iter()
            .filter(|i| matches!(i, LrmItem::Var(_)))
            .count();
        LrmVcd {
            out,
            items,
            nvars,
            timescale: timescale.to_string(),
            dumpfile_text: dumpfile_text.to_string(),
            pending: Vec::new(),
            open: false,
            selected: vec![false; nvars],
            ids: vec![String::new(); nvars],
            old: vec![Old::None; nvars],
            on: true,
            stopped: false,
            last_time: None,
            written: 0,
            limit: None,
            err: None,
        }
    }

    /// Queue a system task; it takes effect at the end of the current time step.
    pub fn request(&mut self, r: Req) {
        self.pending.push(r);
    }

    /// Whether any request waits for the next [`end_step`](Self::end_step).
    pub fn has_pending(&self) -> bool {
        !self.pending.is_empty()
    }

    /// Whether the header has been written (a `$dumpvars` ran).
    pub fn is_open(&self) -> bool {
        self.open
    }

    /// Number of dumpable variables of the design walk.
    pub fn var_count(&self) -> usize {
        self.nvars
    }

    /// The kind of variable `i`, in item order.
    pub fn var(&self, i: usize) -> Option<&LrmVar> {
        self.items
            .iter()
            .filter_map(|it| match it {
                LrmItem::Var(v) => Some(v),
                _ => None,
            })
            .nth(i)
    }

    fn put(&mut self, s: &str) {
        if self.err.is_none()
            && let Err(e) = self.out.write_all(s.as_bytes())
        {
            self.err = Some(e);
        }
        self.written += s.len() as u64;
    }

    /// Select variables for the `$dumpvars` requests (21.7.1.2).
    fn select(&mut self, reqs: &[(u32, Vec<String>)]) {
        // Index the walk: every scope and variable with its dotted path and depth.
        struct Node {
            path: String,
            is_scope: bool,
            var: usize,
            depth: usize,
        }
        let mut nodes: Vec<Node> = Vec::new();
        let mut stack: Vec<String> = Vec::new();
        let mut vi = 0;
        for it in &self.items {
            match it {
                LrmItem::Push { name, .. } => {
                    stack.push(name.clone());
                    nodes.push(Node {
                        path: stack.join("."),
                        is_scope: true,
                        var: 0,
                        depth: stack.len(),
                    });
                }
                LrmItem::Pop => {
                    stack.pop();
                }
                LrmItem::Var(v) => {
                    nodes.push(Node {
                        path: format!("{}.{}", stack.join("."), v.name),
                        is_scope: false,
                        var: vi,
                        depth: stack.len() + 1,
                    });
                    vi += 1;
                }
            }
        }
        for (levels, targets) in reqs {
            let tops: Vec<String>;
            let targets: &[String] = if targets.is_empty() {
                tops = nodes
                    .iter()
                    .filter(|n| n.is_scope && n.depth == 1)
                    .map(|n| n.path.clone())
                    .collect();
                &tops
            } else {
                targets
            };
            for t in targets {
                for (k, n) in nodes.iter().enumerate() {
                    if n.path != *t {
                        continue;
                    }
                    if !n.is_scope {
                        self.selected[n.var] = true;
                        continue;
                    }
                    // The scope is level 1; `levels == 0` means every level below.
                    let prefix = format!("{}.", n.path);
                    for m in &nodes[k + 1..] {
                        if !m.path.starts_with(&prefix) {
                            break;
                        }
                        if m.is_scope {
                            continue;
                        }
                        let rel = m.depth - n.depth; // 1 for a variable directly in the scope
                        if *levels == 0 || (rel as u32) <= *levels {
                            self.selected[m.var] = true;
                        }
                    }
                }
            }
        }
    }

    fn write_header(&mut self, date: &str) {
        let mut h = String::new();
        h.push_str(&format!("$date\n   {date}\n$end\n"));
        h.push_str(&format!(
            "$version\n   Carcilator {}\n   {}\n$end\n",
            env!("CARGO_PKG_VERSION"),
            self.dumpfile_text
        ));
        h.push_str(&format!("$timescale {} $end\n", self.timescale));
        // Which scopes hold a selected variable (directly or below).
        let mut keep = vec![false; self.items.len()];
        let mut open: Vec<usize> = Vec::new();
        let mut vi = 0;
        for (k, it) in self.items.iter().enumerate() {
            match it {
                LrmItem::Push { .. } => open.push(k),
                LrmItem::Pop => {
                    open.pop();
                }
                LrmItem::Var(_) => {
                    if self.selected[vi] {
                        keep[k] = true;
                        for &s in &open {
                            keep[s] = true;
                        }
                    }
                    vi += 1;
                }
            }
        }
        // `Pop` is kept when its `Push` was; track with a stack of the Push decisions.
        let mut pushed: Vec<bool> = Vec::new();
        let (mut vi, mut code) = (0, 0);
        for (k, it) in self.items.iter().enumerate() {
            match it {
                LrmItem::Push { name, ty } => {
                    pushed.push(keep[k]);
                    if keep[k] {
                        h.push_str(&format!("$scope {} {} $end\n", ty.text(), name));
                    }
                }
                LrmItem::Pop => {
                    if pushed.pop().unwrap_or(false) {
                        h.push_str("$upscope $end\n");
                    }
                }
                LrmItem::Var(v) => {
                    if self.selected[vi] {
                        let id = id_code(code);
                        code += 1;
                        let reference = match v.range {
                            Some((m, l)) => format!("{} [{m}:{l}]", v.name),
                            None => v.name.clone(),
                        };
                        h.push_str(&format!(
                            "$var {} {} {} {} $end\n",
                            v.ty.text(),
                            v.width,
                            id,
                            reference
                        ));
                        self.ids[vi] = id;
                    }
                    vi += 1;
                }
            }
        }
        h.push_str("$enddefinitions $end\n");
        self.put(&h);
    }

    fn vars_in_order(&self) -> Vec<(usize, LrmVar)> {
        self.items
            .iter()
            .filter_map(|it| match it {
                LrmItem::Var(v) => Some(v.clone()),
                _ => None,
            })
            .enumerate()
            .collect()
    }

    /// The value-change text of variable `i`, or `None` when nothing is dumpable.
    fn value_text(&self, i: usize, v: &LrmVar, s: &Sampled) -> Option<String> {
        let id = &self.ids[i];
        match v.kind {
            ValKind::Bits => {
                if v.range.is_none() && v.width == 1 {
                    Some(format!("{}{id}", bit_char(&s.val, &s.unk, 0)))
                } else {
                    let digits: String = (0..v.width)
                        .rev()
                        .map(|b| bit_char(&s.val, &s.unk, b))
                        .collect();
                    Some(format!("b{} {id}", shorten(&digits)))
                }
            }
            ValKind::Real => Some(format!("r{} {id}", fmt_g(s.real, 16))),
            ValKind::Event => s.event.then(|| format!("1{id}")),
        }
    }

    fn x_text(&self, i: usize, v: &LrmVar) -> Option<String> {
        let id = &self.ids[i];
        match v.kind {
            ValKind::Bits if v.range.is_none() && v.width == 1 => Some(format!("x{id}")),
            ValKind::Bits => Some(format!("bx {id}")),
            // A real or an event has no x value.
            _ => None,
        }
    }

    fn snapshot(v: &LrmVar, s: &Sampled) -> Old {
        match v.kind {
            ValKind::Bits => Old::Bits(s.val.clone(), s.unk.clone()),
            ValKind::Real => Old::Real(s.real.to_bits()),
            ValKind::Event => Old::Count(s.count),
        }
    }

    fn time_line(&mut self, t: u64) -> String {
        if self.last_time == Some(t) {
            return String::new();
        }
        self.last_time = Some(t);
        format!("#{t}\n")
    }

    /// A checkpoint section (`$dumpvars`, `$dumpall`, `$dumpon`): every selected variable.
    fn section(
        &mut self,
        keyword: &str,
        t: u64,
        sample: &mut dyn FnMut(usize, &mut Sampled),
        as_x: bool,
    ) -> String {
        let mut body = self.time_line(t);
        body.push_str(keyword);
        body.push('\n');
        let mut buf = Sampled::default();
        for (i, v) in self.vars_in_order() {
            if !self.selected[i] {
                continue;
            }
            let line = if as_x {
                self.x_text(i, &v)
            } else {
                sample(i, &mut buf);
                self.old[i] = Self::snapshot(&v, &buf);
                // An event has no value to checkpoint.
                buf.event = false;
                self.value_text(i, &v, &buf)
            };
            if let Some(l) = line {
                body.push_str(&l);
                body.push('\n');
            }
        }
        body.push_str("$end\n");
        body
    }

    /// Process the queued requests and write what changed in the time step ending at `t`.
    pub fn end_step(&mut self, t: u64, date: &str, sample: &mut dyn FnMut(usize, &mut Sampled)) {
        if self.pending.is_empty() && (!self.open || !self.on || self.stopped) {
            return;
        }
        let pending = std::mem::take(&mut self.pending);
        let mut text = String::new();
        let mut rest: Vec<Req> = Vec::new();
        let mut var_reqs: Vec<(u32, Vec<String>)> = Vec::new();
        for r in pending {
            match r {
                Req::Vars { levels, targets } => var_reqs.push((levels, targets)),
                Req::Limit(n) => self.limit = Some(n),
                other => rest.push(other),
            }
        }
        if !self.open && !var_reqs.is_empty() {
            self.select(&var_reqs);
            self.write_header(date);
            self.open = true;
            let c = format!(
                "$comment\n   $dumpvars was executed at time '#{t}'.\n   All initial values are dumped at this time.\n$end\n"
            );
            self.put(&c);
            text.push_str(&self.section("$dumpvars", t, sample, false));
        }
        if self.open && !self.stopped {
            for r in rest {
                match r {
                    Req::Off if self.on => {
                        text.push_str(&self.section("$dumpoff", t, sample, true));
                        self.on = false;
                    }
                    Req::On if !self.on => {
                        text.push_str(&self.section("$dumpon", t, sample, false));
                        self.on = true;
                    }
                    Req::All if self.on => {
                        text.push_str(&self.section("$dumpall", t, sample, false));
                    }
                    Req::Flush => {
                        self.put(&std::mem::take(&mut text));
                        if let Err(e) = self.out.flush() {
                            self.err.get_or_insert(e);
                        }
                    }
                    _ => {}
                }
            }
            if self.on {
                let mut changes = String::new();
                let mut buf = Sampled::default();
                for (i, v) in self.vars_in_order() {
                    if !self.selected[i] {
                        continue;
                    }
                    sample(i, &mut buf);
                    let new = Self::snapshot(&v, &buf);
                    let changed = match (&self.old[i], &new) {
                        (Old::Real(a), Old::Real(b)) => f64::from_bits(*a) != f64::from_bits(*b),
                        (a, b) => a != b,
                    };
                    buf.event = changed && v.kind == ValKind::Event;
                    if changed {
                        if let Some(l) = self.value_text(i, &v, &buf) {
                            changes.push_str(&l);
                            changes.push('\n');
                        }
                        self.old[i] = new;
                    }
                }
                if !changes.is_empty() {
                    text.push_str(&self.time_line(t));
                    text.push_str(&changes);
                }
            }
        }
        if let Some(limit) = self.limit
            && !self.stopped
            && self.written + text.len() as u64 > limit
        {
            self.stopped = true;
            text = "$comment\n   Dump limit reached: dumping stopped.\n$end\n".to_string();
        }
        self.put(&text);
    }

    /// Empty the buffers into the file (`$dumpflush`).
    pub fn flush(&mut self) {
        if let Err(e) = self.out.flush() {
            self.err.get_or_insert(e);
        }
    }

    /// Flush the file; returns the first write error.
    pub fn close(&mut self) -> std::io::Result<()> {
        if let Err(e) = self.out.flush() {
            self.err.get_or_insert(e);
        }
        match self.err.take() {
            Some(e) => Err(e),
            None => Ok(()),
        }
    }
}

/// `$date` text for "now" in UTC (`Mon Jan  2 15:04:05 2006` style).
pub fn date_text() -> String {
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    let (days, rem) = (secs / 86400, secs % 86400);
    // Civil date from days since 1970-01-01 (Howard Hinnant's algorithm).
    let z = days as i64 + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    let months = [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ];
    format!(
        "{} {d}, {y} {:02}:{:02}:{:02}",
        months[(m - 1) as usize],
        rem / 3600,
        rem % 3600 / 60,
        rem % 60
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shortening_follows_table_21_9() {
        assert_eq!(shorten("0010"), "10");
        assert_eq!(shorten("xx10"), "x10");
        assert_eq!(shorten("zzx0"), "zx0");
        assert_eq!(shorten("0x10"), "0x10");
        assert_eq!(shorten("0000"), "0");
        assert_eq!(shorten("1111"), "1111");
        assert_eq!(shorten("xxxx"), "x");
        assert_eq!(shorten("00x"), "0x");
        assert_eq!(shorten("1"), "1");
    }

    #[test]
    fn identifier_codes_are_distinct_printables() {
        let ids: Vec<String> = (0..20000).map(id_code).collect();
        let set: std::collections::HashSet<&String> = ids.iter().collect();
        assert_eq!(set.len(), ids.len());
        assert!(
            ids.iter()
                .all(|s| s.bytes().all(|b| (b'!'..=b'~').contains(&b)))
        );
    }
}

#[cfg(test)]
mod dump_tests {
    use super::*;
    use crate::vcdparse::{Cmd, parse};
    use std::cell::RefCell;
    use std::rc::Rc;

    #[derive(Clone)]
    struct Sink(Rc<RefCell<Vec<u8>>>);
    impl Write for Sink {
        fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
            self.0.borrow_mut().extend_from_slice(b);
            Ok(b.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    fn var(name: &str, w: u32, range: bool) -> LrmItem {
        LrmItem::Var(LrmVar {
            name: name.into(),
            ty: VarType::Reg,
            kind: ValKind::Bits,
            width: w,
            range: range.then_some((w as i32 - 1, 0)),
        })
    }

    fn design() -> Vec<LrmItem> {
        vec![
            LrmItem::Push {
                name: "top".into(),
                ty: ScopeType::Module,
            },
            var("r", 8, true),
            var("s", 1, false),
            LrmItem::Push {
                name: "u1".into(),
                ty: ScopeType::Module,
            },
            var("c", 4, true),
            LrmItem::Push {
                name: "u2".into(),
                ty: ScopeType::Module,
            },
            var("d", 4, true),
            LrmItem::Pop,
            LrmItem::Pop,
            LrmItem::Pop,
        ]
    }

    /// Variable values by index: `vals[i]` as `(val, unk)`.
    type Step = (u64, Vec<Req>, [(u64, u64); 4]);

    fn run(reqs: &[Step]) -> String {
        let sink = Rc::new(RefCell::new(Vec::new()));
        let mut d = LrmVcd::new(
            Box::new(Sink(sink.clone())),
            design(),
            "1 ns",
            "$dumpfile(\"x\")",
        );
        for (t, rq, vals) in reqs {
            for r in rq {
                d.request(r.clone());
            }
            let vals = *vals;
            d.end_step(*t, "d", &mut |i, s| {
                s.val = vec![vals[i].0];
                s.unk = vec![vals[i].1];
            });
        }
        d.close().unwrap();
        let out = sink.borrow().clone();
        String::from_utf8(out).unwrap()
    }

    #[test]
    fn levels_scopes_off_on_all() {
        let z = [(0, 0); 4];
        let text = run(&[
            (
                0,
                vec![Req::Vars {
                    levels: 1,
                    targets: vec!["top.u1".into(), "top.r".into()],
                }],
                [(0b1010, 0), (0, 0), (3, 0), (5, 0)],
            ),
            (5, vec![], [(0b1010, 0b0100), (0, 0), (3, 0), (5, 0)]),
            (7, vec![Req::Off], [(1, 0), (0, 0), (3, 0), (5, 0)]),
            (9, vec![], [(2, 0), (0, 0), (4, 0), (5, 0)]),
            (11, vec![Req::On], [(2, 0), (0, 0), (4, 0), (5, 0)]),
            (12, vec![Req::All], [(2, 0), (0, 0), (4, 0), (5, 0)]),
            (13, vec![], z),
        ]);
        let v = parse(&text);
        assert!(v.validate().is_empty(), "{:?}\n{text}", v.validate());
        // levels=1 on top.u1 selects c only (not u2.d); the variable top.r is selected alone.
        let paths: Vec<String> = v.vars.iter().map(|x| x.path()).collect();
        assert_eq!(paths, ["top.r", "top.u1.c"], "{text}");
        let c = v.canonical();
        assert!(
            c.contains("$dumpvars {\n  top.r=b1010\n  top.u1.c=b11\n}"),
            "{c}"
        );
        // bit 2 became x at #5: 1x1x? value 8'b0000_1010 with bit2 x => b1x10 -> "b1x10".
        assert!(c.contains("#5\ntop.r=b1x10"), "{c}");
        assert!(
            c.contains("#7\n$dumpoff {\n  top.r=bx\n  top.u1.c=bx\n}"),
            "{c}"
        );
        // Nothing between $dumpoff and $dumpon.
        assert!(!c.contains("#9"), "{c}");
        assert!(
            c.contains("#11\n$dumpon {\n  top.r=b10\n  top.u1.c=b100\n}"),
            "{c}"
        );
        assert!(c.contains("#12\n$dumpall {"), "{c}");
        let kinds: Vec<&str> = v
            .cmds
            .iter()
            .filter_map(|c| match c {
                Cmd::Section(k, _) => Some(k.as_str()),
                _ => None,
            })
            .collect();
        assert_eq!(
            kinds,
            ["$dumpvars", "$dumpoff", "$dumpon", "$dumpall"],
            "{c}"
        );
    }

    #[test]
    fn dumpvars_zero_levels_takes_everything_below() {
        let text = run(&[(
            0,
            vec![Req::Vars {
                levels: 0,
                targets: vec!["top".into()],
            }],
            [(1, 0), (1, 0), (1, 0), (1, 0)],
        )]);
        let v = parse(&text);
        assert_eq!(v.vars.len(), 4, "{text}");
        assert_eq!(v.vars[1].reference, "s");
        assert_eq!(v.vars[3].scope, "top.u1.u2");
    }

    #[test]
    fn dumplimit_stops_and_comments() {
        let text = run(&[
            (
                0,
                vec![Req::Vars {
                    levels: 0,
                    targets: vec![],
                }],
                [(1, 0); 4],
            ),
            (1, vec![Req::Limit(10)], [(2, 0); 4]),
            (2, vec![], [(3, 0); 4]),
        ]);
        let v = parse(&text);
        assert!(!v.cmds.iter().any(|c| matches!(c, Cmd::Time(2))), "{text}");
        assert!(text.contains("Dump limit reached"), "{text}");
    }
}
