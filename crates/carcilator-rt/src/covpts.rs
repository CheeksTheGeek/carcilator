// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Code coverage points (`--coverage-line`, `-branch`, `-toggle`, `-expr`, `-user`, `-fsm`).
//!
//! Elaboration (`carc_elab::codecov`) decides which points exist and lowers each one to an
//! increment, `SysFn::Cov` with [`op::PT_HIT`], in the code that reaches it. The points
//! themselves are declared once per definition by [`op::PT_REG`], a call in the initialiser of a
//! hidden variable, so a point that never ran still reaches `coverage.dat` with a zero count.
//! The interpreter and the native generator share this table, so both count identically.
//!
//! Counters belong to the definition (module body), not to the instance, which is what
//! `VerilatedCovImp::write` produces without `--coverage-per-instance`: the counts of the
//! instances sum and their hierarchy names combine (`combineHier`) into one `h` key (`t.a*`).
//!
//! Departure from Verilator (`V3EmitCImp.cpp` `__vlCoverInsert`, `verilated_cov.cpp`): the counter
//! array is a hash map from a point id to a slot, and a toggle point is registered as one entry
//! with `2 * bits` counters instead of a loop of inserts; the records written are the same.

use std::collections::HashMap;

/// Separator of the records of a registration text.
pub const REC: char = '\u{1e}';
/// Separator of the fields of a record.
pub const FLD: char = '\u{1f}';
/// Separator of the instance paths of a record's hierarchy field.
pub const HIER: char = '\u{1d}';

/// Operation codes of the code coverage points (`SysFn::Cov`, shared numbering with `cov::op`).
pub mod op {
    /// text: records, see [`super::Registry::register`]. No arguments. No result.
    pub const PT_REG: u16 = 64;
    /// args `[id]`: count one hit of a line, branch, expression, user or FSM point.
    pub const PT_HIT: u16 = 65;
    /// args `[id, new, old, bits]`: count the changes between two values of a toggle point of
    /// `bits` bits (`VL_COV_TOGGLE_CHG_*`): bit `i` adds to counter `2 * i + new[i]`.
    pub const PT_TOG: u16 = 66;
    /// text: the state and arc tables of FSMs per instance, see [`super::Registry::fsm_register`].
    pub const PT_FSMTAB: u16 = 67;
    /// args `[fsm, new, old, first]`: the FSM `fsm` of the calling instance sampled `new`; the
    /// first call (`first != 0`) counts the initial state, a later one counts the entry into the
    /// state and the arc from `old` when `new != old` ([`super::Registry::fsm_hit`]).
    pub const PT_FSM: u16 = 68;
}

/// One declared point.
#[derive(Debug)]
struct Pt {
    /// The record name: every key but the hierarchy, as `VerilatedCovImp::write` forms it.
    name: String,
    /// Instance paths of the definition, in elaboration order.
    hier: Vec<String>,
    count: u64,
}

/// The code coverage points of one run.
#[derive(Debug, Default)]
pub struct Registry {
    pts: Vec<Pt>,
    /// Point id to slot in `pts`.
    slot: HashMap<u64, usize>,
    /// A registration call ran (even one that declared nothing): the run writes the file.
    registered: bool,
    /// Hits of points whose registration has not run yet (a variable initialiser that counts a
    /// line runs before the hidden registration variable's initialiser).
    pending: HashMap<u64, u64>,
    /// FSM tables by FSM key and instance scope.
    fsm: HashMap<u64, HashMap<String, FsmTab>>,
}

/// The state and arc points of one FSM of one instance (value to point id).
#[derive(Debug, Default)]
struct FsmTab {
    states: HashMap<u128, u64>,
    arcs: HashMap<(u128, u128), u64>,
}

fn field(rec: &str, i: usize) -> &str {
    rec.split(FLD).nth(i).unwrap_or("")
}

impl Registry {
    /// No registration call ran.
    pub fn is_empty(&self) -> bool {
        !self.registered
    }

