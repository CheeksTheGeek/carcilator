// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Delays and event controls.

use crate::expr::Lower;
use carc_ir::{Edge, EventExpr, EventTerm, Sensitivity, ValueId};
use sv_lang::{EdgeKind, Expression, SourceSpan, Statement, TimingControl};
use sv_lang_kinds::{StatementKind as SK, TimingControlKind as TK};

impl<'x, 'a, 'd, 't> Lower<'x, 'a, 'd, 't> {
    /// A delay amount in the definition's time unit: a 64-bit unsigned value, or the real itself
    /// (a time literal such as `#1.5` or `#3ns` under `timeunit 1s`, a `realtime` variable). A
    /// real is scaled to ticks by the consumer before it rounds: rounding it to whole time
    /// units here would turn `#1.5` into 2 and `#3ns` in a 1 s unit into 0 (LRM 3.14.3).
    pub(crate) fn delay_value(&mut self, e: Expression<'d>) -> ValueId {
        let v = self.expr(e);
        let t = self.b.ty(v);
        let u64t = self.b.types().bits(64, false, false);
        if let carc_ir::Type::Real(_) = self.b.types().get(t).clone() {
            return v;
        }
        if self.b.types().bits_info(t).is_some() {
            let i = self.b.info(v);
            let two = self.b.types().bits(i.width, i.signed, false);
            let v = self.convert(v, two);
            return self.convert(v, u64t);
        }
        self.unsup(e.source_range(), "delay amount of this type");
        self.b.uint(64, 0)
    }

    /// The amount of an intra-assignment delay control, as a value.
    pub(crate) fn delay_amount_of(
        &mut self,
        tc: sv_lang::SemNode<'d>,
        span: SourceSpan,
    ) -> Option<ValueId> {
        let Some(t) = tc.as_timing_control() else {
            self.unsup(span, "assignment timing control");
            return None;
        };
        // `Delay3` is a gate/continuous-assignment delay list; the first (rise) amount is used.
        if !matches!(t.kind(), TK::Delay | TK::Delay3) {
            self.unsup(span, "event control in an assignment");
            return None;
        }
        let ch = t.children();
        let Some(e) = ch.first().and_then(|c| c.as_expression()) else {
            self.unsup(span, "delay without an amount");
            return None;
        };
        Some(self.delay_value(e))
    }

    /// Event terms of a `SignalEvent` / `EventList`; `None` after reporting.
    pub(crate) fn event_expr(
        &mut self,
        tc: TimingControl<'d>,
        span: SourceSpan,
    ) -> Option<EventExpr> {
        let mut terms = Vec::new();
        self.event_guard = None;
        self.signal_events = 0;
        if !self.event_terms(tc, span, &mut terms) {
            return None;
        }
        if self.event_guard.is_some() && self.signal_events != 1 {
            self.unsup(span, "event 'iff' guard on a multi-term event control");
            return None;
        }
        Some(EventExpr { terms })
    }

    /// The hidden event a process triggers at every match of sequence `e`.
    pub(crate) fn seq_event_var(&mut self, e: Expression<'d>) -> Option<carc_ir::VarId> {
        if !self.cx.samp.enabled {
            self.unsup(e.source_range(), "sequence event here");
            return None;
        }
        let ety = self.b.types().event();
        let name = format!("__Vseqev{}", self.cx.seq_events.len());
        let v = self.cx.samp.alloc(name, ety, None);
        self.cx.seq_events.push((v, e));
        Some(v)
    }

    pub(crate) fn event_terms_of(
        &mut self,
        tc: TimingControl<'d>,
        span: SourceSpan,
        out: &mut Vec<EventTerm>,
    ) -> bool {
        self.event_terms(tc, span, out)
    }

