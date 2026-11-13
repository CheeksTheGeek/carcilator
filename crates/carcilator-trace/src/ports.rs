// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! The IEEE 1800-2023 clause 21.7.3 extended VCD dumper (`$dumpports`, `$dumpportsoff`,
//! `$dumpportson`, `$dumpportsall`, `$dumpportslimit`, `$dumpportsflush`, `$vcdclose`).
//!
//! The file holds only the ports of the named instances (21.7.3.1: ports of instances below the
//! scope are not dumped). A port is declared `$var port <size> <<n> <name> $end` with `n` counting
//! up from zero in declaration order (21.7.4.2) and its value is `p<state> <strength0>
//! <strength1> <<n>` (21.7.4.3). The state characters are chosen from the direction of the port and
//! the value of its net (21.7.4.3.1): an input port that the surrounding model drives is `D U N Z`
//! (low, high, unknown, three-state), an output port that the instance drives `L H X T`, and an
//! inout port, whose direction a single resolved net value cannot tell, takes the
//! unknown-direction characters `0 1 ? F`. The two strength components are 6 (strong) for the
//! level that is driven and 0 (highz) for the other, 6 6 for an unknown value and 0 0 for
//! three-state, as in the 21.7.4.4 example. A vector writes one state character per bit (most
//! significant first), then the strength0 digits and the strength1 digits of the bits as two words;
//! the LRM gives the scalar syntax only.
//!
//! Like [`crate::lrm`] the dumper writes the values as of the end of the time step, and shares its
//! design walk ([`crate::lrm::LrmItem`]) and sampler with the four-state dumper.

use std::io::Write;

use crate::lrm::{LrmItem, Sampled};

/// A queued control task of 21.7.3.2 to 21.7.3.4.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PReq {
    /// `$dumportsoff`: a checkpoint of all-unknown values, then no more changes.
    Off,
    /// `$dumpportson`: a checkpoint of the current values, then changes again.
    On,
    /// `$dumpportsall`: a checkpoint of the current values.
    All,
    /// `$dumpportslimit(bytes)`.
    Limit(u64),
}

struct Port {
    /// The index of the variable in the walk (the sampler's argument).
    var: usize,
    name: String,
    /// 0 input, 1 output, 2 inout.
    dir: u8,
    width: u32,
    range: Option<(i32, i32)>,
    /// The index of the target the port belongs to (its `$scope`).
    scope: usize,
}

/// The extended VCD of one `$dumpports` call.
pub struct PortsVcd {
    out: Box<dyn Write>,
    ports: Vec<Port>,
    scopes: Vec<String>,
    timescale: String,
    call_text: String,
    pending: Vec<PReq>,
    open: bool,
    on: bool,
    stopped: bool,
    last_time: Option<u64>,
    written: u64,
    limit: Option<u64>,
    old: Vec<Option<(Vec<u64>, Vec<u64>)>>,
    err: Option<std::io::Error>,
}

fn bit_of(val: &[u64], unk: &[u64], i: u32) -> (u64, u64) {
    let (w, o) = ((i / 64) as usize, i % 64);
    (
        val.get(w).copied().unwrap_or(0) >> o & 1,
        unk.get(w).copied().unwrap_or(0) >> o & 1,
    )
}

/// The state character and the strength0/strength1 digits of one bit (see the module docs).
fn state(dir: u8, v: u64, u: u64) -> (char, char, char) {
    // (0, 0) is 0, (1, 0) is 1, (0, 1) is x, (1, 1) is z
    let level = match (v, u) {
        (0, 0) => 0,
        (1, 0) => 1,
        (0, 1) => 2,
        _ => 3,
    };
    let c = match (dir, level) {
        (0, 0) => 'D',
        (0, 1) => 'U',
        (0, 2) => 'N',
        (0, _) => 'Z',
        (1, 0) => 'L',
        (1, 1) => 'H',
        (1, 2) => 'X',
        (1, _) => 'T',
        (_, 0) => '0',
        (_, 1) => '1',
        (_, 2) => '?',
        (_, _) => 'F',
    };
    let (s0, s1) = match level {
        0 => ('6', '0'),
        1 => ('0', '6'),
        2 => ('6', '6'),
        _ => ('0', '0'),
    };
    (c, s0, s1)
}