    /// Declare points. One record each, fields separated by [`FLD`]: id, page, file, line, column,
    /// comment, linescov, fsm_var, fsm_from, fsm_to, fsm_tag, per_instance, hierarchies
    /// (separated by [`HIER`]), toggle shape (`right,left,ranged`, or empty). A toggle record
    /// declares two points for every bit: ids `id + 2 * k + j` (`k` the position from the right
    /// index, `j` 0 for `1->0` and 1 for `0->1`). Declaring an id again changes nothing.
    pub fn register(&mut self, text: &str) {
        self.registered = true;
        for rec in text.split(REC).filter(|r| !r.is_empty()) {
            let id: u64 = field(rec, 0).parse().unwrap_or(0);
            if self.slot.contains_key(&id) {
                continue;
            }
            let (page, file) = (field(rec, 1), field(rec, 2));
            let (line, col) = (field(rec, 3), field(rec, 4));
            let comment = field(rec, 5);
            let hier: Vec<String> = field(rec, 12)
                .split(HIER)
                .filter(|h| !h.is_empty())
                .map(str::to_string)
                .collect();
            let tog = field(rec, 13);
            let mut make = |slot_id: u64, comment: &str| {
                let mut name = String::new();
                name.push_str(&crate::cov::kv("filename", file));
                name.push_str(&crate::cov::kv("lineno", line));
                name.push_str(&crate::cov::kv("column", col));
                // `VerilatedCovImp::write`: the text between the first two characters (`v_`) and '/'.
                let ty = page
                    .get(2..page.find('/').unwrap_or(page.len()))
                    .unwrap_or("")
                    .to_string();
                name.push_str(&crate::cov::kv("type", &ty));
                name.push_str(&crate::cov::kv("page", page));
                for (k, v) in [
                    ("comment", comment),
                    ("linescov", field(rec, 6)),
                    ("fsm_var", field(rec, 7)),
                    ("fsm_from", field(rec, 8)),
                    ("fsm_to", field(rec, 9)),
                    ("fsm_tag", field(rec, 10)),
                ] {
                    if !v.is_empty() {
                        name.push_str(&crate::cov::kv(k, v));
                    }
                }
                if field(rec, 11) != "0" && !field(rec, 11).is_empty() {
                    name.push_str(&crate::cov::kv("per_instance", field(rec, 11)));
                }
                self.slot.insert(slot_id, self.pts.len());
                self.pts.push(Pt {
                    name,
                    hier: hier.clone(),
                    count: self.pending.remove(&slot_id).unwrap_or(0),
                });
            };
            if tog.is_empty() {
                make(id, comment);
            } else {
                let mut it = tog.split(',').map(|n| n.parse::<i64>().unwrap_or(0));
                let (begin, end, ranged) = (
                    it.next().unwrap_or(0),
                    it.next().unwrap_or(0),
                    it.next().unwrap_or(0) != 0,
                );
                let step = if end >= begin { 1 } else { -1 };
                let mut i = begin;
                let mut k = 0u64;
                loop {
                    for j in 0..2u64 {
                        let mut c = comment.to_string();
                        if ranged {
                            c.push_str(&format!("[{i}]"));
                        }
                        c.push_str(if j == 1 { ":0->1" } else { ":1->0" });
                        make(id + 2 * k + j, &c);
                    }
                    if i == end {
                        break;
                    }
                    i += step;
                    k += 1;
                }
            }
        }
    }

    /// Declare the FSM tables. One record each, fields separated by [`FLD`]: `S` or `A`, FSM key,
    /// instance scope, from (empty for `S`), to, point id. The ids are those of the points
    /// declared by [`Self::register`].
    pub fn fsm_register(&mut self, text: &str) {
        for rec in text.split(REC).filter(|r| !r.is_empty()) {
            let num = |i: usize| field(rec, i).parse::<u128>().unwrap_or(0);
            let id = num(5) as u64;
            let tab = self
                .fsm
                .entry(num(1) as u64)
                .or_default()
                .entry(field(rec, 2).to_string())
                .or_default();
            if field(rec, 0) == "S" {
                tab.states.insert(num(4), id);
            } else {
                tab.arcs.insert((num(3), num(4)), id);
            }
        }
    }

    /// FSM `fsm` of the instance `scope` sampled `new` (`old` before). The first call counts the
    /// initial state (`V3FsmDetect`'s `CoverInc(.., initial)`); afterwards a change counts the
    /// entered state and the arc from the old state, when the tables hold them. A repeated value
    /// counts nothing.
    pub fn fsm_hit(&mut self, fsm: u64, scope: &str, new: u128, old: u128, first: bool) {
        // The tables are keyed by the instance path below the model name; a run that names the
        // model (`top.t.u1`) is looked up again without its leading names.
        let Some(by_scope) = self.fsm.get(&fsm) else {
            return;
        };
        let mut s = scope;
        let tab = loop {
            if let Some(t) = by_scope.get(s) {
                break t;
            }
            match s.split_once('.') {
                Some((_, rest)) => s = rest,
                None => return,
            }
        };
        let mut ids = [0u64; 2];
        let mut n = 0;
        if first || new != old {
            if let Some(&id) = tab.states.get(&new) {
                ids[n] = id;
                n += 1;
            }
        }
        if !first
            && new != old
            && let Some(&id) = tab.arcs.get(&(old, new))
        {
            ids[n] = id;
            n += 1;
        }
        for &id in &ids[..n] {
            self.hit(id);
        }
    }

    /// Count one hit of point `id`.
    pub fn hit(&mut self, id: u64) {
        match self.slot.get(&id) {
            Some(&s) => self.pts[s].count += 1,
            None => *self.pending.entry(id).or_insert(0) += 1,
        }
    }

