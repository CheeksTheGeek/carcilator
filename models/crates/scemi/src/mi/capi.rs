// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The C API of the macro-based software side (5.5), as `extern "C"` functions with the names and argument lists of the standard.
//! The handles are boxed Rust objects behind `*mut c_void`; `SceMiInit` attaches to [`Infra::global`]. Where the standard passes
//! `SceMiEC *ec` the function fills it in and returns; with a NULL `ec` the registered error handler is called, and without one the
//! default handler of 5.4.2.1 prints the message and aborts.
//!
//! # Safety
//! These are C entry points: every pointer argument must be NULL where the standard allows it, or valid for the call.
#![allow(non_snake_case, non_camel_case_types, clippy::missing_safety_doc)]

use super::api::{SceMi, SceMiParameters, call_error_handler};
use super::data::{MessageData, SceMiEc, SceMiErrorType, SceMiInfoType};
use super::infra::{InBinding, Infra, OutBinding};
use std::cell::RefCell;
use std::ffi::{CStr, CString, c_char, c_int, c_uint, c_void};

pub type SceMiU32 = c_uint;
pub type SceMiU64 = u64;

#[repr(C)]
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum SceMiErrorTypeC {
    SceMiOK = 0,
    SceMiError = 1,
}

#[repr(C)]
pub struct SceMiECC {
    pub Culprit: *const c_char,
    pub Message: *const c_char,
    pub Type: SceMiErrorTypeC,
    pub Id: c_int,
}

#[repr(C)]
pub struct SceMiICC {
    pub Culprit: *const c_char,
    pub Message: *const c_char,
    pub Type: c_int,
    pub Id: c_int,
}

pub type SceMiErrorHandler = Option<unsafe extern "C" fn(*mut c_void, *mut SceMiECC)>;
pub type SceMiInfoHandler = Option<unsafe extern "C" fn(*mut c_void, *mut SceMiICC)>;
pub type SceMiServiceLoopHandler = Option<unsafe extern "C" fn(*mut c_void, c_int) -> c_int>;

#[repr(C)]
pub struct SceMiMessageInPortBinding {
    pub Context: *mut c_void,
    pub IsReady: Option<unsafe extern "C" fn(*mut c_void)>,
    pub Close: Option<unsafe extern "C" fn(*mut c_void)>,
}

#[repr(C)]
pub struct SceMiMessageOutPortBinding {
    pub Context: *mut c_void,
    pub Receive: Option<unsafe extern "C" fn(*mut c_void, *const c_void)>,
    pub Close: Option<unsafe extern "C" fn(*mut c_void)>,
}

struct Ctx(*mut c_void);
impl Ctx {
    fn p(&self) -> *mut c_void {
        self.0
    }
}
// SAFETY: the pointer is the application's context; the standard makes the application responsible for its thread safety.
unsafe impl Send for Ctx {}

thread_local! {
    static STRINGS: RefCell<Vec<CString>> = const { RefCell::new(Vec::new()) };
}

fn keep(s: &str) -> *const c_char {
    let c = CString::new(s.replace('\0', " ")).unwrap_or_default();
    let p = c.as_ptr();
    STRINGS.with(|v| {
        let mut v = v.borrow_mut();
        if v.len() > 256 {
            v.drain(0..128);
        }
        v.push(c);
    });
    p
}

unsafe fn cstr<'a>(p: *const c_char) -> &'a str {
    if p.is_null() { "" } else { unsafe { CStr::from_ptr(p) }.to_str().unwrap_or("") }
}

/// Fill `ec` for a result: success clears it, an error sets it, a NULL `ec` goes to the error handler (or aborts).
unsafe fn finish(ec: *mut SceMiECC, r: Result<(), SceMiEc>) -> bool {
    match r {
        Ok(()) => {
            if !ec.is_null() {
                unsafe { *ec = SceMiECC { Culprit: c"".as_ptr(), Message: c"".as_ptr(), Type: SceMiErrorTypeC::SceMiOK, Id: 0 } };
            }
            true
        }
        Err(e) => {
            if !ec.is_null() {
                unsafe { *ec = SceMiECC { Culprit: keep(&e.culprit), Message: keep(&e.message), Type: SceMiErrorTypeC::SceMiError, Id: e.id } };
            } else if !call_error_handler(&e) {
                eprintln!("SceMi error in {}: {}", e.culprit, e.message);
                std::process::abort();
            }
            false
        }
    }
}

