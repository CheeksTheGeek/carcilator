// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The software side of the macro-based interface (5.4, the C++ API as Rust): `SceMi`, `SceMiParameters`, the port proxies and the
//! service loop. The C names of 5.5 are in `capi.rs`.
//!
//! Mapping of the C++ API:
//!
//! | C++ | here |
//! |---|---|
//! | `SceMi::Version` | [`SceMi::version`] |
//! | `SceMi::Init` / `Pointer` / `Shutdown` | [`SceMi::init`] / [`SceMi::pointer`] / [`SceMi::shutdown`] |
//! | `SceMi::BindMessageInPort` / `BindMessageOutPort` | [`SceMi::bind_message_in_port`] / [`SceMi::bind_message_out_port`] |
//! | `SceMi::ServiceLoop(g, context)` | [`SceMi::service_loop`] (`g` is a closure; the context is what it captures) |
//! | `SceMiMessageInPortBinding {Context, IsReady, Close}` | [`InBinding`] (closures) |
//! | `SceMiMessageOutPortBinding {Context, Receive, Close}` | [`OutBinding`] (closures) |
//! | `SceMiParameters` | [`SceMiParameters`] |
//! | `SceMiMessageData` | [`MessageData`] |
//! | `SceMiMessageInPortProxy::Send` / `ReplaceBinding` | [`InPortProxy::send`] / [`InPortProxy::replace_binding`] |
//! | `SceMiMessageOutPortProxy::ReplaceBinding` | [`OutPortProxy::replace_binding`] |
//! | `SceMiEC *ec` argument | the `Err(SceMiEc)` of the `Result` (the error handler of 5.4.2.1 is [`SceMi::register_error_handler`]) |

use super::data::{MessageData, SceMiEc, SceMiIc, SceMiInfoType, Sink, fail};
use super::infra::{InBinding, Infra, OutBinding};
use crate::rules::MacroRule;
use std::sync::{Arc, Mutex};

/// The version string of the standard this crate implements (`SCEMI_VERSION_STRING`).
pub const VERSION_STRING: &str = "2.4.0";

type ErrorHandler = Box<dyn FnMut(&SceMiEc) + Send>;
static ERROR_HANDLER: Mutex<Option<ErrorHandler>> = Mutex::new(None);
type InfoHandler = Box<dyn FnMut(&SceMiIc) + Send>;
static INFO_HANDLER: Mutex<Option<InfoHandler>> = Mutex::new(None);

/// Run the registered error handler (5.4.2.1) for `ec`; returns true when there was one.
pub fn call_error_handler(ec: &SceMiEc) -> bool {
    match ERROR_HANDLER.lock().unwrap_or_else(|e| e.into_inner()).as_mut() {
        Some(h) => {
            h(ec);
            true
        }
        None => false,
    }
}

/// A value of the parameter database: signed integer or string (5.4.4.1).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Value {
    Int(i64),
    Str(String),
}

#[derive(Clone, Debug)]
struct Attr {
    name: &'static str,
    value: Value,
    read_only: bool,
}

