// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The C functions of 5.8.2.1 with their standard names, called the way a C host calls them (own test binary: they share the
//! process wide registry).

use scemi::capi::*;
use scemi::host::Cosim;
use scemi::pipe::{Dir, PipeCfg};
use scemi::{PipeHandle, World};
use std::ffi::{CString, c_void};
use std::sync::atomic::{AtomicUsize, Ordering};

static NOTES: AtomicUsize = AtomicUsize::new(0);

unsafe extern "C" fn on_notify(ctx: *mut c_void) {
    NOTES.fetch_add(ctx as usize, Ordering::SeqCst);
}

fn reg(path: &str, dir: Dir, bpe: usize, cap: usize, vis: u32) -> PipeHandle {
    let mut c = PipeCfg::new(dir);
    c.bytes_per_element = bpe;
    c.payload_max_elements = 4;
    c.buffer_max_elements = Some(cap);
    c.visibility_mode = vis;
    World::global().hdl_register(path, &c)
}

fn handle(path: &str) -> *mut c_void {
    let p = CString::new(path).unwrap();
    // SAFETY: a valid NUL terminated string.
    unsafe { scemi_pipe_c_handle(p.as_ptr()) }
}

#[test]
fn handles_queries_and_user_data() {
    let h = reg("capi.q", Dir::Input, 4, 16, 1);
    let p = handle("capi.q");
    assert_eq!(p as usize, h.0);
    assert_eq!(scemi_pipe_get_bytes_per_element(p), 4);
    assert_eq!(scemi_pipe_get_direction(p), 1);
    assert_eq!(scemi_pipe_get_depth(p), 16);
    let q = reg("capi.qo", Dir::Output, 1, 8, 1);
    assert_eq!(scemi_pipe_get_direction(q.0 as *mut c_void), 0);
    assert!(handle("capi.missing").is_null());
    assert!(scemi_pipe_get_user_data(p, 0x10 as *mut c_void).is_null());
    scemi_pipe_put_user_data(p, 0x10 as *mut c_void, 0x99 as *mut c_void);
    assert_eq!(scemi_pipe_get_user_data(p, 0x10 as *mut c_void) as usize, 0x99);
    assert!(scemi_pipe_get_user_data(p, 0x11 as *mut c_void).is_null());
    assert_eq!(scemi_pipe_set_eom_auto_flush(p, 1), 0);
    assert_eq!(scemi_pipe_set_eom_auto_flush(p, 0), 1);
}

#[test]
fn try_calls_with_words_and_bytes() {
    let h = reg("capi.w", Dir::Input, 4, 8, 1);
    let p = h.0 as *mut c_void;
    let w = World::global();
    // 3 elements of 4 bytes = 3 words, sent with an offset of one element in a 4 element buffer
    let data: [u32; 4] = [0xdead_0000, 0x1111_1111, 0x2222_2222, 0x3333_3333];
    // SAFETY: the buffer holds the 3 elements from byte offset 4.
    let sent = unsafe { scemi_pipe_c_try_send(p, 4, 3, data.as_ptr(), 1) };
    assert_eq!(sent, 3);
    let mut out = [0u8; 16];
    assert_eq!(w.hdl_try_receive(h, 0, 4, &mut out), (3, true));
    assert_eq!(&out[..4], &0x1111_1111u32.to_le_bytes());
    assert_eq!(&out[8..12], &0x3333_3333u32.to_le_bytes());
    // byte variant
    let bytes: Vec<u8> = (0..8).collect();
    // SAFETY: 2 elements of 4 bytes.
    let sent = unsafe { scemi_pipe_c_try_send_bytes(p, 0, 2, bytes.as_ptr() as *const _, 0) };
    assert_eq!(sent, 2);
    assert_eq!(scemi_pipe_c_can_send(p), 6);
    assert_eq!(scemi_pipe_c_try_flush(p), 0, "non-empty: flush not done");
    assert_eq!(scemi_pipe_c_in_flush_state(p), 1);
    assert_eq!(w.hdl_try_receive(h, 0, 2, &mut out), (2, false));
    assert_eq!(scemi_pipe_c_try_flush(p), 1);
}

