// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Named, cited rules and violation records of the SCE-MI checkers.
//!
//! Every rule has a stable ID (`SCEMI-P-...` pipes, `SCEMI-F-...` function-based, `SCEMI-M-...` macro-based), the section of
//! SCE-MI 2.4 it comes from (or `defined here` where the standard leaves a choice open) and a one-line statement.
//! `docs/ref/scemi/rules.md` is generated from these tables and gated against them by `tests/catalogue.rs`.

use std::fmt;

/// Define a rule enum with `id()`, `cite()` and `text()`.
macro_rules! rule_enum {
    ($(#[$m:meta])* $vis:vis enum $En:ident { $($v:ident => ($id:literal, $cite:literal, $txt:literal)),* $(,)? }) => {
        $(#[$m])*
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
        $vis enum $En { $($v),* }
        impl $En {
            pub const ALL: &'static [$En] = &[$($En::$v),*];
            /// Stable catalogue ID, e.g. `SCEMI-P-ORDER`.
            pub fn id(self) -> &'static str { match self { $($En::$v => $id),* } }
            /// Section of SCE-MI 2.4 the rule is taken from, or `defined here`.
            pub fn cite(self) -> &'static str { match self { $($En::$v => $cite),* } }
            /// The rule as a sentence.
            pub fn text(self) -> &'static str { match self { $($En::$v => $txt),* } }
        }
    };
}

rule_enum! {
    /// Rules of the transaction pipes (SCE-MI 2.4 sections 4.8 and 5.8).
    pub enum PipeRule {
        CfgVis => ("SCEMI-P-CFG-VIS", "5.8.5.1.1", "VISIBILITY_MODE must be 1 (immediate) or 2 (deferred); the default 0 denotes an illegal pipe interface"),
        CfgBuf => ("SCEMI-P-CFG-BUF", "5.8.5.1.3", "BUFFER_MAX_ELEMENTS, if specified, must be greater than PAYLOAD_MAX_ELEMENTS"),
        CfgThr => ("SCEMI-P-CFG-THR", "5.8.5.1.3", "NOTIFICATION_THRESHOLD must be 1 or BUFFER_MAX_ELEMENTS; all other values are an error"),
        CfgGeom => ("SCEMI-P-CFG-GEOM", "defined here", "BYTES_PER_ELEMENT and PAYLOAD_MAX_ELEMENTS must be at least 1"),
        HdlPayload => ("SCEMI-P-HDL-PAYLOAD", "5.8.5.4", "an HDL-side send, receive, try_send or try_receive with num_elements above PAYLOAD_MAX_ELEMENTS is an error"),
        HdlSync => ("SCEMI-P-HDL-SYNC", "5.8.5.4.1", "a sync_control above 0 on a pipe with IS_CLOCKED_INTF == 0 is an error"),
        ArgCount => ("SCEMI-P-ARG-COUNT", "defined here", "num_elements must be at least 1 on every transfer call, and the data buffer must hold the requested elements from byte_offset"),
        Dir => ("SCEMI-P-DIR", "5.8.2.1", "a send call belongs to an input pipe handle and a receive call to an output pipe handle"),
        FullZero => ("SCEMI-P-FULL-ZERO", "5.8.5.4", "a try_send on a pipe that holds BUFFER_MAX_ELEMENTS elements must return 0"),
        Capacity => ("SCEMI-P-CAPACITY", "5.8.5.1.3", "a pipe never holds more than BUFFER_MAX_ELEMENTS elements"),
        Order => ("SCEMI-P-ORDER", "4.8.1", "the data sent by the producer is received by the consumer unchanged and in the same order"),
        Eom => ("SCEMI-P-EOM", "4.8.8.1.2", "the eom flag is passed as sent and a consumer sees it only with the last element of the message"),
        DeferVis => ("SCEMI-P-DEFER-VIS", "5.8.5.1.1", "in deferred visibility mode the consumer sees no element until the pipe is filled or flushed"),
        ImmVis => ("SCEMI-P-IMM-VIS", "5.8.5.1.1", "in immediate visibility mode every element written by the producer is visible to the consumer at once"),
        Fig511 => ("SCEMI-P-FIG511", "5.8.5.1.4 Figure 5.11", "every pipe operation takes the state transition, with the notify, that Figure 5.11 gives for its visibility mode"),
        FlushDone => ("SCEMI-P-FLUSH-DONE", "5.8.4.3.1", "a flush completes only when the consumer has consumed every element sent before it; try_flush returns 1 exactly when the pipe is empty"),
        AutoFlush => ("SCEMI-P-AUTOFLUSH", "5.8.4.3.3", "with autoflush enabled a send with eom set has the effect of a flush call after it"),
        Shape => ("SCEMI-P-SHAPE", "5.8.4.3.4", "a receive that asks for more elements than the producer sent before an eom or a flush returns fewer valid elements and leaves the pipe empty"),
        CbClear => ("SCEMI-P-CB-CLEAR", "5.8.5.3.3", "scemi_pipe_clear_notify_callback is an error for an unknown handle, an already removed callback or an expired one-time callback"),
        CbOrder => ("SCEMI-P-CB-ORDER", "5.8.5.3.3", "eligible notify callbacks are called in the order of registration"),
        UserData => ("SCEMI-P-USER-DATA", "5.8.5.3.4", "scemi_pipe_put_user_data with an invalid pipe handle or a NULL user_data is an error"),
        Handle => ("SCEMI-P-HANDLE", "5.8.3", "a pipe handle must come from scemi_pipe_c_handle for an existing HDL endpoint path"),
    }
}

rule_enum! {
    /// Rules of the function-based interface (SCE-MI 2.4 sections 4.7 and 5.6).
    pub enum FuncRule {
        Type => ("SCEMI-F-TYPE", "5.6.1.3 Table 5.3", "DPI formal argument types are limited to byte, shortint, int, longint (signed or unsigned), bit, packed bit and logic vectors, string and packed structs"),
        StrDir => ("SCEMI-F-STR-DIR", "5.6.1.3.2", "a string argument is allowed on import DPI-C functions only, never on exports"),
        TaskCtx => ("SCEMI-F-TASK-CTX", "5.6.2.1", "an exported task may be called only from a context imported function or task call chain"),
        TaskTime => ("SCEMI-F-TASK-TIME", "5.6.2.1", "an imported task call chain executes in zero simulation time or delta time"),
        Nest => ("SCEMI-F-NEST", "5.6.2.3", "two levels of DPI nesting (an import that calls an export) are supported; deeper nesting is undefined"),
        ScopeEarly => ("SCEMI-F-SCOPE-EARLY", "5.6.2.4 note", "scope related DPI utility functions cannot be called before design elaboration is complete"),
        PairName => ("SCEMI-F-PAIR-NAME", "5.6.3.1.1", "an HVL-side function is named the HDL-side name with the prefix (default svc_) in front"),
        PairRet => ("SCEMI-F-PAIR-RET", "5.6.3.1.2", "the return types of the HVL-side and HDL-side paired functions match"),
        PairArgs => ("SCEMI-F-PAIR-ARGS", "5.6.3.1.3", "the arguments of a pair are the same, in the same order, with one additional chandle first argument on the HVL side"),
        FuncOnly => ("SCEMI-F-FUNC-ONLY", "5.6.3.1.4", "SV-Connect is defined for functions only, not tasks"),
    }
}

rule_enum! {
    /// Rules of the macro-based interface (SCE-MI 2.4 sections 4.4, 5.2 and 5.4).
    pub enum MacroRule {
        RdyHold => ("SCEMI-M-RDY-HOLD", "5.2.1 note 1", "after TransmitReady or ReceiveReady has been asserted it cannot be removed until a data transfer has taken place"),
        RdyData => ("SCEMI-M-RDY-DATA", "5.2.1 note 2", "after TransmitReady has been asserted the data must be held constant until the transfer"),
        InReady => ("SCEMI-M-IN-READY", "5.2.2.2", "software shall not send on a message input port for which no input-ready notification is outstanding"),
        InReadyProp => ("SCEMI-M-IN-READY-PROP", "5.2.2.2", "input-ready propagates on the first uclock rising edge after reset with ReceiveReady asserted and on the first one after each transfer with ReceiveReady asserted"),
        OutOrder => ("SCEMI-M-OUT-ORDER", "5.2.3.3", "messages of one output port are delivered to software in the order they moved; different ports in the order of their transfer cclock"),
        ClkNum => ("SCEMI-M-CLK-NUM", "5.2.4.1", "two SceMiClockPort instances must not share a ClockNum"),
        ClkPhase => ("SCEMI-M-CLK-PHASE", "5.2.4.3", "it is an error if Phase >= DutyHi + DutyLo"),
        ClkRatio => ("SCEMI-M-CLK-RATIO", "5.2.4", "ratios are relative to the fastest controlled clock (1/1); a ratio below 1/1 or with a zero term is not allowed"),
        ClkBinding => ("SCEMI-M-CLK-BINDING", "5.2.5.1", "every SceMiClockControl names exactly one SceMiClockPort by ClockNum"),
        ClkReset => ("SCEMI-M-CLK-RESET", "5.2.4.4", "Creset starts low, rises, stays high for at least max(ResetCycles) cclock edges, then goes low for the rest of the run"),
        ClkForced => ("SCEMI-M-CLK-FORCED", "5.2.4.4", "while Creset is asserted cclock edges are forced regardless of ReadyForCclock"),
        ClkAlign => ("SCEMI-M-CLK-ALIGN", "5.2.4.5", "all cclocks align on the first uclock rising edge after Creset falls and every cclock edge occurs on a uclock edge"),
        ClkEnable => ("SCEMI-M-CLK-ENABLE", "5.2.5.2", "CclockEnabled is asserted only if every ReadyForCclock is asserted, and an edge is disabled just in time"),
        ClkDontCare => ("SCEMI-M-CLK-DONTCARE", "5.2.5.2", "CclockEnabled is always 0 for a negedge-active don't care duty cycle and CclockNegEdgeEnabled always 0 for a posedge-active one"),
        ClkStop => ("SCEMI-M-CLK-STOP", "4.4.4", "when one transactor stops controlled time, all controlled clocks stop in unison"),
        Stamp => ("SCEMI-M-STAMP", "5.4.5.2", "the cycle stamp of an output message is the count of 1/1 cclock cycles since the end of Creset: 0 while Creset is asserted, 1 at the point of alignment"),
        Binding => ("SCEMI-M-BINDING", "5.4.3.5", "binding a port needs a transactor name and port name that exist; a match shall be found or it is an error"),
        MsgIndex => ("SCEMI-M-MSG-INDEX", "5.4.5.2", "word and bit indexes into a SceMiMessageData must lie inside its width"),
        MsgWidth => ("SCEMI-M-MSG-WIDTH", "5.4.5.1", "a SceMiMessageData can only be sent on a port of its own width"),
        ParamRo => ("SCEMI-M-PARAM-RO", "5.4.4.5", "the predefined parameter attributes of Table 5.1 are read-only and an unknown object kind, index or attribute is an error"),
        ParamLate => ("SCEMI-M-PARAM-LATE", "5.4.4", "parameters must be overridden before SceMi::Init; later overriding has no effect"),
        Version => ("SCEMI-M-VERSION", "5.4.3.1", "SceMi::Init with a version the infrastructure does not support is an error"),
        SendOutput => ("SCEMI-M-SEND-RX", "5.4.7.1", "the message data object handed to a receive callback must not be passed to Send"),
    }
}

/// A rule of any of the three interfaces.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Rule {
    Pipe(PipeRule),
    Func(FuncRule),
    Macro(MacroRule),
}

impl Rule {
    pub fn id(self) -> &'static str {
        match self {
            Rule::Pipe(r) => r.id(),
            Rule::Func(r) => r.id(),
            Rule::Macro(r) => r.id(),
        }
    }
    pub fn cite(self) -> &'static str {
        match self {
            Rule::Pipe(r) => r.cite(),
            Rule::Func(r) => r.cite(),
            Rule::Macro(r) => r.cite(),
        }
    }
    pub fn text(self) -> &'static str {
        match self {
            Rule::Pipe(r) => r.text(),
            Rule::Func(r) => r.text(),
            Rule::Macro(r) => r.text(),
        }
    }
    /// Every rule of the three interfaces, in catalogue order.
    pub fn all() -> Vec<Rule> {
        let mut v: Vec<Rule> = PipeRule::ALL.iter().map(|r| Rule::Pipe(*r)).collect();
        v.extend(FuncRule::ALL.iter().map(|r| Rule::Func(*r)));
        v.extend(MacroRule::ALL.iter().map(|r| Rule::Macro(*r)));
        v
    }
}