/// `SceMiParameters`: the database of attributed objects of Table 5.1, filled from what the hardware side registered (this
/// implementation has no parameter file: the infrastructure linker's output is the registry itself), plus one
/// implementation specific object, `Infrastructure`, with the read-write attribute `OutputQueueDepth`.
pub struct SceMiParameters {
    objs: Vec<(&'static str, Vec<Vec<Attr>>)>,
    used: bool,
    sink: Sink,
    infra: Arc<Infra>,
}

fn a_str(name: &'static str, v: &str) -> Attr {
    Attr { name, value: Value::Str(v.into()), read_only: true }
}
fn a_int(name: &'static str, v: i64) -> Attr {
    Attr { name, value: Value::Int(v), read_only: true }
}

impl SceMiParameters {
    /// `SceMiParameters(paramsFile)`: `params_file` is accepted and ignored (see the type's documentation).
    pub fn new(infra: &Arc<Infra>, _params_file: &str) -> SceMiParameters {
        let mut ins = Vec::new();
        for i in 0..infra.counts().0 {
            let (t, p, w) = infra.in_info(i);
            ins.push(vec![a_str("TransactorName", &t), a_str("PortName", &p), a_int("PortWidth", i64::from(w))]);
        }
        let mut outs = Vec::new();
        for i in 0..infra.counts().1 {
            let (t, p, w) = infra.out_info(i);
            outs.push(vec![a_str("TransactorName", &t), a_str("PortName", &p), a_int("PortWidth", i64::from(w))]);
        }
        let clocks: Vec<Vec<Attr>> = infra
            .clock_specs()
            .iter()
            .map(|s| {
                vec![
                    a_str("ClockName", &s.name),
                    a_int("RatioNumerator", i64::from(s.ratio_num)),
                    a_int("RatioDenominator", i64::from(s.ratio_den)),
                    a_int("DutyHi", i64::from(s.duty_hi)),
                    a_int("DutyLo", i64::from(s.duty_lo)),
                    a_int("Phase", i64::from(s.phase)),
                    a_int("ResetCycles", i64::from(s.reset_cycles)),
                ]
            })
            .collect();
        let bindings: Vec<Vec<Attr>> = infra.control_bindings().iter().map(|(t, c)| vec![a_str("TransactorName", t), a_str("ClockName", c)]).collect();
        let infra_obj = vec![vec![Attr { name: "OutputQueueDepth", value: Value::Int(infra.out_depth() as i64), read_only: false }]];
        SceMiParameters {
            objs: vec![("MessageInPort", ins), ("MessageOutPort", outs), ("Clock", clocks), ("ClockBinding", bindings), ("Infrastructure", infra_obj)],
            used: false,
            sink: infra.sink(),
            infra: Arc::clone(infra),
        }
    }
    #[track_caller]
    fn err(&self, culprit: &str, rule: MacroRule, msg: String) -> SceMiEc {
        fail(&Some(Arc::clone(&self.sink)), self.infra.time_ps(), "params", rule, culprit, msg) // wrapper: the site is the caller of `err`
    }
    fn attr(&self, culprit: &str, kind: &str, index: u32, name: &str) -> Result<&Attr, SceMiEc> {
        let Some((_, objs)) = self.objs.iter().find(|(k, _)| *k == kind) else {
            return Err(self.err(culprit, MacroRule::ParamRo, format!("unknown object kind `{kind}`")));
        };
        let Some(o) = objs.get(index as usize) else {
            return Err(self.err(culprit, MacroRule::ParamRo, format!("index {index} >= {} objects of kind {kind}", objs.len())));
        };
        o.iter().find(|a| a.name == name).ok_or_else(|| self.err(culprit, MacroRule::ParamRo, format!("`{name}` is no attribute of {kind}")))
    }
    /// `NumberOfObjects(objectKind)`.
    pub fn number_of_objects(&self, kind: &str) -> Result<u32, SceMiEc> {
        self.objs
            .iter()
            .find(|(k, _)| *k == kind)
            .map(|(_, o)| o.len() as u32)
            .ok_or_else(|| self.err("SceMiParameters::NumberOfObjects", MacroRule::ParamRo, format!("unknown object kind `{kind}`")))
    }
    /// `AttributeIntegerValue`.
    pub fn attribute_integer_value(&self, kind: &str, index: u32, name: &str) -> Result<i64, SceMiEc> {
        match &self.attr("SceMiParameters::AttributeIntegerValue", kind, index, name)?.value {
            Value::Int(v) => Ok(*v),
            Value::Str(_) => Err(self.err("SceMiParameters::AttributeIntegerValue", MacroRule::ParamRo, format!("{kind}.{name} is a string attribute"))),
        }
    }
    /// `AttributeStringValue`.
    pub fn attribute_string_value(&self, kind: &str, index: u32, name: &str) -> Result<String, SceMiEc> {
        match &self.attr("SceMiParameters::AttributeStringValue", kind, index, name)?.value {
            Value::Str(v) => Ok(v.clone()),
            Value::Int(_) => Err(self.err("SceMiParameters::AttributeStringValue", MacroRule::ParamRo, format!("{kind}.{name} is an integer attribute"))),
        }
    }
    fn check_override(&self, culprit: &str, kind: &str, index: u32, name: &str) -> Result<(), SceMiEc> {
        if self.used {
            return Err(self.err(culprit, MacroRule::ParamLate, "parameters must be overridden before SceMi::Init; this override has no effect".into()));
        }
        let a = self.attr(culprit, kind, index, name)?;
        if a.read_only {
            return Err(self.err(culprit, MacroRule::ParamRo, format!("{kind}.{name} is read-only (Table 5.1)")));
        }
        Ok(())
    }
    /// `OverrideAttributeIntegerValue`.
    pub fn override_attribute_integer_value(&mut self, kind: &str, index: u32, name: &str, value: i64) -> Result<(), SceMiEc> {
        self.check_override("SceMiParameters::OverrideAttributeIntegerValue", kind, index, name)?;
        for (k, objs) in self.objs.iter_mut() {
            if *k == kind {
                for a in objs[index as usize].iter_mut().filter(|a| a.name == name) {
                    a.value = Value::Int(value);
                }
            }
        }
        Ok(())
    }
    /// `OverrideAttributeStringValue`.
    pub fn override_attribute_string_value(&mut self, kind: &str, index: u32, name: &str, value: &str) -> Result<(), SceMiEc> {
        self.check_override("SceMiParameters::OverrideAttributeStringValue", kind, index, name)?;
        for (k, objs) in self.objs.iter_mut() {
            if *k == kind {
                for a in objs[index as usize].iter_mut().filter(|a| a.name == name) {
                    a.value = Value::Str(value.into());
                }
            }
        }
        Ok(())
    }
}

/// The singleton of the software side (5.4.3). A cheap handle: every copy is the same infrastructure.
#[derive(Clone)]
pub struct SceMi {
    infra: Arc<Infra>,
}

static POINTER: Mutex<Option<Arc<Infra>>> = Mutex::new(None);

impl SceMi {
    /// `SceMi::Version("<major>.<minor>.<patch>")`: a version handle, or -1 when the version is not compatible (major 2, minor up
    /// to 4).
    pub fn version(version_string: &str) -> i32 {
        let mut it = version_string.split('.').map(|x| x.parse::<i32>());
        match (it.next(), it.next(), it.next(), it.next()) {
            (Some(Ok(2)), Some(Ok(m)), Some(Ok(p)), None) if (0..=crate::mutation::off("version_minor", 4)).contains(&i64::from(m)) && (0..100).contains(&p) => 200_000 + m * 100 + p,
            _ => -1,
        }
    }
    /// `SceMi::Init(version, parameters)`. `version` must come from [`SceMi::version`]. The parameters are read here: later
    /// overrides have no effect.
    pub fn init(infra: &Arc<Infra>, version: i32, params: &mut SceMiParameters) -> Result<SceMi, SceMiEc> {
        if !(200_000..=200_499).contains(&version) {
            let ec = fail(&Some(infra.sink()), infra.time_ps(), "SceMi", MacroRule::Version, "SceMi::Init", format!("version handle {version} is not one SceMi::Version returned for a compatible version"));
            call_error_handler(&ec);
            return Err(ec);
        }
        if let Some((_, o)) = params.objs.iter().find(|(k, _)| *k == "Infrastructure")
            && let Some(Value::Int(d)) = o.first().and_then(|o| o.iter().find(|a| a.name == "OutputQueueDepth")).map(|a| a.value.clone())
        {
            infra.set_out_depth(d.max(1) as usize);
        }
        params.used = true;
        infra.set_initialised(true);
        *POINTER.lock().unwrap_or_else(|e| e.into_inner()) = Some(Arc::clone(infra));
        Ok(SceMi { infra: Arc::clone(infra) })
    }
    /// `SceMi::Pointer()`: the object `Init` made, or `None` before it.
    pub fn pointer() -> Option<SceMi> {
        POINTER.lock().unwrap_or_else(|e| e.into_inner()).as_ref().map(|i| SceMi { infra: Arc::clone(i) })
    }
    /// `SceMi::RegisterErrorHandler`.
    pub fn register_error_handler(h: impl FnMut(&SceMiEc) + Send + 'static) {
        *ERROR_HANDLER.lock().unwrap_or_else(|e| e.into_inner()) = Some(Box::new(h));
    }
    /// `SceMi::RegisterInfoHandler`.
    pub fn register_info_handler(h: impl FnMut(&SceMiIc) + Send + 'static) {
        *INFO_HANDLER.lock().unwrap_or_else(|e| e.into_inner()) = Some(Box::new(h));
    }
    /// Report an informational message or warning to the info handler (5.4.2.2).
    pub fn info(culprit: &str, message: &str, kind: SceMiInfoType) {
        let ic = SceMiIc { culprit: culprit.into(), message: message.into(), kind, id: 0 };
        if let Some(h) = INFO_HANDLER.lock().unwrap_or_else(|e| e.into_inner()).as_mut() {
            h(&ic);
        }
    }
    /// `SceMi::Shutdown`: the close callbacks of every bound proxy run.
    pub fn shutdown(self) {
        self.infra.close_all();
        self.infra.set_initialised(false);
        *POINTER.lock().unwrap_or_else(|e| e.into_inner()) = None;
    }
    pub fn infra(&self) -> &Arc<Infra> {
        &self.infra
    }
    #[track_caller]
    fn bind_err(&self, culprit: &str, transactor: &str, port: &str) -> SceMiEc {
        let ec = fail(&Some(self.infra.sink()), self.infra.time_ps(), &format!("{transactor}.{port}"), MacroRule::Binding, culprit, format!("no port `{port}` in transactor `{transactor}`")); // wrapper: the site is the caller of `bind_err`
        call_error_handler(&ec);
        ec
    }
    /// `SceMi::BindMessageInPort`.
    pub fn bind_message_in_port(&self, transactor: &str, port: &str, binding: Option<InBinding>) -> Result<InPortProxy, SceMiEc> {
        let Some(i) = self.infra.find_in(transactor, port) else {
            return Err(self.bind_err("SceMi::BindMessageInPort", transactor, port));
        };
        self.infra.bind_in(i, binding);
        let (t, p, w) = self.infra.in_info(i);
        Ok(InPortProxy { infra: Arc::clone(&self.infra), idx: i, transactor: t, port: p, width: w })
    }
    /// `SceMi::BindMessageOutPort`.
    pub fn bind_message_out_port(&self, transactor: &str, port: &str, binding: Option<OutBinding>) -> Result<OutPortProxy, SceMiEc> {
        let Some(i) = self.infra.find_out(transactor, port) else {
            return Err(self.bind_err("SceMi::BindMessageOutPort", transactor, port));
        };
        self.infra.bind_out(i, binding);
        let (t, p, w) = self.infra.out_info(i);
        Ok(OutPortProxy { infra: Arc::clone(&self.infra), idx: i, transactor: t, port: p, width: w })
    }
    /// `SceMi::ServiceLoop(g, context)` (5.4.3.7): dispatch the pending service requests (input-ready notifications before
    /// arrived messages) and call `g(pending)` as the pseudo code of the standard does. When `g` asks to go on with nothing pending
    /// the loop waits for the next uclock edge, which needs a host thread of the co-simulation (without one it returns, as
    /// the host has no way to let the hardware advance). Returns the number of service requests processed.
    pub fn service_loop(&self, mut g: Option<&mut dyn FnMut(bool) -> i32>) -> usize {
        let mut count = 0;
        loop {
            if self.infra.dispatch_one() {
                count += 1;
                if let Some(g) = g.as_mut()
                    && g(true) == 0
                {
                    break;
                }
            } else {
                match g.as_mut() {
                    None => break,
                    Some(g) => {
                        if g(false) == 0 {
                            break;
                        }
                        match self.infra.host_wait() {
                            Some(w) => w(),
                            None => break,
                        }
                    }
                }
            }
        }
        count
    }
}

/// `SceMiMessageInPortProxy`.
pub struct InPortProxy {
    infra: Arc<Infra>,
    idx: usize,
    transactor: String,
    port: String,
    width: u32,
}

impl InPortProxy {
    /// A message object for this port (`SceMiMessageData(const SceMiMessageInPortProxy &)`).
    pub fn new_message(&self) -> MessageData {
        MessageData::for_port(self.width, &format!("{}.{}", self.transactor, self.port), self.infra.sink())
    }
    /// `Send`: queue the message for the hardware side.
    pub fn send(&self, msg: &MessageData) -> Result<(), SceMiEc> {
        self.infra.send(self.idx, msg)
    }
    /// `ReplaceBinding`.
    pub fn replace_binding(&self, binding: Option<InBinding>) {
        self.infra.bind_in(self.idx, binding);
    }
    pub fn transactor_name(&self) -> &str {
        &self.transactor
    }
    pub fn port_name(&self) -> &str {
        &self.port
    }
    pub fn port_width(&self) -> u32 {
        self.width
    }
}

/// `SceMiMessageOutPortProxy`.
pub struct OutPortProxy {
    infra: Arc<Infra>,
    idx: usize,
    transactor: String,
    port: String,
    width: u32,
}

impl OutPortProxy {
    /// `ReplaceBinding`.
    pub fn replace_binding(&self, binding: Option<OutBinding>) {
        self.infra.bind_out(self.idx, binding);
    }
    pub fn transactor_name(&self) -> &str {
        &self.transactor
    }
    pub fn port_name(&self) -> &str {
        &self.port
    }
    pub fn port_width(&self) -> u32 {
        self.width
    }
}