fn boxed<T>(v: T) -> *mut c_void {
    Box::into_raw(Box::new(v)).cast()
}

unsafe fn get<'a, T>(p: *const c_void) -> &'a T {
    unsafe { &*p.cast::<T>() }
}
unsafe fn get_mut<'a, T>(p: *mut c_void) -> &'a mut T {
    unsafe { &mut *p.cast::<T>() }
}

/// `SceMiRegisterErrorHandler`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn SceMiRegisterErrorHandler(handler: SceMiErrorHandler, context: *mut c_void) {
    let ctx = Ctx(context);
    match handler {
        None => {}
        Some(h) => SceMi::register_error_handler(move |ec| {
            let mut c = SceMiECC { Culprit: keep(&ec.culprit), Message: keep(&ec.message), Type: SceMiErrorTypeC::SceMiError, Id: ec.id };
            let _ = &ctx;
            unsafe { h(ctx.p(), &mut c) };
        }),
    }
}

/// `SceMiRegisterInfoHandler`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn SceMiRegisterInfoHandler(handler: SceMiInfoHandler, context: *mut c_void) {
    let ctx = Ctx(context);
    if let Some(h) = handler {
        SceMi::register_info_handler(move |ic| {
            let mut c = SceMiICC { Culprit: keep(&ic.culprit), Message: keep(&ic.message), Type: i32::from(ic.kind == SceMiInfoType::Warning), Id: ic.id };
            let _ = &ctx;
            unsafe { h(ctx.p(), &mut c) };
        });
    }
}

/// `SceMiVersion`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn SceMiVersion(version_string: *const c_char) -> c_int {
    SceMi::version(unsafe { cstr(version_string) })
}

/// `SceMiInit`: returns the handle of the `SceMi` object (the infrastructure of this process) or NULL.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn SceMiInit(version: c_int, parameters: *const c_void, ec: *mut SceMiECC) -> *mut c_void {
    let infra = Infra::global();
    let p: &mut SceMiParameters = unsafe { get_mut(parameters.cast_mut()) };
    match SceMi::init(&infra, version, p) {
        Ok(s) => {
            unsafe { finish(ec, Ok(())) };
            boxed(s)
        }
        Err(e) => {
            unsafe { finish(ec, Err(e)) };
            std::ptr::null_mut()
        }
    }
}

/// `SceMiPointer`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn SceMiPointer(ec: *mut SceMiECC) -> *mut c_void {
    unsafe { finish(ec, Ok(())) };
    SceMi::pointer().map_or(std::ptr::null_mut(), boxed)
}

/// `SceMiShutdown`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn SceMiShutdown(sce_mi: *mut c_void, ec: *mut SceMiECC) {
    if !sce_mi.is_null() {
        let s: Box<SceMi> = unsafe { Box::from_raw(sce_mi.cast()) };
        s.shutdown();
    }
    unsafe { finish(ec, Ok(())) };
}

/// `SceMiBindMessageInPort`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn SceMiBindMessageInPort(
    sce_mi: *mut c_void,
    transactor: *const c_char,
    port: *const c_char,
    binding: *const SceMiMessageInPortBinding,
    ec: *mut SceMiECC,
) -> *mut c_void {
    let s: &SceMi = unsafe { get(sce_mi) };
    let b = if binding.is_null() {
        None
    } else {
        let b = unsafe { &*binding };
        let (ctx_r, ctx_c) = (Ctx(b.Context), Ctx(b.Context));
        let (ready, close) = (b.IsReady, b.Close);
        Some(InBinding {
            is_ready: ready.map(|f| Box::new(move || unsafe { f(ctx_r.p()) }) as Box<dyn FnMut() + Send>),
            close: close.map(|f| Box::new(move || unsafe { f(ctx_c.p()) }) as Box<dyn FnMut() + Send>),
        })
    };
    match s.bind_message_in_port(unsafe { cstr(transactor) }, unsafe { cstr(port) }, b) {
        Ok(p) => {
            unsafe { finish(ec, Ok(())) };
            boxed(p)
        }
        Err(e) => {
            unsafe { finish(ec, Err(e)) };
            std::ptr::null_mut()
        }
    }
}