impl From<PipeRule> for Rule {
    fn from(r: PipeRule) -> Rule {
        Rule::Pipe(r)
    }
}
impl From<FuncRule> for Rule {
    fn from(r: FuncRule) -> Rule {
        Rule::Func(r)
    }
}
impl From<MacroRule> for Rule {
    fn from(r: MacroRule) -> Rule {
        Rule::Macro(r)
    }
}

/// One rule violation at simulation time `t` (ps), at `who` (a pipe path, port name, scope or `-`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Violation {
    pub rule: Rule,
    pub t: u64,
    pub who: String,
    pub msg: String,
}

impl fmt::Display for Violation {
    /// `<ID> [<who>] t=<ps> ps: <message>`
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} [{}] t={} ps: {}", self.rule.id(), self.who, self.t, self.msg)
    }
}

/// A growing list of violations shared by the checkers.
#[derive(Clone, Debug, Default)]
pub struct Violations {
    list: Vec<Violation>,
}

impl Violations {
    #[track_caller]
    pub fn push(&mut self, rule: impl Into<Rule>, t: u64, who: &str, msg: String) {
        if crate::mutation::skip(std::panic::Location::caller()) {
            return;
        }
        self.list.push(Violation { rule: rule.into(), t, who: who.to_string(), msg });
    }
    pub fn all(&self) -> &[Violation] {
        &self.list
    }
    pub fn len(&self) -> usize {
        self.list.len()
    }
    pub fn is_empty(&self) -> bool {
        self.list.is_empty()
    }
    /// The distinct rule IDs seen, sorted.
    pub fn ids(&self) -> Vec<&'static str> {
        let mut v: Vec<&'static str> = self.list.iter().map(|x| x.rule.id()).collect();
        v.sort_unstable();
        v.dedup();
        v
    }
    pub fn has(&self, rule: impl Into<Rule>) -> bool {
        let r = rule.into();
        self.list.iter().any(|v| v.rule == r)
    }
    pub fn clear(&mut self) {
        self.list.clear();
    }
    pub fn take(&mut self) -> Vec<Violation> {
        std::mem::take(&mut self.list)
    }
}

/// Add a finding of a pure check (a `(rule, message)` list) to `list`. Like [`Violations::push`] it is a mutation site.
#[track_caller]
pub fn note<R>(list: &mut Vec<(R, String)>, rule: R, msg: String) {
    if crate::mutation::skip(std::panic::Location::caller()) {
        return;
    }
    list.push((rule, msg));
}