impl PortsVcd {
    /// Declare the ports of the scopes `targets` (dotted paths into the walk `items`) for the file
    /// written to `out`. `call_text` is the `$dumpports(...)` call recorded in `$version`.
    pub fn new(
        out: Box<dyn Write>,
        items: &[LrmItem],
        targets: &[String],
        timescale: &str,
        call_text: &str,
    ) -> PortsVcd {
        let mut ports = Vec::new();
        let mut stack: Vec<String> = Vec::new();
        let mut vi = 0usize;
        let mut scopes: Vec<String> = Vec::new();
        for it in items {
            match it {
                LrmItem::Push { name, .. } => stack.push(name.clone()),
                LrmItem::Pop => {
                    stack.pop();
                }
                LrmItem::Var(v) => {
                    if let Some(dir) = v.port {
                        let path = stack.join(".");
                        if let Some(si) = targets.iter().position(|t| *t == path) {
                            if !scopes.contains(&path) {
                                scopes.push(path);
                            }
                            ports.push(Port {
                                var: vi,
                                name: v.name.clone(),
                                dir,
                                width: v.width,
                                range: v.range,
                                scope: si,
                            });
                        }
                    }
                    vi += 1;
                }
            }
        }
        // the scopes in the order of the scope list
        let mut ordered: Vec<String> = Vec::new();
        for t in targets {
            if scopes.contains(t) && !ordered.contains(t) {
                ordered.push(t.clone());
            }
        }
        for p in &mut ports {
            p.scope = ordered
                .iter()
                .position(|s| *s == targets[p.scope])
                .unwrap_or(0);
        }
        // declaration order within a scope, scopes in list order
        ports.sort_by_key(|p| p.scope);
        let n = ports.len();
        PortsVcd {
            out,
            ports,
            scopes: ordered,
            timescale: timescale.to_string(),
            call_text: call_text.to_string(),
            pending: Vec::new(),
            open: false,
            on: true,
            stopped: false,
            last_time: None,
            written: 0,
            limit: None,
            old: vec![None; n],
            err: None,
        }
    }

    /// Queue a control task; it takes effect at the end of the current time step.
    pub fn request(&mut self, r: PReq) {
        self.pending.push(r);
    }

    fn put(&mut self, s: &str) {
        if self.err.is_none()
            && let Err(e) = self.out.write_all(s.as_bytes())
        {
            self.err = Some(e);
        }
        self.written += s.len() as u64;
    }

    fn header(&mut self, date: &str) {
        let mut h = format!("$date\n   {date}\n$end\n");
        h.push_str(&format!(
            "$version\n   Carcilator {}\n   {}\n$end\n",
            env!("CARGO_PKG_VERSION"),
            self.call_text
        ));
        h.push_str(&format!("$timescale {} $end\n", self.timescale));
        let mut code = 0usize;
        for (si, s) in self.scopes.iter().enumerate() {
            h.push_str(&format!("$scope module {s} $end\n"));
            for p in self.ports.iter().filter(|p| p.scope == si) {
                let size = match p.range {
                    Some((m, l)) if p.width > 1 => format!("[{m}:{l}]"),
                    _ => "1".to_string(),
                };
                h.push_str(&format!("$var port {size} <{code} {} $end\n", p.name));
                code += 1;
            }
            h.push_str("$upscope $end\n");
        }
        h.push_str("$enddefinitions $end\n");
        self.put(&h);
    }

    /// The value-change line of port `i` for the sampled value (`None`: all bits unknown).
    fn line(&self, i: usize, s: Option<&Sampled>) -> String {
        let p = &self.ports[i];
        let (mut cs, mut s0, mut s1) = (String::new(), String::new(), String::new());
        for b in (0..p.width.max(1)).rev() {
            let (v, u) = match s {
                Some(s) => bit_of(&s.val, &s.unk, b),
                None => (0, 1),
            };
            let (c, a, z) = state(p.dir, v, u);
            cs.push(c);
            s0.push(a);
            s1.push(z);
        }
        format!("p{cs} {s0} {s1} <{i}\n")
    }

    fn time_line(&mut self, t: u64) -> String {
        if self.last_time == Some(t) {
            return String::new();
        }
        self.last_time = Some(t);
        format!("#{t}\n")
    }