/// `SceMiBindMessageOutPort`. The message object handed to `Receive` is valid for the call only.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn SceMiBindMessageOutPort(
    sce_mi: *mut c_void,
    transactor: *const c_char,
    port: *const c_char,
    binding: *const SceMiMessageOutPortBinding,
    ec: *mut SceMiECC,
) -> *mut c_void {
    let s: &SceMi = unsafe { get(sce_mi) };
    let b = if binding.is_null() {
        None
    } else {
        let b = unsafe { &*binding };
        let (ctx_r, ctx_c) = (Ctx(b.Context), Ctx(b.Context));
        let (recv, close) = (b.Receive, b.Close);
        Some(OutBinding {
            receive: recv.map(|f| Box::new(move |d: &MessageData| unsafe { f(ctx_r.p(), std::ptr::from_ref(d).cast()) }) as Box<dyn FnMut(&MessageData) + Send>),
            close: close.map(|f| Box::new(move || unsafe { f(ctx_c.p()) }) as Box<dyn FnMut() + Send>),
        })
    };
    match s.bind_message_out_port(unsafe { cstr(transactor) }, unsafe { cstr(port) }, b) {
        Ok(p) => {
            unsafe { finish(ec, Ok(())) };
            boxed(p)
        }
        Err(e) => {
            unsafe { finish(ec, Err(e)) };
            std::ptr::null_mut()
        }
    }
}

/// `SceMiServiceLoop`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn SceMiServiceLoop(sce_mi: *mut c_void, g: SceMiServiceLoopHandler, context: *mut c_void, ec: *mut SceMiECC) -> c_int {
    let s: &SceMi = unsafe { get(sce_mi) };
    let n = match g {
        None => s.service_loop(None),
        Some(f) => {
            let mut h = move |pending: bool| unsafe { f(context, c_int::from(pending)) };
            s.service_loop(Some(&mut h))
        }
    };
    unsafe { finish(ec, Ok(())) };
    n as c_int
}

/// `SceMiParametersNew`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn SceMiParametersNew(params_file: *const c_char, ec: *mut SceMiECC) -> *mut c_void {
    unsafe { finish(ec, Ok(())) };
    boxed(SceMiParameters::new(&Infra::global(), unsafe { cstr(params_file) }))
}

/// `SceMiParametersDelete`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn SceMiParametersDelete(p: *mut c_void) {
    if !p.is_null() {
        drop(unsafe { Box::<SceMiParameters>::from_raw(p.cast()) });
    }
}

/// `SceMiParametersNumberOfObjects`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn SceMiParametersNumberOfObjects(p: *const c_void, kind: *const c_char, ec: *mut SceMiECC) -> c_uint {
    let p: &SceMiParameters = unsafe { get(p) };
    match p.number_of_objects(unsafe { cstr(kind) }) {
        Ok(n) => {
            unsafe { finish(ec, Ok(())) };
            n
        }
        Err(e) => {
            unsafe { finish(ec, Err(e)) };
            0
        }
    }
}

/// `SceMiParametersAttributeIntegerValue`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn SceMiParametersAttributeIntegerValue(p: *const c_void, kind: *const c_char, index: c_uint, name: *const c_char, ec: *mut SceMiECC) -> c_int {
    let p: &SceMiParameters = unsafe { get(p) };
    match p.attribute_integer_value(unsafe { cstr(kind) }, index, unsafe { cstr(name) }) {
        Ok(v) => {
            unsafe { finish(ec, Ok(())) };
            v as c_int
        }
        Err(e) => {
            unsafe { finish(ec, Err(e)) };
            0
        }
    }
}

/// `SceMiParametersAttributeStringValue`. The pointer is valid until the next 128 strings were returned on this thread.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn SceMiParametersAttributeStringValue(p: *const c_void, kind: *const c_char, index: c_uint, name: *const c_char, ec: *mut SceMiECC) -> *const c_char {
    let p: &SceMiParameters = unsafe { get(p) };
    match p.attribute_string_value(unsafe { cstr(kind) }, index, unsafe { cstr(name) }) {
        Ok(v) => {
            unsafe { finish(ec, Ok(())) };
            keep(&v)
        }
        Err(e) => {
            unsafe { finish(ec, Err(e)) };
            std::ptr::null()
        }
    }
}