    /// Count the changes of a toggle point (`VL_COV_TOGGLE_CHG_*`).
    pub fn toggle(&mut self, id: u64, new: u128, old: u128, bits: u32) {
        let chg = new ^ old;
        for i in 0..bits.min(128) {
            if (chg >> i) & 1 != 0 {
                self.hit(id + 2 * u64::from(i) + ((new >> i) & 1) as u64);
            }
        }
    }

    /// Fold the points into the events of `coverage.dat` (`name` to `(hier, count)`).
    pub fn collect(&self, events: &mut std::collections::BTreeMap<String, (String, u64)>) {
        for p in &self.pts {
            let mut hier = String::new();
            for h in &p.hier {
                hier = crate::cov::combine_hier(&hier, h);
            }
            match events.get_mut(&p.name) {
                Some(e) => {
                    e.1 += p.count;
                    e.0 = crate::cov::combine_hier(&e.0, &hier);
                }
                None => {
                    events.insert(p.name.clone(), (hier, p.count));
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rec(id: u64, comment: &str, hier: &str, tog: &str) -> String {
        let f = [
            id.to_string(),
            "v_line/t".into(),
            "t.v".into(),
            "9".into(),
            "3".into(),
            comment.into(),
            "9-11".into(),
            String::new(),
            String::new(),
            String::new(),
            String::new(),
            "0".into(),
            hier.into(),
            tog.into(),
        ];
        f.join(&FLD.to_string())
    }

    #[test]
    fn points_hit_and_collapse_instances() {
        let mut r = Registry::default();
        r.register(&rec(1, "block", &format!("t.a1{HIER}t.a2"), ""));
        r.register(&rec(1, "block", "ignored", ""));
        r.hit(1);
        r.hit(1);
        let mut ev = Default::default();
        r.collect(&mut ev);
        let (name, (hier, n)) = ev.iter().next().unwrap();
        assert_eq!((hier.as_str(), *n), ("t.a*", 2));
        assert!(name.contains("\u{1}S\u{2}9-11"), "{name}");
        assert!(name.contains("\u{1}o\u{2}block"), "{name}");
    }

    #[test]
    fn fsm_points_are_per_instance_and_count_entries() {
        let mut r = Registry::default();
        // Two instances of one FSM (states 0 and 1, arc 0->1), point ids 1..=3 and 11..=13.
        for (scope, base) in [("t.u1", 1u64), ("t.u2", 11)] {
            for (k, c) in ["A", "B", "A->B"].iter().enumerate() {
                r.register(&rec(base + k as u64, &format!("{scope}.s::{c}"), scope, ""));
            }
            let f = |k: &str, from: &str, to: &str, id: u64| {
                [k, "7", scope, from, to, &id.to_string()].join(&FLD.to_string())
            };
            let text = [
                f("S", "", "0", base),
                f("S", "", "1", base + 1),
                f("A", "0", "1", base + 2),
            ]
            .join(&REC.to_string());
            r.fsm_register(&text);
        }
        r.fsm_hit(7, "t.u1", 0, 0, true);
        r.fsm_hit(7, "t.u1", 1, 0, false);
        r.fsm_hit(7, "t.u1", 1, 1, false);
        r.fsm_hit(7, "t.u2", 0, 0, true);
        r.fsm_hit(7, "t.nobody", 1, 0, false);
        let mut ev = Default::default();
        r.collect(&mut ev);
        let get = |hier: &str, c: &str| {
            let c = format!("{hier}.s::{c}");
            ev.iter()
                .find(|(k, v)| k.contains(&format!("\u{2}{c}\u{1}")) && v.0 == hier)
                .map(|(_, v)| v.1)
                .unwrap()
        };
        assert_eq!(get("t.u1", "A"), 1);
        assert_eq!(get("t.u1", "B"), 1);
        assert_eq!(get("t.u1", "A->B"), 1);
        assert_eq!(get("t.u2", "A"), 1);
        assert_eq!(get("t.u2", "B"), 0);
        assert_eq!(get("t.u2", "A->B"), 0);
    }

    #[test]
    fn toggle_bits_count_by_new_value() {
        let mut r = Registry::default();
        r.register(&rec(100, "sig", "t", "0,1,1"));
        r.toggle(100, 0b01, 0b00, 2);
        r.toggle(100, 0b00, 0b01, 2);
        r.toggle(100, 0b11, 0b00, 2);
        let mut ev = Default::default();
        r.collect(&mut ev);
        let get = |c: &str| {
            ev.iter()
                .find(|(k, _)| k.contains(c))
                .map(|(_, v)| v.1)
                .unwrap()
        };
        assert_eq!(get("sig[0]:0->1"), 2);
        assert_eq!(get("sig[0]:1->0"), 1);
        assert_eq!(get("sig[1]:0->1"), 1);
        assert_eq!(get("sig[1]:1->0"), 0);
    }
}