    /// A checkpoint section (`$dumpports`, `$dumpportsall`, `$dumpportson`, `$dumpportsoff`).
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
        for i in 0..self.ports.len() {
            if as_x {
                body.push_str(&self.line(i, None));
            } else {
                sample(self.ports[i].var, &mut buf);
                self.old[i] = Some((buf.val.clone(), buf.unk.clone()));
                body.push_str(&self.line(i, Some(&buf)));
            }
        }
        body.push_str("$end\n");
        body
    }

    /// Whether anything is left to do at the end of a time step.
    pub fn active(&self) -> bool {
        !self.pending.is_empty() || (self.open && self.on && !self.stopped)
    }

    /// Process the queued requests and write what changed in the time step ending at `t`. The
    /// first call writes the header and the initial checkpoint (`$dumpports`).
    pub fn end_step(&mut self, t: u64, date: &str, sample: &mut dyn FnMut(usize, &mut Sampled)) {
        if !self.active() && self.open {
            return;
        }
        let pending = std::mem::take(&mut self.pending);
        let mut text = String::new();
        if !self.open {
            self.header(date);
            self.open = true;
            text.push_str(&self.section("$dumpports", t, sample, false));
        }
        if !self.stopped {
            for r in pending {
                match r {
                    PReq::Limit(n) => self.limit = Some(n),
                    PReq::Off if self.on => {
                        text.push_str(&self.section("$dumpportsoff", t, sample, true));
                        self.on = false;
                    }
                    PReq::On if !self.on => {
                        text.push_str(&self.section("$dumpportson", t, sample, false));
                        self.on = true;
                    }
                    PReq::All if self.on => {
                        text.push_str(&self.section("$dumpportsall", t, sample, false));
                    }
                    _ => {}
                }
            }
            if self.on {
                let mut changes = String::new();
                let mut buf = Sampled::default();
                for i in 0..self.ports.len() {
                    sample(self.ports[i].var, &mut buf);
                    let new = (buf.val.clone(), buf.unk.clone());
                    // compare only the bits of the port
                    let w = self.ports[i].width.max(1);
                    let differs = match &self.old[i] {
                        None => true,
                        Some((ov, ou)) => {
                            (0..w).any(|b| bit_of(ov, ou, b) != bit_of(&new.0, &new.1, b))
                        }
                    };
                    if differs {
                        changes.push_str(&self.line(i, Some(&buf)));
                        self.old[i] = Some(new);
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

    /// Empty the buffer into the file (`$dumpportsflush`).
    pub fn flush(&mut self) {
        if let Err(e) = self.out.flush() {
            self.err.get_or_insert(e);
        }
    }

    /// Write `$vcdclose` at the final time `t` and close the file; returns the first write error.
    pub fn close(&mut self, t: u64) -> std::io::Result<()> {
        if self.open {
            let s = format!("$vcdclose #{t} $end\n");
            self.put(&s);
        }
        if let Err(e) = self.out.flush() {
            self.err.get_or_insert(e);
        }
        match self.err.take() {
            Some(e) => Err(e),
            None => Ok(()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::state;

    #[test]
    fn state_characters_follow_table_21_7_4_3_1_and_the_example() {
        // 21.7.4.4: `pU 0 6`, `pD 6 0`, `pN 6 6`, `pH 0 6`, `pX 6 6`, `pf 0 0` for an inout
        assert_eq!(state(0, 1, 0), ('U', '0', '6'));
        assert_eq!(state(0, 0, 0), ('D', '6', '0'));
        assert_eq!(state(0, 0, 1), ('N', '6', '6'));
        assert_eq!(state(0, 1, 1), ('Z', '0', '0'));
        assert_eq!(state(1, 1, 0), ('H', '0', '6'));
        assert_eq!(state(1, 0, 0), ('L', '6', '0'));
        assert_eq!(state(1, 0, 1), ('X', '6', '6'));
        assert_eq!(state(1, 1, 1), ('T', '0', '0'));
        assert_eq!(state(2, 0, 0), ('0', '6', '0'));
        assert_eq!(state(2, 1, 0), ('1', '0', '6'));
        assert_eq!(state(2, 0, 1), ('?', '6', '6'));
        assert_eq!(state(2, 1, 1), ('F', '0', '0'));
    }
}