/// `SceMiParametersOverrideAttributeIntegerValue`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn SceMiParametersOverrideAttributeIntegerValue(p: *mut c_void, kind: *const c_char, index: c_uint, name: *const c_char, value: c_int, ec: *mut SceMiECC) {
    let p: &mut SceMiParameters = unsafe { get_mut(p) };
    let r = p.override_attribute_integer_value(unsafe { cstr(kind) }, index, unsafe { cstr(name) }, i64::from(value));
    unsafe { finish(ec, r) };
}

/// `SceMiParametersOverrideAttributeStringValue`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn SceMiParametersOverrideAttributeStringValue(p: *mut c_void, kind: *const c_char, index: c_uint, name: *const c_char, value: *const c_char, ec: *mut SceMiECC) {
    let p: &mut SceMiParameters = unsafe { get_mut(p) };
    let r = p.override_attribute_string_value(unsafe { cstr(kind) }, index, unsafe { cstr(name) }, unsafe { cstr(value) });
    unsafe { finish(ec, r) };
}

/// `SceMiMessageDataNew`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn SceMiMessageDataNew(in_proxy: *const c_void, ec: *mut SceMiECC) -> *mut c_void {
    let p: &super::api::InPortProxy = unsafe { get(in_proxy) };
    unsafe { finish(ec, Ok(())) };
    boxed(p.new_message())
}

/// `SceMiMessageDataDelete`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn SceMiMessageDataDelete(m: *mut c_void) {
    if !m.is_null() {
        drop(unsafe { Box::<MessageData>::from_raw(m.cast()) });
    }
}

/// `SceMiMessageDataWidthInBits`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn SceMiMessageDataWidthInBits(m: *const c_void) -> c_uint {
    unsafe { get::<MessageData>(m) }.width_in_bits()
}

/// `SceMiMessageDataWidthInWords`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn SceMiMessageDataWidthInWords(m: *const c_void) -> c_uint {
    unsafe { get::<MessageData>(m) }.width_in_words()
}

/// `SceMiMessageDataSet`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn SceMiMessageDataSet(m: *mut c_void, i: c_uint, word: SceMiU32, ec: *mut SceMiECC) {
    let r = unsafe { get_mut::<MessageData>(m) }.set(i, word);
    unsafe { finish(ec, r) };
}

/// `SceMiMessageDataSetBit`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn SceMiMessageDataSetBit(m: *mut c_void, i: c_uint, bit: c_int, ec: *mut SceMiECC) {
    let r = unsafe { get_mut::<MessageData>(m) }.set_bit(i, bit != 0);
    unsafe { finish(ec, r) };
}

/// `SceMiMessageDataSetBitRange`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn SceMiMessageDataSetBitRange(m: *mut c_void, i: c_uint, range: c_uint, bits: SceMiU32, ec: *mut SceMiECC) {
    let r = unsafe { get_mut::<MessageData>(m) }.set_bit_range(i, range, bits);
    unsafe { finish(ec, r) };
}

/// `SceMiMessageDataGet`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn SceMiMessageDataGet(m: *const c_void, i: c_uint, ec: *mut SceMiECC) -> SceMiU32 {
    match unsafe { get::<MessageData>(m) }.get(i) {
        Ok(v) => {
            unsafe { finish(ec, Ok(())) };
            v
        }
        Err(e) => {
            unsafe { finish(ec, Err(e)) };
            0
        }
    }
}

/// `SceMiMessageDataGetBit`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn SceMiMessageDataGetBit(m: *const c_void, i: c_uint, ec: *mut SceMiECC) -> c_int {
    match unsafe { get::<MessageData>(m) }.get_bit(i) {
        Ok(v) => {
            unsafe { finish(ec, Ok(())) };
            c_int::from(v)
        }
        Err(e) => {
            unsafe { finish(ec, Err(e)) };
            0
        }
    }
}

/// `SceMiMessageDataGetBitRange`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn SceMiMessageDataGetBitRange(m: *const c_void, i: c_uint, range: c_uint, ec: *mut SceMiECC) -> SceMiU32 {
    match unsafe { get::<MessageData>(m) }.get_bit_range(i, range) {
        Ok(v) => {
            unsafe { finish(ec, Ok(())) };
            v
        }
        Err(e) => {
            unsafe { finish(ec, Err(e)) };
            0
        }
    }
}