    fn event_terms(
        &mut self,
        tc: TimingControl<'d>,
        span: SourceSpan,
        out: &mut Vec<EventTerm>,
    ) -> bool {
        match tc.kind() {
            TK::EventList => {
                for c in tc.children() {
                    let Some(t) = c.as_timing_control() else {
                        self.unsup(span, "event list item");
                        return false;
                    };
                    if !self.event_terms(t, span, out) {
                        return false;
                    }
                }
                true
            }
            TK::SignalEvent => {
                self.signal_events += 1;
                let ch = tc.children();
                let Some(e) = ch.first().and_then(|c| c.as_expression()) else {
                    self.unsup(span, "event without a signal");
                    return false;
                };
                if ch.len() > 1 {
                    // `@(edge sig iff en)`: the caller guards the process body with `en`.
                    match ch[1].as_expression() {
                        Some(g) if self.allow_event_guard && self.event_guard.is_none() => {
                            self.event_guard = Some(g);
                        }
                        _ => {
                            self.unsup(span, "event 'iff' guard");
                            return false;
                        }
                    }
                }
                // A virtual interface handle that can designate several instances: wait on
                // the member of every candidate (a change of another one wakes spuriously).
                // `@($global_clock)`: the event of the `global clocking` block.
                if e.kind() == sv_lang_kinds::ExpressionKind::Call
                    && e.call_subroutine_name().as_deref() == Some("$global_clock")
                {
                    let ev = self
                        .global_clocking()
                        .and_then(|ci| self.clocking_event(ci));
                    let Some(ev) = ev else {
                        self.unsup(span, "$global_clock without a global clocking declaration");
                        return false;
                    };
                    out.extend(ev.terms);
                    return true;
                }
                // `@clock` with the default `event clock = $inferred_clock` of a checker (17.4).
                if e.kind() == sv_lang_kinds::ExpressionKind::Call
                    && e.call_subroutine_name().as_deref() == Some("$inferred_clock")
                {
                    return self.inferred_clock(span, out);
                }
                // `@seq`: a hidden event, triggered by a process that matches the sequence.
                if e.kind() == sv_lang_kinds::ExpressionKind::AssertionInstance {
                    let Some(v) = self.seq_event_var(e) else {
                        return false;
                    };
                    out.push(EventTerm {
                        edge: Edge::Event,
                        place: carc_ir::Place::Var(v),
                        iff: None,
                    });
                    return true;
                }
                let multi = self.vif_multi(e);
                if let Some(m) = &multi {
                    self.vif_dispatch = Some((m.handle, m.places.len()));
                }
                let places = match multi {
                    Some(m) => m.places,
                    None => match self.place(e) {
                        Some(p) => vec![p],
                        None => return false,
                    },
                };
                let ty = places[0].1;
                let is_event = matches!(self.b.types().get(ty), carc_ir::Type::Event);
                let edges: &[Edge] = if is_event {
                    &[Edge::Event]
                } else {
                    match tc.edge() {
                        EdgeKind::None => &[Edge::Change],
                        EdgeKind::PosEdge => &[Edge::Pos],
                        EdgeKind::NegEdge => &[Edge::Neg],
                        EdgeKind::BothEdges => &[Edge::Pos, Edge::Neg],
                    }
                };
                for (place, _) in &places {
                    for &edge in edges {
                        out.push(EventTerm {
                            edge,
                            place: place.clone(),
                            iff: None,
                        });
                    }
                }
                true
            }
            _ => {
                self.unsup(span, "this event control");
                false
            }
        }
    }

    /// `always @(...) stmt` / `always @* stmt`: the event control and the statement under it.
    pub(crate) fn leading_event(
        &mut self,
        st: Statement<'d>,
    ) -> Option<(Sensitivity, Statement<'d>)> {
        if st.kind() != SK::Timed {
            return None;
        }
        let tc = st.timing_control()?;
        let inner = st.body()?;
        match tc.kind() {
            TK::ImplicitEvent => Some((Sensitivity::Implicit, inner)),
            TK::SignalEvent | TK::EventList => {
                let ev = self.event_expr(tc, st.source_range())?;
                Some((Sensitivity::Explicit(ev), inner))
            }
            _ => None,
        }
    }
}
