// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The C functions of SCE-MI 2.4 section 5.8.2.1 (`scemi_pipe_c_*` and friends) with their standard names and signatures, over the
//! process wide registry [`World::global`]. Rust code should use [`crate::host`]; this module is for C hosts and for exactness of
//! the names. `void *pipe_handle` is the [`PipeHandle`] value (never NULL); `svBitVecVal` is `u32`, `svBit` is `u8`.
//!
//! An error (invalid handle, wrong direction, bad arguments) is recorded as a violation in the registry, printed to stderr as
//! `SCEMI VIOLATION ...`, and the call returns 0 / does nothing. The blocking functions need a host thread (see [`crate::host`]).

use crate::host::HostPipe;
use crate::world::{ApiError, CallbackHandle, PipeHandle, World};
use std::ffi::{CStr, c_char, c_int, c_void};

/// `typedef void (*scemi_pipe_notify_callback)(void *context)`.
pub type ScemiPipeNotifyCallback = Option<unsafe extern "C" fn(context: *mut c_void)>;

fn handle(p: *mut c_void) -> PipeHandle {
    PipeHandle(p as usize)
}

fn pipe(p: *mut c_void) -> HostPipe {
    HostPipe::from_handle(World::global(), handle(p))
}

fn check<T: Default>(r: Result<T, ApiError>) -> T {
    match r {
        Ok(v) => v,
        Err(e) => {
            eprintln!("SCEMI VIOLATION {}: {}", e.rule.id(), e.msg);
            T::default()
        }
    }
}

fn words_to_bytes(words: *const u32, nbytes: usize) -> Vec<u8> {
    let nw = nbytes.div_ceil(4);
    // SAFETY: the caller of the C function guarantees `words` holds the requested elements from the byte offset on.
    let w = unsafe { std::slice::from_raw_parts(words, nw) };
    w.iter().flat_map(|x| x.to_le_bytes()).take(nbytes).collect()
}

/// Run `f` over a byte view of `words` (read first so that bytes outside the transfer keep their value) and write it back.
fn with_words_mut<R>(words: *mut u32, nbytes: usize, f: impl FnOnce(&mut [u8]) -> R) -> R {
    let nw = nbytes.div_ceil(4);
    // SAFETY: as `words_to_bytes`, and the buffer is writable for an output argument.
    let w = unsafe { std::slice::from_raw_parts_mut(words, nw) };
    let mut b: Vec<u8> = w.iter().flat_map(|x| x.to_le_bytes()).collect();
    let r = f(&mut b);
    for (i, x) in w.iter_mut().enumerate() {
        *x = u32::from_le_bytes([b[4 * i], b[4 * i + 1], b[4 * i + 2], b[4 * i + 3]]);
    }
    r
}

/// `void *scemi_pipe_c_handle(const char *endpoint_path)`: NULL when there is no such endpoint.
///
/// # Safety
/// `endpoint_path` must be a valid NUL terminated string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn scemi_pipe_c_handle(endpoint_path: *const c_char) -> *mut c_void {
    // SAFETY: the caller passes a NUL terminated string.
    let path = unsafe { CStr::from_ptr(endpoint_path) }.to_string_lossy().into_owned();
    match World::global().c_handle(&path) {
        Ok(h) => h.0 as *mut c_void,
        Err(e) => {
            eprintln!("SCEMI VIOLATION {}: {}", e.rule.id(), e.msg);
            std::ptr::null_mut()
        }
    }
}

/// `svBit scemi_pipe_set_eom_auto_flush(void *pipe_handle, svBit enabled)`: returns the previous setting.
#[unsafe(no_mangle)]
pub extern "C" fn scemi_pipe_set_eom_auto_flush(pipe_handle: *mut c_void, enabled: u8) -> u8 {
    u8::from(check(World::global().set_eom_auto_flush(handle(pipe_handle), enabled != 0)))
}

/// `scemi_pipe_set_notify_callback`.
#[unsafe(no_mangle)]
pub extern "C" fn scemi_pipe_set_notify_callback(
    pipe_handle: *mut c_void,
    notify_callback: ScemiPipeNotifyCallback,
    notify_context: *mut c_void,
    callback_threshold: c_int,
) -> *mut c_void {
    let Some(cb) = notify_callback else {
        eprintln!("SCEMI VIOLATION: scemi_pipe_set_notify_callback with a NULL callback");
        return std::ptr::null_mut();
    };
    let ctx = notify_context as usize;
    let f = Box::new(move || {
        // SAFETY: the C caller registered this function and context pair.
        unsafe { cb(ctx as *mut c_void) }
    });
    match World::global().set_notify_callback(handle(pipe_handle), f, callback_threshold.max(0) as usize, ctx) {
        Ok(h) => h.0 as usize as *mut c_void,
        Err(e) => {
            eprintln!("SCEMI VIOLATION {}: {}", e.rule.id(), e.msg);
            std::ptr::null_mut()
        }
    }
}