/// `SceMiMessageDataCycleStamp`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn SceMiMessageDataCycleStamp(m: *const c_void) -> SceMiU64 {
    unsafe { get::<MessageData>(m) }.cycle_stamp()
}

/// `SceMiMessageInPortProxySend`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn SceMiMessageInPortProxySend(p: *mut c_void, m: *const c_void, ec: *mut SceMiECC) {
    let r = unsafe { get::<super::api::InPortProxy>(p) }.send(unsafe { get::<MessageData>(m) });
    unsafe { finish(ec, r) };
}

/// `SceMiMessageInPortProxyReplaceBinding`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn SceMiMessageInPortProxyReplaceBinding(p: *mut c_void, binding: *const SceMiMessageInPortBinding, ec: *mut SceMiECC) {
    let p: &super::api::InPortProxy = unsafe { get(p) };
    let b = if binding.is_null() {
        None
    } else {
        let b = unsafe { &*binding };
        let (ctx_r, ctx_c) = (Ctx(b.Context), Ctx(b.Context));
        let (ready, close) = (b.IsReady, b.Close);
        Some(InBinding {
            is_ready: ready.map(|f| Box::new(move || unsafe { f(ctx_r.p()) }) as Box<dyn FnMut() + Send>),
            close: close.map(|f| Box::new(move || unsafe { f(ctx_c.p()) }) as Box<dyn FnMut() + Send>),
        })
    };
    p.replace_binding(b);
    unsafe { finish(ec, Ok(())) };
}

/// `SceMiMessageInPortProxyTransactorName`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn SceMiMessageInPortProxyTransactorName(p: *const c_void) -> *const c_char {
    keep(unsafe { get::<super::api::InPortProxy>(p) }.transactor_name())
}

/// `SceMiMessageInPortProxyPortName`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn SceMiMessageInPortProxyPortName(p: *const c_void) -> *const c_char {
    keep(unsafe { get::<super::api::InPortProxy>(p) }.port_name())
}

/// `SceMiMessageInPortProxyPortWidth`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn SceMiMessageInPortProxyPortWidth(p: *const c_void) -> c_uint {
    unsafe { get::<super::api::InPortProxy>(p) }.port_width()
}

/// `SceMiMessageOutPortProxyReplaceBinding`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn SceMiMessageOutPortProxyReplaceBinding(p: *mut c_void, binding: *const SceMiMessageOutPortBinding, ec: *mut SceMiECC) {
    let p: &super::api::OutPortProxy = unsafe { get(p) };
    let b = if binding.is_null() {
        None
    } else {
        let b = unsafe { &*binding };
        let (ctx_r, ctx_c) = (Ctx(b.Context), Ctx(b.Context));
        let (recv, close) = (b.Receive, b.Close);
        Some(OutBinding {
            receive: recv.map(|f| Box::new(move |d: &MessageData| unsafe { f(ctx_r.p(), std::ptr::from_ref(d).cast()) }) as Box<dyn FnMut(&MessageData) + Send>),
            close: close.map(|f| Box::new(move || unsafe { f(ctx_c.p()) }) as Box<dyn FnMut() + Send>),
        })
    };
    p.replace_binding(b);
    unsafe { finish(ec, Ok(())) };
}

/// `SceMiMessageOutPortProxyTransactorName`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn SceMiMessageOutPortProxyTransactorName(p: *const c_void) -> *const c_char {
    keep(unsafe { get::<super::api::OutPortProxy>(p) }.transactor_name())
}

/// `SceMiMessageOutPortProxyPortName`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn SceMiMessageOutPortProxyPortName(p: *const c_void) -> *const c_char {
    keep(unsafe { get::<super::api::OutPortProxy>(p) }.port_name())
}

/// `SceMiMessageOutPortProxyPortWidth`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn SceMiMessageOutPortProxyPortWidth(p: *const c_void) -> c_uint {
    unsafe { get::<super::api::OutPortProxy>(p) }.port_width()
}

#[allow(dead_code)]
fn _types(_: SceMiErrorType) {}