#[test]
fn receive_calls_on_an_output_pipe() {
    let h = reg("capi.r", Dir::Output, 4, 8, 1);
    let p = h.0 as *mut c_void;
    let w = World::global();
    let el: Vec<u8> = (1..=12).collect();
    w.hdl_try_send(h, 0, 3, &el, true);
    assert_eq!(scemi_pipe_c_can_receive(p), 3);
    let mut words = [0xffff_ffffu32; 4];
    let mut eom = 0u8;
    // SAFETY: room for byte offset 4 plus 2 elements (12 bytes of the 16 byte buffer).
    let got = unsafe { scemi_pipe_c_try_receive(p, 4, 2, words.as_mut_ptr(), &mut eom) };
    assert_eq!(got, 2);
    assert_eq!(eom, 0);
    assert_eq!(words[0], 0xffff_ffff, "bytes before the offset are untouched");
    assert_eq!(words[1], u32::from_le_bytes([1, 2, 3, 4]));
    assert_eq!(words[2], u32::from_le_bytes([5, 6, 7, 8]));
    let mut bytes = [0u8; 8];
    // SAFETY: room for one element at offset 0.
    let got = unsafe { scemi_pipe_c_try_receive_bytes(p, 0, 2, bytes.as_mut_ptr() as *mut _, &mut eom) };
    assert_eq!((got, eom), (1, 1));
    assert_eq!(&bytes[..4], &[9, 10, 11, 12]);
}

#[test]
fn notify_callbacks_through_the_c_api() {
    let h = reg("capi.n", Dir::Output, 1, 8, 1);
    let p = h.0 as *mut c_void;
    World::global().start();
    NOTES.store(0, Ordering::SeqCst);
    let cb = scemi_pipe_set_notify_callback(p, Some(on_notify), 5 as *mut c_void, 0);
    assert!(!cb.is_null());
    assert_eq!(scemi_pipe_get_notify_context(cb) as usize, 5);
    // a pending receive, then the HDL send fills the pipe
    let mut b = [0u8; 8];
    let mut eom = 0u8;
    // SAFETY: an 8 byte buffer for 8 elements.
    unsafe { scemi_pipe_c_try_receive_bytes(p, 0, 1, b.as_mut_ptr() as *mut _, &mut eom) };
    World::global().hdl_try_send(h, 0, 8, &[1; 8], false);
    World::global().dispatch_c(h);
    assert_eq!(NOTES.load(Ordering::SeqCst), 5);
    scemi_pipe_clear_notify_callback(cb);
    assert!(scemi_pipe_get_notify_context(cb).is_null());
}

#[test]
fn blocking_calls_on_a_host_thread() {
    let h = reg("capi.b", Dir::Input, 1, 5, 1);
    let w = World::global();
    w.start();
    let mut cosim = Cosim::new(w);
    cosim.spawn("c-host", |_| {
        let p = handle("capi.b");
        let msg: Vec<u8> = (1..=30).collect();
        // SAFETY: 30 elements of 1 byte.
        unsafe { scemi_pipe_c_send_bytes(p, 30, msg.as_ptr() as *const _, 1) };
        scemi_pipe_c_flush(p);
    });
    let mut got = Vec::new();
    for _ in 0..400 {
        cosim.run();
        w.dispatch_c(h);
        let mut o = [0u8; 1];
        let (n, _) = w.hdl_try_receive(h, 0, 1, &mut o);
        if n == 1 {
            got.push(o[0]);
        }
        w.dispatch_c(h);
        if cosim.all_done() {
            break;
        }
    }
    assert!(cosim.all_done());
    assert!(cosim.shutdown().is_empty());
    assert_eq!(got, (1..=30).collect::<Vec<u8>>());
    let mine: Vec<_> = w.violations().into_iter().filter(|v| v.who.starts_with("capi.b")).collect();
    assert!(mine.is_empty(), "{mine:?}");
}

#[test]
fn errors_are_recorded_and_return_zero() {
    let h = reg("capi.e", Dir::Input, 1, 8, 1);
    let p = h.0 as *mut c_void;
    let mut eom = 0u8;
    let mut b = [0u8; 4];
    // SAFETY: a valid buffer; the call is a direction error and does nothing.
    let got = unsafe { scemi_pipe_c_try_receive_bytes(p, 0, 1, b.as_mut_ptr() as *mut _, &mut eom) };
    assert_eq!(got, 0);
    assert!(World::global().violations().iter().any(|v| v.rule.id() == "SCEMI-P-DIR"));
}