/// `void scemi_pipe_clear_notify_callback(scemi_pipe_notify_callback_handle)`.
#[unsafe(no_mangle)]
pub extern "C" fn scemi_pipe_clear_notify_callback(notify_callback_handle: *mut c_void) {
    check(World::global().clear_notify_callback(CallbackHandle(notify_callback_handle as u64)));
}

/// `void *scemi_pipe_get_notify_context(scemi_pipe_notify_callback_handle)`.
#[unsafe(no_mangle)]
pub extern "C" fn scemi_pipe_get_notify_context(notify_callback_handle: *mut c_void) -> *mut c_void {
    World::global().get_notify_context(CallbackHandle(notify_callback_handle as u64)) as *mut c_void
}

/// `void scemi_pipe_put_user_data(void *pipe_handle, void *user_key, void *user_data)`.
#[unsafe(no_mangle)]
pub extern "C" fn scemi_pipe_put_user_data(pipe_handle: *mut c_void, user_key: *mut c_void, user_data: *mut c_void) {
    check(World::global().put_user_data(handle(pipe_handle), user_key as usize, user_data as usize));
}

/// `void *scemi_pipe_get_user_data(void *pipe_handle, void *user_key)`: NULL if never stored.
#[unsafe(no_mangle)]
pub extern "C" fn scemi_pipe_get_user_data(pipe_handle: *mut c_void, user_key: *mut c_void) -> *mut c_void {
    World::global().get_user_data(handle(pipe_handle), user_key as usize) as *mut c_void
}

/// `int scemi_pipe_get_bytes_per_element(void *pipe_handle)`.
#[unsafe(no_mangle)]
pub extern "C" fn scemi_pipe_get_bytes_per_element(pipe_handle: *mut c_void) -> c_int {
    check(World::global().get_bytes_per_element(handle(pipe_handle))) as c_int
}

/// `svBit scemi_pipe_get_direction(void *pipe_handle)`: 1 for an input pipe, 0 for an output pipe.
#[unsafe(no_mangle)]
pub extern "C" fn scemi_pipe_get_direction(pipe_handle: *mut c_void) -> u8 {
    u8::from(check(World::global().get_direction(handle(pipe_handle))))
}

/// `int scemi_pipe_get_depth(void *pipe_handle)`.
#[unsafe(no_mangle)]
pub extern "C" fn scemi_pipe_get_depth(pipe_handle: *mut c_void) -> c_int {
    check(World::global().get_depth(handle(pipe_handle))) as c_int
}

/// `void scemi_pipe_c_send(void *, int num_elements, const svBitVecVal *data, svBit eom)`: blocking.
///
/// # Safety
/// `data` must hold `num_elements` elements of the pipe.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn scemi_pipe_c_send(pipe_handle: *mut c_void, num_elements: c_int, data: *const u32, eom: u8) {
    let p = pipe(pipe_handle);
    let n = num_elements.max(0) as usize;
    let bytes = words_to_bytes(data, n * p.bytes_per_element());
    check(p.send(n, &bytes, eom != 0));
}

/// `void scemi_pipe_c_send_bytes(void *, int num_elements, const char *data, svBit eom)`: blocking.
///
/// # Safety
/// `data` must hold `num_elements` elements of the pipe.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn scemi_pipe_c_send_bytes(pipe_handle: *mut c_void, num_elements: c_int, data: *const c_char, eom: u8) {
    let p = pipe(pipe_handle);
    let n = num_elements.max(0) as usize;
    // SAFETY: the caller guarantees `num_elements` elements at `data`.
    let bytes = unsafe { std::slice::from_raw_parts(data as *const u8, n * p.bytes_per_element()) };
    check(p.send(n, bytes, eom != 0));
}

/// `void scemi_pipe_c_flush(void *pipe_handle)`: blocking.
#[unsafe(no_mangle)]
pub extern "C" fn scemi_pipe_c_flush(pipe_handle: *mut c_void) {
    check(pipe(pipe_handle).flush());
}

/// `int scemi_pipe_c_try_send(void *, int byte_offset, int num_elements, const svBitVecVal *data, svBit eom)`.
///
/// # Safety
/// `data` must hold `byte_offset + num_elements * bytes_per_element` bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn scemi_pipe_c_try_send(pipe_handle: *mut c_void, byte_offset: c_int, num_elements: c_int, data: *const u32, eom: u8) -> c_int {
    let p = pipe(pipe_handle);
    let (off, n) = (byte_offset.max(0) as usize, num_elements.max(0) as usize);
    let bytes = words_to_bytes(data, off + n * p.bytes_per_element());
    check(p.try_send(off, n, &bytes, eom != 0)) as c_int
}

/// `int scemi_pipe_c_try_send_bytes(void *, int byte_offset, int num_elements, const char *data, svBit eom)`.
///
/// # Safety
/// `data` must hold `byte_offset + num_elements * bytes_per_element` bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn scemi_pipe_c_try_send_bytes(pipe_handle: *mut c_void, byte_offset: c_int, num_elements: c_int, data: *const c_char, eom: u8) -> c_int {
    let p = pipe(pipe_handle);
    let (off, n) = (byte_offset.max(0) as usize, num_elements.max(0) as usize);
    // SAFETY: the caller guarantees the buffer size.
    let bytes = unsafe { std::slice::from_raw_parts(data as *const u8, off + n * p.bytes_per_element()) };
    check(p.try_send(off, n, bytes, eom != 0)) as c_int
}

/// `int scemi_pipe_c_try_flush(void *pipe_handle)`.
#[unsafe(no_mangle)]
pub extern "C" fn scemi_pipe_c_try_flush(pipe_handle: *mut c_void) -> c_int {
    c_int::from(check(pipe(pipe_handle).try_flush()))
}

/// `int scemi_pipe_c_can_send(void *pipe_handle)`.
#[unsafe(no_mangle)]
pub extern "C" fn scemi_pipe_c_can_send(pipe_handle: *mut c_void) -> c_int {
    check(pipe(pipe_handle).can_send()) as c_int
}

/// `void scemi_pipe_c_receive(void *, int num_elements, int *num_elements_valid, svBitVecVal *data, svBit *eom)`: blocking.
///
/// # Safety
/// `num_elements_valid`, `data` (room for `num_elements` elements) and `eom` must be valid for writing.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn scemi_pipe_c_receive(pipe_handle: *mut c_void, num_elements: c_int, num_elements_valid: *mut c_int, data: *mut u32, eom: *mut u8) {
    let p = pipe(pipe_handle);
    let n = num_elements.max(0) as usize;
    let (valid, e) = with_words_mut(data, n * p.bytes_per_element(), |b| check(p.receive(n, b)));
    // SAFETY: the caller passes valid output pointers.
    unsafe {
        *num_elements_valid = valid as c_int;
        *eom = u8::from(e);
    }
}

/// `void scemi_pipe_c_receive_bytes(void *, int num_elements, int *num_elements_valid, char *data, svBit *eom)`: blocking.
///
/// # Safety
/// As [`scemi_pipe_c_receive`], with `data` a byte buffer.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn scemi_pipe_c_receive_bytes(pipe_handle: *mut c_void, num_elements: c_int, num_elements_valid: *mut c_int, data: *mut c_char, eom: *mut u8) {
    let p = pipe(pipe_handle);
    let n = num_elements.max(0) as usize;
    // SAFETY: the caller guarantees the buffer size.
    let buf = unsafe { std::slice::from_raw_parts_mut(data as *mut u8, n * p.bytes_per_element()) };
    let (valid, e) = check(p.receive(n, buf));
    // SAFETY: the caller passes valid output pointers.
    unsafe {
        *num_elements_valid = valid as c_int;
        *eom = u8::from(e);
    }
}

/// `int scemi_pipe_c_try_receive(void *, int byte_offset, int num_elements, svBitVecVal *data, svBit *eom)`.
///
/// # Safety
/// `data` must have room for `byte_offset + num_elements * bytes_per_element` bytes and `eom` be valid for writing.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn scemi_pipe_c_try_receive(pipe_handle: *mut c_void, byte_offset: c_int, num_elements: c_int, data: *mut u32, eom: *mut u8) -> c_int {
    let p = pipe(pipe_handle);
    let (off, n) = (byte_offset.max(0) as usize, num_elements.max(0) as usize);
    let (got, e) = with_words_mut(data, off + n * p.bytes_per_element(), |b| check(p.try_receive(off, n, b)));
    // SAFETY: valid output pointer.
    unsafe { *eom = u8::from(e) };
    got as c_int
}

/// `int scemi_pipe_c_try_receive_bytes(...)`.
///
/// # Safety
/// As [`scemi_pipe_c_try_receive`], with `data` a byte buffer.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn scemi_pipe_c_try_receive_bytes(pipe_handle: *mut c_void, byte_offset: c_int, num_elements: c_int, data: *mut c_char, eom: *mut u8) -> c_int {
    let p = pipe(pipe_handle);
    let (off, n) = (byte_offset.max(0) as usize, num_elements.max(0) as usize);
    // SAFETY: the caller guarantees the buffer size.
    let buf = unsafe { std::slice::from_raw_parts_mut(data as *mut u8, off + n * p.bytes_per_element()) };
    let (got, e) = check(p.try_receive(off, n, buf));
    // SAFETY: valid output pointer.
    unsafe { *eom = u8::from(e) };
    got as c_int
}

/// `svBit scemi_pipe_c_in_flush_state(void *pipe_handle)`.
#[unsafe(no_mangle)]
pub extern "C" fn scemi_pipe_c_in_flush_state(pipe_handle: *mut c_void) -> u8 {
    u8::from(pipe(pipe_handle).in_flush_state())
}

/// `int scemi_pipe_c_can_receive(void *pipe_handle)`.
#[unsafe(no_mangle)]
pub extern "C" fn scemi_pipe_c_can_receive(pipe_handle: *mut c_void) -> c_int {
    check(pipe(pipe_handle).can_receive()) as c_int
}
